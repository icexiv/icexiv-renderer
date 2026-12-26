use std::sync::Arc;
use super::*;

#[path = "water_depth.rs"]
mod water_depth;

pub(crate) struct FlattenedModel {
    pub vertices: Vec<GpuVertex>,
    pub indices: Vec<u32>,
    pub draw_batches: Vec<DrawBatch>,
    pub lod_groups: Vec<ModelLodGroup>,
    pub joint_names: Vec<String>,
    pub mdl_preview_offsets: HashMap<String, [f32; 3]>,
}

#[cfg(test)]
pub(crate) fn flatten_model<M: ModelRenderData + ?Sized>(
    model: &M,
) -> (Vec<GpuVertex>, Vec<u32>, Vec<DrawBatch>) {
    flatten_model_with_options(model, PreparedModelOptions::default())
}

#[cfg(test)]
pub(crate) fn flatten_model_with_options<M: ModelRenderData + ?Sized>(
    model: &M,
    prepared_options: PreparedModelOptions,
) -> (Vec<GpuVertex>, Vec<u32>, Vec<DrawBatch>) {
    let FlattenedModel {
        vertices,
        indices,
        draw_batches,
        ..
    } = flatten_model_with_options_and_skeleton(model, prepared_options, None);
    (vertices, indices, draw_batches)
}

/// 展平几何 + 构建实例 joint 表。`skeleton` 为 Some 时，全部渲染 mesh 的
/// bone_table 名按首见顺序并入实例 joint 表，顶点 blend 索引（bone_table
/// 绝对下标）经 `bone_table 名 → joint 下标` 重映射；无骨架时 joint 表为空、
/// 顶点写默认槽位（joint 数 0 的旧 shader 分支）。
pub(crate) fn flatten_model_with_options_and_skeleton<M: ModelRenderData + ?Sized>(
    model: &M,
    prepared_options: PreparedModelOptions,
    skeleton: Option<&crate::assets::ModelSkeleton>,
) -> FlattenedModel {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let mut draw_batches = Vec::new();
    let mut joint_names: Vec<String> = Vec::new();
    let mut lod_group_ids = HashMap::new();
    let mut lod_groups = Vec::<ModelLodGroup>::new();

    let prepared_model = prepare_model_for_render_with_options(model, prepared_options.clone());
    let component_offsets =
        model_component_preview_offsets(model, &prepared_model, &prepared_options);
    for prepared_mesh in &prepared_model.meshes {
        if prepared_mesh.mesh_hidden {
            continue;
        }
        let prepared_material = prepared_mesh.prepared_material;
        if !prepared_mesh.renders_in_main_pass
            && !prepared_material
                .render_pass
                .uses_additive_pipeline()
        {
            continue;
        }
        let Some(mesh) = model.meshes().get(prepared_mesh.mesh_index) else {
            continue;
        };

        let mesh_vertices =
            model_mesh_vertices_with_shape_mask(mesh, prepared_options.enabled_shape_mask);
        let component_offset = component_offsets
            .get(prepared_mesh.mesh_index)
            .copied()
            .unwrap_or([0.0; 3]);
        let base = vertices.len() as u32;

        let skinning = skeleton
            .is_some_and(|skeleton| register_mesh_joint_names(mesh, skeleton, &mut joint_names));
        let bone_table = skinning.then(|| mesh.bone_table.as_ref()).flatten();
        vertices.extend(mesh_vertices.iter().map(|vertex| {
            let mut gpu_vertex = GpuVertex::from_model_vertex(vertex);
            for (position, offset) in gpu_vertex.position.iter_mut().zip(component_offset) {
                *position += offset;
            }
            if let Some(bone_table) = bone_table {
                let (joints, weights) = remap_vertex_skinning(vertex, bone_table, &joint_names);
                gpu_vertex = gpu_vertex.with_skinning(joints, weights);
            }
            gpu_vertex
        }));
        let index_start = indices.len() as u32;
        indices.extend(mesh.indices.iter().map(|index| base + *index));
        let transparent_triangles = if prepared_material
            .render_pass
            .sorts_back_to_front()
        {
            transparent_triangles(&mesh_vertices, &mesh.indices, base, component_offset)
        } else {
            Vec::new()
        };
        let path = mesh.path.split_once('#').map_or(mesh.path.as_str(), |(path, _)| path);
        let lod_group = *lod_group_ids.entry(path).or_insert_with(|| {
            let id = lod_groups.len();
            lod_groups.push(ModelLodGroup {
                min: glam::Vec3::splat(f32::INFINITY),
                max: glam::Vec3::splat(f32::NEG_INFINITY),
                lod: mesh.lod,
            });
            id
        });
        let group = &mut lod_groups[lod_group];
        for vertex in &vertices[base as usize..] {
            let position = glam::Vec3::from(vertex.position);
            group.min = group.min.min(position);
            group.max = group.max.max(position);
        }
        draw_batches.push(DrawBatch {
            scattering: Scattering::for_material(
                model.materials().get(prepared_mesh.material_slot),
                model.textures(),
            ),
            layout: if prepared_material.render_pass == PreparedRenderPass::AdditiveLightShaft {
                MaterialLayoutKind::SpecialLightShaft
            } else {
                MaterialLayoutKind::for_material(model.materials().get(prepared_mesh.material_slot))
            },
            character_alpha_split: model
                .materials()
                .get(prepared_mesh.material_slot)
                .is_some_and(has_character_alpha_split),
            lod: mesh.lod.level,
            lod_group,
            model_path: path.to_owned(),
            visor_part: crate::assets::model::helmet_set(path).is_some()
                && mesh.submesh.as_ref().is_some_and(|s| s.attribute_names.iter().any(|a| a == "atr_vsr")),
            material_slot: prepared_mesh.material_slot,
            material_bind_group_index: 0,
            aura_parts: mesh.submesh.as_ref().map_or(0, |submesh| {
                submesh.attribute_names.iter().fold(0, |mask, name| mask | match name.as_str() {
                    "atr_parts_a" => 0x20,
                    "atr_parts_b" => 0x40,
                    "atr_parts_c" => 0x80,
                    "atr_parts_d" => 0x100,
                    "atr_parts_rod" => 0x200,
                    _ => 0,
                })
            }),
            dissolve_surface_compatible: model.materials().get(prepared_mesh.material_slot).is_some_and(material_accepts_dissolve),
            aura_surface_compatible: model
                .materials()
                .get(prepared_mesh.material_slot)
                .is_some_and(material_accepts_aura),
            draw_role: prepared_mesh.draw_role,
            index_start,
            index_count: mesh.indices.len() as u32,
            prepared_material,
            water_plane: (prepared_mesh.prepared_material.shader_family
                == MaterialShaderFamily::Water)
                .then(|| {
                    context::planar_reflection::mesh_plane(
                        &vertices,
                        &indices[index_start as usize..],
                    )
                })
                .flatten(),
            skin_centers: None,
            transparent_triangles,
        });
    }

    assign_material_bind_group_indices(&mut draw_batches);

    // The shader enables skinning for the entire instance when any joints
    // were registered (even vertices with the default single-joint binding).
    if !joint_names.is_empty() {
        for batch in &mut draw_batches {
            if !batch.transparent_triangles.is_empty() {
                batch.skin_centers = Some(Arc::new(SkinCenters::new(&batch.transparent_triangles, &vertices)));
            }
        }
    }

    water_depth::bake_columns(&mut vertices, &indices, &draw_batches);

    let mdl_preview_offsets = model
        .meshes()
        .iter()
        .zip(component_offsets)
        .map(|(mesh, offset)| {
            let path = mesh
                .path
                .split_once('#')
                .map_or(mesh.path.as_str(), |(path, _)| path);
            (path.to_string(), offset)
        })
        .collect();
    FlattenedModel {
        vertices,
        indices,
        draw_batches,
        lod_groups,
        joint_names,
        mdl_preview_offsets,
    }
}

