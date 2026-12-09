//! Decode command payloads while the owning TMLB and its relative-offset tail are available.
use super::{Result, Timeline};
use serde_json::{Value, json};

fn word(bytes: &[u8], at: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(
        bytes
            .get(at..at + 4)
            .ok_or("short TMB visual field")?
            .try_into()?,
    ))
}

fn scalar(bytes: &[u8], at: usize) -> Result<f32> {
    let value = f32::from_bits(word(bytes, at)?);
    if !value.is_finite() {
        return Err("nonfinite TMB visual field".into());
    }
    Ok(value)
}

fn tail<'a>(t: &Timeline<'a>, index: usize, relative: usize) -> Result<&'a [u8]> {
    let last = t.entries.last().ok_or("empty TMLB")?;
    let start = last.offset + 8 + last.payload.len();
    let target = (t.entries[index].offset + 8)
        .checked_add(relative)
        .ok_or("TMB offset overflow")?;
    t.tail
        .get(
            target
                .checked_sub(start)
                .ok_or("visual offset before tail")?..,
        )
        .ok_or_else(|| "visual offset beyond tail".into())
}

fn curve(t: &Timeline<'_>, id: u32) -> Result<Vec<[f32; 5]>> {
    let (i, e) = t
        .entries
        .iter()
        .enumerate()
        .find(|(_, e)| {
            e.tag == *b"TMFC"
                && e.payload.get(..2) == Some(&(id as u16).to_le_bytes())
                && id <= u16::MAX.into()
        })
        .ok_or("missing movement TMFC")?;
    if word(e.payload, 8)? != 1 {
        return Err("expected one movement TMFC channel".into());
    }
    let header = tail(t, i, word(e.payload, 4)? as usize + 4)?;
    let count = word(header, 12)? as usize;
    if !(1..=4096).contains(&count) {
        return Err("invalid movement TMFC key count".into());
    }
    let at = word(header, 8)? as usize;
    let bytes = header
        .get(at..at + count * 24)
        .ok_or("short movement curve")?;
    bytes
        .chunks_exact(24)
        .map(|row| {
            Ok([
                scalar(row, 4)?,
                scalar(row, 12)?,
                scalar(row, 16)?,
                scalar(row, 20)?,
                word(row, 0)? as f32,
            ])
        })
        .collect()
}

pub(super) fn decode(t: &Timeline<'_>, i: usize) -> Result<Option<Value>> {
    let e = &t.entries[i];
    let p = e.payload;
    Ok(Some(match &e.tag {
        b"C018" | b"C058" | b"C059" | b"C083" | b"C084" | b"C104" | b"C178" => {
            use super::rare_commands::{Operation, decode_command};
            let command = decode_command(e.tag, p)?.ok_or("missing visual command")?;
            let layout = match command.operation {
                Operation::LayoutTransform {
                    translation,
                    rotation,
                    scale,
                } => {
                    json!({"command":"transform","translation":translation,"rotation":rotation,"scale":scale})
                }
                Operation::LayoutEffectStart { time, mode, .. } => {
                    json!({"command":"effectStart","time":time,"mode":mode})
                }
                Operation::LayoutEffectTrigger { trigger } => {
                    json!({"command":"effectTrigger","trigger":trigger})
                }
                Operation::GroupTimeline {
                    wait_for_completion,
                    selector,
                    ..
                } => {
                    json!({"command":"groupTimeline","waitForCompletion":wait_for_completion,"selector":selector})
                }
                Operation::LayoutControl { flags } => json!({"command":"control","flags":flags}),
                Operation::FacingProgress { curve_id, .. } => {
                    return Ok(Some(
                        json!({"kind":"facing","curveId":curve_id,"keys":curve(t,curve_id)?}),
                    ));
                }
                _ => return Err("unexpected TMB layout operation".into()),
            };
            json!({"kind":"layout","bindingWord":command.binding_word,"layout":layout})
        }
        b"C094" => {
            let offset = word(p, 20)?;
            let mut mask = 15;
            if offset != 0 {
                let filter = tail(t, i, offset as usize)?;
                if word(filter, 0)? != 0 {
                    mask = word(filter, 4)?;
                }
            }
            json!({"kind":"fade","from":scalar(p,12)?,"to":scalar(p,16)?,"mask":mask})
        }
        b"C093" => {
            let color = |at| -> Result<[f32; 4]> {
                if word(p, at + 4)? != 4 {
                    return Err("invalid C093 vector length".into());
                }
                let b = tail(t, i, word(p, at)? as usize)?;
                Ok([scalar(b, 0)?, scalar(b, 4)?, scalar(b, 8)?, scalar(b, 12)?])
            };
            json!({"kind":"color","from":color(12)?,"to":color(20)?})
        }
        b"C117" | b"C177" => {
            let id = word(p, 12)?;
            json!({"kind":"move","backwards":e.tag==*b"C177","curveId":id,"keys":curve(t,id)?})
        }
        b"C202" => json!({"kind":"weaponPart","part":word(p,12)?,
            "hideStart":p.get(16).ok_or("short C202")? != &0,"hideEnd":p.get(17).ok_or("short C202")? != &0}),
        b"C031" => {
            if word(p, 4)? == 0 {
                return Ok(None);
            }
            let packed = word(p, 12)?;
            json!({"kind":"weaponAnimation","animation":packed as u16,"target":packed>>16})
        }
        _ => return Ok(None),
    }))
}

#[cfg(all(test, feature = "data-snapshot"))]
mod tests {
    use super::*;
    use crate::tmb::TimelineEntry;

    #[test]
    fn color_vectors_are_relative_to_payload_and_confined_to_tail() {
        let mut payload = [0u8; 32];
        payload[12..16].copy_from_slice(&32u32.to_le_bytes());
        payload[16..20].copy_from_slice(&4u32.to_le_bytes());
        payload[20..24].copy_from_slice(&48u32.to_le_bytes());
        payload[24..28].copy_from_slice(&4u32.to_le_bytes());
        let colors: Vec<_> = [1.0f32, 0., 0.5, 1., 2.25, 3., 1.5, 1.]
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect();
        let parse = |payload: &[u8], tail: &[u8]| {
            let timeline = Timeline {
                offset: 0,
                entries: vec![TimelineEntry {
                    offset: 12,
                    tag: *b"C093",
                    payload,
                }],
                tail,
            };
            decode(&timeline, 0)
        };
        let command = parse(&payload, &colors).unwrap().unwrap();
        assert_eq!(command["to"], json!([2.25, 3., 1.5, 1.]));
        assert!(parse(&payload, &colors[..31]).is_err());
        payload[16] = 3;
        assert!(parse(&payload, &colors).is_err());
    }
}
