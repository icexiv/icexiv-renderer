//! Static world collision selected by the scene's TerritoryType row.
use super::timeline::ground::hit_triangles;
use crate::assets::{VfxGroundHit, VfxGroundRaycast, formats::pcb, resource::Resource};
use anyhow::{Context, Result, anyhow, ensure};
use glam::{EulerRot, Mat4, Quat, Vec3};
use icexiv_data::excel::{ColumnType, Exd, Exh, Value};
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn slice(&self, at: usize, len: usize) -> Result<&'a [u8]> {
        self.0
            .get(at..at.checked_add(len).context("layout size overflow")?)
            .context("truncated territory layout")
    }

    fn u32(&self, at: usize) -> Result<u32> {
        Ok(u32::from_le_bytes(self.slice(at, 4)?.try_into()?))
    }

    fn offset(&self, base: usize, field: usize) -> Result<usize> {
        let offset = base
            .checked_add_signed(self.u32(field)? as i32 as isize)
            .context("layout offset overflow")?;
        self.slice(offset, 0)?;
        Ok(offset)
    }

    fn path(&self, base: usize, field: usize) -> Result<&'a str> {
        let offset = self.offset(base, field)?;
        let bytes = &self.0[offset..];
        let end = bytes
            .iter()
            .take(1024)
            .position(|c| *c == 0)
            .context("unterminated layout path")?;
        std::str::from_utf8(&bytes[..end]).context("invalid layout path")
    }

    fn table(&self, base: usize, field: usize, count: usize, stride: usize) -> Result<usize> {
        let at = self.offset(base, field)?;
        self.slice(
            at,
            count
                .checked_mul(stride)
                .context("layout table size overflow")?,
        )?;
        Ok(at)
    }

    fn chunk(&self, file: &[u8; 4], chunk: &[u8; 4]) -> Result<()> {
        ensure!(
            self.slice(0, 4)? == file
                && self.u32(4)? as usize == self.0.len()
                && self.u32(8)? == 1
                && self.slice(12, 4)? == chunk,
            "invalid territory layout header"
        );
        Ok(())
    }
}

fn game_path(path: &str) -> Result<()> {
    ensure!(
        path.len() <= 1023
            && path.split('/').all(|component| {
                !component.is_empty()
                    && component != "."
                    && component != ".."
                    && component
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
            }),
        "invalid territory resource path"
    );
    Ok(())
}

fn lvb_path(source: &mut impl Resource, id: u32) -> Result<String> {
    let header = Exh::parse(&source.read("exd/territorytype.exh")?)?;
    ensure!(
        header
            .columns()
            .get(1)
            .is_some_and(|c| c.data_type == ColumnType::String && c.offset == 4),
        "unsupported TerritoryType BG column"
    );
    let page = header
        .page_for_row(id)
        .context("unknown TerritoryType row")?;
    let suffix = header.languages().first().map_or("", |l| l.suffix());
    let bytes = source.read(&format!("exd/territorytype_{}{suffix}.exd", page.start_id))?;
    let rows = Exd::parse(&bytes, &header)?;
    let row = rows.row(id)?.context("missing TerritoryType row")?;
    let Value::String(bg) = row.field(1)? else {
        return Err(anyhow!("invalid TerritoryType BG"));
    };
    let bg = std::str::from_utf8(bg)?;
    game_path(bg)?;
    Ok(format!("bg/{bg}.lvb"))
}

#[derive(Debug)]
struct Mesh {
    faces: Vec<pcb::Triangle>,
    bounds: [Vec3; 2],
}

impl Mesh {
    fn decode(bytes: &[u8]) -> Result<Self> {
        let faces = pcb::triangles(bytes)?;
        let mut bounds = [Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)];
        for vertex in faces.iter().flatten().copied().map(Vec3::from) {
            bounds[0] = bounds[0].min(vertex);
            bounds[1] = bounds[1].max(vertex);
        }
        Ok(Self { faces, bounds })
    }
}

#[derive(Debug)]
struct Placement {
    mesh: Arc<Mesh>,
    inverse: Mat4,
    bounds: [Vec3; 2],
}

impl Placement {
    fn new(mesh: Arc<Mesh>, matrix: Mat4) -> Option<Self> {
        if mesh.faces.is_empty() || matrix.determinant() == 0. {
            return None;
        }
        let inverse = matrix.inverse();
        if !inverse.is_finite() {
            return None;
        }
        let [lo, hi] = mesh.bounds;
        let mut bounds = [Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)];
        for x in [lo.x, hi.x] {
            for y in [lo.y, hi.y] {
                for z in [lo.z, hi.z] {
                    let p = matrix.transform_point3(Vec3::new(x, y, z));
                    bounds[0] = bounds[0].min(p);
                    bounds[1] = bounds[1].max(p);
                }
            }
        }
        Some(Self {
            mesh,
            inverse,
            bounds,
        })
    }
}