// These SM5 packages declare and sample g_DissolveParam. Some Bg-family
// variants (bgcolorchange, bgcrestchange) omit Dissolve.
pub(crate) fn material_accepts_dissolve(material: &ModelMaterial) -> bool {
    let Some(name) = material.shader_package_name.as_deref() else { return false; };
    let file = name.rsplit(['/', '\\']).next().unwrap_or(name).to_ascii_lowercase();
    matches!(file.trim_start_matches("meddle ").trim(),
        "character.shpk" | "characterlegacy.shpk" | "characterinc.shpk" | "characterglass.shpk"
        | "characterocclusion.shpk" | "skin.shpk" | "hair.shpk" | "iris.shpk"
        | "characterscroll.shpk" | "characterstockings.shpk" | "characterreflection.shpk"
        | "charactertransparency.shpk" | "charactertattoo.shpk" | "bg.shpk" | "bgprop.shpk"
        | "bguvscroll.shpk" | "crystal.shpk")
}

// These SM5 packages declare ApplyAuraColor (`g_AuraParam` + 3 aura samplers)
// in retail 050000: all 12 character SHPKs plus crystal.shpk.
pub(crate) fn material_accepts_aura(material: &ModelMaterial) -> bool {
    let Some(name) = material.shader_package_name.as_deref() else {
        return false;
    };
    let file = name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(name)
        .to_ascii_lowercase();
    matches!(
        file.trim_start_matches("meddle ").trim(),
        "character.shpk"
            | "characterglass.shpk"
            | "characterinc.shpk"
            | "characterlegacy.shpk"
            | "charactermultitile.shpk"
            | "characterreflection.shpk"
            | "characterscroll.shpk"
            | "characterstockings.shpk"
            | "charactertransparency.shpk"
            | "hair.shpk"
            | "iris.shpk"
            | "skin.shpk"
            | "crystal.shpk"
    )
}

/// mesh 的 bone_table 名按表序并入实例 joint 表（去重，首见顺序）。skeleton
/// 参数仅用于确认按名匹配可用（缺失名回退单位阵 joint，见 joint_matrices）。
pub(crate) fn register_mesh_joint_names(
    mesh: &crate::render::ModelMesh,
    _skeleton: &crate::assets::ModelSkeleton,
    joint_names: &mut Vec<String>,
) -> bool {
    let Some(bone_table) = &mesh.bone_table else {
        return false;
    };
    for name in bone_table.bone_names.iter().flatten() {
        if joint_names.len() >= MAX_JOINTS {
            eprintln!(
                "model skinning: joint table truncated at {MAX_JOINTS} bones (mesh {})",
                mesh.path
            );
            break;
        }
        if !joint_names.iter().any(|existing| existing == name) {
            joint_names.push(name.clone());
        }
    }
    true
}

