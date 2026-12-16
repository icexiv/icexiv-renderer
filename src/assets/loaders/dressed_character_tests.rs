use crate::assets::chara_assemble::CharacterCustomize;
use crate::assets::equipment_params::{EQUIPMENT_PARAMETER_PATH, EquipmentParameterEntry, EquipmentParameterTable};
use crate::assets::model::{ColorTableRowColors, LoadedModel, ModelBounds, ModelColorDyeTable, ModelLegacyColorDyeTableRow, ModelMesh, ModelShapeInfo, ModelShapeTarget, ModelShapeVertexDelta, ModelSubmeshInfo, ModelTextureTexelLayout, PackedModelId, ModelMaterial, ModelTexture, ModelTextureKind};
use std::collections::{HashMap, HashSet};
use super::chara::{CharacterAssemblyLoadRequest, DressedEquipmentPiece, load_character_assembly_from_resource};
use super::mesh::meshes_from_mdl_bytes;
use super::outfit::{DressedCharacterData, DressedCharacterLoadRequest, DressedPieceLoad, EquipmentMaterialRange, apply_dressed_visibility, load_dressed_character_scene_from_resource, load_dressed_character_with_skeleton_from_resource, plan_dressed_concealment};
use super::texture::fallback_model_material;
use super::staining::{StainingTemplates, apply_model_stains};
use super::staining::apply_dressed_piece_stains;



fn mesh(path: &str, material_name: &str, mask: u32, names: &[&str]) -> ModelMesh {
    ModelMesh {
        lod: Default::default(),
        path: path.to_string(),
        part_index: 0,
        mesh_category: None,
        submesh: Some(ModelSubmeshInfo {
            index: 0,
            table_index: 0,
            imc_attribute_mask: None,
            attribute_index_mask: mask,
            attribute_index_mask_hex: format!("0x{mask:08X}"),
            attribute_names: names.iter().map(|name| name.to_string()).collect(),
            bone_start_index: 0,
            bone_count: 0,
        }),
        shape_influences: Vec::new(),
        shape_targets: Vec::new(),
        material_index: 0,
        material_slot: 0,
        material_name: material_name.to_string(),
        color: [0.0; 3],
        bone_table: None,
        vertices: Vec::new(),
        indices: Vec::new(),
    }
}

fn piece(
    category: u32,
    mesh_start: usize,
    mesh_end: usize,
    imc_mask: Option<u16>,
    eqp_raw: u64,
) -> DressedPieceLoad {
    DressedPieceLoad {
        item_id: category,
        equip_slot_category: category,
        is_accessory: category >= 9,
        mesh_start,
        mesh_end,
        material_start: 0,
        material_end: 0,
        imc_mask,
        eqp: Some(EquipmentParameterEntry { raw: eqp_raw }),
    }
}

fn kept_paths(meshes: &[ModelMesh]) -> Vec<&str> {
    meshes.iter().map(|mesh| mesh.path.as_str()).collect()
}

/// 指定 race 的捏脸夹具（race byte：1 中原、2 精灵、3 拉拉、4 猫魅、
/// 5 鲁加、6 敖龙、7 硌狮、8 维埃拉）。
fn customize(race: u8) -> CharacterCustomize {
    CharacterCustomize {
        race,
        ..Default::default()
    }
}

const TOP_CLOTH: &str = "chara/equipment/e0001/model/c1301e0001_top.mdl#part-0-submesh-0";
const TOP_SKIN: &str = "chara/equipment/e0001/model/c1301e0001_top.mdl#part-0-submesh-1";
const DWN_CLOTH: &str = "chara/equipment/e0001/model/c1301e0001_dwn.mdl#part-0-submesh-0";
const DWN_SKIN: &str = "chara/equipment/e0001/model/c1301e0001_dwn.mdl#part-0-submesh-1";
const BARE_GLV: &str = "chara/equipment/e0000/model/c1301e0000_glv.mdl#part-0-submesh-0";
const BARE_SHO: &str = "chara/equipment/e0000/model/c1301e0000_sho.mdl#part-0-submesh-0";
const SMALL_SHO: &str = "chara/equipment/e0001/model/c1301e0001_sho.mdl#part-0-submesh-0";
const HAIR: &str = "chara/human/c1301/obj/hair/h0001/model/c1301h0001_hir.mdl#part-0-submesh-0";
const FACE: &str = "chara/human/c1301/obj/face/f0001/model/c1301f0001_fac.mdl#part-0-submesh-0";
const TAIL: &str = "chara/human/c1301/obj/tail/t0001/model/c1301t0001_til.mdl";
const ZEAR: &str = "chara/human/c1801/obj/zear/z0001/model/c1801z0001_zer.mdl";
const EAR_GEAR: &str = "chara/accessory/a0043/model/c1301a0043_ear.mdl";
const GEAR_TOP: &str = "chara/equipment/e0908/model/c1301e0908_top.mdl#part-0-submesh-0";
const SKIN_MAT: &str = "mt_c1301b0001_a.mtrl";
const CLOTH_MAT: &str = "mt_c1301e0001_top_a.mtrl";

#[test]
fn visibility_replaces_default_top_and_keeps_empty_slot() {
    use EquipmentParameterEntry as E;
    let mut meshes = vec![
        mesh(TOP_CLOTH, CLOTH_MAT, 0x1, &["atr_nek"]),
        mesh(TOP_SKIN, SKIN_MAT, 0x1, &["atr_ude"]),
        mesh(TOP_SKIN, SKIN_MAT, 0x1, &["atr_nek"]),
        mesh(GEAR_TOP, "mt_c1301e0908_top_a.mtrl", 0, &[]),
    ];
    let eqp = (1 << E::BODY_HIDE_SHORT_GLOVES) | (1 << E::BODY_HIDE_GORGET);
    let pieces = [piece(4, 3, 4, None, eqp)];
    let hidden = apply_dressed_visibility(&mut meshes, 3, &pieces, &customize(6));
    assert_eq!(kept_paths(&meshes), [GEAR_TOP]);
    assert_eq!(
        hidden,
        ["top:body"]
    );

    // 无 top 装备：小衣布料与皮肤全部保留。
    let mut meshes = vec![
        mesh(TOP_CLOTH, CLOTH_MAT, 0x1, &["atr_nek"]),
        mesh(TOP_SKIN, SKIN_MAT, 0x1, &["atr_ude"]),
    ];
    let hidden = apply_dressed_visibility(&mut meshes, 2, &[], &customize(6));
    assert!(hidden.is_empty());
    assert_eq!(meshes.len(), 2);
}

#[test]
fn visibility_removes_bare_limbs_for_glv_and_sho() {
    let mut meshes = vec![
        mesh(BARE_GLV, SKIN_MAT, 0, &[]),
        mesh(SMALL_SHO, "mt_c1301e0001_sho_a.mtrl", 0, &[]),
        mesh(BARE_SHO, SKIN_MAT, 0, &[]),
    ];
    let pieces = [piece(5, 3, 3, None, 0), piece(8, 3, 3, None, 0)];
    let hidden = apply_dressed_visibility(&mut meshes, 3, &pieces, &customize(6));
    assert!(meshes.is_empty());
    assert_eq!(hidden, ["glv:body", "sho:body"]);

    // 仅 glv 装备：只去裸肤手，小衣/裸肤足保留。
    let mut meshes = vec![
        mesh(BARE_GLV, SKIN_MAT, 0, &[]),
        mesh(SMALL_SHO, "mt_c1301e0001_sho_a.mtrl", 0, &[]),
        mesh(BARE_SHO, SKIN_MAT, 0, &[]),
    ];
    let pieces = [piece(5, 3, 3, None, 0)];
    let hidden = apply_dressed_visibility(&mut meshes, 3, &pieces, &customize(6));
    assert_eq!(kept_paths(&meshes), [SMALL_SHO, BARE_SHO]);
    assert_eq!(hidden, ["glv:body"]);
}

#[test]
fn visibility_gear_imc_mask_is_mdl_local_and_name_collision_safe() {
    use EquipmentParameterEntry as E;
    // 身体与装备的 attribute 名冲突（atr_hij 两边都有）：身体侧按 EQP 名
    // 集合丢弃，装备侧按 IMC 变体名映射（bit 0 -> atr_gv_a，bit 1 -> atr_gv_b）裁剪，
    // 非变体属性 atr_hij 不受 IMC 误杀。
    let mut meshes = vec![
        mesh(TOP_SKIN, SKIN_MAT, 0x1, &["atr_hij"]),
        mesh(
            "chara/equipment/e0908/model/c1301e0908_glv.mdl#part-0-submesh-0",
            "mt_c1301e0908_glv_a.mtrl",
            0x3,
            &["atr_hij", "atr_gv_a"],
        ),
        mesh(
            "chara/equipment/e0908/model/c1301e0908_glv.mdl#part-0-submesh-1",
            "mt_c1301e0908_glv_a.mtrl",
            0x5,
            &["atr_hij", "atr_gv_b"],
        ),
    ];
    let pieces = [piece(5, 1, 3, Some(0b001), 1 << E::HAND_HIDE_FOREARM)];
    let hidden = apply_dressed_visibility(&mut meshes, 1, &pieces, &customize(6));
    assert_eq!(
        kept_paths(&meshes),
        ["chara/equipment/e0908/model/c1301e0908_glv.mdl#part-0-submesh-0"]
    );
    assert_eq!(hidden, ["top:skin:atr_hij"]);
}

#[test]
fn visibility_hand_hiding_cross_slot_override() {
    use EquipmentParameterEntry as E;
    // Retained arms on the equipped top follow the glove EQP only when hands are shown:
    // mid glove (HAND_HIDE_FOREARM) hides distal forearm (atr_hij) and keeps proximal upper arm (atr_ude).
    for (top_eqp, keep_hij) in [(1 << E::BODY_SHOW_HAND, false), (0, true)] {
        let mut meshes = vec![
            mesh("gear_top#ude", SKIN_MAT, 1, &["atr_ude"]),
            mesh("gear_top#hij", SKIN_MAT, 1, &["atr_hij"]),
        ];
        let pieces = [
            piece(4, 0, 2, None, top_eqp),
            piece(5, 2, 2, None, 1 << E::HAND_HIDE_FOREARM),
        ];
        apply_dressed_visibility(&mut meshes, 0, &pieces, &customize(6));
        assert_eq!(
            kept_paths(&meshes),
            if keep_hij {
                vec!["gear_top#ude", "gear_top#hij"]
            } else {
                vec!["gear_top#ude"]
            }
        );
    }

    let mut meshes = vec![mesh(GEAR_TOP, SKIN_MAT, 1, &["atr_nek"])];
    let pieces = [
        piece(3, 0, 0, None, 1 << E::HEAD_HIDE_NECK),
        piece(4, 0, 1, None, 1 << E::BODY_SHOW_HEAD),
    ];
    let hidden = apply_dressed_visibility(&mut meshes, 0, &pieces, &customize(6));
    assert_eq!(hidden, ["top-gear:atr_nek"]);
    assert!(meshes.is_empty());
}

#[test]
fn visibility_hair_rules_follow_met_eqp() {
    use EquipmentParameterEntry as E;
    let hair_pair = || {
        vec![
            mesh(HAIR, "mt_c1301h0001_a.mtrl", 0x1, &["atr_top"]),
            mesh(HAIR, "mt_c1301h0001_a.mtrl", 0x1, &["atr_kam"]),
        ]
    };
    // HeadHideScalp：只去 atr_top 子网格。
    let mut meshes = hair_pair();
    let pieces = [piece(3, 2, 2, None, 1 << E::HEAD_HIDE_SCALP)];
    let hidden = apply_dressed_visibility(&mut meshes, 2, &pieces, &customize(6));
    assert_eq!(meshes.len(), 1);
    assert_eq!(hidden, ["hair:atr_top"]);

    // HeadHideHair：全部头发网格。
    let mut meshes = hair_pair();
    let pieces = [piece(3, 2, 2, None, 1 << E::HEAD_HIDE_HAIR)];
    let hidden = apply_dressed_visibility(&mut meshes, 2, &pieces, &customize(6));
    assert!(meshes.is_empty());
    assert_eq!(hidden, ["hair:all"]);

    // HeadShowHairOverride 覆盖 HeadHideHair。
    let mut meshes = hair_pair();
    let pieces = [piece(
        3,
        2,
        2,
        None,
        (1 << E::HEAD_HIDE_HAIR) | (1 << E::HEAD_SHOW_HAIR_OVERRIDE),
    )];
    let hidden = apply_dressed_visibility(&mut meshes, 2, &pieces, &customize(6));
    assert_eq!(meshes.len(), 2);
    assert!(hidden.is_empty());

    // e0395 的 EQP byte5 mode 1：隐藏 atr_kam，并在剩余头发上启用 shp_hib。
    let mut plain = mesh(HAIR, "mt_c1301h0001_a.mtrl", 0, &[]);
    plain.vertices.push(crate::assets::ModelVertex {
        position: [0., 0., 0.],
        normal: [0., 1., 0.],
        blend_weights: None,
        blend_indices: None,
        uv0: [0.; 2],
        uv1: [0.; 2],
        uv2: [0.; 2],
        uv3: [0.; 2],
        texcoord2: None,
        texcoord5: None,
        bitangent: [0.; 4],
        normal1: None,
        bitangent1: None,
        color: [0.; 4],
        color1: None,
        flow0: None,
        flow1: None,
    });
    plain.shape_targets.push(ModelShapeTarget {
        shape: ModelShapeInfo {
            index: 0,
            name: Some("shp_hib".to_string()),
            shape_index_mask: 1,
            shape_index_mask_hex: "0x00000001".to_string(),
            shape_mesh_index: 0,
            shape_value_count: 1,
        },
        vertex_deltas: vec![ModelShapeVertexDelta {
            vertex_index: 0,
            position: [0., 1., 0.],
            normal: [0., 0., 0.],
        }],
    });
    let mut meshes = vec![mesh(HAIR, "mt_c1301h0001_a.mtrl", 0x1, &["atr_kam"]), plain];
    let pieces = [piece(3, 2, 2, None, 0x0b70_2308_7860_270d)];
    let hidden = apply_dressed_visibility(&mut meshes, 2, &pieces, &customize(6));
    assert_eq!(meshes.len(), 1);
    assert_eq!(meshes[0].vertices[0].position, [0., 1., 0.]);
    assert_eq!(hidden, ["hair:atr_kam", "hair:shape:shp_hib"]);

    // HeadHideNeck → top 皮肤 atr_nek。
    let mut meshes = vec![mesh(TOP_SKIN, SKIN_MAT, 0x1, &["atr_nek"])];
    let pieces = [piece(3, 1, 1, None, 1 << E::HEAD_HIDE_NECK)];
    let hidden = apply_dressed_visibility(&mut meshes, 1, &pieces, &customize(6));
    assert!(meshes.is_empty());
    assert_eq!(hidden, ["top:skin:atr_nek"]);
}

