//! Offline authoring tool; import-action.py can also build it against a specific data checkout.
#[cfg(feature = "data-snapshot")]
#[path = "data_snapshot/binary.rs"]
mod binary;
#[cfg(feature = "data-snapshot")]
#[path = "data_snapshot/havok.rs"]
mod havok;
#[cfg(feature = "data-snapshot")]
#[path = "data_snapshot/tmb.rs"]
mod tmb;
#[cfg(not(feature = "data-snapshot"))]
use icexiv_data::tmb::{ResourceKind, Timeline, TimelineLimits};
use serde_json::{Value, json};
use std::{
    error::Error,
    path::{Component, Path},
};
#[cfg(feature = "data-snapshot")]
use tmb::{ResourceKind, Timeline, TimelineLimits};
type Result<T> = std::result::Result<T, Box<dyn Error>>;

#[path = "../../src/assets/formats/tmb.rs"]
mod rare_commands;
mod visual_commands;

fn walk(
    read: &mut impl FnMut(&str) -> Result<Vec<u8>>,
    path: &str,
    stack: &mut Vec<String>,
    calls: &mut Vec<Value>,
    output: &mut Vec<Value>,
    clips: &mut Option<Vec<Value>>,
    props: &mut Vec<Value>,
    sounds: &mut Vec<Value>,
    visuals: &mut Vec<Value>,
    budget: &mut usize,
) -> Result<()> {
    if path.is_empty()
        || !path
            .split('/')
            .all(|p| !p.is_empty() && p != "." && p != "..")
        || !Path::new(path)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
    {
        return Err("invalid logical TMB path".into());
    }
    if stack.len() >= 32 || stack.iter().any(|p| p == path) {
        return Err(format!("recursive C002 at {path}").into());
    }
    *budget = budget.checked_sub(1).ok_or("TMB expansion limit")?;
    stack.push(path.to_owned());
    let bytes = read(path)?;
    if bytes.len() > 16 << 20 {
        return Err("TMB size limit".into());
    }
    if rare_commands::has_extended_header(&bytes) {
        let wide = rare_commands::parse_envelope(&bytes)?;
        // These layout cues target a world object or a layout sound binding.
        // Neither carries a C002/C010/C012/C063 resource for the action manifest.
        wide.validate_extended_layout()?;
        stack.pop();
        return Ok(());
    }
    let timelines = Timeline::parse_sequence(&bytes, TimelineLimits::default())?;
    let [t] = timelines.as_slice() else {
        return Err("expected one standalone timeline".into());
    };
    walk_timeline(
        read, t, path, stack, calls, output, clips, props, sounds, visuals, budget,
    )?;
    stack.pop();
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn walk_timeline(
    read: &mut impl FnMut(&str) -> Result<Vec<u8>>,
    t: &Timeline<'_>,
    path: &str,
    stack: &mut Vec<String>,
    calls: &mut Vec<Value>,
    output: &mut Vec<Value>,
    clips: &mut Option<Vec<Value>>,
    props: &mut Vec<Value>,
    sounds: &mut Vec<Value>,
    visuals: &mut Vec<Value>,
    budget: &mut usize,
) -> Result<()> {
    for l in t.command_links(4 << 20, 1_000_000)? {
        let entry = &t.entries[l.command];
        let link = |id: u16, start: i16, duration: i32| -> Result<Value> {
            let actor = t.actor(l.actor)?;
            let track = t.track(l.track)?;
            let conditions = track.conditions().map(|cs| {
                cs.map(|c| [c.operation, c.value, c.float_value.to_bits()]).collect::<Vec<_>>()
            });
            Ok(json!({"tmb":path,"actor":actor.id,"actor_start":actor.start,
                "ability_delay":actor.ability_delay,"track":track.id,"track_start":track.start,
                "conditions":conditions,"command":id,"start":start,"duration":duration}))
        };
        if let Some(mut visual) = visual_commands::decode(t, l.command)? {
            if visuals.len() >= 4096 {
                return Err("visual command count limit".into());
            }
            let p = entry.payload;
            let id = u16::from_le_bytes(p[..2].try_into()?);
            let start = i16::from_le_bytes(p[2..4].try_into()?);
            // C031's first word is an enable flag. Its animation persists until replaced.
            let duration = if entry.tag == *b"C031" {
                1
            } else {
                i32::from_le_bytes(p[4..8].try_into()?)
            };
            calls.push(link(id, start, duration)?);
            visual["chain"] = json!(calls);
            visuals.push(visual);
            calls.pop();
            continue;
        }
        if let Some(prop) = rare_commands::decode_prop(entry.tag, entry.payload) {
            if prop.model != 0 && prop.body != 0 {
                calls.push(link(prop.id, prop.start, prop.duration)?);
                let packed = u64::from(prop.variant) << 32 | u64::from(prop.body) << 16 | u64::from(prop.model);
                let mut record = json!({"chain":calls, "modelMain":packed.to_string(),
                    "modelId":prop.model, "bodyId":prop.body, "variantId":prop.variant,
                    "summonId":prop.summon_id, "atchState":prop.attach_state});
                if entry.tag == *b"C043" {
                    record["source"] = json!("c043");
                    record["commandType"] = json!(8);
                }
                props.push(record);
                calls.pop();
            }
            continue;
        }
        let Some(r) = t.command_resource(l.command)? else {
            continue;
        };
        let c010 = clips.is_some() && matches!(&entry.tag, b"C010" | b"C009");
        if !c010
            && !matches!(
                r.kind,
                ResourceKind::Timeline | ResourceKind::Effect | ResourceKind::Sound
            )
        {
            continue;
        }
        calls.push(link(r.id, r.start, r.duration)?);
        let name = std::str::from_utf8(r.name)?;
        if r.kind == ResourceKind::Timeline {
            let name = if name.ends_with(".tmb") {
                name.to_owned()
            } else {
                format!("{name}.tmb")
            };
            walk(
                read, &name, stack, calls, output, clips, props, sounds, visuals, budget,
            )?;
        } else if r.kind == ResourceKind::Sound {
            if sounds.len() < 1024 {
                sounds.push(json!({"chain":calls,"scd":name}));
            }
        } else if c010 {
            let clips = clips.as_mut().unwrap();
            if clips.len() >= 1024 {
                return Err("C010 occurrence limit".into());
            }
            let mut clip = json!({"chain":calls,"name":name});
            if entry.tag == *b"C010" && entry.payload[12] == 1 {
                let frame = |offset| {
                    f32::from_le_bytes(entry.payload[offset..offset + 4].try_into().unwrap())
                };
                let frames = [frame(16), frame(20)];
                if !frames.iter().all(|f| f.is_finite()) {
                    return Err("nonfinite C010 source frames".into());
                }
                clip["sourceFrames"] = json!(frames);
            }
            clips.push(clip);
        } else {
            if output.len() >= 1024 {
                return Err("C012 occurrence limit".into());
            }
            let fx = t.effect_command(l.command)?.ok_or("expected C012")?;
            let targets = fx
                .targets
                .map(|b| json!({"origin":b.origin,"kind":b.kind,"id":b.id}));
            output.push(json!({"chain":calls,"targets":targets,"avfx":name,"scale":fx.scale,"rotation_radians":fx.rotation_radians,"position":fx.position,"color":fx.color,"visibility":fx.visibility}));
        }
        calls.pop();
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "pack")]
    #[test]
    fn retail_import_matches_timeline_frame_fixtures() -> Result<()> {
        let Some(dir) = std::env::var_os("XIV_GAME_DIR") else {
            return Ok(());
        };
        let root = Path::new(&dir).join("sqpack");
        let rt = tokio::runtime::Builder::new_current_thread().build()?;
        let sq = icexiv_data::sqpack::SqPack::new(
            rt.block_on(icexiv_data::sqpack::local::Local::new(root))?,
        );
        for (path, fixture) in [
            (
                "chara/action/mon_sp/m0403/mon_sp048.tmb",
                include_str!("../../tests/fixtures/tmb/facing.json"),
            ),
            (
                "chara/action/magic/cnj_white/stone.tmb",
                include_str!("../../tests/fixtures/tmb/stone.json"),
            ),
        ] {
            let mut clips = Some(Vec::new());
            let mut effects = Vec::new();
            let mut visuals = Vec::new();
            walk(
                &mut |name| Ok(rt.block_on(sq.read(name))?),
                path,
                &mut vec![],
                &mut vec![],
                &mut effects,
                &mut clips,
                &mut vec![],
                &mut vec![],
                &mut visuals,
                &mut 1024,
            )?;
            let expected: Value = serde_json::from_str(fixture)?;
            if expected["kind"] == "facing" {
                let actual = visuals.iter().find(|v| v["kind"] == "facing").unwrap();
                assert_eq!(actual["chain"], expected["chain"]);
                assert_eq!(actual["curveId"], expected["curveId"]);
                assert_eq!(
                    serde_json::from_value::<Vec<[f32; 5]>>(actual["keys"].clone())?,
                    serde_json::from_value::<Vec<[f32; 5]>>(expected["keys"].clone())?
                );
            } else {
                assert_eq!(json!({"effects":effects,"clips":clips}), expected);
            }
        }
        Ok(())
    }

    #[test]
    fn c043_type8_payload_decodes_loop_prop_window() {
        let payload = [
            0x1d, 0x00, 0x00, 0x00, 0x3c, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x08, 0x00,
            0x00, 0x00, 0xad, 0x26, 0x29, 0x00, 0x01, 0x00, 0x00, 0x00,
        ];
        let decode = |p: &[u8]| rare_commands::decode_prop(*b"C043", p);
        let prop = decode(&payload).unwrap();
        assert_eq!(
            (
                prop.id,
                prop.start,
                prop.duration,
                prop.model,
                prop.body,
                prop.variant
            ),
            (29, 0, 60, 9901, 41, 1)
        );
        assert!(decode(&payload[..20]).is_none());
        let mut other_type = payload;
        other_type[12] = 7;
        assert!(decode(&other_type).is_none());
    }
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().collect();
    #[cfg(feature = "pack")]
    if args.get(1).is_some_and(|s| s == "--pack") {
        return pack::run(&args[2..]);
    }
    if !matches!(args.len(), 3 | 4) || args.get(3).is_some_and(|s| s != "--clips") {
        return Err("usage: icexiv-action EXTRACTED_ROOT LOGICAL_TMB [--clips] | --pack SQPACK (ACTION_ID | --timeline ID | --timelines CSV) CAS [--actor RACE [--weapon-style bt_STYLE] [--face FACE_SET]] [PAP ...]".into());
    }
    let root = Path::new(&args[1]);
    let mut events = vec![];
    let mut clips = (args.get(3).map(String::as_str) == Some("--clips")).then(Vec::new);
    let mut props = vec![];
    let mut sounds = vec![];
    let mut visuals = vec![];
    walk(
        &mut |p| {
            let resource = root.join(p);
            if resource.metadata()?.len() > 16 << 20 {
                return Err("TMB size limit".into());
            }
            Ok(std::fs::read(resource)?)
        },
        &args[2],
        &mut vec![],
        &mut vec![],
        &mut events,
        &mut clips,
        &mut props,
        &mut sounds,
        &mut visuals,
        &mut 1024,
    )?;
    if let Some(clips) = clips {
        serde_json::to_writer(
            std::io::stdout().lock(),
            &json!({"effects":events,"clips":clips,"visualCommands":visuals}),
        )?;
    } else {
        serde_json::to_writer(std::io::stdout().lock(), &events)?;
    }
    Ok(())
}
#[cfg(feature = "pack")]
#[path = "pack_action.rs"]
mod pack;