/// 顶点 blend 数据 → 8 槽实例 joint 索引 + 原始权重。blend 索引是 **MDL
/// bone_table 的绝对下标**（submesh 的 bone_start_index/bone_count 只是该
/// submesh 引用窗口的声明，不参与重映射——对 d0001e0001_dwn 实测：按窗口
/// 偏移重映射会把 submesh 网格撕碎，绝对下标边长守恒）。名缺失/越界回退
/// joint 0（该 joint 矩阵由数据层回退为单位阵语义由 joint_matrices 保证；
/// 真实数据不会触发）。
pub(crate) fn remap_vertex_skinning(
    vertex: &crate::render::ModelVertex,
    bone_table: &crate::assets::ModelBoneTable,
    joint_names: &[String],
) -> ([u8; 8], [f32; 8]) {
    let default = ([0u8; 8], [1.0f32, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
    let (Some(blend_weights), Some(blend_indices)) = (vertex.blend_weights, vertex.blend_indices)
    else {
        return default;
    };
    let slots = usize::from(blend_weights.count).clamp(1, 8);
    let mut joints = [0u8; 8];
    let mut weights = [0.0f32; 8];
    for slot in 0..slots {
        let window = usize::from(blend_indices.values[slot]);
        joints[slot] = bone_table
            .bone_names
            .get(window)
            .and_then(|name| name.as_ref())
            .and_then(|name| joint_names.iter().position(|existing| existing == name))
            .map(|joint| joint.min(u8::MAX as usize) as u8)
            .unwrap_or(0);
        weights[slot] = blend_weights.values[slot];
    }
    (joints, weights)
}

pub(crate) fn model_component_preview_offsets<M: ModelRenderData + ?Sized>(
    model: &M,
    prepared_model: &crate::render::PreparedModel,
    prepared_options: &PreparedModelOptions,
) -> Vec<[f32; 3]> {
    let mut offsets = vec![[0.0; 3]; model.meshes().len()];
    // 角色拼装等原位布局：全零偏移，全部件按游戏坐标重叠。
    if !prepared_options.component_preview_layout {
        return offsets;
    }
    let Some(max_component) = prepared_model
        .meshes
        .iter()
        .map(|mesh| model.mesh_component_index(mesh.mesh_index) as usize)
        .max()
    else {
        return offsets;
    };
    if max_component == 0 {
        return offsets;
    }

    let mut minimums = vec![[f32::INFINITY; 3]; max_component + 1];
    let mut maximums = vec![[f32::NEG_INFINITY; 3]; max_component + 1];
    let mut present = vec![false; max_component + 1];
    for prepared_mesh in &prepared_model.meshes {
        if prepared_mesh.mesh_hidden {
            continue;
        }
        if !prepared_mesh.renders_in_main_pass
            && !prepared_mesh
                .prepared_material
                .render_pass
                .uses_additive_pipeline()
        {
            continue;
        }
        let Some(mesh) = model.meshes().get(prepared_mesh.mesh_index) else {
            continue;
        };
        let component = model.mesh_component_index(prepared_mesh.mesh_index) as usize;
        for vertex in
            model_mesh_vertices_with_shape_mask(mesh, prepared_options.enabled_shape_mask).iter()
        {
            present[component] = true;
            for axis in 0..3 {
                minimums[component][axis] = minimums[component][axis].min(vertex.position[axis]);
                maximums[component][axis] = maximums[component][axis].max(vertex.position[axis]);
            }
        }
    }

    let components = present
        .iter()
        .enumerate()
        .filter_map(|(component, present)| present.then_some(component))
        .collect::<Vec<_>>();
    if components.len() < 2 {
        return offsets;
    }

    let largest_extent = components
        .iter()
        .flat_map(|component| {
            (0..3).map(|axis| maximums[*component][axis] - minimums[*component][axis])
        })
        .fold(0.0_f32, f32::max);
    let gap = (largest_extent * 0.16).max(0.04);
    let total_width = components
        .iter()
        .map(|component| maximums[*component][0] - minimums[*component][0])
        .sum::<f32>()
        + gap * (components.len().saturating_sub(1) as f32);
    let mut cursor = -total_width * 0.5;
    let mut component_offsets = vec![0.0_f32; max_component + 1];
    for component in components {
        let width = maximums[component][0] - minimums[component][0];
        let source_center = (minimums[component][0] + maximums[component][0]) * 0.5;
        let target_center = cursor + width * 0.5;
        component_offsets[component] = target_center - source_center;
        cursor += width + gap;
    }

    for (mesh_index, offset) in offsets.iter_mut().enumerate() {
        let component = model.mesh_component_index(mesh_index) as usize;
        offset[0] = component_offsets
            .get(component)
            .copied()
            .unwrap_or_default();
    }
    offsets
}

pub(crate) fn gpu_vertices_bounds(vertices: &[GpuVertex]) -> Option<([f32; 3], f32)> {
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for vertex in vertices {
        for axis in 0..3 {
            min[axis] = min[axis].min(vertex.position[axis]);
            max[axis] = max[axis].max(vertex.position[axis]);
        }
    }
    if min.iter().any(|value| !value.is_finite()) || max.iter().any(|value| !value.is_finite()) {
        return None;
    }
    let center = [
        (min[0] + max[0]) * 0.5,
        (min[1] + max[1]) * 0.5,
        (min[2] + max[2]) * 0.5,
    ];
    let radius = vertices
        .iter()
        .map(|vertex| {
            let x = vertex.position[0] - center[0];
            let y = vertex.position[1] - center[1];
            let z = vertex.position[2] - center[2];
            (x * x + y * y + z * z).sqrt()
        })
        .fold(0.0_f32, f32::max)
        .max(0.0001);
    Some((center, radius))
}

pub(crate) fn transparent_triangles(
    vertices: &[crate::render::ModelVertex],
    indices: &[u32],
    vertex_base: u32,
    offset: [f32; 3],
) -> Vec<TransparentTriangle> {
    indices
        .chunks_exact(3)
        .map(|triangle| {
            let center = (|| {
                let positions = [
                    vertices.get(triangle[0] as usize)?.position,
                    vertices.get(triangle[1] as usize)?.position,
                    vertices.get(triangle[2] as usize)?.position,
                ];
                Some([
                    (positions[0][0] + positions[1][0] + positions[2][0]) / 3.0 + offset[0],
                    (positions[0][1] + positions[1][1] + positions[2][1]) / 3.0 + offset[1],
                    (positions[0][2] + positions[1][2] + positions[2][2]) / 3.0 + offset[2],
                ])
            })()
            .unwrap_or([0.0; 3]);
            TransparentTriangle {
                indices: [
                    vertex_base + triangle[0],
                    vertex_base + triangle[1],
                    vertex_base + triangle[2],
                ],
                center,
            }
        })
        .collect()
}

#[cfg(test)]
pub(crate) fn sorted_scene_transparent_batches(
    instance_batches: &[&[DrawBatch]],
    yaw: f32,
    pitch: f32,
) -> SortedSceneTransparentDraws {
    sorted_scene_transformed_batches(instance_batches, transparent_sort_direction(yaw, pitch), |_, _| true, |_, _, _, c| c)
}

/// Maximum total transparent triangles for which global cross-group triangle
/// interleaving is used. Above this threshold, render-state groups are ordered
/// back-to-front as whole draws (with fast intra-group triangle sorting),
/// preventing cross-equipment / cross-submesh draw-call fragmentation.
pub(crate) const GLOBAL_INTERLEAVE_TRIANGLE_LIMIT: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MaterialBindingKey {
    material_slot: usize,
    layout: MaterialLayoutKind,
    prepared_material: PreparedMaterial,
    draw_role: ModelMeshDrawRole,
    head_slot: bool,
}

/// Deduplicate `material_bind_group_index` across submeshes that produce
/// bit-identical material and overlay bind groups.
pub(crate) fn assign_material_bind_group_indices(draw_batches: &mut [DrawBatch]) -> usize {
    let mut keys: Vec<MaterialBindingKey> = Vec::new();
    for batch in draw_batches.iter_mut() {
        let key = MaterialBindingKey {
            material_slot: batch.material_slot,
            layout: batch.layout,
            prepared_material: batch.prepared_material,
            draw_role: batch.draw_role,
            head_slot: crate::assets::model::helmet_set(&batch.model_path).is_some(),
        };
        let index = keys.iter().position(|k| *k == key).unwrap_or_else(|| {
            let idx = keys.len();
            keys.push(key);
            idx
        });
        batch.material_bind_group_index = index;
    }
    keys.len()
}

/// Complete render-state equivalence key for merging transparent submeshes
/// within the same `ModelInstance` into a single draw call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TransparentStateKey<'a> {
    pub(crate) material_bind_group_index: usize,
    pub(crate) material_slot: usize,
    pub(crate) layout: MaterialLayoutKind,
    pub(crate) prepared_material: PreparedMaterial,
    pub(crate) draw_role: ModelMeshDrawRole,
    pub(crate) lod: u8,
    pub(crate) lod_group: usize,
    pub(crate) visor_part: bool,
    pub(crate) aura_parts: u32,
    pub(crate) aura_surface_compatible: bool,
    pub(crate) dissolve_surface_compatible: bool,
    pub(crate) character_alpha_split: bool,
    pub(crate) model_path: &'a str,
}

/// Merged transparent submeshes sharing one render state and visibility predicate
/// inside a `GpuModelAsset`.
#[derive(Clone, Debug)]
pub(crate) struct TransparentGroup {
    pub(crate) representative_batch: usize,
    pub(crate) batch_indices: Vec<usize>,
    pub(crate) static_index_start: u32,
    pub(crate) static_index_count: u32,
    pub(crate) triangle_count: usize,
}

pub(crate) fn build_transparent_groups(
    draw_batches: &[DrawBatch],
) -> (Vec<TransparentGroup>, Vec<u32>) {
    let mut groups: Vec<TransparentGroup> = Vec::new();
    for (batch_index, batch) in draw_batches.iter().enumerate() {
        if !batch.pass().sorts_back_to_front() || batch.transparent_triangles.is_empty() {
            continue;
        }
        let key = batch.transparent_state_key();
        if let Some(group) = groups
            .iter_mut()
            .find(|g| draw_batches[g.representative_batch].transparent_state_key() == key)
        {
            group.batch_indices.push(batch_index);
            group.triangle_count += batch.transparent_triangles.len();
        } else {
            groups.push(TransparentGroup {
                representative_batch: batch_index,
                batch_indices: vec![batch_index],
                static_index_start: 0,
                static_index_count: 0,
                triangle_count: batch.transparent_triangles.len(),
            });
        }
    }
    let total_indices: usize = groups.iter().map(|g| g.triangle_count * 3).sum();
    let mut static_indices = Vec::with_capacity(total_indices);
    for group in &mut groups {
        group.static_index_start = static_indices.len() as u32;
        for &batch_index in &group.batch_indices {
            for tri in &draw_batches[batch_index].transparent_triangles {
                static_indices.extend_from_slice(&tri.indices);
            }
        }
        group.static_index_count = static_indices.len() as u32 - group.static_index_start;
    }
    (groups, static_indices)
}

/// Order-preserving descending IEEE-754 key matching `b.total_cmp(&a)` for
/// back-to-front sorting via `u64` keys `(depth_sort_key << 32) | ordinal`.
#[inline]
pub(crate) fn depth_sort_key(depth: f32) -> u32 {
    let bits = depth.to_bits();
    let mask = if (bits & 0x8000_0000) != 0 {
        0xFFFF_FFFF
    } else {
        0x8000_0000
    };
    !(bits ^ mask)
}

/// Build a common depth ordering from the active instances' posed triangles.
/// Eye translation cancels when comparing depths in the same camera frame.
#[cfg(test)]
pub(crate) fn sorted_scene_transformed_batches(
    instance_batches: &[&[DrawBatch]],
    forward: glam::Vec3,
    visible: impl Fn(usize, &DrawBatch) -> bool,
    world: impl Fn(usize, &DrawBatch, usize, glam::Vec3) -> glam::Vec3,
) -> SortedSceneTransparentDraws {
    let mut total_triangles = 0usize;
    for (instance_index, batches) in instance_batches.iter().enumerate() {
        for batch in *batches {
            if visible(instance_index, batch) && batch.pass().sorts_back_to_front() {
                total_triangles += batch.transparent_triangles.len();
            }
        }
    }
    let mut sorted = SortedSceneTransparentDraws {
        indices: vec![Vec::new(); instance_batches.len()],
        draws: Vec::new(),
    };
    if total_triangles == 0 {
        return sorted;
    }

    if total_triangles <= GLOBAL_INTERLEAVE_TRIANGLE_LIMIT {
        let mut triangles = Vec::with_capacity(total_triangles);
        for (instance_index, batches) in instance_batches.iter().enumerate() {
            for (batch_index, batch) in batches.iter().enumerate() {
                if visible(instance_index, batch) && batch.pass().sorts_back_to_front() {
                    triangles.extend(
                        batch
                            .transparent_triangles
                            .iter()
                            .enumerate()
                            .map(|(ordinal, triangle)| {
                                let depth = world(
                                    instance_index,
                                    batch,
                                    ordinal,
                                    triangle.center.into(),
                                )
                                .dot(forward);
                                (depth, instance_index, batch_index, triangle)
                            }),
                    );
                }
            }
        }
        // Stable ties retain the instance, batch and primitive submission order.
        triangles.sort_by(|a, b| b.0.total_cmp(&a.0));

        for (_, instance_index, batch_index, triangle) in triangles {
            let instance_indices = &mut sorted.indices[instance_index];
            let index_start = instance_indices.len() as u32;
            instance_indices.extend_from_slice(&triangle.indices);
            let state_key = instance_batches[instance_index][batch_index].transparent_state_key();
            let merge_into_last = sorted
                .draws
                .last_mut()
                .filter(|draw| {
                    draw.instance_index == instance_index
                        && !draw.static_indices
                        && instance_batches[instance_index][draw.batch_index]
                            .transparent_state_key()
                            == state_key
                })
                .map(|draw| draw.index_count += 3);
            if merge_into_last.is_none() {
                sorted.draws.push(SceneTransparentDraw {
                    instance_index,
                    batch_index,
                    index_start,
                    index_count: 3,
                    static_indices: false,
                });
            }
        }
        return sorted;
    }

    // Large scenes: group by (instance, render-state key), sort triangles inside
    // each group (1 draw call per group), and order groups back-to-front by
    // mean depth so distinct equipment/materials never interleave into thousands
    // of tiny draw calls.
    struct PendingGroup {
        instance_index: usize,
        representative_batch: usize,
        batch_indices: Vec<usize>,
        triangle_count: usize,
    }
    let mut groups: Vec<PendingGroup> = Vec::new();
    for (instance_index, batches) in instance_batches.iter().enumerate() {
        let group_start = groups.len();
        for (batch_index, batch) in batches.iter().enumerate() {
            if !visible(instance_index, batch)
                || !batch.pass().sorts_back_to_front()
                || batch.transparent_triangles.is_empty()
            {
                continue;
            }
            let key = batch.transparent_state_key();
            if let Some(group) = groups[group_start..]
                .iter_mut()
                .find(|g| batches[g.representative_batch].transparent_state_key() == key)
            {
                group.batch_indices.push(batch_index);
                group.triangle_count += batch.transparent_triangles.len();
            } else {
                groups.push(PendingGroup {
                    instance_index,
                    representative_batch: batch_index,
                    batch_indices: vec![batch_index],
                    triangle_count: batch.transparent_triangles.len(),
                });
            }
        }
    }

    let mut group_draws: Vec<(f32, usize, SceneTransparentDraw)> = Vec::with_capacity(groups.len());
    let mut tri_keys: Vec<(u64, [u32; 3])> = Vec::new();
    for (group_ordinal, group) in groups.into_iter().enumerate() {
        tri_keys.clear();
        tri_keys.reserve(group.triangle_count);
        let mut depth_sum = 0.0_f64;
        let mut tri_ordinal = 0u32;
        for &batch_index in &group.batch_indices {
            let batch = &instance_batches[group.instance_index][batch_index];
            for (ordinal, triangle) in batch.transparent_triangles.iter().enumerate() {
                let depth = world(group.instance_index, batch, ordinal, triangle.center.into())
                    .dot(forward);
                depth_sum += f64::from(depth);
                let sort_key = ((depth_sort_key(depth) as u64) << 32) | (tri_ordinal as u64);
                tri_keys.push((sort_key, triangle.indices));
                tri_ordinal += 1;
            }
        }
        tri_keys.sort_unstable_by_key(|&(k, _)| k);
        let instance_indices = &mut sorted.indices[group.instance_index];
        let index_start = instance_indices.len() as u32;
        instance_indices.reserve(tri_keys.len() * 3);
        for &(_, indices) in &tri_keys {
            instance_indices.extend_from_slice(&indices);
        }
        let mean_depth = (depth_sum / (tri_keys.len().max(1) as f64)) as f32;
        group_draws.push((
            mean_depth,
            group_ordinal,
            SceneTransparentDraw {
                instance_index: group.instance_index,
                batch_index: group.representative_batch,
                index_start,
                index_count: (tri_keys.len() * 3) as u32,
                static_indices: false,
            },
        ));
    }
    group_draws.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    sorted.draws = group_draws.into_iter().map(|(_, _, draw)| draw).collect();
    sorted
}

/// 包围球并（AABB 包住各球再取最小外接球的保守近似，覆盖全部输入球）。
pub(crate) fn scene_bounds_from_spheres(spheres: &[([f32; 3], f32)]) -> ([f32; 3], f32) {
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for (center, radius) in spheres {
        for axis in 0..3 {
            min[axis] = min[axis].min(center[axis] - radius);
            max[axis] = max[axis].max(center[axis] + radius);
        }
    }
    if min.iter().any(|value| !value.is_finite()) {
        return ([0.0; 3], 1.0);
    }
    let center = [
        (min[0] + max[0]) * 0.5,
        (min[1] + max[1]) * 0.5,
        (min[2] + max[2]) * 0.5,
    ];
    let radius = spheres
        .iter()
        .map(|(sphere_center, sphere_radius)| {
            let delta = glam::Vec3::from(*sphere_center) - glam::Vec3::from(center);
            delta.length() + sphere_radius
        })
        .fold(0.0_f32, f32::max)
        .max(0.0001);
    (center, radius)
}

#[cfg(test)]
pub(crate) fn transparent_sort_direction(yaw: f32, pitch: f32) -> glam::Vec3 {
    let pitch = pitch.clamp(-1.35, 1.35);
    glam::Vec3::new(
        -yaw.sin() * pitch.cos(),
        -pitch.sin(),
        -yaw.cos() * pitch.cos(),
    )
    .normalize_or_zero()
}

/// Lightweight per-render-pass state deduplication cache.
/// Avoids redundant `set_pipeline`, `set_vertex_buffer`, `set_index_buffer`,
/// and `set_bind_group` calls across adjacent draws inside a render pass.
#[derive(Default)]
pub(crate) struct PassStateCache<'a> {
    pipeline: Option<&'a wgpu::RenderPipeline>,
    vertex_buffer: Option<&'a wgpu::Buffer>,
    index_buffer: Option<&'a wgpu::Buffer>,
    bind_group0: Option<&'a wgpu::BindGroup>,
    bind_group1: Option<wgpu::BindGroup>,
    bind_group2: Option<&'a wgpu::BindGroup>,
    bind_group3: Option<&'a wgpu::BindGroup>,
}