#[test]
fn visibility_dwn_leg_hiding_and_pants_tuck() {
    use EquipmentParameterEntry as E;
    let gear_dwn_leg = "chara/equipment/e0908/model/c1301e0908_dwn.mdl#part-0-submesh-0";
    let gear_dwn_hip = "chara/equipment/e0908/model/c1301e0908_dwn.mdl#part-0-submesh-1";
    let mut meshes = vec![
        mesh(DWN_CLOTH, "mt_c1301e0001_dwn_a.mtrl", 0x1, &["atr_hiz"]),
        mesh(DWN_SKIN, SKIN_MAT, 0x1, &["atr_hiz"]),
        mesh(DWN_SKIN, SKIN_MAT, 0x1, &["atr_sne"]),
        mesh(gear_dwn_leg, "mt_c1301e0908_dwn_a.mtrl", 0x1, &["atr_leg"]),
        mesh(gear_dwn_hip, "mt_c1301e0908_dwn_a.mtrl", 0x1, &["atr_hip"]),
    ];
    let pieces = [
        piece(
            7,
            3,
            5,
            None,
            (1 << E::LEG_SHOW_FOOT) | (1 << E::LEG_HIDE_KNEE_PADS),
        ),
        piece(8, 5, 5, None, 1 << E::FOOT_HIDE_CALF),
    ];
    let hidden = apply_dressed_visibility(&mut meshes, 3, &pieces, &customize(6));
    assert_eq!(kept_paths(&meshes), [gear_dwn_hip]);
    assert_eq!(
        hidden,
        [
            "dwn:body",
            "dwn-gear:atr_leg"
        ]
    );

    // Ankle-only boot (FOOT_HIDE_ANKLE=1, FOOT_HIDE_CALF=0, e.g. e0004): must NOT hide atr_sne shin!
    let gear_dwn_sne = "chara/equipment/e0007/model/c0201e0007_dwn.mdl#part-0-submesh-1";
    let gear_dwn_hiz = "chara/equipment/e0007/model/c0201e0007_dwn.mdl#part-0-submesh-2";
    let mut ankle_meshes = vec![
        mesh(gear_dwn_sne, "mt_c0201e0007_dwn_a.mtrl", 0x1, &["atr_sne"]),
        mesh(gear_dwn_hiz, "mt_c0201e0007_dwn_a.mtrl", 0x2, &["atr_hiz"]),
    ];
    let ankle_pieces = [
        piece(7, 0, 2, None, 1 << E::LEG_SHOW_FOOT),
        piece(
            8,
            2,
            2,
            None,
            (1 << E::FOOT_HIDE_ANKLE) | (1 << E::FOOT_HIDE_KNEE),
        ),
    ];
    let ankle_hidden = apply_dressed_visibility(&mut ankle_meshes, 0, &ankle_pieces, &customize(2));
    assert_eq!(kept_paths(&ankle_meshes), [gear_dwn_sne, gear_dwn_hiz]);
    assert_eq!(ankle_hidden, ["dwn-gear:atr_leg"]);

    // BodyShowLeg 关闭：整个默认下装（布料+皮肤）直接整体隐藏（无需 LEG_HIDE_KNEE_PADS）。
    let mut meshes = vec![
        mesh(DWN_CLOTH, "mt_c1301e0001_dwn_a.mtrl", 0, &[]),
        mesh(DWN_SKIN, SKIN_MAT, 0x1, &["atr_hiz"]),
    ];
    let pieces = [piece(4, 2, 2, None, 0)];
    let hidden = apply_dressed_visibility(&mut meshes, 2, &pieces, &customize(6));
    assert!(meshes.is_empty());
    assert_eq!(hidden, ["dwn:body"]);

    // 对照：BodyShowLeg 开启时默认下装保留，且 top 条目的 LEG 位不生效。
    let mut meshes = vec![mesh(DWN_SKIN, SKIN_MAT, 0x1, &["atr_hiz"])];
    let pieces = [
        piece(
            4,
            1,
            1,
            None,
            (1 << E::BODY_SHOW_LEG) | (1 << E::LEG_HIDE_KNEE_PADS),
        ),
    ];
    let hidden = apply_dressed_visibility(&mut meshes, 1, &pieces, &customize(6));
    assert_eq!(meshes.len(), 1);
    assert!(hidden.is_empty());
}

#[test]
fn visibility_onesie_eqp_hides_default_body_and_equipped_slots() {
    use EquipmentParameterEntry as E;
    let gear_met = "chara/equipment/e9062/model/c0604e9062_met.mdl";
    let gear_top = "chara/equipment/e9059/model/c0604e9059_top.mdl";
    let gear_glv = "chara/equipment/e0009/model/c0101e0009_glv.mdl";
    let gear_dwn = "chara/equipment/e0007/model/c0101e0007_dwn.mdl";
    let gear_sho = "chara/equipment/e0004/model/c0101e0004_sho.mdl";

    // Full bodysuit (e9059-like): BODY_SHOW_HEAD=1, BODY_SHOW_LEG=0, BODY_SHOW_HAND=0, LEG_SHOW_FOOT=0.
    // Must hide default body dwn/glv/sho AND equipped glv/dwn/sho while keeping met + top + face.
    let mut meshes = vec![
        mesh(FACE, "mt_c0604f0201_fac_a.mtrl", 0, &[]),
        mesh(TOP_CLOTH, CLOTH_MAT, 0, &[]),
        mesh(TOP_SKIN, SKIN_MAT, 0, &[]),
        mesh(DWN_CLOTH, "mt_c0101e0001_dwn_a.mtrl", 0, &[]),
        mesh(DWN_SKIN, SKIN_MAT, 0, &[]),
        mesh(BARE_GLV, SKIN_MAT, 0, &[]),
        mesh(SMALL_SHO, "mt_c0101e0001_sho_a.mtrl", 0, &[]),
        mesh(BARE_SHO, SKIN_MAT, 0, &[]),
        mesh(gear_met, "mt_c0604e9062_met_a.mtrl", 0, &[]),
        mesh(gear_top, "mt_c0604e9059_top_a.mtrl", 0, &[]),
        mesh(gear_glv, "mt_c0101e0009_glv_a.mtrl", 0, &[]),
        mesh(gear_dwn, "mt_c0101e0007_dwn_a.mtrl", 0x1, &["atr_leg"]),
        mesh(gear_sho, "mt_c0101e0004_sho_a.mtrl", 0, &[]),
    ];
    let pieces = [
        piece(3, 8, 9, None, 1 << E::HEAD_SHOW_EAR_HUMAN),
        piece(4, 9, 10, None, 1 << E::BODY_SHOW_HEAD),
        piece(5, 10, 11, None, 0),
        piece(7, 11, 12, None, 1 << E::LEG_SHOW_FOOT),
        piece(8, 12, 13, None, 0),
    ];
    let hidden = apply_dressed_visibility(&mut meshes, 8, &pieces, &customize(2));
    assert_eq!(kept_paths(&meshes), [FACE, gear_met, gear_top]);
    assert_eq!(
        hidden,
        [
            "top:body",
            "dwn:body",
            "glv:body",
            "sho:body",
            "glv:gear",
            "dwn:gear",
            "sho:gear",
        ]
    );

    // Full bodysuit with BODY_SHOW_HEAD=0 also hides face and equipped met piece.
    let mut meshes = vec![
        mesh(FACE, "mt_c0604f0201_fac_a.mtrl", 0, &[]),
        mesh(gear_met, "mt_c0604e9062_met_a.mtrl", 0, &[]),
        mesh(gear_top, "mt_c0604e9059_top_a.mtrl", 0, &[]),
    ];
    let pieces = [
        piece(3, 1, 2, None, 0),
        piece(4, 2, 3, None, (1 << E::BODY_SHOW_LEG) | (1 << E::BODY_SHOW_HAND)),
    ];
    let hidden = apply_dressed_visibility(&mut meshes, 1, &pieces, &customize(2));
    assert_eq!(kept_paths(&meshes), [gear_top]);
    assert_eq!(hidden, ["face:all", "met:gear"]);

    // Footed leg garment (dwn with LEG_SHOW_FOOT=0): hides default BodySho and equipped sho,
    // without triggering dwn-gear:atr_leg tuck against the hidden shoe.
    let mut meshes = vec![
        mesh(SMALL_SHO, "mt_c0101e0001_sho_a.mtrl", 0, &[]),
        mesh(BARE_SHO, SKIN_MAT, 0, &[]),
        mesh(gear_dwn, "mt_c0101e0007_dwn_a.mtrl", 0x1, &["atr_leg"]),
        mesh(gear_sho, "mt_c0101e0004_sho_a.mtrl", 0, &[]),
    ];
    let pieces = [
        piece(7, 2, 3, None, 0),
        piece(8, 3, 4, None, 1 << E::FOOT_HIDE_CALF),
    ];
    let hidden = apply_dressed_visibility(&mut meshes, 2, &pieces, &customize(2));
    assert_eq!(kept_paths(&meshes), [gear_dwn]);
    assert_eq!(hidden, ["sho:body", "sho:gear"]);
}

#[test]
fn visibility_earring_piece_gated_by_race_group_bit() {
    use EquipmentParameterEntry as E;
    // 耳饰件（slot 9 饰品）：头部条目清角色种族组的耳饰位 → 整件丢弃。
    let meshes = || {
        vec![
            mesh(EAR_GEAR, "mt_c1301a0043_ear_a.mtrl", 0, &[]),
            mesh(EAR_GEAR, "mt_c1301a0043_ear_a.mtrl", 0, &[]),
        ]
    };
    // 中原（耳饰位 46）：met 清 46 → 丢弃。
    let mut m = meshes();
    let pieces = [piece(3, 2, 2, None, 0), piece(9, 0, 2, None, 0)];
    let hidden = apply_dressed_visibility(&mut m, 2, &pieces, &customize(1));
    assert!(m.is_empty());
    assert_eq!(hidden, ["ear:gear"]);

    // 敖龙（耳饰位 49）：met 清 46 但置 49 → 保留（种族组区分）。
    let mut m = meshes();
    let pieces = [
        piece(3, 2, 2, None, 1 << E::HEAD_SHOW_EARRINGS_AURA),
        piece(9, 0, 2, None, 0),
    ];
    let hidden = apply_dressed_visibility(&mut m, 2, &pieces, &customize(6));
    assert_eq!(m.len(), 2);
    assert!(hidden.is_empty());

    // 无 met：耳饰恒显示。
    let mut m = meshes();
    let pieces = [piece(9, 0, 2, None, 0)];
    let hidden = apply_dressed_visibility(&mut m, 2, &pieces, &customize(1));
    assert_eq!(m.len(), 2);
    assert!(hidden.is_empty());

    // BodyShowHead 关闭：耳饰位改读 top 条目（top 清 46 → 中原耳饰隐藏，
    // 即使 met 条目置位；同时 met 散件本身也被整件隐藏）。
    let mut m = meshes();
    let pieces = [
        piece(3, 2, 2, None, 1 << E::HEAD_SHOW_EARRINGS_HYUR_ROE),
        piece(4, 2, 2, None, 1 << E::BODY_SHOW_LEG),
        piece(9, 0, 2, None, 0),
    ];
    let hidden = apply_dressed_visibility(&mut m, 2, &pieces, &customize(1));
    assert!(m.is_empty());
    assert_eq!(hidden, ["met:gear", "ear:gear"]);
}

