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
