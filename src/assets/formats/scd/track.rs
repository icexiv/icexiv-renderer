//! Win32 TrackCmd v11. Timing operands are in milliseconds.
//! Layout names follow Lumina Data/Parsing/Scd/ScdTrack.cs.
use super::*;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Parameter {
    Volume,
    Pitch,
    Pan,
    FrontRear,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Command {
    Version(u16),
    Set(Parameter, f32, u32),
    Random(Parameter, f32, f32),
    Wait(u32),
    RandomWait(u32, u32),
    Release(u32),
    KeyOn,
    KeyOff,
    CutOff,
    LoopStart(u32, u32),
    LoopEnd,
    External(u16, i16),
    ModulationOff(u32),
    Filter {
        kind: u32,
        cutoff: f32,
        resonance: f32,
        gain: f32,
    },
    ChannelVolume,
    VolumeCurve,
    Modulation([u32; 3]),
    InnerSound(u16, u16),
    Unknown64(u8),
    End,
}

impl Track<'_> {
    /// Each command retains its opcode for retail coverage audits. Stop at End,
    /// never interpret trailing alignment or an unknown operand as an opcode.
    pub fn commands(&self) -> Result<Vec<(u16, Command)>> {
        use Command::*;
        use Parameter::*;
        let mut tail = self.program;
        let mut out = Vec::new();
        loop {
            let op = half(tail, 0)?;
            tail = &tail[2..];
            let u = |at| word(tail, at);
            let f = |at| -> Result<f32> {
                let v = f32::from_bits(u(at)?);
                ensure!(v.is_finite(), "invalid track float");
                Ok(v)
            };
            let (cmd, len) = match op {
                0 | 16 => (End, 0),
                1 | 2 | 6 | 33 => {
                    let p = match op {
                        1 => Volume,
                        2 => Pitch,
                        6 => Pan,
                        _ => FrontRear,
                    };
                    (Set(p, f(0)?, u(4)?), 8)
                }
                3 => (Wait(u(0)?), 4),
                5 => (Release(u(0)?), 4),
                7 => (KeyOn, 0),
                8..=10 => (
                    Random([Volume, Pitch, Pan][(op - 8) as usize], f(4)?, f(0)?),
                    8,
                ),
                12 => (KeyOff, 0),
                13 => (LoopStart(u(0)?, u(4)?), 8),
                14 => (LoopEnd, 0),
                15 => {
                    let idx = half(tail, 2)? as i16;
                    (
                        External(half(tail, 0)?, idx),
                        4 + 2 * idx.min(0).unsigned_abs() as usize,
                    )
                }
                29 => (ModulationOff(u(0)?), 4),
                34 => (RandomWait(u(0)?, u(4)?), 8),
                36 => (CutOff, 0),
                47 => (Version(half(tail, 0)?), 2),
                59 => (
                    Filter {
                        kind: u(0)?,
                        cutoff: f(4)?,
                        resonance: f(8)?,
                        gain: f(12)?,
                    },
                    16,
                ),
                4 => (Modulation([u(0)?, u(4)?, u(8)?]), 12),
                60 => (InnerSound(half(tail, 0)?, half(tail, 2)?), 4),
                64 => {
                    let count = half(tail, 0)?.to_le_bytes()[1];
                    (Unknown64(count), 4 + 12 * count as usize)
                }
                61 => (VolumeCurve, 6 + 4 * half(tail, 4)? as usize),
                63 => {
                    let mut n = 6;
                    for _ in 0..half(tail, 4)? {
                        n += 6 + 4 * half(tail, n + 4)? as usize;
                    }
                    (ChannelVolume, n)
                }
                _ => anyhow::bail!("unsupported SCD Track opcode {op}"),
            };
            tail = split(tail, len)?.1;
            out.push((op, cmd));
            if cmd == End {
                return Ok(out);
            }
        }
    }
}