#[test]
fn visibility_ear_geometry_by_race_mechanism() {
    use EquipmentParameterEntry as E;
    // 人族（中原 race 1，bit 50）：脸部 atr_mim 子网格隐藏。
    let mut meshes = vec![
        mesh(FACE, "mt_c1301f0001_fac_a.mtrl", 0x1, &["atr_mim"]),
        mesh(FACE, "mt_c1301f0001_fac_a.mtrl", 0x1, &["atr_kao"]),
    ];
    let pieces = [piece(3, 2, 2, None, 0)];
    let hidden = apply_dressed_visibility(&mut meshes, 2, &pieces, &customize(1));
    assert_eq!(meshes.len(), 1);
    assert_eq!(hidden, ["face:atr_mim"]);

    // 敖龙（bit 52）：脸部 atr_hrn 子网格隐藏；含 atr_hrn 的组合网格同隐。
    let mut meshes = vec![
        mesh(FACE, "mt_c1301f0001_fac_a.mtrl", 0x1, &["atr_hrn"]),
        mesh(
            FACE,
            "mt_c1301f0001_fac_a.mtrl",
            0x3,
            &["atr_hrn", "atr_fv_c"],
        ),
        mesh(FACE, "mt_c1301f0001_fac_a.mtrl", 0x1, &["atr_kao"]),
    ];
    let pieces = [piece(3, 2, 2, None, 1 << E::HEAD_SHOW_EAR_HUMAN)];
    let hidden = apply_dressed_visibility(&mut meshes, 3, &pieces, &customize(6));
    assert_eq!(meshes.len(), 1);
    assert_eq!(hidden, ["face:atr_hrn"]);

    // 维埃拉（bit 53）：zear 部件整网格隐藏，脸部不动。
    let mut meshes = vec![
        mesh(ZEAR, "mt_c1801z0001_zer_a.mtrl", 0, &[]),
        mesh(FACE, "mt_c1801f0001_fac_a.mtrl", 0, &[]),
    ];
    let pieces = [piece(3, 2, 2, None, 0)];
    let hidden = apply_dressed_visibility(&mut meshes, 2, &pieces, &customize(8));
    assert_eq!(kept_paths(&meshes), [FACE]);
    assert_eq!(hidden, ["zear:all"]);

    // 猫魅（bit 51）：耳朵无 attribute 隔离 → 不隐藏，记诊断。
    let mut meshes = vec![mesh(FACE, "mt_c0801f0001_fac_a.mtrl", 0, &[])];
    let pieces = [piece(3, 1, 1, None, 0)];
    let hidden = apply_dressed_visibility(&mut meshes, 1, &pieces, &customize(4));
    assert_eq!(meshes.len(), 1);
    assert_eq!(hidden, ["face:ear-miqo-unsupported"]);

    // 对应耳位置位 → 全部保留。
    let mut meshes = vec![
        mesh(FACE, "mt_c1301f0001_fac_a.mtrl", 0x1, &["atr_hrn"]),
        mesh(ZEAR, "mt_c1801z0001_zer_a.mtrl", 0, &[]),
    ];
    let pieces = [piece(
        3,
        2,
        2,
        None,
        (1 << E::HEAD_SHOW_EAR_AURA) | (1 << E::HEAD_SHOW_EAR_VIERA),
    )];
    let hidden = apply_dressed_visibility(&mut meshes, 2, &pieces, &customize(6));
    assert_eq!(meshes.len(), 2);
    assert!(hidden.is_empty());
}

#[test]
fn visibility_body_show_head_clear_hides_face_and_drives_head_rules() {
    use EquipmentParameterEntry as E;
    // 全身套装（top 清 BodyShowHead）：脸部网格整体丢弃，头发/颈/耳规则
    // 改读 top 条目（41+42 → 全发、44 → atr_nek）。
    let mut meshes = vec![
        mesh(FACE, "mt_c1301f0001_fac_a.mtrl", 0x1, &["atr_kao"]),
        mesh(HAIR, "mt_c1301h0001_a.mtrl", 0x1, &["atr_top"]),
        mesh(TOP_SKIN, SKIN_MAT, 0x1, &["atr_nek"]),
    ];
    let top_eqp =
        (1 << E::HEAD_HIDE_SCALP) | (1 << E::HEAD_HIDE_HAIR) | (1 << E::HEAD_HIDE_NECK);
    let pieces = [piece(4, 3, 3, None, top_eqp)];
    let hidden = apply_dressed_visibility(&mut meshes, 3, &pieces, &customize(6));
    assert!(meshes.is_empty());
    assert_eq!(hidden, ["face:all", "hair:all", "top:body"]);

    // top 清 BodyShowHead 时 met 散件被整件隐藏，且 met 条目的头发位不再生效
    // （全发仍按 top 条目的 41+42 隐藏——top 条目 41/42 未置位时头发保留）。
    let mut meshes = vec![mesh(HAIR, "mt_c1301h0001_a.mtrl", 0x1, &["atr_top"])];
    let pieces = [
        piece(4, 1, 1, None, 0), // BodyShowHead 清、头发位全清
        piece(3, 1, 1, None, 1 << E::HEAD_HIDE_HAIR),
    ];
    let hidden = apply_dressed_visibility(&mut meshes, 1, &pieces, &customize(6));
    assert_eq!(meshes.len(), 1, "BodyShowHead 清时头发规则读 top 条目");
    assert_eq!(hidden, ["met:gear"]);

    // 对照：BodyShowHead 置位时头发规则读 met 条目。
    let mut meshes = vec![mesh(HAIR, "mt_c1301h0001_a.mtrl", 0x1, &["atr_top"])];
    let pieces = [
        piece(4, 1, 1, None, 1 << E::BODY_SHOW_HEAD),
        piece(3, 1, 1, None, 1 << E::HEAD_HIDE_HAIR),
    ];
    let hidden = apply_dressed_visibility(&mut meshes, 1, &pieces, &customize(6));
    assert!(meshes.is_empty());
    assert_eq!(hidden, ["hair:all"]);
}

#[test]
fn visibility_tail_gated_by_top_or_leg_entry() {
    use EquipmentParameterEntry as E;
    let tail_mesh = || mesh(TAIL, "mt_c1301t0001_a.mtrl", 0, &[]);
    // 猫魅/敖龙 + top 清 ShowTail(13) → 尾丢弃（top 置 BodyShowHead/
    // BodyShowLeg 以隔离头部/腿部跨槽规则）。
    let mut meshes = vec![tail_mesh()];
    let pieces = [piece(
        4,
        1,
        1,
        None,
        (1 << E::LEG_SHOW_TAIL) | (1 << E::BODY_SHOW_HEAD) | (1 << E::BODY_SHOW_LEG),
    )];
    let hidden = apply_dressed_visibility(&mut meshes, 1, &pieces, &customize(4));
    assert!(meshes.is_empty());
    assert_eq!(hidden, ["tail:all"]);

    // top 置 13 但 dwn 清 LegShowTail(22) → 任一关闭即藏。
    let mut meshes = vec![tail_mesh()];
    let pieces = [
        piece(
            4,
            1,
            1,
            None,
            (1 << E::BODY_SHOW_TAIL) | (1 << E::BODY_SHOW_LEG) | (1 << E::BODY_SHOW_HEAD),
        ),
        piece(7, 1, 1, None, 0),
    ];
    let hidden = apply_dressed_visibility(&mut meshes, 1, &pieces, &customize(6));
    assert!(meshes.is_empty());
    assert_eq!(hidden, ["tail:all"]);

    // 两件都置位 → 保留。
    let mut meshes = vec![tail_mesh()];
    let pieces = [
        piece(
            4,
            1,
            1,
            None,
            (1 << E::BODY_SHOW_TAIL) | (1 << E::BODY_SHOW_LEG) | (1 << E::BODY_SHOW_HEAD),
        ),
        piece(7, 1, 1, None, 1 << E::LEG_SHOW_TAIL),
    ];
    let hidden = apply_dressed_visibility(&mut meshes, 1, &pieces, &customize(6));
    assert_eq!(meshes.len(), 1);
    assert!(hidden.is_empty());

    // BodyShowLeg 关闭：LegShowTail 改读 top 条目（top 置 13 但清 22 → 藏）。
    let mut meshes = vec![tail_mesh()];
    let pieces = [piece(
        4,
        1,
        1,
        None,
        (1 << E::BODY_SHOW_TAIL) | (1 << E::BODY_SHOW_HEAD),
    )];
    let hidden = apply_dressed_visibility(&mut meshes, 1, &pieces, &customize(6));
    assert!(meshes.is_empty());
    assert_eq!(hidden, ["tail:all"]);

    // 无尾种族（中原）：位全清也不动（无尾网格部件，规则空转）。
    let mut meshes = vec![tail_mesh()];
    let pieces = [piece(4, 1, 1, None, 0)];
    let hidden = apply_dressed_visibility(&mut meshes, 1, &pieces, &customize(1));
    assert_eq!(meshes.len(), 1);
    assert!(hidden.is_empty());
}

/// 双 stain 行的 legacy STM 夹具（diffuse 列满表：行 1/2 不同 diffuse，
/// 其余行零；其余列空 = 广播默认值。列长只能是 0/单元素/满表，见
/// `staining::decode_array`）。
fn staining_fixture(template: u32, diffuse_a: [f32; 3], diffuse_b: [f32; 3]) -> Vec<u8> {
    const STM_MAGIC: u16 = 0x534d;
    const STM_VERSION_LEGACY: u16 = 0x0101;
    const STAINS: usize = 254;
    let color_row = |color: [f32; 3]| {
        color
            .into_iter()
            .flat_map(|value| half::f16::from_f32(value).to_bits().to_le_bytes())
            .collect::<Vec<_>>()
    };
    let mut diffuse_column = [color_row(diffuse_a), color_row(diffuse_b)].concat();
    diffuse_column.resize(STAINS * 6, 0);
    let columns = vec![
        diffuse_column,
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    ];
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&STM_MAGIC.to_le_bytes());
    bytes.extend_from_slice(&STM_VERSION_LEGACY.to_le_bytes());
    bytes.extend_from_slice(&1_u16.to_le_bytes());
    bytes.extend_from_slice(&[0, 0]);
    bytes.extend_from_slice(&template.to_le_bytes());
    bytes.extend_from_slice(&0_u32.to_le_bytes());
    let mut cumulative_bytes = 0_usize;
    for column in &columns {
        cumulative_bytes += column.len();
        bytes.extend_from_slice(
            &u16::try_from(cumulative_bytes / 2)
                .expect("fixture offset")
                .to_le_bytes(),
        );
    }
    for column in columns {
        bytes.extend_from_slice(&column);
    }
    bytes
}

fn dyeable_material(name: &str) -> ModelMaterial {
    let base_row = ColorTableRowColors {
        diffuse: [0.1, 0.2, 0.3],
        specular: [0.2, 0.3, 0.4],
        ..ColorTableRowColors::default()
    };
    let dye_row = ModelLegacyColorDyeTableRow {
        template: 42,
        diffuse: true,
        specular: false,
        emissive: false,
        gloss: false,
        specular_strength: false,
    };
    let mut material = fallback_model_material(0, 0, name.to_string(), [0.5; 3]);
    material.path = Some(format!("chara/equipment/{name}"));
    material.has_color_dye_table = true;
    material.color_dye_table = Some(ModelColorDyeTable::Legacy(vec![dye_row.clone(), dye_row]));
    material.color_table_rows = Some(vec![base_row, base_row]);
    material.index_texture = Some(0);
    material.texture_indices = vec![0];
    material
}

#[test]
fn apply_dressed_piece_stains_restains_only_target_slice() {
    let base = DressedCharacterData {
        model: LoadedModel {
            item_id: 0,
            item_name: "dressed".to_string(),
            model_main: PackedModelId::from_raw(101),
            model_sub: None,
            stain_ids: [0, 0],
            load_diagnostics: Vec::new(),
            loaded_paths: Vec::new(),
            bounds: ModelBounds::default(),
            materials: vec![
                dyeable_material("body.mtrl"),
                dyeable_material("piece-a.mtrl"),
                dyeable_material("piece-b.mtrl"),
            ],
            textures: vec![ModelTexture {
                path: "index.tex".to_string(),
                kind: ModelTextureKind::Index,
                cube_mips: Vec::new(),
                texel_layout: ModelTextureTexelLayout::Standard,
                width: 1,
                height: 1,
                array_size: 1,
                array_layer_height: 1,
                rgba: vec![0, 0, 0, 255],
                rgba_f32: None,
                bc: None,
            }],
            meshes: Vec::new(),
        },
        equipment_material_ranges: vec![
            EquipmentMaterialRange {
                item_id: 10,
                equip_slot_category: 4,
                material_start: 1,
                material_end: 2,
            },
            EquipmentMaterialRange {
                item_id: 20,
                equip_slot_category: 5,
                material_start: 2,
                material_end: 3,
            },
        ],
        hidden_body_attributes: Vec::new(),
    };
    let templates = StainingTemplates::from_load_results(
        Ok(staining_fixture(42, [0.8, 0.4, 0.2], [0.1, 0.9, 0.3])),
        Err("not needed".to_string()),
    );

    let stained_b = apply_dressed_piece_stains(&base, 20, [1, 0], &templates);
    // 其余切片不动：无染色记录、材质原样。
    assert!(stained_b.materials[0].staining_application.is_none());
    assert!(stained_b.materials[1].staining_application.is_none());
    assert_eq!(stained_b.materials[0], base.model.materials[0]);
    assert_eq!(stained_b.materials[1], base.model.materials[1]);
    assert_eq!(
        stained_b.materials[2]
            .staining_application
            .as_ref()
            .map(|application| application.report.rows_changed),
        Some(2)
    );
    // 目标切片染色结果与整模型染色一致（同基准色表 + 同模板）。
    let whole = apply_model_stains(&base.model, [1, 0], &templates);
    assert_eq!(
        stained_b.materials[2].staining_application,
        whole.materials[2].staining_application
    );
    assert_eq!(
        stained_b.materials[2].active_color_table(),
        whole.materials[2].active_color_table()
    );

    // 同切片换色：只影响目标切片，且两行 stain 产出不同颜色。
    let stained_b2 = apply_dressed_piece_stains(&base, 20, [2, 0], &templates);
    assert_eq!(stained_b2.materials[0], base.model.materials[0]);
    assert_eq!(stained_b2.materials[1], base.model.materials[1]);
    assert_ne!(
        stained_b.materials[2].active_color_table(),
        stained_b2.materials[2].active_color_table()
    );

    // 清除染色：恢复基准色表。
    let reset = apply_dressed_piece_stains(&base, 20, [0, 0], &templates);
    let neutral = apply_model_stains(&base.model, [0, 0], &templates);
    assert!(reset.materials[2].staining_application.is_none());
    assert_eq!(
        reset.materials[2].active_color_table(),
        neutral.materials[2].active_color_table()
    );

    // 未知 item_id：原样返回。
    let untouched = apply_dressed_piece_stains(&base, 99, [1, 0], &templates);
    assert_eq!(untouched, base.model);
}