impl<'a> PassStateCache<'a> {
    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }

    #[inline]
    pub(crate) fn set_pipeline(
        &mut self,
        pass: &mut wgpu::RenderPass<'a>,
        pipeline: &'a wgpu::RenderPipeline,
    ) {
        if self.pipeline.is_none_or(|p| !std::ptr::eq(p, pipeline)) {
            pass.set_pipeline(pipeline);
            self.pipeline = Some(pipeline);
        }
    }

    #[inline]
    pub(crate) fn set_vertex_buffer(
        &mut self,
        pass: &mut wgpu::RenderPass<'a>,
        buffer: &'a wgpu::Buffer,
    ) {
        if self.vertex_buffer.is_none_or(|b| !std::ptr::eq(b, buffer)) {
            pass.set_vertex_buffer(0, buffer.slice(..));
            self.vertex_buffer = Some(buffer);
        }
    }

    #[inline]
    pub(crate) fn set_index_buffer(
        &mut self,
        pass: &mut wgpu::RenderPass<'a>,
        buffer: &'a wgpu::Buffer,
    ) {
        if self.index_buffer.is_none_or(|b| !std::ptr::eq(b, buffer)) {
            pass.set_index_buffer(buffer.slice(..), wgpu::IndexFormat::Uint32);
            self.index_buffer = Some(buffer);
        }
    }

    #[inline]
    pub(crate) fn set_bind_group0(
        &mut self,
        pass: &mut wgpu::RenderPass<'a>,
        group: &'a wgpu::BindGroup,
    ) {
        if self.bind_group0.is_none_or(|g| g != group) {
            pass.set_bind_group(0, group, &[]);
            self.bind_group0 = Some(group);
        }
    }

    #[inline]
    pub(crate) fn set_bind_group1(
        &mut self,
        pass: &mut wgpu::RenderPass<'a>,
        group: &wgpu::BindGroup,
    ) {
        if self.bind_group1.as_ref() != Some(group) {
            pass.set_bind_group(1, group, &[]);
            self.bind_group1 = Some(group.clone());
        }
    }

    #[inline]
    pub(crate) fn set_bind_group2(
        &mut self,
        pass: &mut wgpu::RenderPass<'a>,
        group: &'a wgpu::BindGroup,
    ) {
        if self.bind_group2.is_none_or(|g| g != group) {
            pass.set_bind_group(2, group, &[]);
            self.bind_group2 = Some(group);
        }
    }

    #[inline]
    pub(crate) fn set_bind_group3(
        &mut self,
        pass: &mut wgpu::RenderPass<'a>,
        group: &'a wgpu::BindGroup,
    ) {
        if self.bind_group3.is_none_or(|g| g != group) {
            pass.set_bind_group(3, group, &[]);
            self.bind_group3 = Some(group);
        }
    }
}

