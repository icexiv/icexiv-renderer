//! Less common commands in standalone Win32 TMLBs. Offsets below are relative
//! to the command payload, after its tag and size. The common binding word varies in
//! layout timelines and is zero in the observed combat actor cues.
#[derive(Debug, PartialEq)]
pub struct Command {
    pub id: u16,
    pub start: i16,
    pub duration: i32,
    pub binding_word: u32,
    pub operation: Operation,
}

#[derive(Debug, PartialEq)]
pub enum Operation {
    LayoutTransform {
        translation: [f32; 3],
        rotation: [f32; 3],
        scale: [f32; 3],
    },
    LinkedCommand {
        reference: u32,
        parameter: u32,
    },
    SoundStart {
        parameter: f32,
    },
    SoundStop {
        parameter: f32,
    },
    LayoutEffectStart {
        time: f32,
        mode: u8,
        trailing: [u8; 3],
    },
    LayoutEffectTrigger {
        trigger: i32,
    },
    GroupTimeline {
        wait_for_completion: bool,
        selector: u8,
        trailing: [u8; 3],
    },
    LayoutControl {
        flags: [u8; 4],
    },
    FacingProgress {
        curve_id: u32,
        parameters: [u32; 3],
    },
    QuickTimeEvent {
        parameters: [u32; 2],
    },
    ModelFlagOverride {
        parameters: [u32; 2],
    },
}

/// Returns None for commands handled elsewhere. Reject a new layout for a
/// known tag instead of interpreting a prefix with the wrong version.
pub fn decode_command(tag: [u8; 4], p: &[u8]) -> Result<Option<Command>, &'static str> {
    let size = match &tag {
        b"C018" => 48,
        b"C021" | b"C194" | b"C215" | b"C058" => 20,
        b"C056" | b"C057" | b"C059" | b"C083" | b"C084" | b"C104" => 16,
        b"C178" => 28,
        _ => return Ok(None),
    };
    if p.len() != size {
        return Err("unexpected TMB command payload size");
    }
    let bytes = |at: usize| -> [u8; 4] { p[at..at + 4].try_into().unwrap() };
    let word = |at| u32::from_le_bytes(bytes(at));
    let float = |at| f32::from_le_bytes(bytes(at));
    let vector = |at| [float(at), float(at + 4), float(at + 8)];
    use Operation::*;
    let operation = match &tag {
        b"C018" => LayoutTransform {
            translation: vector(12),
            rotation: vector(24),
            scale: vector(36),
        },
        b"C021" => LinkedCommand {
            reference: word(12),
            parameter: word(16),
        },
        b"C056" => SoundStart {
            parameter: float(12),
        },
        b"C057" => SoundStop {
            parameter: float(12),
        },
        b"C058" => LayoutEffectStart {
            time: float(12),
            mode: p[16],
            trailing: p[17..20].try_into().unwrap(),
        },
        b"C059" => LayoutEffectTrigger {
            trigger: i32::from_le_bytes(bytes(12)),
        },
        b"C083" | b"C084" => GroupTimeline {
            wait_for_completion: tag == *b"C083",
            selector: p[12],
            trailing: p[13..16].try_into().unwrap(),
        },
        b"C104" => LayoutControl { flags: bytes(12) },
        b"C178" => FacingProgress {
            curve_id: word(12),
            parameters: [word(16), word(20), word(24)],
        },
        b"C194" => QuickTimeEvent {
            parameters: [word(12), word(16)],
        },
        b"C215" => ModelFlagOverride {
            parameters: [word(12), word(16)],
        },
        _ => unreachable!(),
    };
    Ok(Some(Command {
        id: u16::from_le_bytes(p[..2].try_into().unwrap()),
        start: i16::from_le_bytes(p[2..4].try_into().unwrap()),
        duration: i32::from_le_bytes(bytes(4)),
        binding_word: word(8),
        operation,
    }))
}

/// Model and attachment words shared by the standalone and PAP-local prop cues.
pub struct PropCommand {
    pub id: u16,
    pub start: i16,
    pub duration: i32,
    pub model: u16,
    pub body: u16,
    pub variant: u16,
    pub summon_id: u8,
    pub attach_state: u8,
}