/// 真实数据集成探针：敖龙女默认身体 + e0908 制敌五件（总冠军制敌系列，
/// ilvl 790；model_main 低 16 位 = set 908、次段 = IMC 子集 2），glv 染色。
#[test]
#[ignore = "loads a dressed character from the installed game; requires XIV_GAME_DIR"]
fn load_dressed_au_ra_with_e0908_set_from_installed_game() {
    let game_dir =
        std::env::var("XIV_GAME_DIR").unwrap_or_else(|_| r"E:\_ff14\game".to_string());
    let mut resource = crate::assets::resource::SqPackResource::from_existing(&game_dir);
    // 敖龙女有效取值：tribe 11（晨曦）/12（暮晖），head 0-3（→ f0001-f0004），
    // hair 须命中 character-make.json 的 hairOptions（51 不在其中）。
    let customize = CharacterCustomize {
        race: 6,
        gender: 1,
        age: 1,
        height: 50,
        tribe: 11,
        head: 1,
        hair: 1,
        ..Default::default()
    };
    assert_eq!(customize.race_code(), 1401);
    let naked = load_character_assembly_from_resource(
        &mut resource,
        &CharacterAssemblyLoadRequest::new(customize, "naked"),
    )
    .expect("naked assembly");

    let piece =
        |item_id: u32, name: &str, category: u32, stain_ids: [u8; 2]| DressedEquipmentPiece {
            item_id,
            item_name: name.to_string(),
            model_main: 0x2_038C,
            model_sub: 0,
            equip_slot_category: category,
            stain_ids,
        };
    let equipment = vec![
        piece(49685, "总冠军制敌头甲", 3, [0, 0]),
        piece(49686, "总冠军制敌上衣", 4, [0, 0]),
        piece(49687, "总冠军制敌手套", 5, [1, 0]),
        piece(49688, "总冠军制敌马裤", 7, [0, 0]),
        piece(49689, "总冠军制敌矮靴", 8, [0, 0]),
    ];
    let request =
        DressedCharacterLoadRequest::new(customize, "dressed-au-ra").with_equipment(equipment);
    let (data, skeleton) =
        load_dressed_character_with_skeleton_from_resource(&mut resource, &request)
            .expect("dressed load");
    eprintln!(
        "dressed: meshes={} (naked {}) materials={} textures={} diagnostics={} hidden={:?}",
        data.model.meshes.len(),
        naked.meshes.len(),
        data.model.materials.len(),
        data.model.textures.len(),
        data.model.load_diagnostics.len(),
        data.hidden_body_attributes
    );

    assert!(data.model.meshes.len() > naked.meshes.len());
    assert!(skeleton.is_some());
    // 材质区间不相交且在界内（按槽位序单调）。
    let ranges = &data.equipment_material_ranges;
    assert_eq!(ranges.len(), 5);
    let mut end = 0;
    for range in ranges {
        assert!(range.material_start >= end && range.material_end > range.material_start);
        end = range.material_end;
    }
    assert!(end <= data.model.materials.len());
    // 骨骼名并集在渲染器关节表上限内。
    let joints: HashSet<&str> = data
        .model
        .meshes
        .iter()
        .flat_map(|mesh| mesh.bone_table.iter())
        .flat_map(|table| table.bone_names.iter().flatten())
        .map(|name| name.as_str())
        .collect();
    assert!(joints.len() <= 256, "joint union {}", joints.len());
    // top/dwn 装备 → 小衣布料遮蔽。
    assert!(
        data.hidden_body_attributes
            .iter()
            .any(|entry| entry == "top:body")
    );
    assert!(
        data.hidden_body_attributes
            .iter()
            .any(|entry| entry == "dwn:body")
    );
    // 染色的 glv 件：材质切片内有染色落地。
    let glv = ranges
        .iter()
        .find(|range| range.item_id == 49687)
        .expect("glv range");
    assert!(
        data.model.materials[glv.material_start..glv.material_end]
            .iter()
            .any(|material| material.staining_application.is_some())
    );
}

/// 头部 EQP 规则测试集的真实数据探针：EQP 条目位 + 脸部/尾/兔耳 MDL
/// attribute 表（规则实现的地面真值）。
///
/// 测试集（assets/collection-catalog.json 查证）：
/// - 暗黑之面（16091，set 393，slot 3）：全盔——41/42/44 置位，46-53 全清。
/// - C1战术兜帽（41544，set 836，slot 3）：开面帽——耳饰位仅 48（猫魅/硌狮/
///   维埃拉组）清；耳位 51（猫魅）清，50/52/53 置。
/// - 黯云制敌头盔（44610，set 871，slot 3）：开面盔——41/42 清、44 置，
///   耳饰/耳位（46-53）全清。
/// - 波奇服/波奇头套（15479/15478，set 6023）：BodyShowHead(10)/ShowTail(13)/
///   LegShowTail(22) 全清，41/42 置位，46-53 全清。
/// - 先锋御敌战甲（42398，set 846，slot 4）：ShowTail(13) 清。
/// - 维埃拉束膝裤（33945，set 744，slot 7）：LegShowTail(22) 清。
#[test]
#[ignore = "probes EQP head-rule sets from the installed game; requires XIV_GAME_DIR"]
fn probe_eqp_head_rule_sets_from_installed_game() {
    use crate::assets::resource::Resource;
    let game_dir =
        std::env::var("XIV_GAME_DIR").unwrap_or_else(|_| r"E:\_ff14\game".to_string());
    let mut resource = crate::assets::resource::SqPackResource::from_existing(&game_dir);
    let bytes = resource
        .read(EQUIPMENT_PARAMETER_PATH)
        .expect("read equipmentparameter.eqp");
    let table = EquipmentParameterTable::from_bytes(&bytes);
    use EquipmentParameterEntry as E;

    let entry = |set_id: u16| table.entry(set_id).expect("EQP entry");
    // 暗黑之面：全盔（遮头皮+全发+颈），耳饰/耳全族关闭。
    let helm = entry(393);
    assert!(helm.flag(E::HEAD_HIDE_SCALP) && helm.flag(E::HEAD_HIDE_HAIR));
    assert!(helm.flag(E::HEAD_HIDE_NECK));
    for bit in 46..=53 {
        assert!(!helm.flag(bit), "set 393 bit {bit} must be clear");
    }
    // C1战术兜帽：耳饰仅猫魅/硌狮/维埃拉组关闭（48），耳位仅猫魅（51）清。
    let hood = entry(836);
    assert!(hood.flag(E::HEAD_SHOW_EARRINGS_HYUR_ROE));
    assert!(hood.flag(E::HEAD_SHOW_EARRINGS_LALA_ELEZEN));
    assert!(!hood.flag(E::HEAD_SHOW_EARRINGS_MIQO_HROTH_VIERA));
    assert!(hood.flag(E::HEAD_SHOW_EARRINGS_AURA));
    assert!(hood.flag(E::HEAD_SHOW_EAR_HUMAN));
    assert!(!hood.flag(E::HEAD_SHOW_EAR_MIQO));
    assert!(hood.flag(E::HEAD_SHOW_EAR_AURA));
    assert!(hood.flag(E::HEAD_SHOW_EAR_VIERA));
    // 黯云制敌头盔：开面（41/42 清）但耳饰/耳全族关闭。
    let kabuto = entry(871);
    assert!(!kabuto.flag(E::HEAD_HIDE_SCALP) && !kabuto.flag(E::HEAD_HIDE_HAIR));
    for bit in 46..=53 {
        assert!(!kabuto.flag(bit), "set 871 bit {bit} must be clear");
    }
    // 波奇套装：met 驱动遮头（BodyShowHead 置位——头套件自身条目驱动），
    // 全发 + 遮尾（13/22 双清）。
    let pig = entry(6023);
    assert!(pig.flag(E::BODY_SHOW_HEAD));
    assert!(pig.flag(E::HEAD_HIDE_SCALP) && pig.flag(E::HEAD_HIDE_HAIR));
    assert!(!pig.flag(E::BODY_SHOW_TAIL));
    assert!(!pig.flag(E::LEG_SHOW_TAIL));
    for bit in 46..=53 {
        assert!(!pig.flag(bit), "set 6023 bit {bit} must be clear");
    }
    // 幽灵套装：全身套装遮头（BodyShowHead 清）+ 全发 + 耳饰/耳全族关闭；
    // BodyShowLeg 清 → 腿部规则（含 LegShowTail 22 清 → 遮尾）也读本条目。
    let ghost = entry(137);
    assert!(!ghost.flag(E::BODY_SHOW_HEAD));
    assert!(!ghost.flag(E::BODY_SHOW_LEG));
    assert!(ghost.flag(E::HEAD_HIDE_SCALP) && ghost.flag(E::HEAD_HIDE_HAIR));
    assert!(!ghost.flag(E::LEG_SHOW_TAIL));
    for bit in 46..=53 {
        assert!(!ghost.flag(bit), "set 137 bit {bit} must be clear");
    }
    // 先锋御敌战甲：top 遮尾（13 清）；维埃拉束膝裤：dwn 遮尾（22 清）。
    assert!(!entry(846).flag(E::BODY_SHOW_TAIL));
    assert!(!entry(744).flag(E::LEG_SHOW_TAIL));
    // 小衣参照：全部显示。
    let small = entry(1);
    for bit in 46..=53 {
        assert!(small.flag(bit), "set 1 bit {bit} must be set");
    }

    // 测试集的模型文件存在性（c1401 敖龙女 + c0101 回退链）。
    for set_id in [137u16, 6023, 846, 744] {
        let mut row = String::new();
        for slot in ["met", "top", "glv", "dwn", "sho"] {
            for race in [1401u16, 101] {
                let path = format!(
                    "chara/equipment/e{set_id:04}/model/c{race:04}e{set_id:04}_{slot}.mdl"
                );
                if resource.exists(&path) {
                    row.push_str(&format!(" c{race:04}_{slot}"));
                }
            }
        }
        eprintln!("set {set_id} models:{row}");
    }

    // 脸部 MDL attribute 表：人族（中原/精灵/拉拉/鲁加）含 atr_mim，敖龙含
    // atr_hrn，猫魅/硌狮/维埃拉两者皆无（猫魅耳在脸部基础网格内，不可隔离）。
    let mut face_attribute_names = |race_code: u16, face: u16| -> Vec<String> {
        let path = format!(
            "chara/human/c{race_code:04}/obj/face/f{face:04}/model/c{race_code:04}f{face:04}_fac.mdl"
        );
        let bytes = resource.read(&path).expect("read face mdl");
        let meshes = meshes_from_mdl_bytes(&path, &bytes).expect("parse face mdl");
        meshes
            .iter()
            .flat_map(|mesh| {
                mesh.submesh
                    .iter()
                    .flat_map(|submesh| submesh.attribute_names.iter().cloned())
                    .collect::<Vec<_>>()
            })
            .collect()
    };
    for race_code in [101u16, 201, 501, 601, 901, 1001, 1101, 1201] {
        let names = face_attribute_names(race_code, 1);
        assert!(
            names.iter().any(|name| name == "atr_mim"),
            "c{race_code:04} face must carry atr_mim: {names:?}"
        );
    }
    for race_code in [701u16, 801, 1501, 1701, 1801] {
        let names = face_attribute_names(race_code, 1);
        assert!(
            !names
                .iter()
                .any(|name| name == "atr_mim" || name == "atr_hrn"),
            "c{race_code:04} face must not carry ear attributes: {names:?}"
        );
    }
    // 硌狮女（脸文件从 f0005 起）。
    let names = face_attribute_names(1601, 5);
    assert!(
        !names
            .iter()
            .any(|name| name == "atr_mim" || name == "atr_hrn")
    );
    for race_code in [1301u16, 1401] {
        let names = face_attribute_names(race_code, 1);
        assert!(
            names.iter().any(|name| name == "atr_hrn"),
            "c{race_code:04} face must carry atr_hrn: {names:?}"
        );
    }
}