#[derive(Default, Debug)]
pub(super) struct Territory {
    instances: Vec<Placement>,
}

impl VfxGroundRaycast for Territory {
    fn hit_segment(&self, start: [f32; 3], end: [f32; 3]) -> Option<VfxGroundHit> {
        let [a, b] = [start, end].map(Vec3::from);
        let min = a.min(b);
        let max = a.max(b);
        self.instances
            .iter()
            .filter(|p| p.bounds[0].cmple(max).all() && min.cmple(p.bounds[1]).all())
            .filter_map(|p| {
                if p.inverse == Mat4::IDENTITY {
                    return hit_triangles(&p.mesh.faces, start, end, true);
                }
                let [from, to] = [a, b].map(|v| p.inverse.transform_point3(v).to_array());
                let mut hit = hit_triangles(&p.mesh.faces, from, to, true)?;
                hit.position = a.lerp(b, hit.fraction).to_array();
                hit.normal = p
                    .inverse
                    .transpose()
                    .transform_vector3(hit.normal.into())
                    .normalize()
                    .to_array();
                Some(hit)
            })
            .min_by(|a, b| a.fraction.total_cmp(&b.fraction))
    }
}

#[derive(Default)]
pub(super) struct Plan {
    models: BTreeMap<String, Vec<Mat4>>,
    count: usize,
    inspected: usize,
}

impl Plan {
    fn charge(&mut self, n: usize) -> Result<()> {
        self.inspected = self
            .inspected
            .checked_add(n)
            .context("territory layout work overflow")?;
        ensure!(
            self.inspected <= 4_000_000,
            "territory layout work budget exceeded"
        );
        Ok(())
    }

    fn add(&mut self, path: &str, matrix: Mat4) -> Result<()> {
        game_path(path)?;
        ensure!(
            self.count < 500_000 && (self.models.len() < 16_384 || self.models.contains_key(path)),
            "territory collision placement budget exceeded"
        );
        self.models.entry(path.to_owned()).or_default().push(matrix);
        self.count += 1;
        Ok(())
    }

    #[cfg(target_arch = "wasm32")]
    pub(super) fn paths(&self) -> impl Iterator<Item = &str> {
        self.models.keys().map(String::as_str)
    }

    pub(super) fn read(source: &mut impl Resource, id: u32) -> Result<Self> {
        let path = lvb_path(source, id)?;
        let lvb = source.read(&path)?;
        let s = Bytes(&lvb);
        s.chunk(b"LVB1", b"SCN1")?;
        let scene = 20;
        let general = s.offset(scene, scene + 8)?;
        let root = if s.u32(general + 4)? == 0 {
            ""
        } else {
            s.path(general, general + 4)?
        };
        let list = format!("{root}/collision/list.pcb");
        let mut plan = Self::default();
        if !root.is_empty() {
            game_path(root)?;
            let list = source.read(&list)?;
            let count = Bytes(&list).u32(0)? as usize;
            ensure!(
                count <= 16_384 && list.len() == (count + 1) * 32,
                "invalid terrain PCB directory"
            );
            let mut ids = HashSet::new();
            for row in list[32..].chunks_exact(32) {
                let key = Bytes(row).u32(0)?;
                ensure!(ids.insert(key), "duplicate terrain PCB directory entry");
                plan.add(&format!("{root}/collision/tr{key:04}.pcb"), Mat4::IDENTITY)?;
            }
        }
        // With CFC zero the client chooses the first matching territory in its key-sorted map.
        let mut key = None;
        if s.u32(scene + 12)? != 0 {
            let filters = s.offset(scene, scene + 12)?;
            let count = s.u32(filters + 4)? as usize;
            let table = s.table(filters, filters, count, 28)?;
            for i in 0..count {
                let at = table + i * 28;
                if u32::from(u16::from_le_bytes(s.slice(at + 16, 2)?.try_into()?)) == id {
                    let candidate = s.u32(at + 4)?;
                    key = Some(key.map_or(candidate, |old: u32| old.min(candidate)));
                }
            }
        }
        let count = s.u32(scene + 24)? as usize;
        let table = s.table(scene, scene + 20, count, 4)?;
        plan.charge(count)?;
        for i in 0..count {
            let path = s.path(table, table + i * 4)?;
            if path.ends_with(".lgb") {
                game_path(path)?;
                let bytes = source.read(path)?;
                plan.background(&bytes, key)?;
            }
        }
        Ok(plan)
    }