pub(crate) fn draw_model_batch_range_cached<'a>(
    render_pass: &mut wgpu::RenderPass<'a>,
    state: &mut PassStateCache<'a>,
    palette: &'a wgpu::BindGroup,
    material_bind_groups: &'a [MaterialBindings],
    surface_overlay_bind_groups: &'a [wgpu::BindGroup],
    auras: &'a [&'a ModelVfxAuraResource],
    dissolves: &'a [&'a VfxDissolveResource],
    batch: &DrawBatch,
    indices: std::ops::Range<u32>,
) -> bool {
    let material_bind_group = material_bind_groups
        .get(batch.material_bind_group_index)
        .or_else(|| material_bind_groups.first());
    let aura = if auras.is_empty() || !batch.aura_surface_compatible {
        None
    } else {
        auras
            .iter()
            .copied()
            .filter(|r| r.owner_palette == *palette && batch.accepts_aura_target(&r.target_model_path))
            .min_by_key(|r| {
                (
                    std::cmp::Reverse(r.priority),
                    r.creation_order.get().unwrap_or(u64::MAX),
                )
            })
            .filter(|r| batch.matches_aura_parts(r.body_filter))
            .filter(|r| {
                r.texture.separate.is_none() || material_bind_group.is_some_and(|m| m.separate_aura)
            })
    };
    let dissolve = if dissolves.is_empty() || !batch.dissolve_surface_compatible {
        None
    } else {
        dissolves
            .iter()
            .copied()
            .filter(|r| {
                r.owner_palette == *palette && batch.accepts_dissolve_target(&r.target_model_path)
            })
            .min_by_key(|r| (std::cmp::Reverse(r.priority.get()), r.creation_order.get()))
            .filter(|r| batch.matches_aura_parts(r.body_filter))
    };
    let overlay_bind_group = aura.map(|r| &r.overlay_bind_group).or_else(|| {
        surface_overlay_bind_groups
            .get(batch.material_bind_group_index)
            .or_else(|| surface_overlay_bind_groups.first())
    });
    if let (Some(bind_group), Some(overlay_bind_group)) = (material_bind_group, overlay_bind_group)
    {
        let palette = dissolve.map_or(palette, |r| &r.bind_group);
        state.set_bind_group2(render_pass, palette);
        let index = batch.material_bind_group_index;
        let override_group = aura.and_then(|a| a.material_group(index, bind_group));
        state.set_bind_group1(
            render_pass,
            override_group.as_ref().unwrap_or(&bind_group.group),
        );
        state.set_bind_group3(render_pass, overlay_bind_group);
        render_pass.draw_indexed(indices, 0, 0..1);
        return true;
    }
    false
}