/// 头部/尾部 EQP 规则的真实数据着装探针：合并版隐藏标签与场景版遮蔽计划
/// 一致驱动（猫魅女 + 全盔 ⇒ 耳饰件隐藏 + 头发全隐 + 猫耳诊断；敖龙女 +
/// 开面盔 ⇒ 角隐藏；敖龙女 + 波奇套装 ⇒ 脸/发/尾/耳饰全隐）。
#[test]
#[ignore = "drives dressed EQP visibility tags from the installed game; requires XIV_GAME_DIR"]
fn dressed_eqp_visibility_tags_from_installed_game() {
    let game_dir =
        std::env::var("XIV_GAME_DIR").unwrap_or_else(|_| r"E:\_ff14\game".to_string());
    let mut resource = crate::assets::resource::SqPackResource::from_existing(&game_dir);
    let miqo_female = CharacterCustomize {
        race: 4,
        gender: 1,
        age: 1,
        height: 50,
        tribe: 5,
        head: 1,
        hair: 1,
        ..Default::default()
    };
    assert_eq!(miqo_female.race_code(), 801);
    let au_ra_female = CharacterCustomize {
        race: 6,
        gender: 1,
        age: 1,
        height: 50,
        tribe: 11,
        head: 1,
        hair: 1,
        ..Default::default()
    };
    let piece =
        |item_id: u32, name: &str, category: u32, model_main: u64| DressedEquipmentPiece {
            item_id,
            item_name: name.to_string(),
            model_main,
            model_sub: 0,
            equip_slot_category: category,
            stain_ids: [0, 0],
        };
    // 暗黑之面（set 393）+ 亚拉戈高位咏咒耳坠（7215，set 43）。
    let full_helm = piece(16091, "暗黑之面", 3, 0x1_0189);
    let earring = piece(7215, "亚拉戈高位咏咒耳坠", 9, 0x1_002B);

    // 猫魅女 + 全盔 + 耳坠：耳饰件隐藏（48 清）、头发全隐、猫耳诊断。
    let request = DressedCharacterLoadRequest::new(miqo_female, "miqo-full-helm")
        .with_equipment(vec![full_helm.clone(), earring.clone()]);
    let (merged, _) =
        load_dressed_character_with_skeleton_from_resource(&mut resource, &request)
            .expect("merged miqo load");
    for expected in ["hair:all", "ear:gear", "face:ear-miqo-unsupported"] {
        assert!(
            merged
                .hidden_body_attributes
                .iter()
                .any(|entry| entry == expected),
            "merged must record {expected}: {:?}",
            merged.hidden_body_attributes
        );
    }
    let scene_request = DressedCharacterLoadRequest::new(miqo_female, "miqo-full-helm-scene")
        .with_equipment(vec![full_helm.clone(), earring.clone()]);
    let scene = load_dressed_character_scene_from_resource(&mut resource, &scene_request)
        .expect("scene miqo load");
    let plan = plan_dressed_concealment(&miqo_female, &scene.body, &scene.pieces);
    assert!(
        plan.hidden_pieces.contains(&(9, 7215)),
        "scene plan must hide the earring piece: {:?}",
        plan.hidden_pieces
    );
    assert!(plan.hidden_notes.contains(&"hair:all".to_string()));

    // 敖龙女 + 黯云制敌头盔（871）：角隐藏（face:atr_hrn）、头发保留。
    let kabuto = piece(44610, "黯云制敌头盔", 3, 0x2_0367);
    let request = DressedCharacterLoadRequest::new(au_ra_female, "au-ra-kabuto")
        .with_equipment(vec![kabuto]);
    let (merged, _) =
        load_dressed_character_with_skeleton_from_resource(&mut resource, &request)
            .expect("merged au-ra load");
    assert!(
        merged
            .hidden_body_attributes
            .iter()
            .any(|entry| entry == "face:atr_hrn"),
        "merged must hide au-ra horns: {:?}",
        merged.hidden_body_attributes
    );
    assert!(
        !merged
            .hidden_body_attributes
            .iter()
            .any(|entry| entry == "hair:all"),
        "kabuto keeps hair: {:?}",
        merged.hidden_body_attributes
    );

    // 敖龙女 + 幽灵套装（top 语义加载）：全身套装（BodyShowHead 清）→
    // 脸/发/角/尾全隐（尾：BodyShowLeg 清 → LegShowTail 读 top 条目，22 清）。
    let ghost_top = piece(6107, "尖啸幽灵套装", 4, 0x1_0089);
    let request = DressedCharacterLoadRequest::new(au_ra_female, "au-ra-ghost")
        .with_equipment(vec![ghost_top]);
    let (merged, _) =
        load_dressed_character_with_skeleton_from_resource(&mut resource, &request)
            .expect("merged ghost load");
    for expected in ["face:all", "hair:all", "tail:all"] {
        assert!(
            merged
                .hidden_body_attributes
                .iter()
                .any(|entry| entry == expected),
            "mascot suit must record {expected}: {:?}",
            merged.hidden_body_attributes
        );
    }

    // 猫魅女 + 先锋御敌战甲（846，top ShowTail 清）：尾隐藏。
    let vanguard_top = piece(42398, "先锋御敌战甲", 4, 0x1_034E);
    let request = DressedCharacterLoadRequest::new(miqo_female, "miqo-vanguard")
        .with_equipment(vec![vanguard_top]);
    let (merged, _) =
        load_dressed_character_with_skeleton_from_resource(&mut resource, &request)
            .expect("merged vanguard load");
    assert!(
        merged
            .hidden_body_attributes
            .iter()
            .any(|entry| entry == "tail:all"),
        "vanguard top must hide the tail: {:?}",
        merged.hidden_body_attributes
    );
}

/// 女仆装（e6016）种族变体与 EQDP 地面真值探针：
/// 1. 全部 18 族 × 5 槽的 `c{race}e6016_{slot}.mdl` 存在性矩阵；
/// 2. 各族 EQDP（`chara/xls/charadb/equipmentdeformerparameter/c{race}.eqdp`）
///    set 6016 条目的 HasMaterial/HasModel 位（xivModdingFramework `Eqp.cs`
///    布局：u16 条目，槽序 [met,top,glv,dwn,sho] 各 2 位，bit0 材质 bit1 模型）；
/// 3. 敖龙女着装女仆装五件实际命中的模型路径。
#[test]
#[ignore = "probes e6016 race variants and EQDP from the installed game; requires XIV_GAME_DIR"]
fn probe_e6016_race_variants_and_eqdp() {
    use crate::assets::resource::Resource;
    let game_dir =
        std::env::var("XIV_GAME_DIR").unwrap_or_else(|_| r"E:\_ff14\game".to_string());
    let mut resource = crate::assets::resource::SqPackResource::from_existing(&game_dir);

    let races: [u16; 18] = [
        101, 201, 301, 401, 501, 601, 701, 801, 901, 1001, 1101, 1201, 1301, 1401, 1501, 1601,
        1701, 1801,
    ];
    let slots = ["met", "top", "glv", "dwn", "sho"];

    eprintln!("== e6016 MDL existence (race x slot) ==");
    for race in races {
        let mut row = String::new();
        for slot in slots {
            let path = format!("chara/equipment/e6016/model/c{race:04}e6016_{slot}.mdl");
            row.push_str(&format!(
                " {slot}={}",
                if resource.exists(&path) { "1" } else { "0" }
            ));
        }
        eprintln!("c{race:04}:{row}");
    }

    let eqdp_entry = |bytes: &[u8], set_id: u16| -> Option<u16> {
        let block_size = usize::from(u16::from_le_bytes([bytes[2], bytes[3]]));
        let block_count = usize::from(u16::from_le_bytes([bytes[4], bytes[5]]));
        let header_entry_offset = 6 + 2 * (usize::from(set_id) / block_size);
        let base_data_offset =
            u16::from_le_bytes([bytes[header_entry_offset], bytes[header_entry_offset + 1]]);
        if base_data_offset == 0xFFFF {
            return None;
        }
        let full_header = 6 + 2 * block_count;
        let offset = full_header
            + usize::from(base_data_offset) * 2
            + (usize::from(set_id) % block_size) * 2;
        Some(u16::from_le_bytes([bytes[offset], bytes[offset + 1]]))
    };

    eprintln!("== EQDP set 6016 (M=HasMaterial m=HasModel, slot order met/top/glv/dwn/sho) ==");
    for race in races {
        let path = format!("chara/xls/charadb/equipmentdeformerparameter/c{race:04}.eqdp");
        let Ok(bytes) = resource.read(&path) else {
            eprintln!("c{race:04}: eqdp missing");
            continue;
        };
        match eqdp_entry(&bytes, 6016) {
            None => eprintln!("c{race:04}: block omitted (all zero)"),
            Some(raw) => {
                let mut row = String::new();
                for (idx, slot) in slots.iter().enumerate() {
                    let has_material = (raw >> (idx * 2)) & 1 != 0;
                    let has_model = (raw >> (idx * 2 + 1)) & 1 != 0;
                    row.push_str(&format!(
                        " {slot}=M{}m{}",
                        u8::from(has_material),
                        u8::from(has_model)
                    ));
                }
                eprintln!("c{race:04}: raw=0x{raw:04x}{row}");
            }
        }
    }

    // 一致性校验：候选链（骨变形树祖先）上首个文件存在者 == 首个 EQDP
    // HasModel=1 者。覆盖多个年代的装备套装与饰品套装 × 18 族 × 全槽位。
    let eqdp_has_model = |bytes: &[u8], set_id: u16, slot_idx: usize| -> Option<bool> {
        eqdp_entry(bytes, set_id).map(|raw| (raw >> (slot_idx * 2 + 1)) & 1 != 0)
    };
    let mut mismatches = 0usize;
    for (set_id, is_accessory) in [
        (1u16, false),
        (908, false),
        (6016, false),
        (55, true),
        (98, true),
    ] {
        let (root, type_prefix, eqdp_root, slot_list): (&str, char, &str, &[&str]) =
            if is_accessory {
                (
                    "chara/accessory/a",
                    'a',
                    "chara/xls/charadb/accessorydeformerparameter",
                    &["ear", "nek", "wrs", "rir", "ril"],
                )
            } else {
                (
                    "chara/equipment/e",
                    'e',
                    "chara/xls/charadb/equipmentdeformerparameter",
                    &slots,
                )
            };
        let eqdp_by_race: HashMap<u16, Option<Vec<u8>>> = races
            .iter()
            .map(|race| {
                let bytes = resource.read(&format!("{eqdp_root}/c{race:04}.eqdp")).ok();
                (*race, bytes)
            })
            .collect();
        for (slot_idx, slot) in slot_list.iter().enumerate() {
            for race in races {
                let chain = crate::assets::model::equipment_model_race_candidates(race);
                let file_pick = chain.iter().copied().find(|candidate| {
                    resource.exists(&format!(
                        "{root}{set_id:04}/model/c{candidate:04}{type_prefix}{set_id:04}_{slot}.mdl"
                    ))
                });
                let eqdp_pick = chain.iter().copied().find(|candidate| {
                    eqdp_by_race
                        .get(candidate)
                        .and_then(|bytes| bytes.as_ref())
                        .and_then(|bytes| eqdp_has_model(bytes, set_id, slot_idx))
                        .unwrap_or(false)
                });
                if file_pick != eqdp_pick {
                    mismatches += 1;
                    eprintln!(
                        "MISMATCH {type_prefix}{set_id:04} {slot} c{race:04}: file={file_pick:?} eqdp={eqdp_pick:?}"
                    );
                }
            }
        }
    }
    assert_eq!(mismatches, 0, "chain existence probing must match EQDP");

    // 女仆装（e6016）关键断言：敖龙女 top 经链回退到中原女 c0201（而不是
    // 旧实现的 c0101 中原男）；met 用自有模型。
    let top_pick = crate::assets::model::equipment_model_race_candidates(1401)
        .into_iter()
        .find(|race| {
            resource.exists(&format!(
                "chara/equipment/e6016/model/c{race:04}e6016_top.mdl"
            ))
        });
    assert_eq!(top_pick, Some(201));

    // 小衣 e0001 的 EQDP HasModel（对照 `smallclothes_model_race_candidates`）。
    eprintln!("== EQDP set 1 top HasModel ==");
    for race in [1601u16, 1001, 201, 1701, 701, 1801, 801, 1501, 901, 101] {
        let path = format!("chara/xls/charadb/equipmentdeformerparameter/c{race:04}.eqdp");
        let Ok(bytes) = resource.read(&path) else {
            continue;
        };
        let top = eqdp_has_model(&bytes, 1, 1).unwrap_or(false);
        eprintln!("c{race:04} e0001 top HasModel={}", u8::from(top));
    }

    // 敖龙女 + 女仆装五件（14972-14976，model_main 0x11780 = set 6016 + IMC 子集 1）。
    let customize = CharacterCustomize {
        race: 6,
        gender: 1,
        age: 1,
        height: 50,
        tribe: 11,
        head: 1,
        hair: 1,
        ..Default::default()
    };
    let piece = |item_id: u32, category: u32| DressedEquipmentPiece {
        item_id,
        item_name: format!("maid-{item_id}"),
        model_main: 0x1_1780,
        model_sub: 0,
        equip_slot_category: category,
        stain_ids: [0, 0],
    };
    let equipment = vec![
        piece(14972, 3),
        piece(14973, 4),
        piece(14974, 5),
        piece(14975, 7),
        piece(14976, 8),
    ];
    let request = DressedCharacterLoadRequest::new(customize, "dressed-au-ra-maid-probe")
        .with_equipment(equipment);
    let (data, _) = load_dressed_character_with_skeleton_from_resource(&mut resource, &request)
        .expect("dressed maid load");
    eprintln!("== c1401 maid loaded paths (e6016) ==");
    for path in &data.model.loaded_paths {
        if path.contains("e6016") {
            eprintln!("{path}");
        }
    }
    eprintln!("== c1401 maid mesh paths ==");
    for mesh in &data.model.meshes {
        eprintln!("{}", mesh.path);
    }

    // human.pbd 种族骨变形树（委托 icexiv_data::pbd::Pbd 解析）。
    eprintln!("== human.pbd deform tree ==");
    let Ok(pbd_bytes) = resource.read("chara/xls/boneDeformer/human.pbd") else {
        panic!("human.pbd missing");
    };
    let pbd = icexiv_data::pbd::Pbd::parse(&pbd_bytes).expect("parse human.pbd");
    for i in 0..pbd.deformer_count() {
        let deformer = pbd.deformer(i).expect("deformer");
        let mut chain = vec![deformer.skeleton_id];
        let mut cursor = pbd.connection(deformer.connection_index).expect("conn").parent;
        while let Some(parent_conn) = cursor {
            let conn = pbd.connection(parent_conn).expect("parent conn");
            chain.push(pbd.deformer_id(conn.deformer_index).expect("parent id"));
            cursor = conn.parent;
        }
        eprintln!(
            "c{:04} deform chain to root: {chain:04?}",
            deformer.skeleton_id
        );
    }
}

