use icexiv_data::mdl::{Element, Mdl, MeshRole};

use crate::assets::model::{
    ModelBlendIndices, ModelBlendWeights, ModelBoneTable, ModelShapeInfo, ModelSubmeshInfo,
    ModelVertex,
};

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MdlGeometryMesh {
    pub mesh_index: usize,
    pub level: u8,
    pub model_range: f32,
    pub category: String,
    pub material_index: u16,
    pub material_name: String,
    pub bone_table: Option<ModelBoneTable>,
    pub shape_targets: Vec<MdlGeometryShapeTarget>,
    pub vertices: Vec<ModelVertex>,
    pub indices: Vec<u16>,
    pub submeshes: Vec<MdlGeometrySubmesh>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MdlGeometryShapeTarget {
    pub info: ModelShapeInfo,
    pub replacements: Vec<MdlGeometryShapeReplacement>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MdlGeometryShapeReplacement {
    pub base_indices_index: usize,
    pub replacing_vertex_index: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MdlGeometrySubmesh {
    pub info: ModelSubmeshInfo,
    pub index_offset: usize,
    pub index_count: usize,
}

fn role_category(role: MeshRole) -> &'static str {
    match role {
        MeshRole::Normal => "normal",
        MeshRole::Water => "water",
        MeshRole::Shadow => "shadow",
        MeshRole::TerrainShadow => "terrainShadow",
        MeshRole::VerticalFog => "verticalFog",
        MeshRole::LightShaft => "lightShaft",
        MeshRole::Glass => "glass",
        MeshRole::MaterialChange => "materialChange",
        MeshRole::CrestChange => "crestChange",
    }
}

pub(crate) fn extract_mdl_geometry(
    path: &str,
    bytes: &[u8],
) -> anyhow::Result<Vec<MdlGeometryMesh>> {
    let mdl =
        Mdl::parse(bytes).map_err(|err| anyhow::anyhow!("failed to parse MDL {path}: {err}"))?;
    let attribute_names: Vec<String> = (0..mdl.attribute_count())
        .map(|i| {
            mdl.attribute(i)
                .map(|s| String::from_utf8_lossy(s).into_owned())
                .unwrap_or_default()
        })
        .collect();
    let bone_names: Vec<String> = (0..mdl.bone_count())
        .map(|i| {
            mdl.bone_name(i)
                .map(|s| String::from_utf8_lossy(s).into_owned())
                .unwrap_or_default()
        })
        .collect();

    let mut meshes = Vec::new();
    for level in 0..mdl.header().lod_count {
        extract_level(path, &mdl, level, &attribute_names, &bone_names, &mut meshes)?;
    }
    Ok(meshes)
}

fn extract_level(
    path: &str,
    mdl: &Mdl<'_>,
    level: u8,
    attribute_names: &[String],
    bone_names: &[String],
    meshes: &mut Vec<MdlGeometryMesh>,
) -> anyhow::Result<()> {
    let lod = mdl
        .lod(usize::from(level))
        .map_err(|err| anyhow::anyhow!("model {path} has no LOD{level} metadata: {err}"))?;

    let mut mesh_indices: Vec<(usize, String)> = Vec::new();
    // Terrain shadows have a distinct declaration and mesh table.
    for range in lod.ranges.into_iter().filter(|r| r.role != MeshRole::TerrainShadow) {
        let start = usize::from(range.start);
        let end = start.saturating_add(usize::from(range.count));
        let category = role_category(range.role);
        for mesh_index in start..end {
            if !mesh_indices.iter().any(|(existing, _)| *existing == mesh_index) {
                mesh_indices.push((mesh_index, category.to_string()));
            }
        }
    }

    for (mesh_index, category) in mesh_indices {
        let Ok(meta) = mdl.mesh_metadata(mesh_index) else {
            continue;
        };
        if meta.vertex_count == 0 || meta.index_count == 0 {
            continue;
        }
        let geom = mdl.geometry(usize::from(level), mesh_index).map_err(|err| {
            anyhow::anyhow!("failed to access mesh {mesh_index} in {path}: {err}")
        })?;
        let declaration: Vec<Element> = geom
            .declaration()
            .map_err(|err| anyhow::anyhow!("mesh {mesh_index} declaration in {path}: {err}"))?
            .collect();

        let vertex_count = usize::from(meta.vertex_count);
        let mut vertices = vec![default_model_vertex(); vertex_count];
        for vertex_index in 0..vertex_count {
            let vertex = &mut vertices[vertex_index];
            for &element in &declaration {
                if usize::from(element.stream) >= 3
                    || usize::from(element.stream) >= usize::from(meta.stream_count)
                    || meta.stream_strides[usize::from(element.stream)] == 0
                {
                    continue;
                }
                let decoded = geom.vertex_element(vertex_index, element).map_err(|err| {
                    anyhow::anyhow!(
                        "mesh {mesh_index} vertex {vertex_index} in {path}: {err}"
                    )
                })?;
                apply_vertex_element(vertex, element, decoded)?;
            }
        }
        for vertex in &mut vertices {
            vertex.normal = normalized_or_fallback(vertex.normal);
            vertex.bitangent = sanitized_bitangent(vertex.bitangent);
            vertex.normal1 = vertex.normal1.map(normalized_or_fallback);
            vertex.bitangent1 = vertex.bitangent1.map(sanitized_bitangent);
        }

        let indices: Vec<u16> = geom
            .indices()
            .map_err(|err| anyhow::anyhow!("mesh {mesh_index} indices in {path}: {err}"))?
            .collect();
        if indices.iter().any(|&index| usize::from(index) >= vertices.len()) {
            anyhow::bail!(
                "mesh {mesh_index} in {path} contains an index outside its vertex buffer"
            );
        }

        let material_name = mdl
            .material(usize::from(meta.material_index))
            .ok()
            .map(|s| String::from_utf8_lossy(s).into_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("material-{}", meta.material_index));

        let bone_table = (meta.bone_table_index != u16::MAX)
            .then(|| {
                let table_idx = usize::from(meta.bone_table_index);
                let indices: Vec<u16> = mdl.bone_table(table_idx).ok()?.collect();
                let names = indices
                    .iter()
                    .map(|&bi| {
                        bone_names
                            .get(usize::from(bi))
                            .cloned()
                            .filter(|name| !name.is_empty())
                    })
                    .collect();
                Some(ModelBoneTable {
                    index: table_idx,
                    bone_count: indices.len() as u32,
                    bone_indices: indices,
                    bone_names: names,
                })
            })
            .flatten();

        let submeshes = geometry_submeshes(mdl, &meta, attribute_names);
        let shape_targets = geometry_shape_targets(mdl, usize::from(level), meta.start_index);

        meshes.push(MdlGeometryMesh {
            mesh_index,
            level,
            model_range: lod.model_range,
            category,
            material_index: meta.material_index,
            material_name,
            bone_table,
            shape_targets,
            vertices,
            indices,
            submeshes,
        });
    }

    Ok(())
}

fn geometry_shape_targets(mdl: &Mdl<'_>, level: usize, mesh_start_index: u32) -> Vec<MdlGeometryShapeTarget> {
    let mut targets = Vec::new();
    for shape_index in 0..mdl.shape_count() {
        let Ok(shape) = mdl.shape(shape_index) else {
            continue;
        };
        let shape_name = String::from_utf8_lossy(shape.name).into_owned();
        let start = usize::from(shape.mesh_starts[level]);
        let count = usize::from(shape.mesh_counts[level]);
        for shape_mesh_index in start..start.saturating_add(count) {
            let Ok(shape_mesh) = mdl.shape_mesh(shape_mesh_index) else {
                continue;
            };
            if shape_mesh.mesh_index_offset != mesh_start_index {
                continue;
            }
            let shape_index_mask = 1_u32.checked_shl(shape_index as u32).unwrap_or(0);
            let info = ModelShapeInfo {
                index: shape_index,
                name: (!shape_name.is_empty()).then(|| shape_name.clone()),
                shape_index_mask,
                shape_index_mask_hex: format!("0x{shape_index_mask:08X}"),
                shape_mesh_index,
                shape_value_count: shape_mesh.value_count,
            };
            let value_start = shape_mesh.value_offset as usize;
            let value_count = shape_mesh.value_count as usize;
            let mut replacements = Vec::with_capacity(value_count);
            for offset in 0..value_count {
                let Ok(value) = mdl.shape_value(value_start + offset) else {
                    break;
                };
                replacements.push(MdlGeometryShapeReplacement {
                    base_indices_index: usize::from(value.base_index),
                    replacing_vertex_index: usize::from(value.replacement_vertex),
                });
            }
            targets.push(MdlGeometryShapeTarget { info, replacements });
        }
    }
    targets.sort_by_key(|target| (target.info.index, target.info.shape_mesh_index));
    targets
}

fn geometry_submeshes(
    mdl: &Mdl<'_>,
    mesh: &icexiv_data::mdl::Mesh,
    attribute_names: &[String],
) -> Vec<MdlGeometrySubmesh> {
    let start = usize::from(mesh.submesh_start);
    let count = usize::from(mesh.submesh_count);
    let mut out = Vec::with_capacity(count);
    for (local_index, table_index) in (start..start.saturating_add(count)).enumerate() {
        let Ok(submesh) = mdl.submesh(table_index) else {
            continue;
        };
        let Some(relative_offset) = submesh.index_offset.checked_sub(mesh.start_index) else {
            continue;
        };
        // Housing MDLs without an attribute table can use this field as a
        // bounding-box index. Such a model has no visibility bits to require.
        let attribute_index_mask = if attribute_names.is_empty() {
            0
        } else {
            submesh.attribute_mask
        };
        let mut names = Vec::new();
        for (bit, name) in attribute_names.iter().enumerate() {
            if bit < 32 && (attribute_index_mask & (1_u32 << bit)) != 0 {
                names.push(name.clone());
            }
        }
        out.push(MdlGeometrySubmesh {
            info: ModelSubmeshInfo {
                index: local_index,
                table_index,
                imc_attribute_mask: None,
                attribute_index_mask,
                attribute_index_mask_hex: format!("0x{attribute_index_mask:08X}"),
                attribute_names: names,
                bone_start_index: submesh.bone_start,
                bone_count: submesh.bone_count,
            },
            index_offset: relative_offset as usize,
            index_count: submesh.index_count as usize,
        });
    }
    out
}

fn apply_vertex_element(
    vertex: &mut ModelVertex,
    element: Element,
    decoded: [f32; 8],
) -> anyhow::Result<()> {
    match element.usage {
        0 => {
            vertex.position = if element.kind == 0 {
                [decoded[0], decoded[0], decoded[0]]
            } else {
                [decoded[0], decoded[1], decoded[2]]
            };
        }
        1 => {
            let (count, normalized) = match element.kind {
                5 => (4_u8, false),
                8 => (4_u8, true),
                17 => (8_u8, false),
                other => anyhow::bail!("unsupported blend weights vertex type {other}"),
            };
            let mut values = [0.0; 8];
            for i in 0..usize::from(count) {
                values[i] = if normalized {
                    decoded[i]
                } else {
                    decoded[i] / 255.0
                };
            }
            vertex.blend_weights = Some(ModelBlendWeights { count, values });
        }
        2 => {
            let count = match element.kind {
                5 => 4_u8,
                17 => 8_u8,
                other => anyhow::bail!("unsupported blend indices vertex type {other}"),
            };
            let mut values = [0_u8; 8];
            for i in 0..usize::from(count) {
                values[i] = decoded[i].round().clamp(0.0, 255.0) as u8;
            }
            vertex.blend_indices = Some(ModelBlendIndices { count, values });
        }
        3 => {
            let normal = if element.kind == 0 {
                [decoded[0], decoded[0], decoded[0]]
            } else {
                [decoded[0], decoded[1], decoded[2]]
            };
            match element.usage_index {
                0 => vertex.normal = normal,
                1 => vertex.normal1 = Some(normal),
                _ => {}
            }
        }
        4 => {
            apply_texcoord(
                vertex,
                element.usage_index,
                [decoded[0], decoded[1], decoded[2], decoded[3]],
            );
        }
        5 => {
            let flow = [decoded[0], decoded[1], decoded[2], decoded[3]];
            match element.usage_index {
                0 => vertex.flow0 = Some(flow),
                1 => vertex.flow1 = Some(flow),
                _ => {}
            }
        }
        6 => {
            // Bitangent is stored as unsigned normalized byte4 (0..1 -> -1..1).
            let scale = if element.kind == 8 { 2.0 } else { 2.0 / 255.0 };
            let w = decoded[3] * scale - 1.0;
            let sign = if w > 0.0 { 1.0 } else { -1.0 };
            let bitangent = [
                decoded[0] * scale - 1.0,
                decoded[1] * scale - 1.0,
                decoded[2] * scale - 1.0,
                sign,
            ];
            match element.usage_index {
                0 => vertex.bitangent = bitangent,
                1 => vertex.bitangent1 = Some(bitangent),
                _ => {}
            }
        }
        7 => {
            let color = [decoded[0], decoded[1], decoded[2], decoded[3]];
            match element.usage_index {
                0 => vertex.color = color,
                1 => vertex.color1 = Some(color),
                _ => {}
            }
        }
        _ => {}
    }
    Ok(())
}

fn default_model_vertex() -> ModelVertex {
    ModelVertex {
        position: [0.0; 3],
        blend_weights: None,
        blend_indices: None,
        normal: [0.0; 3],
        uv0: [0.0; 2],
        uv1: [0.0; 2],
        uv2: [0.0; 2],
        uv3: [0.0; 2],
        texcoord2: None,
        texcoord5: None,
        bitangent: [0.0; 4],
        normal1: None,
        bitangent1: None,
        color: [1.0; 4],
        color1: None,
        flow0: None,
        flow1: None,
    }
}

fn apply_texcoord(vertex: &mut ModelVertex, usage_index: u8, uv: [f32; 4]) {
    match usage_index {
        0 => {
            vertex.uv0 = [uv[0], uv[1]];
            vertex.uv1 = [uv[2], uv[3]];
        }
        1 => {
            vertex.uv2 = [uv[0], uv[1]];
            vertex.uv3 = [uv[2], uv[3]];
        }
        2 => vertex.texcoord2 = Some([uv[0], uv[1]]),
        5 => vertex.texcoord5 = Some(uv),
        _ => {}
    }
}

fn normalized_or_fallback(normal: [f32; 3]) -> [f32; 3] {
    let length = (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]).sqrt();
    if length.is_finite() && length > 0.0001 {
        [normal[0] / length, normal[1] / length, normal[2] / length]
    } else {
        [0.0, 1.0, 0.0]
    }
}

fn sanitized_bitangent(bitangent: [f32; 4]) -> [f32; 4] {
    let length =
        (bitangent[0] * bitangent[0] + bitangent[1] * bitangent[1] + bitangent[2] * bitangent[2])
            .sqrt();
    let xyz = if length.is_finite()
        && length > 0.0001
        && bitangent[..3].iter().all(|value| value.is_finite())
    {
        [
            bitangent[0] / length,
            bitangent[1] / length,
            bitangent[2] / length,
        ]
    } else {
        [1.0, 0.0, 0.0]
    };
    let sign = if bitangent[3].is_nan() || bitangent[3] > 0.0 {
        1.0
    } else {
        -1.0
    };
    [xyz[0], xyz[1], xyz[2], sign]
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const MODEL_FILE_HEADER_SIZE: usize = 68;
    const VERTEX_DECLARATION_SIZE: usize = 17 * 8;
    const VERTEX_STREAM_END: u8 = 0xff;

    #[derive(Clone, Copy)]
    struct VertexElement {
        stream: u8,
        offset: u8,
        vertex_type: u8,
        usage: u8,
        usage_index: u8,
    }

    fn apply_vertex_element(
        vertex: &mut ModelVertex,
        bytes: &[u8],
        offset: usize,
        element: VertexElement,
    ) -> anyhow::Result<()> {
        let elem = Element {
            stream: element.stream,
            offset: element.offset,
            kind: element.vertex_type,
            usage: element.usage,
            usage_index: element.usage_index,
        };
        let decoded = elem
            .decode(&bytes[offset..])
            .map_err(|err| anyhow::anyhow!("{err}"))?;
        super::apply_vertex_element(vertex, elem, decoded)
    }

    fn read_tangent(bytes: &[u8], offset: usize) -> anyhow::Result<[f32; 4]> {
        let mut vertex = default_model_vertex();
        apply_vertex_element(
            &mut vertex,
            bytes,
            offset,
            VertexElement {
                stream: 0,
                offset: 0,
                vertex_type: 8,
                usage: 6,
                usage_index: 0,
            },
        )?;
        Ok(vertex.bitangent)
    }

    #[test]
    fn extracts_extra_lod_meshes_from_raw_mdl() {
        let bytes = fixture_mdl_with_normal_and_glass_mesh();
        let meshes = extract_mdl_geometry("test.mdl", &bytes).expect("geometry");

        assert_eq!(meshes.len(), 2);
        assert_eq!(meshes[0].mesh_index, 0);
        assert_eq!(meshes[0].category, "normal");
        assert_eq!(meshes[0].material_index, 0);
        assert_eq!(meshes[0].vertices.len(), 3);
        assert_eq!(meshes[0].indices, vec![0, 1, 2]);
        assert_eq!(meshes[1].mesh_index, 1);
        assert_eq!(meshes[1].category, "glass");
        assert_eq!(meshes[1].material_index, 1);
        assert_eq!(meshes[1].material_name, "/mt_glass.mtrl");
        assert_eq!(meshes[1].submeshes[0].index_offset, 0);
        assert_eq!(meshes[1].submeshes[0].info.attribute_index_mask, 1);
        assert_eq!(meshes[1].submeshes[0].info.attribute_names, vec!["atr_bv_a"]);
        assert_eq!(meshes[1].indices, vec![0, 1, 2]);
    }

    #[test]
    fn submesh_indices_without_an_attribute_table_do_not_require_visibility_bits() {
        let bytes = fixture_mdl(false);
        let meshes = extract_mdl_geometry("furniture.mdl", &bytes).expect("geometry");
        let info = &meshes[1].submeshes[0].info;
        assert_eq!(info.attribute_index_mask, 0);
        assert_eq!(info.attribute_index_mask_hex, "0x00000000");
        assert!(info.attribute_names.is_empty());
    }

    #[test]
    fn sanitized_bitangent_normalizes_xyz_and_sign() {
        let bitangent = sanitized_bitangent([0.0, 3.0, 4.0, 0.0]);

        assert_eq!(bitangent, [0.0, 0.6, 0.8, -1.0]);
    }

    #[test]
    fn sanitized_bitangent_falls_back_for_invalid_xyz() {
        let bitangent = sanitized_bitangent([0.0, 0.0, 0.0, f32::NAN]);

        assert_eq!(bitangent, [1.0, 0.0, 0.0, 1.0]);
    }

    #[test]
    fn tangent_sign_uses_decoded_positive_w() {
        assert_eq!(read_tangent(&[128, 255, 128, 128], 0).unwrap()[3], 1.0);
        assert_eq!(read_tangent(&[128, 255, 128, 127], 0).unwrap()[3], -1.0);
    }

    #[test]
    fn blend_weights_and_indices_are_preserved() {
        let mut vertex = default_model_vertex();
        apply_vertex_element(
            &mut vertex,
            &[255, 128, 64, 0],
            0,
            VertexElement {
                stream: 0,
                offset: 0,
                vertex_type: 8,
                usage: 1,
                usage_index: 0,
            },
        )
        .expect("blend weights");
        apply_vertex_element(
            &mut vertex,
            &[3, 2, 1, 0],
            0,
            VertexElement {
                stream: 0,
                offset: 0,
                vertex_type: 5,
                usage: 2,
                usage_index: 0,
            },
        )
        .expect("blend indices");

        assert_eq!(
            vertex.blend_weights,
            Some(ModelBlendWeights {
                count: 4,
                values: [1.0, 128.0 / 255.0, 64.0 / 255.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            })
        );
        assert_eq!(
            vertex.blend_indices,
            Some(ModelBlendIndices {
                count: 4,
                values: [3, 2, 1, 0, 0, 0, 0, 0],
            })
        );
    }

    #[test]
    fn eight_slot_blend_weights_and_indices_are_preserved() {
        let mut vertex = default_model_vertex();
        apply_vertex_element(
            &mut vertex,
            &[255, 224, 192, 160, 128, 96, 64, 32],
            0,
            VertexElement {
                stream: 0,
                offset: 0,
                vertex_type: 17,
                usage: 1,
                usage_index: 0,
            },
        )
        .expect("eight-slot blend weights");
        apply_vertex_element(
            &mut vertex,
            &[10, 11, 12, 13, 14, 15, 16, 17],
            0,
            VertexElement {
                stream: 0,
                offset: 0,
                vertex_type: 17,
                usage: 2,
                usage_index: 0,
            },
        )
        .expect("eight-slot blend indices");

        assert_eq!(
            vertex.blend_weights,
            Some(ModelBlendWeights {
                count: 8,
                values: [
                    1.0,
                    224.0 / 255.0,
                    192.0 / 255.0,
                    160.0 / 255.0,
                    128.0 / 255.0,
                    96.0 / 255.0,
                    64.0 / 255.0,
                    32.0 / 255.0,
                ],
            })
        );
        assert_eq!(
            vertex.blend_indices,
            Some(ModelBlendIndices {
                count: 8,
                values: [10, 11, 12, 13, 14, 15, 16, 17],
            })
        );
    }

    #[test]
    fn extra_texcoord_usage_does_not_overwrite_primary_uvs() {
        let mut vertex = default_model_vertex();
        let primary = f32_bytes(&[0.1, 0.2, 0.3, 0.4]);
        apply_vertex_element(
            &mut vertex,
            &primary,
            0,
            VertexElement {
                stream: 0,
                offset: 0,
                vertex_type: 3,
                usage: 4,
                usage_index: 0,
            },
        )
        .expect("primary uv");

        let extra = f32_bytes(&[0.9, 0.8, 0.7, 0.6]);
        apply_vertex_element(
            &mut vertex,
            &extra,
            0,
            VertexElement {
                stream: 0,
                offset: 0,
                vertex_type: 3,
                usage: 4,
                usage_index: 1,
            },
        )
        .expect("extra uv");

        for (usage_index, vertex_type, bytes) in [
            (2, 13, [0x94, 0x38, 0x7e, 0xc2]), // First #40675 river vertex.
            (5, 8, [0, 64, 128, 255]),
        ] {
            apply_vertex_element(
                &mut vertex,
                &bytes,
                0,
                VertexElement {
                    stream: 0,
                    offset: 0,
                    vertex_type,
                    usage: 4,
                    usage_index,
                },
            )
            .unwrap();
        }
        assert_eq!(vertex.texcoord2, Some([0.572265625, -3.24609375]));
        assert_eq!(vertex.texcoord5, Some([0., 64. / 255., 128. / 255., 1.]));

        assert_eq!(vertex.uv0, [0.1, 0.2]);
        assert_eq!(vertex.uv1, [0.3, 0.4]);
        assert_eq!(vertex.uv2, [0.9, 0.8]);
        assert_eq!(vertex.uv3, [0.7, 0.6]);
    }

    #[test]
    fn explicit_black_vertex_color_is_preserved() {
        let mut vertex = default_model_vertex();
        apply_vertex_element(
            &mut vertex,
            &[0, 0, 0, 255],
            0,
            VertexElement {
                stream: 0,
                offset: 0,
                vertex_type: 8,
                usage: 7,
                usage_index: 0,
            },
        )
        .expect("vertex color");

        assert_eq!(vertex.color, [0.0, 0.0, 0.0, 1.0]);
    }

    #[test]
    fn secondary_vertex_color_is_preserved() {
        let mut vertex = default_model_vertex();
        apply_vertex_element(
            &mut vertex,
            &[255, 128, 0, 64],
            0,
            VertexElement {
                stream: 0,
                offset: 0,
                vertex_type: 8,
                usage: 7,
                usage_index: 1,
            },
        )
        .expect("secondary vertex color");

        assert_eq!(vertex.color, [1.0, 1.0, 1.0, 1.0]);
        assert_eq!(vertex.color1, Some([1.0, 128.0 / 255.0, 0.0, 64.0 / 255.0]));
    }

    #[test]
    fn flow_vertex_attributes_are_preserved() {
        let mut vertex = default_model_vertex();
        apply_vertex_element(
            &mut vertex,
            &[0, 128, 255, 64],
            0,
            VertexElement {
                stream: 0,
                offset: 0,
                vertex_type: 8,
                usage: 5,
                usage_index: 0,
            },
        )
        .expect("primary flow");
        apply_vertex_element(
            &mut vertex,
            &[255, 0, 128, 32],
            0,
            VertexElement {
                stream: 0,
                offset: 0,
                vertex_type: 8,
                usage: 5,
                usage_index: 1,
            },
        )
        .expect("secondary flow");

        assert_eq!(vertex.flow0, Some([0.0, 128.0 / 255.0, 1.0, 64.0 / 255.0]));
        assert_eq!(vertex.flow1, Some([1.0, 0.0, 128.0 / 255.0, 32.0 / 255.0]));
    }

    #[test]
    fn secondary_normal_and_bitangent_are_preserved() {
        let mut vertex = default_model_vertex();
        apply_vertex_element(
            &mut vertex,
            &f32_bytes(&[0.0, 3.0, 4.0]),
            0,
            VertexElement {
                stream: 0,
                offset: 0,
                vertex_type: 2,
                usage: 3,
                usage_index: 1,
            },
        )
        .expect("secondary normal");
        apply_vertex_element(
            &mut vertex,
            &[128, 255, 128, 127],
            0,
            VertexElement {
                stream: 0,
                offset: 0,
                vertex_type: 8,
                usage: 6,
                usage_index: 1,
            },
        )
        .expect("secondary bitangent");

        assert_eq!(vertex.normal, [0.0, 0.0, 0.0]);
        assert_eq!(vertex.normal1, Some([0.0, 3.0, 4.0]));
        assert_eq!(vertex.bitangent, [0.0, 0.0, 0.0, 0.0]);
        assert_eq!(
            vertex.bitangent1,
            Some([
                128.0 * 2.0 / 255.0 - 1.0,
                1.0,
                128.0 * 2.0 / 255.0 - 1.0,
                -1.0,
            ])
        );
    }

    #[test]
    fn missing_vertex_color_defaults_to_white() {
        assert_eq!(default_model_vertex().color, [1.0, 1.0, 1.0, 1.0]);
        assert_eq!(default_model_vertex().blend_weights, None);
        assert_eq!(default_model_vertex().blend_indices, None);
        assert_eq!(default_model_vertex().normal1, None);
        assert_eq!(default_model_vertex().bitangent1, None);
        assert_eq!(default_model_vertex().color1, None);
        assert_eq!(default_model_vertex().flow0, None);
        assert_eq!(default_model_vertex().flow1, None);
    }

    pub(crate) fn fixture_mdl_with_normal_and_glass_mesh() -> Vec<u8> {
        fixture_mdl(true)
    }

    fn fixture_mdl(has_attribute_table: bool) -> Vec<u8> {
        const MODEL_HEADER_SIZE: usize = 56;
        const LOD_SIZE: usize = 60;
        const EXTRA_LOD_SIZE: usize = 40;
        const MESH_SIZE: usize = 36;
        const SUBMESH_SIZE: usize = 16;
        const STRIDE: usize = 40;

        let mut bytes = vec![0; MODEL_FILE_HEADER_SIZE];
        write_u32(&mut bytes, 0, 0x0100_0006);
        write_u32(&mut bytes, 4, (2 * VERTEX_DECLARATION_SIZE) as u32);
        write_u16(&mut bytes, 12, 2);
        write_u16(&mut bytes, 14, 2);
        write_u8(&mut bytes, 64, 1);

        for _ in 0..2 {
            let declaration = bytes.len();
            bytes.extend_from_slice(&[0; VERTEX_DECLARATION_SIZE]);
            write_vertex_element(&mut bytes, declaration, 0, 0, 2, 0, 0);
            write_vertex_element(&mut bytes, declaration, 1, 12, 2, 3, 0);
            write_vertex_element(&mut bytes, declaration, 2, 24, 1, 4, 0);
            write_vertex_element(&mut bytes, declaration, 3, 32, 8, 6, 0);
            write_vertex_element(&mut bytes, declaration, 4, 36, 8, 7, 0);
            write_u8(&mut bytes, declaration + 5 * 8, VERTEX_STREAM_END);
        }

        let runtime_start = bytes.len();
        let string_table = b"atr_bv_a\0/mt_normal.mtrl\0/mt_glass.mtrl\0";
        let string_header = bytes.len();
        bytes.extend_from_slice(&[0; 8]);
        write_u16(&mut bytes, string_header, 3);
        write_u32(&mut bytes, string_header + 4, string_table.len() as u32);
        bytes.extend_from_slice(string_table);

        let model_header = bytes.len();
        bytes.extend_from_slice(&[0; MODEL_HEADER_SIZE]);
        write_f32(&mut bytes, model_header, 1.0);
        write_u16(&mut bytes, model_header + 0x04, 2);
        write_u16(&mut bytes, model_header + 0x06, u16::from(has_attribute_table));
        write_u16(&mut bytes, model_header + 0x08, 2);
        write_u16(&mut bytes, model_header + 0x0a, 2);
        write_u8(&mut bytes, model_header + 0x16, 1);
        write_u8(&mut bytes, model_header + 0x1b, 0x10);

        let lod0 = bytes.len();
        bytes.extend_from_slice(&[0; LOD_SIZE * 3]);
        write_u16(&mut bytes, lod0, 0);
        write_u16(&mut bytes, lod0 + 2, 1);

        let extra_lod0 = bytes.len();
        bytes.extend_from_slice(&[0; EXTRA_LOD_SIZE * 3]);
        write_u16(&mut bytes, extra_lod0 + 4, 1);
        write_u16(&mut bytes, extra_lod0 + 6, 1);

        for mesh_index in 0..2 {
            let mesh = bytes.len();
            bytes.extend_from_slice(&[0; MESH_SIZE]);
            write_u16(&mut bytes, mesh, 3);
            write_u32(&mut bytes, mesh + 4, 3);
            write_u16(&mut bytes, mesh + 8, mesh_index as u16);
            write_u16(&mut bytes, mesh + 10, mesh_index as u16);
            write_u16(&mut bytes, mesh + 12, 1);
            write_u32(&mut bytes, mesh + 16, (mesh_index * 3) as u32);
            write_u32(&mut bytes, mesh + 20, (mesh_index * 3 * STRIDE) as u32);
            write_u8(&mut bytes, mesh + 32, STRIDE as u8);
            write_u8(&mut bytes, mesh + 35, 1);
        }

        if has_attribute_table {
            bytes.extend_from_slice(&0_u32.to_le_bytes());
        }

        for submesh_index in 0..2 {
            let submesh = bytes.len();
            bytes.extend_from_slice(&[0; SUBMESH_SIZE]);
            write_u32(&mut bytes, submesh, (submesh_index * 3) as u32);
            write_u32(&mut bytes, submesh + 4, 3);
            write_u32(&mut bytes, submesh + 8, 1);
        }

        let material_a_offset = b"atr_bv_a\0".len() as u32;
        let material_b_offset = b"atr_bv_a\0/mt_normal.mtrl\0".len() as u32;
        bytes.extend_from_slice(&material_a_offset.to_le_bytes());
        bytes.extend_from_slice(&material_b_offset.to_le_bytes());
        // Submesh bone map length (0) + runtime padding byte (0) + 4 bounding boxes (4 * 32 bytes)
        bytes.extend_from_slice(&0_u32.to_le_bytes());
        bytes.push(0);
        bytes.extend_from_slice(&[0; 4 * 32]);
        let runtime_size = (bytes.len() - runtime_start) as u32;
        write_u32(&mut bytes, 8, runtime_size);

        let vertex_buffer_offset = bytes.len();
        write_u32(&mut bytes, 16, vertex_buffer_offset as u32);
        for mesh_index in 0..2 {
            for vertex_index in 0..3 {
                write_vertex(&mut bytes, mesh_index as f32, vertex_index as f32);
            }
        }
        let vertex_buffer_size = (bytes.len() - vertex_buffer_offset) as u32;
        write_u32(&mut bytes, 40, vertex_buffer_size);

        let index_buffer_offset = bytes.len();
        write_u32(&mut bytes, 28, index_buffer_offset as u32);
        for index in [0_u16, 1, 2, 0, 1, 2] {
            bytes.extend_from_slice(&index.to_le_bytes());
        }
        let index_buffer_size = (bytes.len() - index_buffer_offset) as u32;
        write_u32(&mut bytes, 52, index_buffer_size);

        write_u32(&mut bytes, lod0 + 44, vertex_buffer_size);
        write_u32(&mut bytes, lod0 + 48, index_buffer_size);
        write_u32(&mut bytes, lod0 + 52, vertex_buffer_offset as u32);
        write_u32(&mut bytes, lod0 + 56, index_buffer_offset as u32);

        bytes
    }

    fn write_vertex(bytes: &mut Vec<u8>, mesh: f32, vertex: f32) {
        bytes.extend_from_slice(
            &[mesh, vertex, 0.0]
                .into_iter()
                .flat_map(f32::to_le_bytes)
                .collect::<Vec<_>>(),
        );
        bytes.extend_from_slice(
            &[0.0_f32, 0.0, 1.0]
                .into_iter()
                .flat_map(f32::to_le_bytes)
                .collect::<Vec<_>>(),
        );
        bytes.extend_from_slice(
            &[0.0_f32, 0.0]
                .into_iter()
                .flat_map(f32::to_le_bytes)
                .collect::<Vec<_>>(),
        );
        bytes.extend_from_slice(&[255, 128, 128, 255]);
        bytes.extend_from_slice(&[255, 255, 255, 255]);
    }

    fn f32_bytes(values: &[f32]) -> Vec<u8> {
        values
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect()
    }

    fn write_vertex_element(
        bytes: &mut [u8],
        declaration: usize,
        index: usize,
        element_offset: u8,
        vertex_type: u8,
        usage: u8,
        usage_index: u8,
    ) {
        let write_offset = declaration + index * 8;
        bytes[write_offset] = 0;
        bytes[write_offset + 1] = element_offset;
        bytes[write_offset + 2] = vertex_type;
        bytes[write_offset + 3] = usage;
        bytes[write_offset + 4] = usage_index;
    }

    fn write_u8(bytes: &mut [u8], offset: usize, value: u8) {
        bytes[offset] = value;
    }

    fn write_u16(bytes: &mut [u8], offset: usize, value: u16) {
        bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
    }

    fn write_u32(bytes: &mut Vec<u8>, offset: usize, value: u32) {
        if offset == bytes.len() {
            bytes.extend_from_slice(&value.to_le_bytes());
        } else {
            bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        }
    }

    fn write_f32(bytes: &mut [u8], offset: usize, value: f32) {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
}
