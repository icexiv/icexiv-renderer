//! Physical meshes referenced by furniture BG instances, in root-SGB coordinates.
use super::normalize_furniture_resource_path;
#[cfg(test)]
use crate::assets::Resource;
use crate::assets::formats::pcb;
use anyhow::{Context, Result, ensure};
use glam::{EulerRot, Mat4, Quat};
use icexiv_data::sgb::{Asset, Sgb, Transform};
use std::{collections::HashMap, sync::Arc};

pub(crate) type CollisionMesh = Arc<[pcb::Triangle]>;

fn instance_matrix(transform: Transform) -> Mat4 {
    let [x, y, z] = transform.rotation;
    Mat4::from_scale_rotation_translation(
        transform.scale.into(),
        Quat::from_euler(EulerRot::ZYX, z, y, x),
        transform.translation.into(),
    )
}

pub(crate) fn transform_faces(
    triangles: &[pcb::Triangle],
    placement: Mat4,
) -> impl Iterator<Item = pcb::Triangle> + '_ {
    let mirrored = placement.determinant().is_sign_negative();
    triangles.iter().map(move |face| {
        let mut world = face.map(|p| placement.transform_point3(p.into()).to_array());
        // The client tests winding after transforming the ray into mesh space.
        if mirrored {
            world.swap(1, 2);
        }
        world
    })
}

#[cfg(test)]
pub(crate) fn load_collision(
    resource: &mut impl Resource,
    root: &str,
    diagnostics: &mut Vec<String>,
) -> Option<CollisionMesh> {
    crate::assets::resource::block_on_ready(load_collision_async(
        &crate::assets::SyncResource::new(resource),
        root,
        diagnostics,
    ))
}

pub(crate) async fn load_collision_async(
    resource: &impl crate::assets::AsyncResource,
    root: &str,
    diagnostics: &mut Vec<String>,
) -> Option<CollisionMesh> {
    struct Reader<'a, R> {
        resource: &'a R,
        cache: HashMap<String, CollisionMesh>,
        ancestors: Vec<String>,
        diagnostics: &'a mut Vec<String>,
    }
    impl<R: crate::assets::AsyncResource> Reader<'_, R> {
        async fn load(&mut self, path: &str, group: bool) -> Result<CollisionMesh> {
            if let Some(mesh) = self.cache.get(path) {
                return Ok(mesh.clone());
            }
            let bytes = self.resource.read(path).await?;
            let mesh: CollisionMesh = if group {
                ensure!(
                    self.ancestors.len() < 64 && !self.ancestors.iter().any(|p| p == path),
                    "cyclic or deeply nested furniture SGB"
                );
                self.ancestors.push(path.to_owned());
                let faces = self.group(&bytes).await;
                self.ancestors.pop();
                faces?.into()
            } else {
                pcb::triangles(&bytes)?.into()
            };
            self.cache.insert(path.to_owned(), mesh.clone());
            Ok(mesh)
        }

        async fn group(&mut self, bytes: &[u8]) -> Result<Vec<pcb::Triangle>> {
            let group = Sgb::parse(bytes)?;
            let mut faces = Vec::new();
            for instance in group.group.layers.iter().flat_map(|layer| &layer.instances) {
                let (ref_path, is_group) = match instance.asset {
                    Asset::SharedGroup { path } => (path, true),
                    Asset::Background { collision_path, .. } if !collision_path.is_empty() => {
                        // File-backed and analytic shapes use different fields in the BG record.
                        let kind = bytes
                            .get(instance.offset + 56..instance.offset + 60)
                            .context("truncated BG collision type")?;
                        if kind != 1u32.to_le_bytes() {
                            continue;
                        }
                        (collision_path, false)
                    }
                    _ => continue,
                };
                let path = normalize_furniture_resource_path(&String::from_utf8_lossy(ref_path));
                if path.is_empty() {
                    continue;
                }
                match Box::pin(self.load(&path, is_group)).await {
                    Ok(mesh) => {
                        ensure!(
                            faces.len().saturating_add(mesh.len()) <= 1_000_000,
                            "furniture collision exceeds face limit"
                        );
                        let placement = instance_matrix(instance.transform);
                        faces.extend(transform_faces(&mesh, placement));
                    }
                    Err(err) => self
                        .diagnostics
                        .push(format!("{path}: furniture collision: {err:#}")),
                }
            }
            Ok(faces)
        }
    }
    let mut reader = Reader {
        resource,
        cache: Default::default(),
        ancestors: vec![],
        diagnostics,
    };
    match reader.load(root, true).await {
        Ok(mesh) if !mesh.is_empty() => Some(mesh),
        Ok(_) => None,
        Err(err) => {
            reader
                .diagnostics
                .push(format!("{root}: furniture collision: {err:#}"));
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    #[ignore = "requires the original game SqPack in XIV_GAME_DIR"]
    fn retail_housing_explicit_colliders_decode() -> Result<()> {
        use crate::assets::{
            furniture::{FurnitureModelKind, furniture_sgb_path},
            resource::SqPackResource,
        };
        let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
        let mut diagnostics = Vec::new();
        let mut colliders = 0;
        let mut face_count = 0;
        for kind in [FurnitureModelKind::Indoor, FurnitureModelKind::Outdoor] {
            for key in 1..=4000 {
                let path = furniture_sgb_path(kind, key);
                if !game.exists(&path) {
                    continue;
                }
                if let Some(mesh) = load_collision(&mut game, &path, &mut diagnostics) {
                    colliders += 1;
                    face_count += mesh.len();
                }
            }
        }
        eprintln!(
            "housing models carrying PCB geometry={colliders}, triangle instances={face_count}"
        );
        assert!(colliders > 500 && face_count > 30_000);
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        Ok(())
    }

    #[test]
    fn bg_rotation_matches_native_sgb_transform() {
        let m = instance_matrix(Transform {
            translation: [1., 2., 3.],
            rotation: [0.2, 0.4, 0.6],
            scale: [2., 3., 4.],
        });
        let (s, q, t) = m.to_scale_rotation_translation();
        assert!(q.abs_diff_eq(
            Quat::from_array([0.035055883, 0.21776257, 0.26923457, 0.93747717]),
            1e-6
        ));
        assert!(s.abs_diff_eq(glam::vec3(2., 3., 4.), 1e-6));
        assert_eq!(t, glam::vec3(1., 2., 3.));
    }
}
