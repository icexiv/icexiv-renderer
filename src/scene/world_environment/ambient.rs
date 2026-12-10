//! AMB lighting tables. Local probes use timed weather slots, global skylight uses sky-set IDs.
use anyhow::{Context, Result, bail, ensure};
use icexiv_data::{amb::Amb, envb::periodic_key_span};

pub type Coefficients = [[f32; 9]; 3];

pub enum AmbientTable<'a> {
    Skylight(Amb<'a>),
    Probe {
        visibility: [f32; 9],
        weather: [AmbientPhases; 32],
    },
}

#[derive(Default)]
pub struct AmbientPhases {
    pub(super) times: Vec<f32>,
    pub(super) values: Vec<Coefficients>,
}

impl AmbientPhases {
    pub fn sample(&self, seconds: f32) -> Option<Coefficients> {
        let (a, b, w) = periodic_key_span(&self.times, 86400., seconds)?;
        Some(std::array::from_fn(|c| {
            std::array::from_fn(|i| self.values[a][c][i] * (1. - w) + self.values[b][c][i] * w)
        }))
    }
}

impl<'a> AmbientTable<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self> {
        ensure!(bytes.get(..4) == Some(b"AMB\0"), "invalid AMB magic");
        let big = match bytes.get(4..6) {
            Some([1, 0]) => false,
            Some([0, 1]) => true,
            _ => bail!("unsupported AMB version"),
        };
        match bytes.get(7) {
            Some(1) => return Ok(Self::Skylight(Amb::parse(bytes)?)),
            Some(0) => {}
            _ => bail!("unsupported AMB variant"),
        }
        let mut rest = &bytes[8..];
        let mut word = || -> Result<u32> {
            let (head, tail) = rest.split_at_checked(4).context("truncated AMB probe")?;
            rest = tail;
            Ok(if big {
                u32::from_be_bytes(head.try_into()?)
            } else {
                u32::from_le_bytes(head.try_into()?)
            })
        };
        let mut visibility = [0.; 9];
        for value in &mut visibility {
            *value = finite(word()?)?;
        }
        let mut counts = [0; 32];
        for n in &mut counts {
            *n = word()?;
        }
        let total: u64 = counts.iter().copied().map(u64::from).sum();
        ensure!(
            172 + 112 * total == bytes.len() as u64,
            "invalid AMB probe size"
        );
        let mut weather = std::array::from_fn(|_| AmbientPhases::default());
        for (group, n) in weather.iter_mut().zip(counts) {
            for _ in 0..n {
                let mut sh = [[0.; 9]; 3];
                for v in sh.iter_mut().flatten() {
                    *v = finite(word()?)?;
                }
                group.values.push(sh);
                group.times.push(finite(word()?)?);
            }
            ensure!(
                n == 0 || periodic_key_span(&group.times, 86400., 0.).is_some(),
                "invalid probe times"
            );
        }
        Ok(Self::Probe {
            visibility,
            weather,
        })
    }

    /// For a probe, the ID is the local weather slot. For skylight, it is the ENVB sky-set ID.
    pub fn phases(self, id: u16) -> Result<AmbientPhases> {
        match self {
            Self::Probe { mut weather, .. } => {
                let group = weather
                    .get_mut(usize::from(id))
                    .context("invalid local weather slot")?;
                ensure!(!group.times.is_empty(), "empty local weather slot");
                Ok(std::mem::take(group))
            }
            Self::Skylight(sky) => {
                let group = sky.group(id).context("missing AMB sky group")?;
                let count = group.record_count();
                ensure!(count > 0, "empty AMB sky group");
                let values = (0..count)
                    .map(|i| Ok(group.coefficients(i)?.context("missing AMB phase")?))
                    .collect::<Result<_>>()?;
                Ok(AmbientPhases {
                    times: (0..count)
                        .map(|i| (86400. * i as f64 / count as f64) as f32)
                        .collect(),
                    values,
                })
            }
        }
    }
}

fn finite(bits: u32) -> Result<f32> {
    let value = f32::from_bits(bits);
    ensure!(value.is_finite(), "nonfinite AMB coefficient or time");
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_samples_explicit_keys_across_midnight_and_checks_lengths() -> Result<()> {
        let mut bytes = vec![0; 172];
        bytes[..8].copy_from_slice(b"AMB\0\x01\0\0\0");
        bytes[44..48].copy_from_slice(&2u32.to_le_bytes());
        for (seconds, value) in [(3600f32, 9f32), (72000., 2.)] {
            for _ in 0..27 {
                bytes.extend(value.to_le_bytes());
            }
            bytes.extend(seconds.to_le_bytes());
        }
        let phases = AmbientTable::parse(&bytes)?.phases(0)?;
        assert_eq!(phases.sample(3600.).unwrap()[0][0], 9.);
        assert!((phases.sample(0.).unwrap()[2][8] - 7.6).abs() < 0.001);
        bytes.pop();
        assert!(AmbientTable::parse(&bytes).is_err());
        Ok(())
    }

    #[cfg(all(not(target_arch = "wasm32"), feature = "gpu-tests"))]
    #[test]
    fn retail_ambient_inventory_decodes_every_phase() -> Result<()> {
        use crate::assets::{Platform, sqpack};
        use std::{fs, path::PathBuf};
        let game = PathBuf::from(std::env::var("XIV_GAME_DIR")?).join("sqpack");
        let inventory = fs::read_to_string(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("docs/verification/world-env-and-skinned-sort/amb-inventory.csv"),
        )?;
        let mut variants = [0; 2];
        for line in inventory.lines().skip(1) {
            let fields: Vec<_> = line.split(',').collect();
            let offset = fields[1].parse()?;
            let data = sqpack::read_entry(
                Platform::Win32,
                &mut fs::File::open(game.join(fields[0]))?,
                offset,
            )?;
            assert_eq!(data.len(), fields[3].parse::<usize>()?);
            assert_eq!(data[7], fields[5].parse::<u8>()?);
            match AmbientTable::parse(&data).with_context(|| line.to_owned())? {
                AmbientTable::Probe { weather, .. } => {
                    variants[0] += 1;
                    for group in weather.iter().filter(|g| !g.times.is_empty()) {
                        assert!(
                            group
                                .sample(0.)
                                .unwrap()
                                .iter()
                                .flatten()
                                .all(|v| v.is_finite())
                        );
                    }
                }
                AmbientTable::Skylight(sky) => {
                    variants[1] += 1;
                    for g in sky.groups() {
                        for i in 0..g.record_count() {
                            g.coefficients(i)?.context("missing sky phase")?;
                        }
                    }
                }
            }
        }
        assert_eq!(variants, [2384, 1]);
        Ok(())
    }
}