pub fn decode_prop(tag: [u8; 4], p: &[u8]) -> Option<PropCommand> {
    let (model_offset, summon_id, attach_state) = match &tag {
        b"C043" if p.len() == 24 && p[12..16] == 8u32.to_le_bytes() => (16, 0, 0),
        b"C198" if p.len() == 32 => (24, p[20], p[21]),
        _ => return None,
    };
    let half = |at: usize| u16::from_le_bytes([p[at], p[at + 1]]);
    Some(PropCommand {
        id: half(0),
        start: half(2) as i16,
        duration: i32::from_le_bytes(p[4..8].try_into().unwrap()),
        model: half(model_offset),
        body: half(model_offset + 2),
        variant: half(model_offset + 4),
        summon_id,
        attach_state,
    })
}

/// A standalone TMLB. Positions (including entry-relative pointers) remain
/// relative to the original unmodified file. Compact and wide records use
/// different field layouts even when their FourCCs match.
#[derive(Debug)]
pub struct Envelope<'a> {
    pub extended: bool,
    pub entries: Vec<Entry<'a>>,
    pub tail: &'a [u8],
}

#[derive(Debug)]
pub struct Entry<'a> {
    pub offset: usize,
    pub tag: [u8; 4],
    pub payload: &'a [u8],
}

/// Offset 12 is a count in wide files and an ASCII record tag in compact ones.
pub fn has_extended_header(bytes: &[u8]) -> bool {
    bytes
        .get(8..12)
        .is_some_and(|count| count != [0; 4] && bytes.get(12..16) == Some(count))
}

pub fn parse_envelope(bytes: &[u8]) -> Result<Envelope<'_>, &'static str> {
    let header = bytes.get(..12).ok_or("short TMLB header")?;
    let word = |b: &[u8]| u32::from_le_bytes(b.try_into().unwrap()) as usize;
    if &header[..4] != b"TMLB" || word(&header[4..8]) != bytes.len() {
        return Err("invalid TMLB magic or extent");
    }
    let count = word(&header[8..12]);
    let extended = has_extended_header(bytes);
    let mut at = if extended {
        if bytes.get(16..32) != Some(&[0; 16]) || bytes.get(32..36) != Some(b"TMDH") {
            return Err("invalid extended TMLB header");
        }
        32
    } else {
        12
    };
    if count > (bytes.len() - at) / 8 || count > 1_000_000 {
        return Err("invalid TMLB entry count");
    }
    let mut entries = Vec::with_capacity(count);
    for _ in 0..count {
        let remaining = &bytes[at..];
        let head = remaining.get(..8).ok_or("short TMLB record")?;
        if !head[..4]
            .iter()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        {
            return Err("invalid TMLB record tag");
        }
        let size = word(&head[4..8]);
        let payload = remaining.get(8..size).ok_or("invalid TMLB record size")?;
        entries.push(Entry {
            offset: at,
            tag: head[..4].try_into().unwrap(),
            payload,
        });
        at += size;
    }
    Ok(Envelope {
        extended,
        entries,
        tail: &bytes[at..],
    })
}

/// The wide C056 contains ten LE words. Preserve fields whose behaviour is
/// unknown. In particular, its float time fields do not use compact tick units.
#[derive(Debug, PartialEq)]
pub struct ExtendedSoundStart {
    pub prefix: [u32; 2],
    pub id: u32,
    pub layout_word: u32,
    pub start: f32,
    pub duration: f32,
    pub flags: u32,
    pub binding_word: u32,
    pub parameters: [u32; 2],
}