/// 小衣（e0001）与裸肤（e0000）回退语义探针：
/// 1. 18 族 × 5 槽的 `c{race}e0001/e0000_{slot}.mdl` 文件存在性矩阵与各族
///    EQDP set 1 / set 0 条目的 HasModel 位（布局同 e6016 探针）；
/// 2. 骨变形树祖先链（[`crate::assets::model::equipment_model_race_candidates`]）上
///    "首个文件存在者"与"首个 EQDP HasModel=1 者"逐族逐槽对照（set 1 硬
///    断言，set 0 仅报告——set 0 是否走 EQDP 由本探针判定）；
/// 3. 逐族打印 e0001/e0000 各槽的有效来源族，对照
///    [`crate::assets::chara_assemble::smallclothes_model_race_candidates`] /
///    [`crate::assets::chara_assemble::bare_limb_model_race_candidates`] 的当前回退。
#[test]
#[ignore = "probes smallclothes/bare-limb race fallback from the installed game; requires XIV_GAME_DIR"]
fn probe_smallclothes_bare_limb_race_fallback_eqdp() {
    use crate::assets::resource::Resource;
    let game_dir =
        std::env::var("XIV_GAME_DIR").unwrap_or_else(|_| r"E:\_ff14\game".to_string());
    let mut resource = crate::assets::resource::SqPackResource::from_existing(&game_dir);

    let races: [u16; 18] = [
        101, 201, 301, 401, 501, 601, 701, 801, 901, 1001, 1101, 1201, 1301, 1401, 1501, 1601,
        1701, 1801,
    ];
    let slots = ["met", "top", "glv", "dwn", "sho"];

    let eqdp_entry = |bytes: &[u8], set_id: u16| -> Option<u16> {
        let block_size = usize::from(u16::from_le_bytes([bytes[2], bytes[3]]));
        let block_count = usize::from(u16::from_le_bytes([bytes[4], bytes[5]]));
        let header_entry_offset = 6 + 2 * (usize::from(set_id) / block_size);
        let base_data_offset =
            u16::from_le_bytes([bytes[header_entry_offset], bytes[header_entry_offset + 1]]);
        if base_data_offset == 0xFFFF {
            return None;
        }
        let full_header = 6 + 2 * block_count;
        let offset = full_header
            + usize::from(base_data_offset) * 2
            + (usize::from(set_id) % block_size) * 2;
        Some(u16::from_le_bytes([bytes[offset], bytes[offset + 1]]))
    };
    let eqdp_has_model = |bytes: &[u8], set_id: u16, slot_idx: usize| -> Option<bool> {
        eqdp_entry(bytes, set_id).map(|raw| (raw >> (slot_idx * 2 + 1)) & 1 != 0)
    };
    let eqdp_by_race: HashMap<u16, Option<Vec<u8>>> = races
        .iter()
        .map(|race| {
            let bytes = resource
                .read(&format!(
                    "chara/xls/charadb/equipmentdeformerparameter/c{race:04}.eqdp"
                ))
                .ok();
            (*race, bytes)
        })
        .collect();

    for set_id in [1u16, 0] {
        eprintln!("== e{set_id:04} MDL existence (f) vs EQDP HasModel (e), race x slot ==");
        for race in races {
            let mut row = String::new();
            for (idx, slot) in slots.iter().enumerate() {
                let path = format!(
                    "chara/equipment/e{set_id:04}/model/c{race:04}e{set_id:04}_{slot}.mdl"
                );
                let file = resource.exists(&path);
                let eqdp = eqdp_by_race
                    .get(&race)
                    .and_then(|bytes| bytes.as_ref())
                    .and_then(|bytes| eqdp_has_model(bytes, set_id, idx))
                    .unwrap_or(false);
                row.push_str(&format!(" {slot}=f{}e{}", u8::from(file), u8::from(eqdp)));
            }
            eprintln!("c{race:04}:{row}");
        }
    }

    // 链一致性：骨变形树祖先链上首个文件存在者 == 首个 EQDP HasModel=1 者。
    let mut mismatches = 0usize;
    for set_id in [1u16, 0] {
        for (slot_idx, slot) in slots.iter().enumerate() {
            for race in races {
                let chain = crate::assets::model::equipment_model_race_candidates(race);
                let file_pick = chain.iter().copied().find(|candidate| {
                    resource.exists(&format!(
                        "chara/equipment/e{set_id:04}/model/c{candidate:04}e{set_id:04}_{slot}.mdl"
                    ))
                });
                let eqdp_pick = chain.iter().copied().find(|candidate| {
                    eqdp_by_race
                        .get(candidate)
                        .and_then(|bytes| bytes.as_ref())
                        .and_then(|bytes| eqdp_has_model(bytes, set_id, slot_idx))
                        .unwrap_or(false)
                });
                if file_pick != eqdp_pick {
                    mismatches += 1;
                    eprintln!(
                        "MISMATCH e{set_id:04} {slot} c{race:04}: file={file_pick:?} eqdp={eqdp_pick:?}"
                    );
                }
            }
        }
    }
    assert_eq!(mismatches, 0, "chain existence probing must match EQDP");

    // 逐族有效来源（链上首个文件存在者）对照当前回退表首个回退族。
    eprintln!("== effective e0001/e0000 source race vs current tables ==");
    for race in races {
        let chain = crate::assets::model::equipment_model_race_candidates(race);
        let mut pick = |set_id: u16, slot: &str| {
            chain.iter().copied().find(|candidate| {
                resource.exists(&format!(
                    "chara/equipment/e{set_id:04}/model/c{candidate:04}e{set_id:04}_{slot}.mdl"
                ))
            })
        };
        let smallclothes = crate::assets::chara_assemble::smallclothes_model_race_candidates(race);
        let bare_limb = crate::assets::chara_assemble::bare_limb_model_race_candidates(race);
        eprintln!(
            "c{race:04}: e0001 top={:?} dwn={:?} sho={:?} | e0000 glv={:?} sho={:?} | smallclothes={smallclothes:04?} bare_limb={bare_limb:04?}",
            pick(1, "top"),
            pick(1, "dwn"),
            pick(1, "sho"),
            pick(0, "glv"),
            pick(0, "sho"),
        );
    }
}

#[test]
fn visibility_e0672_variant_and_glove_occlusion_rules() {
    use EquipmentParameterEntry as E;
    // Mirrors c0101e0672_top.mdl local attribute order:
    // bit0=atr_lod, bit1=atr_tv_a, bit2=atr_ude, bit3=atr_tv_b, bit4=atr_hij
    let e0672_meshes = || {
        vec![
            mesh("e0672_top#base", "mt_e0672_top_a.mtrl", 0, &[]),
            mesh("e0672_top#waist_lod", "mt_e0672_top_a.mtrl", 0x01, &["atr_lod"]),
            mesh("e0672_top#sleeve_a", "mt_e0672_top_a.mtrl", 0x02, &["atr_tv_a"]),
            mesh("e0672_top#sleeve_a_ude", "mt_e0672_top_a.mtrl", 0x06, &["atr_tv_a", "atr_ude"]),
            mesh("e0672_top#trim_b", "mt_e0672_top_a.mtrl", 0x08, &["atr_tv_b"]),
            mesh("e0672_top#skin_hij", "mt_c0101b0001_a.mtrl", 0x10, &["atr_hij"]),
            mesh("e0672_top#skin_ude", "mt_c0101b0001_a.mtrl", 0x04, &["atr_ude"]),
            mesh("e0672_top#skin_ude_b", "mt_c0101b0001_a.mtrl", 0x0C, &["atr_ude", "atr_tv_b"]),
        ]
    };

    // Subset 2 (#30690, IMC 0x3FE = hide atr_tv_a, show atr_tv_b), no gloves:
    let mut meshes = e0672_meshes();
    let pieces = [piece(4, 0, meshes.len(), Some(0x3FE), 1 << E::BODY_SHOW_HAND)];
    apply_dressed_visibility(&mut meshes, 0, &pieces, &customize(6));
    assert_eq!(
        kept_paths(&meshes),
        [
            "e0672_top#base",
            "e0672_top#waist_lod",
            "e0672_top#trim_b",
            "e0672_top#skin_hij",
            "e0672_top#skin_ude",
            "e0672_top#skin_ude_b",
        ]
    );

    // Subset 2 (#30690) + short glove (HAND_HIDE_ELBOW only, forearm=0): keeps atr_ude & atr_hij.
    let mut meshes = e0672_meshes();
    let n = meshes.len();
    let pieces = [
        piece(4, 0, n, Some(0x3FE), 1 << E::BODY_SHOW_HAND),
        piece(5, n, n, None, 1 << E::HAND_HIDE_ELBOW),
    ];
    apply_dressed_visibility(&mut meshes, 0, &pieces, &customize(6));
    assert_eq!(meshes.len(), 6);

    // Subset 2 (#30690) + mid glove (HAND_HIDE_FOREARM only): hides distal forearm atr_hij, keeps proximal upper arm atr_ude.
    let mut meshes = e0672_meshes();
    let n = meshes.len();
    let pieces = [
        piece(4, 0, n, Some(0x3FE), 1 << E::BODY_SHOW_HAND),
        piece(5, n, n, None, 1 << E::HAND_HIDE_FOREARM),
    ];
    let hidden = apply_dressed_visibility(&mut meshes, 0, &pieces, &customize(6));
    assert_eq!(
        kept_paths(&meshes),
        [
            "e0672_top#base",
            "e0672_top#waist_lod",
            "e0672_top#trim_b",
            "e0672_top#skin_ude",
            "e0672_top#skin_ude_b",
        ]
    );
    assert!(hidden.contains(&"top-gear:atr_hij".to_string()));
    assert!(!hidden.contains(&"top-gear:atr_ude".to_string()));

    // Subset 2 (#30690) + long glove (HAND_HIDE_ELBOW + HAND_HIDE_FOREARM): hides atr_ude & atr_hij.
    let mut meshes = e0672_meshes();
    let n = meshes.len();
    let pieces = [
        piece(4, 0, n, Some(0x3FE), 1 << E::BODY_SHOW_HAND),
        piece(5, n, n, None, (1 << E::HAND_HIDE_ELBOW) | (1 << E::HAND_HIDE_FOREARM)),
    ];
    let hidden = apply_dressed_visibility(&mut meshes, 0, &pieces, &customize(6));
    assert_eq!(
        kept_paths(&meshes),
        ["e0672_top#base", "e0672_top#waist_lod", "e0672_top#trim_b"]
    );
    assert!(hidden.contains(&"top-gear:atr_ude".to_string()));
    assert!(hidden.contains(&"top-gear:atr_hij".to_string()));

    // Subset 1 (#30685, IMC 0x3FD = show atr_tv_a, hide atr_tv_b), no gloves:
    let mut meshes = e0672_meshes();
    let pieces = [piece(4, 0, meshes.len(), Some(0x3FD), 1 << E::BODY_SHOW_HAND)];
    apply_dressed_visibility(&mut meshes, 0, &pieces, &customize(6));
    assert_eq!(
        kept_paths(&meshes),
        [
            "e0672_top#base",
            "e0672_top#waist_lod",
            "e0672_top#sleeve_a",
            "e0672_top#sleeve_a_ude",
            "e0672_top#skin_hij",
            "e0672_top#skin_ude",
        ]
    );
}

