//! Little-endian SEDBSSCF. All table entries are absolute file offsets.
mod track;
use anyhow::{Context, Result, ensure};
pub use track::{Command, Parameter};

pub struct Scd<'a> {
    pub number: u16,
    pub sounds: Vec<Sound>,
    pub tracks: Vec<Track<'a>>,
    pub waves: Vec<Wave<'a>>,
}

pub struct Sound {
    pub kind: u8,
    pub bus: u8,
    pub priority: u8,
    pub attributes: u32,
    pub volume: f32,
    pub local_number: u16,
    pub routes: Vec<Route>,
}

#[derive(Debug, Clone, Copy)]
pub struct Route {
    pub track: u16,
    /// 0x4fff is a non-local reference on Win32.
    pub wave: u16,
    /// Extra words on cycle and group-selection routes.
    pub selection: Option<[u16; 2]>,
}

/// Variable-length track program. Keep unknown instructions and padding intact.
pub struct Track<'a> {
    pub first_opcode: u16,
    pub program: &'a [u8],
}

#[derive(Debug, Clone, Copy)]
pub struct Wave<'a> {
    pub channels: u32,
    pub sample_rate: u32,
    pub codec: u32,
    pub loop_offsets: [u32; 2],
    pub flags: u32,
    pub markers: Option<&'a [u8]>,
    pub format: &'a [u8],
    pub data: &'a [u8],
}

pub(crate) fn half(b: &[u8], at: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(
        b.get(at..)
            .and_then(|v| v.first_chunk())
            .copied()
            .context("short SCD halfword")?,
    ))
}
pub(crate) fn word(b: &[u8], at: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(
        b.get(at..)
            .and_then(|v| v.first_chunk())
            .copied()
            .context("short SCD word")?,
    ))
}
fn split(b: &[u8], n: usize) -> Result<(&[u8], &[u8])> {
    b.split_at_checked(n).context("SCD entry exceeds bounds")
}

impl<'a> Scd<'a> {
    pub fn parse(b: &'a [u8]) -> Result<Self> {
        ensure!(
            b.starts_with(b"SEDBSSCF") && word(b, 8)? == 3 && b.get(12) == Some(&0),
            "unsupported SCD header"
        );
        // Some multi-wave banks undercount alignment padding in this field.
        // Bound every record by the next physical offset and the SqPack extent.
        ensure!(
            (48..=b.len()).contains(&(word(b, 16)? as usize)) && word(b, 20)? == 0,
            "invalid SCD size"
        );
        let base = half(b, 14)? as usize;
        ensure!(base >= 48, "invalid SCD table base");
        let table = |at: usize, n: u16| -> Result<Vec<usize>> {
            (0..n as usize)
                .map(|i| {
                    Ok(word(b, at.checked_add(i * 4).context("SCD offset overflow")?)? as usize)
                })
                .collect()
        };
        let sounds = table(base + 32, half(b, base)?)?;
        let tracks = table(word(b, base + 8)? as usize, half(b, base + 2)?)?;
        let waves = table(word(b, base + 12)? as usize, half(b, base + 4)?)?;
        let mut bounds = vec![b.len()];
        bounds.extend_from_slice(&sounds);
        bounds.extend_from_slice(&tracks);
        bounds.extend_from_slice(&waves);
        for field in [16, 20, 24] {
            let offset = word(b, base + field)? as usize;
            if offset != 0 {
                bounds.push(word(b, offset)? as usize);
            }
        }
        bounds.sort_unstable();
        ensure!(bounds.last() == Some(&b.len()), "invalid SCD offset");
        let entry = |at: usize| -> Result<&'a [u8]> {
            ensure!(at >= base + 32, "SCD entry overlaps header");
            let end = *bounds
                .get(bounds.partition_point(|&x| x <= at))
                .context("empty SCD entry")?;
            Ok(&b[at..end])
        };
        Ok(Self {
            number: half(b, base + 6)?,
            sounds: sounds
                .into_iter()
                .map(|a| Sound::parse(entry(a)?))
                .collect::<Result<_>>()?,
            tracks: tracks
                .into_iter()
                .map(|a| {
                    let program = entry(a)?;
                    Ok(Track {
                        first_opcode: half(program, 0)?,
                        program,
                    })
                })
                .collect::<Result<_>>()?,
            waves: waves
                .into_iter()
                .map(|a| Wave::parse(entry(a)?))
                .collect::<Result<_>>()?,
        })
    }

    pub fn wave_for(&self, sound: usize, route: usize) -> Result<&Wave<'a>> {
        let r = self
            .sounds
            .get(sound)
            .and_then(|s| s.routes.get(route))
            .context("missing SCD sound route")?;
        self.tracks
            .get(r.track as usize)
            .context("missing SCD track")?;
        self.waves.get(r.wave as usize).context("missing SCD wave")
    }
}

