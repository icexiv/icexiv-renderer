use anyhow::Result;
use crate::assets::ModelSkeleton;

pub(super) fn mdl_points(bytes: &[u8]) -> Result<Vec<crate::assets::avfx::VfxBindPoint>> {
    Ok(crate::assets::mdl_element_ids_from_mdl_bytes(bytes)?
        .into_iter()
        .map(|p| crate::assets::avfx::VfxBindPoint {
            id: p.id,
            parent_bone: p.parent_bone,
            translate: p.translate,
            rotate: p.rotate,
        })
        .collect())
}

/// The weapon listener queries ElementIds 3 and 5, then the optional centre 4.
pub(super) fn weapon_trail(mut point: impl FnMut(u32) -> Option<[f32; 3]>) -> Option<[[f32; 3]; 3]> {
    let first = point(3)?;
    let last = point(5)?;
    let middle = point(4).unwrap_or_else(|| std::array::from_fn(|i| (first[i] + last[i]) * 0.5));
    Some([first, middle, last])
}

pub(super) fn posed_weapon_trail(
    points: &[crate::assets::VfxBindPoint],
    skeleton: Option<&ModelSkeleton>,
    bones: &[[f32; 16]],
    world: glam::Mat4,
) -> Option<[[f32; 3]; 3]> {
    weapon_trail(|id| {
        let point = points.iter().find(|point| point.id == id)?;
        let matrix = crate::assets::vfx::bind_point_world_matrix(point, skeleton, bones);
        Some(world.transform_point3(glam::Vec3::from_slice(&matrix[12..15])).into())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weapon_trail_requires_both_edges_and_interpolates_only_the_missing_centre() {
        let points = [[0., 1., 2.], [2., 1., 6.], [4., -3., 0.]];
        let query = |missing| weapon_trail(|id| (id != missing).then_some(points[(id - 3) as usize]));
        assert_eq!(query(0), Some(points));
        assert_eq!(query(3), None);
        assert_eq!(query(5), None);
        assert_eq!(query(4), Some([points[0], [2., -1., 1.], points[2]]));
    }
}
