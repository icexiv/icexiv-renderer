//! Win32 bgplate/terrain.tera. Plate indices are MDL file numbers.
use crate::assets::model::TerrainPlateEdges;
use anyhow::{Context, Result, ensure};
use std::collections::HashMap;

pub struct TerrainGrid {
    size: u32,
    cells: Vec<(i32, i32)>,
    index: HashMap<(i32, i32), usize>,
}

impl TerrainGrid {
    pub fn parse(data: &[u8]) -> Result<Self> {
        let header = data.get(..52).context("short terrain header")?;
        ensure!(header[..4] == [3, 0, 0, 1], "unsupported terrain version");
        let count = u32::from_le_bytes(header[4..8].try_into()?) as usize;
        let size = u32::from_le_bytes(header[8..12].try_into()?);
        ensure!(
            size > 0 && count.checked_mul(4) == Some(data.len() - 52),
            "invalid terrain grid"
        );
        let mut index = HashMap::new();
        let mut cells = Vec::new();
        for row in data[52..].chunks_exact(4) {
            let cell = (
                i16::from_le_bytes([row[0], row[1]]) as i32,
                i16::from_le_bytes([row[2], row[3]]) as i32,
            );
            ensure!(
                index.insert(cell, cells.len()).is_none(),
                "duplicate terrain cell"
            );
            cells.push(cell);
        }
        Ok(Self { size, cells, index })
    }

    pub fn cells(&self) -> &[(i32, i32)] {
        &self.cells
    }
    pub fn plate_size(&self) -> u32 {
        self.size
    }
    pub fn center(&self, plate: usize) -> Option<glam::Vec3> {
        let &(x, z) = self.cells.get(plate)?;
        Some(glam::Vec3::new(x as f32 + 0.5, 0., z as f32 + 0.5) * self.size as f32)
    }

    /// Recompute after each residency or LOD change. Only coarser resident
    /// geometry extends into its finer neighbor. No skirt across unloaded cells.
    pub fn edges(&self, loaded: &[(usize, u8)]) -> Result<Vec<TerrainPlateEdges>> {
        let mut levels = HashMap::new();
        for &(plate, lod) in loaded {
            ensure!(
                plate < self.cells.len() && lod <= 2 && levels.insert(plate, lod).is_none(),
                "invalid loaded terrain plate"
            );
        }
        Ok(loaded
            .iter()
            .map(|&(plate, lod)| {
                let (x, z) = self.cells[plate];
                let mut edges = TerrainPlateEdges::default();
                // MDL TEXCOORD5 channels in order. One 1/128-plate overlap per LOD step.
                for (channel, (dx, dz)) in
                    [(-1, 0), (0, 1), (1, 0), (0, -1)].into_iter().enumerate()
                {
                    if let Some(&other) = self
                        .index
                        .get(&(x + dx, z + dz))
                        .and_then(|id| levels.get(id))
                        && other < lod
                    {
                        let width = self.size as f32 / 128. * f32::from(lod - other);
                        edges.x[channel] = width * dx as f32;
                        edges.z[channel] = width * dz as f32;
                        edges.normal_bias = self.size as f32 / 1024.;
                    }
                }
                edges
            })
            .collect())
    }
}

#[test]
fn tera_sparse_residency_and_lod_edges() -> Result<()> {
    let mut bytes = vec![0; 52];
    bytes[..12].copy_from_slice(&[3, 0, 0, 1, 4, 0, 0, 0, 128, 0, 0, 0]);
    bytes.extend([0, 0, 0, 0, 255, 255, 0, 0, 0, 0, 1, 0, 1, 0, 0, 0]);
    let grid = TerrainGrid::parse(&bytes)?;
    assert_eq!(grid.center(1).unwrap().x, -64.);
    let edges = grid.edges(&[(0, 2), (1, 1), (2, 0)])?;
    assert_eq!(edges[0].x, [-1., 0., 0., 0.]);
    assert_eq!(edges[0].z, [0., 2., 0., 0.]);
    assert_eq!(edges[1], Default::default());
    assert_eq!(grid.edges(&[(0, 1), (1, 1)])?[0], Default::default());
    assert!(grid.edges(&[(1, 0), (1, 2)]).is_err());
    bytes.pop();
    assert!(TerrainGrid::parse(&bytes).is_err());
    Ok(())
}