impl Envelope<'_> {
    pub fn extended_sound_start(
        &self,
        index: usize,
    ) -> Result<Option<ExtendedSoundStart>, &'static str> {
        let entry = self.entries.get(index).ok_or("TMLB entry index")?;
        if !self.extended || entry.tag != *b"C056" {
            return Ok(None);
        }
        let p = entry.payload;
        if p.len() != 40 {
            return Err("invalid extended C056 size");
        }
        let word = |i: usize| u32::from_le_bytes(p[i..i + 4].try_into().unwrap());
        Ok(Some(ExtendedSoundStart {
            prefix: [word(0), word(4)],
            id: word(8),
            layout_word: word(12),
            start: f32::from_bits(word(16)),
            duration: f32::from_bits(word(20)),
            flags: word(24),
            binding_word: word(28),
            parameters: [word(32), word(36)],
        }))
    }
}

/// A reference in the wide TMAL → TMAC → TMTR → command list. Offsets are
/// relative to the end of the payload's eight-byte prefix, including on TMAC.
impl Envelope<'_> {
    pub fn extended_links(
        &self,
        index: usize,
    ) -> Result<impl ExactSizeIterator<Item = u32> + '_, &'static str> {
        let e = self.entries.get(index).ok_or("TMLB entry index")?;
        if !self.extended {
            return Err("expected a wide link table");
        }
        let field = match (&e.tag, e.payload.len()) {
            (b"TMAL", 24) => 8,
            (b"TMAC", 40) => 28,
            (b"TMTR", 24) => 12,
            _ => return Err("invalid wide link owner"),
        };
        let word = |p: &[u8]| u32::from_le_bytes(p.try_into().unwrap());
        let offset = word(&e.payload[field..field + 4]) as usize;
        let count = word(&e.payload[field + 4..field + 8]) as usize;
        let last = self.entries.last().ok_or("empty TMLB")?;
        let tail_start = last.offset + 8 + last.payload.len();
        let start = (e.offset + 16)
            .checked_add(offset)
            .and_then(|n| n.checked_sub(tail_start))
            .ok_or("invalid wide link offset")?;
        let ids = self
            .tail
            .get(start..)
            .and_then(|b| b.get(..count.checked_mul(4)?))
            .ok_or("short wide link list")?;
        Ok(ids.chunks_exact(4).map(word))
    }
    /// Validate the object/track/command graph of the wide layout dialect.
    pub fn validate_extended_layout(&self) -> Result<(), &'static str> {
        if !self.extended {
            return Err("expected an extended TMLB");
        }
        let mut ids = std::collections::BTreeMap::new();
        for e in &self.entries {
            if matches!(&e.tag, b"TMAC" | b"TMTR" | b"C013" | b"C056") {
                let id = u32::from_le_bytes(
                    e.payload
                        .get(8..12)
                        .ok_or("short wide ID")?
                        .try_into()
                        .unwrap(),
                );
                if ids.insert(id, e.tag).is_some() {
                    return Err("duplicate wide layout ID");
                }
            }
        }
        let mut remaining_links = 1_000_000usize;
        for (i, entry) in self.entries.iter().enumerate() {
            match &entry.tag {
                b"TMAL" | b"TMAC" | b"TMTR" => {
                    let links = self.extended_links(i)?;
                    remaining_links = remaining_links
                        .checked_sub(links.len())
                        .ok_or("wide layout link limit")?;
                    for id in links {
                        let target = ids.get(&id).ok_or("missing wide layout target")?;
                        if !matches!(
                            (&entry.tag, target),
                            (b"TMAL", b"TMAC") | (b"TMAC", b"TMTR") | (b"TMTR", b"C013" | b"C056")
                        ) {
                            return Err("invalid wide layout link");
                        }
                    }
                }
                b"C056" => {
                    self.extended_sound_start(i)?.ok_or("expected wide C056")?;
                }
                b"C013" if entry.payload.len() == 40 => (),
                b"TMDH" | b"TMFC" => (),
                _ => return Err("unsupported extended layout entry"),
            }
        }
        Ok(())
    }
}

/// Compact actor commands. The caller supplies the owning file and the tail
/// boundary so an entry-relative vector cannot alias another command.
#[derive(Debug, Clone, PartialEq)]
pub enum ActorParameter {
    C006(u32),
    Color { from: [f32; 4], to: [f32; 4] },
    Fade { from: f32, to: f32, mask: u32 },
}