#[derive(Clone, Debug)]
pub(crate) struct ModelLodGroup {
    pub min: glam::Vec3,
    pub max: glam::Vec3,
    pub lod: crate::assets::model::ModelMeshLod,
}

/// Conservative union for scheduling. The fragment chooses just one row.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Scattering {
    pub fur: bool,
    pub diffuse: bool,
}

impl Scattering {
    pub(super) fn for_material(
        material: Option<&ModelMaterial>,
        textures: &[ModelTexture],
    ) -> Self {
        let mut result = Self::default();
        let Some(m) = material else { return result };
        let Some(name) = m.shader_package_name.as_deref() else {
            return result;
        };
        const RETAIL: crate::assets::formats::spm::ShaderTypes =
            crate::assets::formats::spm::retail();
        let table = m.shader_types.as_deref().unwrap_or(&RETAIL);
        let mut include = |id: usize| {
            let p = table[id.min(31)];
            result.fur |= p[12] > 0.;
            result.diffuse |= p[2] > 0. && p[15] > 0. && p[0] != 1.;
        };
        if material_shader_family(Some(name)) == MaterialShaderFamily::Skin {
            include(m.shader_type.unwrap_or(1) as usize);
        } else if (name.eq_ignore_ascii_case("character.shpk")
            || name.eq_ignore_ascii_case("characterinc.shpk"))
            && m.index_texture.is_some_and(|i| i < textures.len())
            && let Some(rows) = m.active_color_table()
        {
            for row in rows {
                include(row.shader_index as usize);
            }
        }
        result
    }
}

#[derive(Clone, Debug)]
pub(crate) struct DrawBatch {
    pub(super) scattering: Scattering,
    pub(crate) layout: MaterialLayoutKind,
    pub(crate) lod: u8,
    pub(crate) lod_group: usize,
    pub(crate) model_path: String,
    pub(crate) visor_part: bool,
    pub(crate) material_slot: usize,
    pub(crate) material_bind_group_index: usize,
    pub(crate) character_alpha_split: bool,
    pub(crate) aura_surface_compatible: bool,
    pub(crate) dissolve_surface_compatible: bool,
    pub(crate) aura_parts: u32,
    pub(crate) draw_role: ModelMeshDrawRole,
    pub(crate) index_start: u32,
    pub(crate) index_count: u32,
    pub(crate) prepared_material: PreparedMaterial,
    pub(crate) transparent_triangles: Vec<TransparentTriangle>,
    pub(super) water_plane: Option<(glam::Vec3, glam::Vec3)>,
    pub(super) skin_centers: Option<Arc<SkinCenters>>,
}