#[test]
#[ignore = "requires XIV_GAME_DIR with retail FFXIV SqPack"]
fn retail_30690_standalone_and_dressed_imc_and_glove_occlusion() {
    let game_dir = std::env::var("XIV_GAME_DIR").unwrap_or_else(|_| {
        format!("{}/LinuxGames/ffxiv/game", std::env::var("HOME").unwrap())
    });
    let mut game = crate::assets::SqPackResource::from_existing(&game_dir);

    let has_attr = |meshes: &[ModelMesh], needle_path: &str, attr: &str| {
        meshes.iter().any(|m| {
            m.lod.level == 0
                && m.path.contains(needle_path)
                && m.submesh
                    .as_ref()
                    .is_some_and(|s| s.attribute_names.iter().any(|n| n == attr))
        })
    };

    // 1. Standalone #30690 (subset 2, c0101 & c0201) vs #30685 (subset 1, c0101):
    for (item_id, model_main, race_id, expect_tv_a, expect_tv_b) in [
        (30690u32, "131744", 101u16, false, true),
        (30690, "131744", 201, false, true),
        (30685, "66208", 101, true, false),
    ] {
        let spec = crate::scene::standalone::StandaloneSpec::Equipment {
            model_main: model_main.into(),
            model_sub: None,
            equip_slot_category: 4,
            race_id,
            stain_ids: [0, 0],
            item_id,
        };
        let bundle = crate::scene::EntityBundle::load_standalone(&mut game, &spec, None).unwrap();
        assert!(has_attr(&bundle.model.meshes, "e0672_top", "atr_lod"), "item #{item_id} c{race_id:04} must keep atr_lod waist/belt");
        assert_eq!(has_attr(&bundle.model.meshes, "e0672_top", "atr_tv_a"), expect_tv_a, "item #{item_id} c{race_id:04} atr_tv_a");
        assert_eq!(has_attr(&bundle.model.meshes, "e0672_top", "atr_tv_b"), expect_tv_b, "item #{item_id} c{race_id:04} atr_tv_b");
    }

    // 2. Dressed #30690 on Au Ra M (6-0) & Au Ra F (6-1), plus short vs long glove occlusion,
    //    plus non-variant garment e0908 regression check.
    let top_30690 = DressedEquipmentPiece {
        item_id: 30690,
        item_name: "寄叶五三式强袭军装".into(),
        model_main: 131744,
        model_sub: 0,
        equip_slot_category: 4,
        stain_ids: [0, 0],
    };
    let short_glv = DressedEquipmentPiece {
        item_id: 30691,
        item_name: "寄叶五三式强袭手套".into(),
        model_main: 197279,
        model_sub: 0,
        equip_slot_category: 5,
        stain_ids: [0, 0],
    };
    let long_glv = DressedEquipmentPiece {
        item_id: 10182,
        item_name: "e0160长手套".into(),
        model_main: 65696,
        model_sub: 0,
        equip_slot_category: 5,
        stain_ids: [0, 0],
    };
    for gender in [0u8, 1] {
        let cust = CharacterCustomize { race: 6, gender, tribe: 11, age: 1, head: 1, hair: 1, height: 50, ..Default::default() };
        let req = DressedCharacterLoadRequest::new(cust, "aura-30690").with_equipment(vec![top_30690.clone()]);
        let (data, _) = load_dressed_character_with_skeleton_from_resource(&mut game, &req).unwrap();
        assert!(has_attr(&data.model.meshes, "e0672_top", "atr_lod"));
        assert!(!has_attr(&data.model.meshes, "e0672_top", "atr_tv_a"));
        assert!(has_attr(&data.model.meshes, "e0672_top", "atr_tv_b"));
        assert!(has_attr(&data.model.meshes, "e0672_top", "atr_ude"));
        assert!(has_attr(&data.model.meshes, "e0672_top", "atr_hij"));
    }

    let aura_m = CharacterCustomize { race: 6, gender: 0, tribe: 11, age: 1, head: 1, hair: 1, height: 50, ..Default::default() };
    let (with_short, _) = load_dressed_character_with_skeleton_from_resource(
        &mut game,
        &DressedCharacterLoadRequest::new(aura_m, "short-glv").with_equipment(vec![top_30690.clone(), short_glv]),
    ).unwrap();
    assert!(has_attr(&with_short.model.meshes, "e0672_top", "atr_ude"));
    assert!(has_attr(&with_short.model.meshes, "e0672_top", "atr_hij"));

    let (with_long, _) = load_dressed_character_with_skeleton_from_resource(
        &mut game,
        &DressedCharacterLoadRequest::new(aura_m, "long-glv").with_equipment(vec![top_30690, long_glv]),
    ).unwrap();
    assert!(has_attr(&with_long.model.meshes, "e0672_top", "atr_lod"));
    assert!(!has_attr(&with_long.model.meshes, "e0672_top", "atr_ude"));
    assert!(!has_attr(&with_long.model.meshes, "e0672_top", "atr_hij"));

    // Non-variant garment (e0908 top, IMC 0x3FF): loads cleanly without losing any submesh.
    let no_var = DressedEquipmentPiece {
        item_id: 908,
        item_name: "e0908".into(),
        model_main: 908 | (1 << 16),
        model_sub: 0,
        equip_slot_category: 4,
        stain_ids: [0, 0],
    };
    let (plain, _) = load_dressed_character_with_skeleton_from_resource(
        &mut game,
        &DressedCharacterLoadRequest::new(aura_m, "e0908").with_equipment(vec![no_var]),
    ).unwrap();
    assert!(plain.model.meshes.iter().any(|m| m.path.contains("e0908_top")));
}

#[test]
#[ignore = "requires XIV_GAME_DIR with retail FFXIV SqPack; scans all equipment and weapon items"]
fn retail_audit_imc_variant_mapping_across_all_items() {
    use crate::assets::Resource;
    use icexiv_data::{
        excel::{Exd, Exh, Language, Value},
        imc::Imc,
        mdl::Mdl,
    };
    let field_u64 = |v: Value<'_>| -> Option<u64> {
        match v {
            Value::UInt8(x) => Some(x as u64),
            Value::UInt16(x) => Some(x as u64),
            Value::UInt32(x) => Some(x as u64),
            Value::UInt64(x) => Some(x),
            Value::Int8(x) => Some(x as u64),
            Value::Int16(x) => Some(x as u64),
            Value::Int32(x) => Some(x as u64),
            Value::Int64(x) => Some(x as u64),
            _ => None,
        }
    };
    let game_dir = std::env::var("XIV_GAME_DIR").unwrap_or_else(|_| {
        format!("{}/LinuxGames/ffxiv/game", std::env::var("HOME").unwrap())
    });
    let mut game = crate::assets::SqPackResource::from_existing(&game_dir);
    let exh_bytes = game.read("exd/item.exh").expect("read exd/item.exh");
    let exh = Exh::parse(&exh_bytes).expect("parse exd/item.exh");
    let lang = if exh.languages().contains(&Language::ChineseSimplified) {
        Language::ChineseSimplified
    } else {
        exh.languages()[0]
    };

    let mut mdl_cache: HashMap<String, Option<Vec<String>>> = HashMap::new();
    let mut imc_cache: HashMap<String, Option<Vec<u8>>> = HashMap::new();
    let mut equip_affected = 0usize;
    let mut weapon_affected = 0usize;
    let mut unknown_variant_attrs = HashSet::new();

    for page_path in exh.page_paths("Item", lang).expect("item page paths") {
        let Ok(page_bytes) = game.read(&page_path) else { continue };
        let exd = Exd::parse(&page_bytes, &exh).expect("parse item exd");
        for row in exd.rows() {
            let slot_cat = row.field(17).ok().and_then(field_u64).unwrap_or(0) as u32;
            let main_raw = row.field(47).ok().and_then(field_u64).unwrap_or(0);
            let sub_raw = row.field(48).ok().and_then(field_u64).unwrap_or(0);
            if main_raw == 0 { continue; }
            if let Some(slot) = crate::assets::equipment_slot_info(slot_cat) {
                let model = crate::assets::PackedEquipmentModelId::from_raw(main_raw);
                if model.set_id == 0 { continue; }
                let part = crate::assets::imc_slot_offset(slot.abbreviation).unwrap() as u8;
                let imc_path = crate::assets::equipment_imc_path(model.set_id, slot.is_accessory);
                let imc_bytes = imc_cache
                    .entry(imc_path.clone())
                    .or_insert_with(|| game.read(&imc_path).ok());
                let imc_mask = imc_bytes
                    .as_deref()
                    .and_then(|b| Imc::parse(b).ok()?.entry(model.variant_id, part).ok())
                    .map(|e| e.raw_mask & 0x3FF);
                let mut affected = false;
                for race in [101u16, 201] {
                    let prefix = if slot.is_accessory { "accessory/a" } else { "equipment/e" };
                    let tag = if slot.is_accessory { 'a' } else { 'e' };
                    let path = format!("chara/{prefix}{:04}/model/c{race:04}{tag}{:04}_{}.mdl", model.set_id, model.set_id, slot.abbreviation);
                    let attrs = mdl_cache.entry(path.clone()).or_insert_with(|| {
                        game.read(&path).ok().and_then(|b| {
                            let mdl = Mdl::parse(&b).ok()?;
                            Some((0..mdl.attribute_count()).filter_map(|i| mdl.attribute(i).ok().map(|s| String::from_utf8_lossy(s).into_owned())).collect())
                        })
                    });
                    let Some(attrs) = attrs.as_ref() else { continue };
                    for name in attrs {
                        if name.starts_with("atr_") && name.len() == 8 && &name.as_bytes()[5..7] == b"v_" && crate::assets::imc_variant_attribute_bit(name).is_none() {
                            unknown_variant_attrs.insert(name.clone());
                        }
                    }
                    if let Some(mask) = imc_mask && mask != 0x3FF {
                        for (bit, name) in attrs.iter().enumerate() {
                            let old = (u32::from(mask) & (1u32 << bit)) != 0;
                            let new = crate::assets::is_attribute_enabled_by_imc(name, Some(mask));
                            if old != new {
                                affected = true;
                            }
                        }
                    }
                }
                if affected {
                    equip_affected += 1;
                }
            } else if crate::assets::is_weapon_equip_slot_category(slot_cat) {
                let mut affected = false;
                for raw in [main_raw, sub_raw] {
                    if raw == 0 { continue; }
                    let w = PackedModelId::from_raw(raw);
                    if w.model_id == 0 || w.body_id == 0 { continue; }
                    let path = format!("chara/weapon/w{:04}/obj/body/b{:04}/model/w{:04}b{:04}.mdl", w.model_id, w.body_id, w.model_id, w.body_id);
                    let imc_path = crate::assets::weapon_imc_path(w.model_id, w.body_id);
                    let attrs = mdl_cache.entry(path.clone()).or_insert_with(|| {
                        game.read(&path).ok().and_then(|b| {
                            let mdl = Mdl::parse(&b).ok()?;
                            Some((0..mdl.attribute_count()).filter_map(|i| mdl.attribute(i).ok().map(|s| String::from_utf8_lossy(s).into_owned())).collect())
                        })
                    });
                    let Some(attrs) = attrs.as_ref() else { continue };
                    let imc_bytes = imc_cache
                        .entry(imc_path.clone())
                        .or_insert_with(|| game.read(&imc_path).ok());
                    let imc_mask = imc_bytes
                        .as_deref()
                        .and_then(|b| Imc::parse(b).ok()?.entry(w.variant_id, 0).ok())
                        .map(|e| e.raw_mask & 0x3FF);
                    if let Some(mask) = imc_mask && mask != 0x3FF {
                        for (bit, name) in attrs.iter().enumerate() {
                            let old = (u32::from(mask) & (1u32 << bit)) != 0;
                            let new = crate::assets::is_attribute_enabled_by_imc(name, Some(mask));
                            if old != new {
                                affected = true;
                            }
                        }
                    }
                }
                if affected {
                    weapon_affected += 1;
                }
            }
        }
    }
    eprintln!("retail IMC audit: equip_affected={equip_affected} weapon_affected={weapon_affected}");
    assert!(unknown_variant_attrs.is_empty(), "unrecognized variant attributes: {unknown_variant_attrs:?}");
    assert!(equip_affected > 1500, "expected >1500 retail equipment items affected by old bug, got {equip_affected}");
    assert!(weapon_affected > 800, "expected >800 retail weapon items affected by old bug, got {weapon_affected}");
}

#[test]
#[ignore = "requires XIV_GAME_DIR with retail SqPack"]
fn retail_missing_and_loaded_slots_match_cached_visibility() {
    let mut game = crate::assets::SqPackResource::from_existing(std::env::var("XIV_GAME_DIR").unwrap());
    let customize = CharacterCustomize {
        race: 6, tribe: 11, age: 1, head: 1, hair: 1, height: 50, ..Default::default()
    };
    let gear = |id, model, slot| DressedEquipmentPiece {
        item_id: id, model_main: model, equip_slot_category: slot,
        model_sub: 0, item_name: format!("#{id}"), stain_ids: [0, 0],
    };
    for (top, dwn, missing) in [(131744, 65681, false), (0x1ffff, 0x1ffff, true)] {
        let request = DressedCharacterLoadRequest::new(customize, "slot-parity").with_equipment(vec![
            gear(30690, top, 4), gear(6976, dwn, 7),
        ]);
        let (merged, _) = load_dressed_character_with_skeleton_from_resource(&mut game, &request).unwrap();
        let cached = load_dressed_character_scene_from_resource(&mut game, &request).unwrap();
        assert_eq!(cached.pieces.len(), if missing { 0 } else { 2 });
        assert_eq!(merged.equipment_material_ranges.len(), cached.pieces.len());
        let plan = plan_dressed_concealment(&customize, &cached.body, &cached.pieces);
        assert_eq!(merged.hidden_body_attributes, plan.hidden_notes);

        let mut expected = Vec::new();
        for (i, mesh) in cached.body.meshes.iter().enumerate() {
            let hidden_by_name = mesh.submesh.as_ref().is_some_and(|s|
                s.attribute_names.iter().any(|name| plan.body_hidden_attributes.contains(name)));
            if !plan.body_hidden_meshes.contains(&i) && !hidden_by_name {
                expected.push((mesh.lod.level, mesh.path.as_str()));
            }
        }
        for piece in &cached.pieces {
            let (_, enabled) = plan.piece_enabled_attributes.iter()
                .find(|(id, _)| *id == (piece.equip_slot_category, piece.item_id)).unwrap();
            for mesh in &piece.model.meshes {
                if mesh.submesh.as_ref().is_none_or(|s| s.attribute_names.iter().all(|a| enabled.contains(a))) {
                    expected.push((mesh.lod.level, mesh.path.as_str()));
                }
            }
        }
        let actual: Vec<_> = merged.model.meshes.iter().map(|m| (m.lod.level, m.path.as_str())).collect();
        assert_eq!(actual, expected);
        for default in ["e0001_top", "e0001_dwn"] {
            assert_eq!(actual.iter().any(|(_, path)| path.contains(default)), missing);
        }
    }
}