pub fn actor_parameter(
    entry: &Entry<'_>,
    file: &[u8],
    tail_start: usize,
) -> Result<Option<ActorParameter>, &'static str> {
    let p = entry.payload;
    let size = match &entry.tag {
        b"C006" => 16,
        b"C068" => 28,
        b"C093" => 32,
        b"C094" => 24,
        _ => return Ok(None),
    };
    if p.len() != size {
        return Err("unexpected TMB parameter size");
    }
    fn word(b: &[u8], at: usize) -> Result<u32, &'static str> {
        Ok(u32::from_le_bytes(
            *b.get(at..)
                .and_then(|v| v.first_chunk())
                .ok_or("short TMB parameter")?,
        ))
    }
    fn scalar(b: &[u8], at: usize) -> Result<f32, &'static str> {
        let v = f32::from_bits(word(b, at)?);
        v.is_finite().then_some(v).ok_or("nonfinite TMB parameter")
    }
    let indirect = |at| {
        let offset = word(p, at)? as usize;
        entry
            .offset
            .checked_add(8)
            .and_then(|n| n.checked_add(offset))
            .filter(|&n| n >= tail_start)
            .and_then(|n| file.get(n..))
            .ok_or("invalid TMB parameter offset")
    };
    let color = |at| {
        if word(p, at + 4)? != 4 {
            return Err("invalid TMB color length");
        }
        let b = indirect(at)?;
        Ok([scalar(b, 0)?, scalar(b, 4)?, scalar(b, 8)?, scalar(b, 12)?])
    };
    Ok(Some(match &entry.tag {
        b"C006" => ActorParameter::C006(word(p, 12)?),
        b"C094" => {
            let mut mask = 15;
            if word(p, 20)? != 0 {
                let b = indirect(20)?;
                if word(b, 0)? != 0 {
                    mask = word(b, 4)?;
                }
            }
            ActorParameter::Fade {
                from: scalar(p, 12)?,
                to: scalar(p, 16)?,
                mask,
            }
        }
        _ => ActorParameter::Color {
            from: color(12)?,
            to: color(20)?,
        },
    }))
}

/// C043 selector. Only the inline variant carries a packed model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeaponState {
    Arrow(bool),
    HostItem,
    SlotTwo,
    Inline(u64),
}

pub fn weapon_state(p: &[u8]) -> Result<WeaponState, &'static str> {
    if p.len() != 24 {
        return Err("invalid C043 length");
    }
    let selector = u32::from_le_bytes(p[12..16].try_into().unwrap());
    let model = u64::from_le_bytes(p[16..24].try_into().unwrap());
    match (selector, model) {
        (1 | 2, 0) => Ok(WeaponState::Arrow(selector == 2)),
        (3, 0) => Ok(WeaponState::HostItem),
        (5, 0) => Ok(WeaponState::SlotTwo),
        (8, _) => Ok(WeaponState::Inline(model)),
        _ => Err("unknown C043 state"),
    }
}

impl Operation {
    /// Compact C056/C057 only. CN 192a4f1 / 192a4c4 truncate to a signed
    /// 64-bit integer, then pass the low 32 bits in EDX. No unit is inferred.
    pub fn layout_sound_argument(&self) -> Option<u32> {
        let (Self::SoundStart { parameter } | Self::SoundStop { parameter }) = *self else {
            return None;
        };
        // CVTTSS2SI produces the integer indefinite value for invalid input.
        let bound = -(i64::MIN as f32);
        Some(if (-bound..bound).contains(&parameter) {
            parameter as i64 as u32
        } else {
            0
        })
    }
}

#[test]
fn compact_layout_sound_truncates_before_dispatch() {
    for (value, expected) in [
        (1.75, 1),
        (-1.75, u32::MAX),
        (4294967296., 0),
        (f32::NAN, 0),
    ] {
        for op in [
            Operation::SoundStart { parameter: value },
            Operation::SoundStop { parameter: value },
        ] {
            assert_eq!(op.layout_sound_argument(), Some(expected));
        }
    }
}