    // LayoutManager::CreateLayer (0x140719550), ordinary territory with no active festival.
    fn layer_active(&mut self, s: &Bytes, layer: usize, key: Option<u32>) -> Result<bool> {
        if s.slice(layer + 24, 2)? != [0; 2]
            || s.slice(layer + 28, 1)? != [0]
            || s.slice(layer + 32, 1)? != [0]
        {
            return Ok(false);
        }
        let Some(key) = key else {
            return Ok(true);
        };
        let filter = s.offset(layer, layer + 20)?;
        let op = s.u32(filter)?;
        if op == 0 {
            return Ok(true);
        }
        if op != 1 && op != 2 {
            return Ok(false);
        }
        let count = s.u32(filter + 8)? as i32;
        let count = count.max(0) as usize;
        self.charge(count)?;
        let list = s.table(filter, filter + 4, count, 4)?;
        for i in 0..count {
            if s.u32(list + i * 4)? == key {
                return Ok(op == 1);
            }
        }
        Ok(op == 2)
    }

    fn background(&mut self, bytes: &[u8], key: Option<u32>) -> Result<()> {
        let s = Bytes(bytes);
        s.chunk(b"LGB1", b"LGP1")?;
        let count = s.u32(32)? as usize;
        let layers = s.table(20, 28, count, 4)?;
        self.charge(count)?;
        for i in 0..count {
            let layer = s.offset(layers, layers + i * 4)?;
            if !self.layer_active(&s, layer, key)? {
                continue;
            }
            let count = s.u32(layer + 12)? as usize;
            let instances = s.table(layer, layer + 8, count, 4)?;
            self.charge(count)?;
            for i in 0..count {
                let at = s.offset(instances, instances + i * 4)?;
                if s.u32(at)? != 1 || s.u32(at + 56)? != 1 {
                    continue;
                }
                let path = s.path(at, at + 52)?;
                let mut xyz = [0.; 9];
                for (i, v) in xyz.iter_mut().enumerate() {
                    *v = f32::from_bits(s.u32(at + 12 + i * 4)?);
                }
                ensure!(
                    xyz.iter().all(|v| v.is_finite()),
                    "nonfinite LGB collider transform"
                );
                let [x, y, z] = [xyz[3], xyz[4], xyz[5]];
                let matrix = Mat4::from_scale_rotation_translation(
                    Vec3::from_slice(&xyz[6..]),
                    Quat::from_euler(EulerRot::ZYX, z, y, x),
                    Vec3::from_slice(&xyz[..3]),
                );
                self.add(path, matrix)?;
            }
        }
        Ok(())
    }

    pub(super) fn load(self, source: &mut impl Resource) -> Result<Territory> {
        let mut instances = Vec::with_capacity(self.count);
        let mut face_count = 0usize;
        for (path, matrices) in self.models {
            let bytes = source.read(&path).with_context(|| path.clone())?;
            let mesh = Arc::new(Mesh::decode(&bytes).with_context(|| path.clone())?);
            face_count += mesh.faces.len();
            ensure!(
                face_count <= 8_000_000,
                "territory collision mesh budget exceeded"
            );
            instances.extend(
                matrices
                    .into_iter()
                    .filter_map(|m| Placement::new(mesh.clone(), m)),
            );
        }
        Ok(Territory { instances })
    }
}

impl super::EffectPlayer {
    /// Use a real TerritoryType row to supply world collision to C012 and AVFX.
    pub fn set_territory(&mut self, id: u32, source: &mut impl Resource) -> Result<()> {
        let region = Plan::read(source, id)?.load(source)?;
        self.scene_ground.set_territory(Some(region));
        Ok(())
    }

    pub fn clear_territory(&mut self) {
        self.scene_ground.set_territory(None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinary_layers_use_the_native_flags_and_signed_filter_offsets() -> Result<()> {
        let mut data = [0u8; 96];
        let layer = 48;
        data[layer + 20..layer + 24].copy_from_slice(&(-48i32).to_le_bytes());
        data[4..8].copy_from_slice(&12u32.to_le_bytes());
        data[8..12].copy_from_slice(&1u32.to_le_bytes());
        data[12..16].copy_from_slice(&123u32.to_le_bytes());
        let mut plan = Plan::default();
        for (op, expected) in [
            (0, [true, true]),
            (1, [true, false]),
            (2, [false, true]),
            (3, [false, false]),
        ] {
            data[..4].copy_from_slice(&u32::to_le_bytes(op));
            let bytes = Bytes(&data);
            assert!(plan.layer_active(&bytes, layer, None)?);
            for (key, wanted) in [123, 124].into_iter().zip(expected) {
                assert_eq!(plan.layer_active(&bytes, layer, Some(key))?, wanted);
            }
        }
        for offset in [24, 28, 32] {
            data[layer + offset] = 1;
            assert!(!plan.layer_active(&Bytes(&data), layer, None)?);
            data[layer + offset] = 0;
        }
        Ok(())
    }
}