#[test]
#[ignore = "verifies retail BodyType 3/4 NPCs and ankle-boot atr_sne visibility; requires XIV_GAME_DIR"]
fn retail_body_type_4_and_ankle_boot_visibility() {
    let mut game =
        crate::assets::SqPackResource::from_existing(std::env::var("XIV_GAME_DIR").unwrap());
    let gear = |id, model, slot| DressedEquipmentPiece {
        item_id: id,
        model_main: model,
        equip_slot_category: slot,
        model_sub: 0,
        item_name: format!("#{id}"),
        stain_ids: [0, 0],
    };

    // 1. Alisaie (1007684): Elezen F child c0604, Face=201 (head=200), Hair=201, e9061+e9059+e0007+e0004.
    let alisaie = CharacterCustomize {
        race: 2,
        gender: 1,
        age: 4,
        height: 255,
        tribe: 3,
        head: 200,
        hair: 201,
        highlight_type: 1,
        r_eye_color: 146,
        l_eye_color: 146,
        ear_muscle_tail_size: 50,
        tail_ears_type: 1,
        bust: 50,
        ..Default::default()
    };
    assert_eq!(alisaie.race_code(), 604);
    let alisaie_req = DressedCharacterLoadRequest::new(alisaie, "alisaie").with_equipment(vec![
        gear(1, 9061 | (1 << 16), 3),
        gear(2, 9059 | (1 << 16), 4),
        gear(3, 7 | (82 << 16), 7),
        gear(4, 4 | (150 << 16), 8),
    ]);
    let (alisaie_data, alisaie_skel) =
        load_dressed_character_with_skeleton_from_resource(&mut game, &alisaie_req)
            .expect("Alisaie c0604 dressed character must load cleanly");
    assert!(alisaie_skel.is_some());
    assert!(
        alisaie_data
            .model
            .meshes
            .iter()
            .any(|m| m.path.contains("c0604f0201_fac.mdl"))
    );
    assert!(
        alisaie_data
            .model
            .meshes
            .iter()
            .any(|m| m.path.contains("c0604h0201_hir.mdl"))
    );
    assert!(
        alisaie_data
            .model
            .meshes
            .iter()
            .any(|m| m.path.contains("c0604e9059_top.mdl"))
    );
    assert!(
        !alisaie_data
            .hidden_body_attributes
            .iter()
            .any(|n| n == "dwn-gear:atr_sne"),
        "ankle boot e0004 must NOT hide atr_sne shin: {:?}",
        alisaie_data.hidden_body_attributes
    );

    // 2. Alphinaud (1003053): Elezen M child c0504.
    let alphinaud = CharacterCustomize {
        race: 2,
        gender: 0,
        age: 4,
        height: 50,
        tribe: 3,
        head: 200,
        hair: 201,
        highlight_type: 1,
        r_eye_color: 146,
        l_eye_color: 146,
        ..Default::default()
    };
    assert_eq!(alphinaud.race_code(), 504);
    let alph_req = DressedCharacterLoadRequest::new(alphinaud, "alphinaud").with_equipment(vec![
        gear(1, 9062 | (1 << 16), 3),
        gear(2, 9059 | (1 << 16), 4),
    ]);
    let (alph_data, _) = load_dressed_character_with_skeleton_from_resource(&mut game, &alph_req)
        .expect("Alphinaud c0504 must load cleanly");
    assert!(
        alph_data
            .model
            .meshes
            .iter()
            .any(|m| m.path.contains("c0504f0201_fac.mdl"))
    );
    assert!(
        alph_data
            .model
            .meshes
            .iter()
            .any(|m| m.path.contains("c0504e9059_top.mdl"))
    );

    // 3. Gosetsu (1018057): Roegadyn M elder (age=3 -> c0901), Face=191 (head=190), Hair=201, e9128.
    let gosetsu = CharacterCustomize {
        race: 5,
        gender: 0,
        age: 3,
        height: 100,
        tribe: 10,
        head: 190,
        hair: 201,
        ..Default::default()
    };
    assert_eq!(gosetsu.race_code(), 901);
    let gos_req = DressedCharacterLoadRequest::new(gosetsu, "gosetsu").with_equipment(vec![
        gear(1, 9128 | (1 << 16), 4),
        gear(2, 9128 | (1 << 16), 5),
        gear(3, 9128 | (1 << 16), 7),
        gear(4, 9128 | (1 << 16), 8),
    ]);
    let (gos_data, _) = load_dressed_character_with_skeleton_from_resource(&mut game, &gos_req)
        .expect("Gosetsu c0901 elder must load cleanly");
    assert!(
        gos_data
            .model
            .meshes
            .iter()
            .any(|m| m.path.contains("c0901f0191_fac.mdl"))
    );
    assert!(
        gos_data
            .model
            .meshes
            .iter()
            .any(|m| m.path.contains("c0901e9128_top.mdl"))
    );

    // 4. Child Au Ra M (1024253): c1304 with Xaela Face=101 (head=100 -> f0101 fallback to f0001).
    let aura_child = CharacterCustomize {
        race: 6,
        gender: 0,
        age: 4,
        height: 50,
        tribe: 12,
        head: 100,
        hair: 4,
        ..Default::default()
    };
    assert_eq!(aura_child.race_code(), 1304);
    let aura_req = DressedCharacterLoadRequest::new(aura_child, "aura-child");
    let (aura_data, _) = load_dressed_character_with_skeleton_from_resource(&mut game, &aura_req)
        .expect("Child Au Ra c1304 with Xaela face 101 must load cleanly via f0001 fallback");
    assert!(
        aura_data
            .model
            .meshes
            .iter()
            .any(|m| m.path.contains("c1304f0001_fac.mdl"))
    );
}

#[test]
#[ignore = "verifies icexiv-db#16 (c0301 + e0009 mid glove) and icexiv-db#17 (c0604 + e9059 onesie) against retail SqPack; requires XIV_GAME_DIR"]
fn retail_issue_16_mid_glove_and_issue_17_onesie_visibility() {
    let game_dir = std::env::var("XIV_GAME_DIR").unwrap_or_else(|_| {
        format!("{}/LinuxGames/ffxiv/game", std::env::var("HOME").unwrap())
    });
    let mut game = crate::assets::SqPackResource::from_existing(&game_dir);
    let gear = |id, model, slot| DressedEquipmentPiece {
        item_id: id,
        model_main: model,
        equip_slot_category: slot,
        model_sub: 0,
        item_name: format!("#{id}"),
        stain_ids: [0, 0],
    };
    let has_attr = |meshes: &[ModelMesh], needle_path: &str, attr: &str| {
        meshes.iter().any(|m| {
            m.lod.level == 0
                && m.path.contains(needle_path)
                && m.submesh
                    .as_ref()
                    .is_some_and(|s| s.attribute_names.iter().any(|n| n == attr))
        })
    };

    // icexiv-db#16: Geierhard (#1000125, Highlander M c0301) with e0009 top v23 + mid glove v111 + dwn v76 + sho v155.
    let geierhard = CharacterCustomize {
        race: 1,
        gender: 0,
        age: 1,
        height: 50,
        tribe: 2,
        head: 0,
        hair: 1,
        ..Default::default()
    };
    assert_eq!(geierhard.race_code(), 301);
    let geierhard_req = DressedCharacterLoadRequest::new(geierhard, "geierhard-1000125")
        .with_equipment(vec![
            gear(4, 1507337, 4),  // e0009 top v23
            gear(5, 7274505, 5),  // e0009 glv v111 (HAND_HIDE_FOREARM=1, HAND_HIDE_ELBOW=0)
            gear(7, 4980745, 7),  // e0009 dwn v76
            gear(8, 10158089, 8), // e0009 sho v155
        ]);
    let (geierhard_data, _) =
        load_dressed_character_with_skeleton_from_resource(&mut game, &geierhard_req)
            .expect("Geierhard c0301 + e0009 must load cleanly");
    assert!(
        has_attr(&geierhard_data.model.meshes, "c0301e0009_top.mdl", "atr_ude"),
        "mid glove e0009 must preserve proximal upper arm atr_ude on c0301e0009_top.mdl"
    );
    assert!(
        !has_attr(&geierhard_data.model.meshes, "c0301e0009_top.mdl", "atr_hij"),
        "mid glove e0009 must hide distal forearm atr_hij on c0301e0009_top.mdl"
    );
    assert!(
        geierhard_data
            .hidden_body_attributes
            .iter()
            .any(|n| n == "top-gear:atr_hij"),
        "expected top-gear:atr_hij note, got {:?}",
        geierhard_data.hidden_body_attributes
    );
    assert!(
        !geierhard_data
            .hidden_body_attributes
            .iter()
            .any(|n| n == "top-gear:atr_ude"),
        "must not record top-gear:atr_ude for mid glove, got {:?}",
        geierhard_data.hidden_body_attributes
    );
    let geierhard_scene = load_dressed_character_scene_from_resource(&mut game, &geierhard_req)
        .expect("Geierhard scene load");
    let geierhard_plan =
        plan_dressed_concealment(&geierhard, &geierhard_scene.body, &geierhard_scene.pieces);
    assert_eq!(geierhard_data.hidden_body_attributes, geierhard_plan.hidden_notes);

    // icexiv-db#17: Alisaie (#1003054, Elezen F child c0604) with e9062 hood + e9059 full bodysuit
    // (BODY_SHOW_LEG=0, BODY_SHOW_HAND=0, LEG_SHOW_FOOT=0, BODY_SHOW_HEAD=1).
    let alisaie = CharacterCustomize {
        race: 2,
        gender: 1,
        age: 4,
        height: 255,
        tribe: 3,
        head: 200,
        hair: 201,
        highlight_type: 1,
        r_eye_color: 146,
        l_eye_color: 146,
        ear_muscle_tail_size: 50,
        tail_ears_type: 1,
        bust: 50,
        ..Default::default()
    };
    assert_eq!(alisaie.race_code(), 604);
    for (label, equipment) in [
        (
            "alisaie-onesie-only",
            vec![gear(3, 9062 | (1 << 16), 3), gear(4, 9059 | (1 << 16), 4)],
        ),
        (
            "alisaie-onesie-with-extra-slots",
            vec![
                gear(3, 9062 | (1 << 16), 3),
                gear(4, 9059 | (1 << 16), 4),
                gear(5, 9903 | (1 << 16), 5),
                gear(7, 9903 | (1 << 16), 7),
                gear(8, 9903 | (1 << 16), 8),
            ],
        ),
    ] {
        let req = DressedCharacterLoadRequest::new(alisaie, label).with_equipment(equipment);
        let (data, _) = load_dressed_character_with_skeleton_from_resource(&mut game, &req)
            .expect("Alisaie c0604 + e9059 + e9062 must load cleanly");
        assert!(
            data.model.meshes.iter().any(|m| m.path.contains("c0604e9059_top.mdl")),
            "{label}: onesie top must be present"
        );
        assert!(
            data.model.meshes.iter().any(|m| m.path.contains("c0604e9062_met.mdl")),
            "{label}: hood met must remain visible (BODY_SHOW_HEAD=1)"
        );
        for forbidden in ["e0001_top", "e0001_dwn", "e0001_sho", "e0000_sho", "e0000_glv", "e9903_"] {
            assert!(
                !data.model.meshes.iter().any(|m| m.path.contains(forbidden)),
                "{label}: onesie e9059 must hide {forbidden}, found in meshes"
            );
        }
        let scene = load_dressed_character_scene_from_resource(&mut game, &req)
            .expect("Alisaie scene load");
        let plan = plan_dressed_concealment(&alisaie, &scene.body, &scene.pieces);
        assert_eq!(data.hidden_body_attributes, plan.hidden_notes, "{label}");
        if label == "alisaie-onesie-with-extra-slots" {
            assert!(plan.hidden_pieces.contains(&(5, 5)), "{label}: glv piece hidden");
            assert!(plan.hidden_pieces.contains(&(7, 7)), "{label}: dwn piece hidden");
            assert!(plan.hidden_pieces.contains(&(8, 8)), "{label}: sho piece hidden");
        }
    }
}
