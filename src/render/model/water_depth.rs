//! Static bathymetry for standalone meshes. At upload, cast a vertical ray
//! under each water vertex against opaque triangles of its own MDL and LOD.
//! The water programs use FLOW1.w for the interpolated column height.
use super::*;

fn column(point: [f32; 3], tri: [[f32; 3]; 3]) -> Option<f32> {
    let [a, b, c] = tri.map(glam::Vec3::from);
    let point = glam::Vec3::from(point);
    let xz = |p: glam::Vec3| glam::vec2(p.x, p.z);
    let (ab, ac, ap) = (xz(b - a), xz(c - a), xz(point - a));
    let area = ab.perp_dot(ac);
    if area.abs() < 1e-9 {
        return None;
    }
    let u = ap.perp_dot(ac) / area;
    let v = ab.perp_dot(ap) / area;
    let depth = point.y - (a.y + u * (b.y - a.y) + v * (c.y - a.y));
    (u >= -1e-5 && v >= -1e-5 && u + v <= 1.00001 && depth >= 0.).then_some(depth)
}

pub(super) fn bake_columns(vertices: &mut [GpuVertex], indices: &[u32], batches: &[DrawBatch]) {
    let range = |b: &DrawBatch| b.index_start as usize..(b.index_start + b.index_count) as usize;
    let mut queries = HashMap::<_, Vec<usize>>::new();
    for batch in batches
        .iter()
        .filter(|b| b.prepared_material.shader_family == MaterialShaderFamily::Water)
    {
        queries
            .entry((batch.lod_group, batch.lod))
            .or_default()
            .extend(
                indices[range(batch)]
                    .iter()
                    .map(|&i| i as usize)
                    .filter(|&i| i < vertices.len()),
            );
    }
    for (group, mut water) in queries {
        water.sort_unstable();
        water.dedup();
        water
            .sort_unstable_by(|&a, &b| vertices[a].position[0].total_cmp(&vertices[b].position[0]));
        for &i in &water {
            vertices[i].flow1[3] = f32::INFINITY;
        }
        for batch in batches.iter().filter(|b| {
            (b.lod_group, b.lod) == group
                && b.pass() == PreparedRenderPass::Opaque
                && b.prepared_material.shader_family != MaterialShaderFamily::Water
        }) {
            for triangle in indices[range(batch)].chunks_exact(3) {
                let [Some(a), Some(b), Some(c)] = [triangle[0], triangle[1], triangle[2]]
                    .map(|i| vertices.get(i as usize).map(|v| v.position))
                else {
                    continue;
                };
                let xmin = a[0].min(b[0]).min(c[0]);
                let xmax = a[0].max(b[0]).max(c[0]);
                let start = water.partition_point(|&i| vertices[i].position[0] < xmin);
                let end = water.partition_point(|&i| vertices[i].position[0] <= xmax);
                for &i in &water[start..end] {
                    if let Some(depth) = column(vertices[i].position, [a, b, c]) {
                        vertices[i].flow1[3] = vertices[i].flow1[3].min(depth);
                    }
                }
            }
        }
        // Keep missing-bed values finite before raster interpolation.
        for &i in &water {
            if !vertices[i].flow1[3].is_finite() {
                vertices[i].flow1[3] = -1.;
            }
        }
    }
}

#[test]
fn vertical_column_intersects_sloped_bed_in_either_winding() {
    let tri = [[0., 1., 0.], [1., 2., 0.], [0., 1., 1.]];
    assert_eq!(column([0.25, 2., 0.5], tri), Some(0.75));
    assert_eq!(
        column([0.25, 2., 0.5], [tri[2], tri[1], tri[0]]),
        Some(0.75)
    );
    assert_eq!(column([0.25, 1., 0.5], tri), None);
    assert_eq!(column([1., 2., 1.], tri), None);
}
