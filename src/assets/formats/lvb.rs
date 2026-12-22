//! Win32 SCN1 embedded groups and LGP1 external groups used by environment lighting.
use anyhow::{Context, Result, ensure};
use glam::{EulerRot, Mat4, Quat, Vec3};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    Ellipsoid,
    Box,
    Cylinder,
}

pub struct Volume {
    pub id: u32,
    pub location: u32,
    pub transform: Mat4,
    pub shape: Shape,
    pub envb: String,
    pub range: f32,
}

#[derive(Default)]
pub struct Layout {
    pub volumes: Vec<Volume>,
    pub locations: HashMap<u32, String>,
    pub reflections: HashMap<u32, (String, Vec3)>,
    pub children: Vec<(String, Mat4)>,
}

struct Reader<'a>(&'a [u8]);
impl Reader<'_> {
    fn word(&self, p: usize) -> Result<u32> {
        Ok(u32::from_le_bytes(
            *self
                .0
                .get(p..)
                .and_then(|b| b.first_chunk())
                .context("short layout")?,
        ))
    }
    fn ptr(&self, base: usize, p: usize) -> Result<usize> {
        let at = base
            .checked_add_signed(self.word(p)? as i32 as isize)
            .context("layout offset")?;
        ensure!(at < self.0.len(), "layout pointer outside file");
        Ok(at)
    }
    fn path(&self, base: usize, p: usize) -> Result<String> {
        if self.word(p)? == 0 {
            return Ok(String::new());
        }
        let rest = &self.0[self.ptr(base, p)?..];
        let end = rest
            .iter()
            .take(1024)
            .position(|&v| v == 0)
            .context("layout path")?;
        let path = std::str::from_utf8(&rest[..end])?;
        if !path.is_empty() {
            crate::paths::validate_game_path(path)?;
        }
        Ok(path.to_owned())
    }
    fn table(&self, base: usize, p: usize, budget: &mut usize) -> Result<std::ops::Range<usize>> {
        let n = self.word(p + 4)? as usize;
        *budget = budget.checked_sub(n).context("layout work budget")?;
        if n == 0 {
            return Ok(0..0);
        }
        let start = self.ptr(base, p)?;
        ensure!(n <= (self.0.len() - start) / 4, "short layout table");
        Ok(start..start + n * 4)
    }
    fn transform(&self, a: usize) -> Result<Mat4> {
        let mut v = [0.; 9];
        for (i, x) in v.iter_mut().enumerate() {
            *x = f32::from_bits(self.word(a + 12 + 4 * i)?);
        }
        let m = Mat4::from_scale_rotation_translation(
            Vec3::from_slice(&v[6..]),
            Quat::from_euler(EulerRot::ZYX, v[5], v[4], v[3]),
            Vec3::from_slice(&v),
        );
        ensure!(m.is_finite(), "nonfinite layout transform");
        Ok(m)
    }
}

impl Layout {
    pub fn parse(data: &[u8]) -> Result<Self> {
        let r = Reader(data);
        ensure!(
            r.word(4)? as usize == data.len() && r.word(8)? == 1,
            "bad scene size or count"
        );
        let mut budget = 1_000_000;
        let mut result = Self::default();
        let mut groups = Vec::new();
        match (data.get(..4), data.get(12..16)) {
            (Some(b"LGB1"), Some(b"LGP1")) => groups.push(20),
            (Some(b"LVB1" | b"SGB1"), Some(b"SCN1")) => {
                let paths = r.table(20, 40, &mut budget)?;
                let base = paths.start;
                for p in paths.step_by(4) {
                    let path = r.path(base, p)?;
                    if path.ends_with(".lgb") || path.ends_with(".sgb") {
                        result.children.push((path, Mat4::IDENTITY));
                    }
                }
                let n = r.word(24)? as usize;
                if n > 0 {
                    let base = r.ptr(20, 20)?;
                    ensure!(
                        n <= (data.len() - base) / 16 && n <= 4096,
                        "invalid group count"
                    );
                    groups.extend((0..n).map(|i| base + 16 * i));
                }
            }
            _ => anyhow::bail!("unknown scene format"),
        }
        for group in groups {
            let layers = r.table(group, group + 8, &mut budget)?;
            let base = layers.start;
            for l in layers.step_by(4) {
                let layer = r.ptr(base, l)?;
                if r.word(layer + 24)? & 0xffff != 0
                    || r.word(layer + 28)? & 255 != 0
                    || r.word(layer + 32)? & 255 != 0
                {
                    continue;
                }
                let objects = r.table(layer, layer + 8, &mut budget)?;
                let start = objects.start;
                for p in objects.step_by(4) {
                    let a = r.ptr(start, p)?;
                    let id = r.word(a + 4)?;
                    match r.word(a)? {
                        47 => {
                            let path = r.path(a, a + 48)?;
                            // EnvLocation stores two independent relative paths.
                            if let Ok(tex) = r.path(a, a + 52)
                                && tex.ends_with(".tex")
                                && let Ok(transform) = r.transform(a)
                            {
                                result.reflections.insert(id, (tex, transform.w_axis.truncate()));
                            }
                            if path.ends_with(".amb") {
                                result.locations.insert(id, path);
                            }
                        }
                        13 if r.word(a + 52)? != 0 => {
                            let range = f32::from_bits(r.word(a + 64)?);
                            ensure!(range.is_finite(), "invalid EnvSet range");
                            result.volumes.push(Volume {
                                id,
                                location: r.word(a + 52)?,
                                transform: r.transform(a)?,
                                range,
                                shape: match r.word(a + 56)? {
                                    1 => Shape::Ellipsoid,
                                    2 => Shape::Box,
                                    3 => Shape::Cylinder,
                                    _ => continue,
                                },
                                envb: r.path(a, a + 48)?,
                            });
                        }
                        6 => {
                            let path = r.path(a, a + 48)?;
                            if path.ends_with(".sgb") {
                                result.children.push((path, r.transform(a)?));
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        Ok(result)
    }
}

#[test]
fn sgb_embedded_envset_and_location_offsets() -> Result<()> {
    let mut b = vec![0u8; 364];
    b[..4].copy_from_slice(b"SGB1");
    b[12..16].copy_from_slice(b"SCN1");
    for (p, w) in [
        (4, 364u32),
        (8, 1),
        (16, 72),
        (20, 64),
        (24, 1),
        (92, 16),
        (96, 1),
        (100, 4),
        (112, 48),
        (116, 2),
        (152, 8),
        (156, 96),
        (160, 13),
        (164, 567),
        (196, 2f32.to_bits()),
        (200, 1f32.to_bits()),
        (204, 2f32.to_bits()),
        (208, 168),
        (212, 42),
        (216, 3),
        (224, 100f32.to_bits()),
        (248, 47),
        (252, 42),
        (296, 96),
    ] {
        b[p..p + 4].copy_from_slice(&w.to_le_bytes());
    }
    b[328..339].copy_from_slice(b"bg/abc.envb");
    b[344..354].copy_from_slice(b"bg/abc.amb");
    let scene = Layout::parse(&b)?;
    let v = &scene.volumes[0];
    assert_eq!(v.shape, Shape::Cylinder);
    assert_eq!(v.envb, "bg/abc.envb");
    assert_eq!(scene.locations[&v.location], "bg/abc.amb");
    b[156..160].copy_from_slice(&i32::MIN.to_le_bytes());
    assert!(Layout::parse(&b).is_err());
    Ok(())
}