impl Sound {
    fn parse(b: &[u8]) -> Result<Self> {
        let attributes = word(b, 4)?;
        let mut tail = split(b, 16)?.1;
        if attributes & 0x100 != 0 {
            tail = split(tail, word(tail, 0)? as usize)?.1;
        }
        if attributes & 0x400 != 0 {
            tail = split(
                tail,
                usize::from(*tail.first().context("short bus ducking")?),
            )?
            .1;
        }
        if attributes & 0x800 != 0 {
            tail = split(
                tail,
                tail.get(1).copied().context("short acceleration")? as usize,
            )?
            .1;
        }
        if attributes & 0x2000 != 0 {
            tail = split(tail, half(tail, 2)? as usize)?.1;
        }
        for flag in [0x40, 0x8000] {
            if attributes & flag != 0 {
                tail = split(tail, half(tail, 2)? as usize)?.1;
            }
        }
        let stride = if matches!(b[3], 2 | 4 | 12 | 13) {
            8
        } else {
            4
        };
        let routes = (0..b[0] as usize)
            .map(|i| {
                Ok(Route {
                    track: half(tail, i * stride)?,
                    wave: half(tail, i * stride + 2)?,
                    selection: if stride == 8 {
                        Some([half(tail, i * stride + 4)?, half(tail, i * stride + 6)?])
                    } else {
                        None
                    },
                })
            })
            .collect::<Result<_>>()?;
        Ok(Self {
            kind: b[3],
            bus: b[1],
            priority: b[2],
            attributes,
            volume: f32::from_bits(word(b, 8)?),
            local_number: half(b, 12)?,
            routes,
        })
    }
}
impl<'a> Wave<'a> {
    fn parse(b: &'a [u8]) -> Result<Self> {
        let flags = word(b, 28)?;
        let (extra, body) = split(&b[32..], word(b, 24)? as usize)?;
        let (markers, format) = if flags & 1 != 0 {
            ensure!(extra.starts_with(b"MARK"), "missing SCD MARK");
            let (mark, fmt) = split(extra, word(extra, 4)? as usize)?;
            (Some(mark), fmt)
        } else {
            (None, extra)
        };
        Ok(Self {
            channels: word(b, 4)?,
            sample_rate: word(b, 8)?,
            codec: word(b, 12)?,
            loop_offsets: [word(b, 16)?, word(b, 20)?],
            flags,
            markers,
            format,
            data: split(body, word(b, 0)? as usize)?.0,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scd_group_routes_skip_selection_and_bus_descriptors() {
        let mut b = vec![0; 16];
        b[0] = 2;
        b[3] = 12;
        b[4..8].copy_from_slice(&0x2400u32.to_le_bytes());
        b.extend([16, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        b.extend([2, 0, 16, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        b.extend([0, 0, 3, 0, 50, 0, 0, 0, 1, 0, 7, 0, 100, 0, 1, 0]);
        let routes = Sound::parse(&b).unwrap().routes;
        assert_eq!(routes[1].track, 1);
        assert_eq!(routes[1].wave, 7);
        assert_eq!(routes[1].selection, Some([100, 1]));
        b.pop();
        assert!(Sound::parse(&b).is_err());
    }
}