impl DrawBatch {
    pub(crate) fn transparent_state_key(&self) -> TransparentStateKey<'_> {
        TransparentStateKey {
            material_bind_group_index: self.material_bind_group_index,
            material_slot: self.material_slot,
            layout: self.layout,
            prepared_material: self.prepared_material,
            draw_role: self.draw_role,
            lod: self.lod,
            lod_group: self.lod_group,
            visor_part: self.visor_part,
            aura_parts: self.aura_parts,
            aura_surface_compatible: self.aura_surface_compatible,
            dissolve_surface_compatible: self.dissolve_surface_compatible,
            character_alpha_split: self.character_alpha_split,
            model_path: &self.model_path,
        }
    }

    pub(crate) fn matches_aura_parts(&self, body_filter: u32) -> bool {
        body_filter == 0 || self.aura_parts & body_filter != 0
    }

    pub(crate) fn accepts_dissolve_target(&self, target_model_path: &str) -> bool {
        self.index_count >= 3 && self.dissolve_surface_compatible && self.model_path == target_model_path
    }

    pub(crate) fn accepts_aura_target(&self, target_model_path: &str) -> bool {
        self.index_count >= 3
            && self.aura_surface_compatible
            && self.model_path == target_model_path
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct TransparentTriangle {
    pub(crate) indices: [u32; 3],
    pub(crate) center: [f32; 3],
}

/// Per-joint first moments of the three vertices. Linearity lets the sorter
/// recover the exact skinned centroid with one matrix multiply per contributing joint.
#[derive(Clone, Debug)]
pub(super) struct SkinCenters {
    offsets: Vec<usize>,
    moments: Vec<(u8, glam::Vec4)>,
}

impl SkinCenters {
    pub(super) fn new(triangles: &[TransparentTriangle], vertices: &[GpuVertex]) -> Self {
        let mut offsets = Vec::with_capacity(triangles.len() + 1);
        let mut moments = Vec::<(u8, glam::Vec4)>::new();
        for triangle in triangles {
            let start = moments.len();
            offsets.push(start);
            for index in triangle.indices {
                let Some(v) = vertices.get(index as usize) else { continue };
                let position = glam::Vec3::from(v.position).extend(1.);
                let weights = v.weights0.into_iter().chain(v.weights1);
                let scale = 1. / (3. * weights.clone().sum::<f32>().max(0.000001));
                for (joint, weight) in v.joints.into_iter().flat_map(u32::to_le_bytes).zip(weights) {
                    if weight == 0. { continue }
                    let term = position * (weight * scale);
                    if let Some((_, sum)) = moments[start..].iter_mut().find(|(j, _)| *j == joint) {
                        *sum += term;
                    } else {
                        moments.push((joint, term));
                    }
                }
            }
        }
        offsets.push(moments.len());
        Self { offsets, moments }
    }

    #[cfg(test)]
    pub(super) fn center(&self, triangle: usize, palette: &[glam::Mat4]) -> glam::Vec3 {
        self.moments[self.offsets[triangle]..self.offsets[triangle + 1]].iter()
            .filter_map(|(j, moment)| palette.get(*j as usize).map(|m| (*m * *moment).truncate()))
            .sum()
    }

    /// Exact skinned depth along `world_forward` using precomputed per-joint
    /// linear dot vectors `joint_depth[j] = palette[j]^T * (world_3x3^T * forward, 0)`.
    #[inline]
    pub(super) fn depth(&self, triangle: usize, joint_depth: &[glam::Vec4]) -> f32 {
        let mut sum = 0.0_f32;
        for &(j, moment) in &self.moments[self.offsets[triangle]..self.offsets[triangle + 1]] {
            if let Some(axis) = joint_depth.get(j as usize) {
                sum += axis.dot(moment);
            }
        }
        sum
    }
}

/// 跨实例全局排序的透明绘制计划：`indices[instance]` 是该实例按深度序
/// 排好的索引流（写入实例自己的 transparent index buffer），`draws` 是跨
/// 实例的全局绘制顺序（`static_indices == true` 时直接绑定静态透明索引缓冲，
/// 跳过 CPU 逐三角排序与 `write_buffer`）。
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SortedSceneTransparentDraws {
    pub(crate) indices: Vec<Vec<u32>>,
    pub(crate) draws: Vec<SceneTransparentDraw>,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct SceneTransparentDraw {
    pub(crate) instance_index: usize,
    pub(crate) batch_index: usize,
    pub(crate) index_start: u32,
    pub(crate) index_count: u32,
    pub(crate) static_indices: bool,
}

impl DrawBatch {
    pub(crate) fn pass(&self) -> PreparedRenderPass {
        self.prepared_material.render_pass
    }

    // The core uses the original indices. The same batch still contributes
    // its fringe to the sorted (or weighted) transparent queue.
    pub(super) fn solid_pass(&self) -> Option<PreparedRenderPass> {
        match self.pass() {
            PreparedRenderPass::Opaque => Some(PreparedRenderPass::Opaque),
            PreparedRenderPass::Cutout => Some(PreparedRenderPass::Cutout),
            _ if self.character_alpha_split => Some(PreparedRenderPass::Cutout),
            _ => None,
        }
    }

    pub(crate) fn render_backfaces(&self) -> bool {
        self.prepared_material.render_backfaces
    }

    pub(crate) fn uses_dither_depth_prepass(&self) -> bool {
        self.pass().sorts_back_to_front()
            && matches!(
                self.prepared_material.alpha_policy.draw_depth_mode,
                MaterialDrawDepthMode::Dither
            )
    }

    pub(crate) fn uses_additive_glass_pipeline(
        &self,
        glass_blend_mode: ModelGlassBlendMode,
    ) -> bool {
        self.pass() == PreparedRenderPass::Glass
            && matches!(glass_blend_mode, ModelGlassBlendMode::Additive)
    }

    pub(crate) fn uses_outline_pass(&self) -> bool {
        self.prepared_material.feature_flags.uses_outline
            && matches!(self.pass(), PreparedRenderPass::Opaque | PreparedRenderPass::Cutout)
            && matches!(
                self.draw_role,
                ModelMeshDrawRole::Normal
                    | ModelMeshDrawRole::Glass
                    | ModelMeshDrawRole::MaterialChange
            )
    }
}

#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct GpuVertex {
    pub(crate) position: [f32; 3],
    pub(crate) normal: [f32; 3],
    pub(crate) texcoord0: [f32; 4],
    pub(crate) bitangent: [f32; 4],
    pub(crate) color: [f32; 4],
    pub(crate) texcoord1: [f32; 4],
    pub(crate) texcoord2: [f32; 2],
    pub(crate) texcoord5: [f32; 4],
    pub(crate) color1: [f32; 4],
    pub(crate) normal1: [f32; 3],
    pub(crate) bitangent1: [f32; 4],
    pub(crate) flow0: [f32; 4],
    pub(crate) flow1: [f32; 4],
    // 蒙皮槽位（0..3 在 joints.x 低字节，4..7 在 joints.y）。8 个 u8 索引打包
    // 成一个 Uint32x2 顶点属性：保守 limits 下限（downlevel_webgl2_defaults）
    // 的 max vertex attributes 只有 16，joints0/1 各占一个 location 会超限。
    // 无蒙皮数据时
    // joints=0、weights0=(1,0,0,0)，走 shader 的 joint 数 0 旧分支，渲染与
    // 非蒙皮路径逐位一致。u32 槽位排在 f32 前，保持 Pod 无填充对齐。
    pub(crate) joints: [u32; 2],
    pub(crate) weights0: [f32; 4],
    pub(crate) weights1: [f32; 4],
}

impl GpuVertex {
    pub(crate) const ATTRIBUTES: [wgpu::VertexAttribute; 16] = [
        wgpu::VertexAttribute {
            offset: std::mem::offset_of!(GpuVertex, position) as wgpu::BufferAddress,
            shader_location: 0,
            format: wgpu::VertexFormat::Float32x3,
        },
        wgpu::VertexAttribute {
            offset: std::mem::offset_of!(GpuVertex, normal) as wgpu::BufferAddress,
            shader_location: 1,
            format: wgpu::VertexFormat::Float32x3,
        },
        wgpu::VertexAttribute {
            offset: std::mem::offset_of!(GpuVertex, texcoord0) as wgpu::BufferAddress,
            shader_location: 2,
            format: wgpu::VertexFormat::Float32x4,
        },
        wgpu::VertexAttribute {
            offset: std::mem::offset_of!(GpuVertex, bitangent) as wgpu::BufferAddress,
            shader_location: 3,
            format: wgpu::VertexFormat::Float32x4,
        },
        wgpu::VertexAttribute {
            offset: std::mem::offset_of!(GpuVertex, color) as wgpu::BufferAddress,
            shader_location: 4,
            format: wgpu::VertexFormat::Float32x4,
        },
        wgpu::VertexAttribute {
            offset: std::mem::offset_of!(GpuVertex, texcoord1) as wgpu::BufferAddress,
            shader_location: 5,
            format: wgpu::VertexFormat::Float32x4,
        },
        wgpu::VertexAttribute {
            offset: std::mem::offset_of!(GpuVertex, texcoord2) as wgpu::BufferAddress,
            shader_location: 6,
            format: wgpu::VertexFormat::Float32x2,
        },
        wgpu::VertexAttribute {
            offset: std::mem::offset_of!(GpuVertex, texcoord5) as wgpu::BufferAddress,
            shader_location: 7,
            format: wgpu::VertexFormat::Float32x4,
        },
        wgpu::VertexAttribute {
            offset: std::mem::offset_of!(GpuVertex, color1) as wgpu::BufferAddress,
            shader_location: 8,
            format: wgpu::VertexFormat::Float32x4,
        },
        wgpu::VertexAttribute {
            offset: std::mem::offset_of!(GpuVertex, normal1) as wgpu::BufferAddress,
            shader_location: 9,
            format: wgpu::VertexFormat::Float32x3,
        },
        wgpu::VertexAttribute {
            offset: std::mem::offset_of!(GpuVertex, bitangent1) as wgpu::BufferAddress,
            shader_location: 10,
            format: wgpu::VertexFormat::Float32x4,
        },
        wgpu::VertexAttribute {
            offset: std::mem::offset_of!(GpuVertex, flow0) as wgpu::BufferAddress,
            shader_location: 11,
            format: wgpu::VertexFormat::Float32x4,
        },
        wgpu::VertexAttribute {
            offset: std::mem::offset_of!(GpuVertex, flow1) as wgpu::BufferAddress,
            shader_location: 12,
            format: wgpu::VertexFormat::Float32x4,
        },
        wgpu::VertexAttribute {
            offset: std::mem::offset_of!(GpuVertex, joints) as wgpu::BufferAddress,
            shader_location: 13,
            format: wgpu::VertexFormat::Uint32x2,
        },
        wgpu::VertexAttribute {
            offset: std::mem::offset_of!(GpuVertex, weights0) as wgpu::BufferAddress,
            shader_location: 14,
            format: wgpu::VertexFormat::Float32x4,
        },
        wgpu::VertexAttribute {
            offset: std::mem::offset_of!(GpuVertex, weights1) as wgpu::BufferAddress,
            shader_location: 15,
            format: wgpu::VertexFormat::Float32x4,
        },
    ];

    pub(crate) fn from_model_vertex(vertex: &crate::render::ModelVertex) -> Self {
        Self {
            position: vertex.position,
            normal: vertex.normal,
            texcoord0: [vertex.uv0[0], vertex.uv0[1], vertex.uv1[0], vertex.uv1[1]],
            bitangent: vertex.bitangent,
            color: vertex.color,
            texcoord1: [vertex.uv2[0], vertex.uv2[1], vertex.uv3[0], vertex.uv3[1]],
            texcoord2: vertex.texcoord2.unwrap_or_default(),
            texcoord5: vertex.texcoord5.unwrap_or_default(),
            // Negative alpha marks a missing stream for wind; the vertex shader restores opaque white.
            color1: vertex.color1.unwrap_or([1.0, 1.0, 1.0, -1.0]),
            normal1: vertex.normal1.unwrap_or(vertex.normal),
            bitangent1: vertex.bitangent1.unwrap_or(vertex.bitangent),
            flow0: vertex.flow0.unwrap_or([0.0; 4]),
            flow1: vertex.flow1.unwrap_or([0.0; 4]),
            joints: [0; 2],
            weights0: [1.0, 0.0, 0.0, 0.0],
            weights1: [0.0; 4],
        }
    }

    /// 写入 8 槽 joint 索引（实例 joint 表下标，低字节在前的 u8×8 打包）与
    /// 原始权重（GPU 按和归一）。
    pub(crate) fn with_skinning(mut self, joints: [u8; 8], weights: [f32; 8]) -> Self {
        self.joints = [
            u32::from_le_bytes([joints[0], joints[1], joints[2], joints[3]]),
            u32::from_le_bytes([joints[4], joints[5], joints[6], joints[7]]),
        ];
        self.weights0 = [weights[0], weights[1], weights[2], weights[3]];
        self.weights1 = [weights[4], weights[5], weights[6], weights[7]];
        self
    }

    pub(crate) fn layout() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<GpuVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &Self::ATTRIBUTES,
        }
    }
}
