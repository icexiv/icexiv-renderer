use crate::assets::chara_assemble::CharacterCustomize;
use crate::assets::equipment_params::EquipmentParameterEntry;
use crate::assets::model::{LoadedModel, ModelBlendIndices, ModelBlendWeights, ModelBounds, ModelSubmeshInfo, PackedModelId, ModelMesh, ModelVertex};
use super::outfit::{DressedPieceModel, WEAPON_ATTACH_BONE_MAIN_HAND, WeaponAttachInfo, bake_weapon_attach, plan_dressed_concealment};


fn body_mesh(path: &str, material_name: &str) -> ModelMesh {
    ModelMesh {
        lod: Default::default(),
        path: path.to_string(),
        part_index: 0,
        mesh_category: None,
        submesh: None,
        shape_influences: Vec::new(),
        shape_targets: Vec::new(),
        material_index: 0,
        material_slot: 0,
        material_name: material_name.to_string(),
        color: [1.0, 1.0, 1.0],
        bone_table: None,
        vertices: Vec::new(),
        indices: Vec::new(),
    }
}

fn mesh_with_attributes(path: &str, material_name: &str, names: &[&str]) -> ModelMesh {
    let mut mesh = body_mesh(path, material_name);
    mesh.submesh = Some(ModelSubmeshInfo {
        index: 0,
        table_index: 0,
        imc_attribute_mask: None,
        attribute_index_mask: if names.is_empty() {
            0
        } else {
            (1 << names.len()) - 1
        },
        attribute_index_mask_hex: String::new(),
        attribute_names: names.iter().map(|name| name.to_string()).collect(),
        bone_start_index: 0,
        bone_count: 0,
    });
    mesh
}

fn piece_model(meshes: Vec<ModelMesh>) -> LoadedModel {
    LoadedModel {
        item_id: 1,
        item_name: "piece".to_string(),
        model_main: PackedModelId::from_raw(0),
        model_sub: None,
        stain_ids: [0, 0],
        load_diagnostics: Vec::new(),
        loaded_paths: Vec::new(),
        bounds: ModelBounds::default(),
        materials: Vec::new(),
        textures: Vec::new(),
        meshes,
    }
}

fn piece(
    equip_slot_category: u32,
    eqp_raw: u64,
    imc_mask: Option<u16>,
    meshes: Vec<ModelMesh>,
) -> DressedPieceModel {
    DressedPieceModel {
        item_id: u32::from(equip_slot_category),
        item_name: format!("piece-{equip_slot_category}"),
        equip_slot_category,
        is_accessory: equip_slot_category >= 9,
        stain_ids: [0, 0],
        imc_mask,
        eqp: (eqp_raw != 0).then(|| EquipmentParameterEntry { raw: eqp_raw }),
        attach: None,
        model: std::rc::Rc::new(piece_model(meshes)),
    }
}

fn eqp_bits(bits: &[u8]) -> u64 {
    bits.iter().fold(0_u64, |raw, bit| raw | (1 << bit))
}

/// 指定 race 的捏脸夹具（race byte：1 中原、4 猫魅、6 敖龙、8 维埃拉）。
fn customize(race: u8) -> CharacterCustomize {
    CharacterCustomize {
        race,
        ..Default::default()
    }
}

#[test]
fn concealment_plan_hides_body_regions_and_gates_piece_attributes() {
    let body = piece_model(vec![
        body_mesh("chara/equipment/e0001_top/top_cloth.mdl", "a0001"),
        mesh_with_attributes(
            "chara/equipment/e0001_top/top_skin.mdl",
            "b0001",
            &["atr_nek", "atr_ude"],
        ),
        mesh_with_attributes(
            "chara/equipment/e0001_dwn/dwn_skin.mdl",
            "b0001",
            &["atr_hiz"],
        ),
        body_mesh("chara/equipment/e0001_dwn/dwn_cloth.mdl", "a0001"),
        body_mesh("chara/equipment/e0000_sho/sho.mdl", "a0001"),
        mesh_with_attributes(
            "chara/human/c0101/obj/hair/h0001/h0001.mdl",
            "b0001",
            &["atr_top"],
        ),
    ]);
    // top：遮颈（atr_nek）；dwn 带 atr_leg 变体位；sho 触发裤脚塞靴。
    let pieces = vec![
        piece(
            4,
            eqp_bits(&[
                EquipmentParameterEntry::BODY_HIDE_GORGET,
                EquipmentParameterEntry::BODY_SHOW_LEG,
                EquipmentParameterEntry::BODY_SHOW_HAND,
                EquipmentParameterEntry::BODY_SHOW_HEAD,
            ]),
            None,
            Vec::new(),
        ),
        piece(
            7,
            0,
            None,
            vec![mesh_with_attributes(
                "chara/equipment/d0001e0007/dwn.mdl",
                "a0001",
                &["atr_leg", "atr_knk"],
            )],
        ),
        piece(8, 0, None, Vec::new()),
    ];

    let plan = plan_dressed_concealment(&customize(6), &body, &pieces);

    assert_eq!(plan.body_hidden_meshes, vec![0, 1, 2, 3, 4]);
    assert!(plan.body_hidden_attributes.is_empty());
    // dwn 件启用名单：IMC 缺失全启用，但 sho 在身去除 atr_leg。
    let dwn_enabled = plan
        .piece_enabled_attributes
        .iter()
        .find(|((slot, _), _)| *slot == 7)
        .map(|(_, names)| names.clone())
        .unwrap();
    assert_eq!(dwn_enabled, vec!["atr_knk".to_string()]);
    assert!(plan.hidden_notes.contains(&"top:body".to_string()));
    assert!(plan.hidden_notes.contains(&"dwn:body".to_string()));
    assert!(plan.hidden_notes.contains(&"dwn-gear:atr_leg".to_string()));
}

#[test]
fn replaced_default_slots_match_cached_plan_and_keep_explicit_e0001() {
    use super::outfit::{DressedPieceLoad, apply_dressed_visibility};
    let customize = customize(6);
    for (slot, tag) in [(4, "top"), (7, "dwn")] {
        let path = format!("chara/equipment/e0001/model/c1301e0001_{tag}.mdl");
        let mut defaults = vec![body_mesh(&path, "cloth"), body_mesh(&path, "b0001")];
        let mut lod = defaults[1].clone();
        lod.lod.level = 1;
        defaults.push(lod);
        let body = piece_model(defaults.clone());
        let mut explicit = defaults.clone();
        for mesh in &mut explicit {
            mesh.material_slot = 12;
        }
        let worn = piece(slot, 0, None, explicit.clone());
        let plan = plan_dressed_concealment(&customize, &body, &[worn]);
        assert_eq!(plan.body_hidden_meshes, [0, 1, 2]);
        assert!(plan.hidden_pieces.is_empty());
        let mut merged = defaults.clone();
        merged.extend(explicit.clone());
        let loaded = DressedPieceLoad {
            item_id: slot, equip_slot_category: slot, is_accessory: false,
            mesh_start: 3, mesh_end: 6, material_start: 0, material_end: 0,
            imc_mask: None, eqp: None,
        };
        let notes = apply_dressed_visibility(&mut merged, 3, &[loaded], &customize);
        assert_eq!(notes, plan.hidden_notes);
        assert_eq!(merged, explicit);
        let mut merged = defaults.clone();
        let empty = plan_dressed_concealment(&customize, &body, &[]);
        assert!(empty.body_hidden_meshes.is_empty());
        apply_dressed_visibility(&mut merged, 3, &[], &customize);
        assert_eq!(merged, defaults);
    }
}

#[test]
fn concealment_plan_without_equipment_hides_nothing() {
    let body = piece_model(vec![
        body_mesh("chara/equipment/e0001_top/top_cloth.mdl", "a0001"),
        mesh_with_attributes(
            "chara/human/c0101/obj/hair/h0001/h0001.mdl",
            "b0001",
            &["atr_top"],
        ),
    ]);

    let plan = plan_dressed_concealment(&customize(6), &body, &[]);

    assert!(plan.body_hidden_meshes.is_empty());
    assert!(plan.body_hidden_attributes.is_empty());
    assert!(plan.piece_enabled_attributes.is_empty());
    assert!(plan.hidden_notes.is_empty());
}

#[test]
fn facewear_coexists_with_helmet_without_triggering_head_eqp_concealment() {
    use EquipmentParameterEntry as E;
    let body = piece_model(vec![
        mesh_with_attributes(
            "chara/human/c0101/obj/hair/h0001/h0001.mdl",
            "b0001",
            &["atr_top"],
        ),
        mesh_with_attributes(
            "chara/human/c0101/obj/face/f0001/f0001.mdl",
            "b0001",
            &["atr_mim"],
        ),
    ]);
    let helmet = piece(
        3,
        eqp_bits(&[E::HEAD_HIDE_SCALP]),
        None,
        vec![body_mesh("chara/equipment/e0001/model/c0101e0001_met.mdl", "met")],
    );
    let mut facewear = piece(
        crate::assets::model::EQUIP_SLOT_CATEGORY_FACEWEAR,
        0,
        None,
        vec![body_mesh("chara/equipment/e6014/model/c0101e6014_met.mdl", "fw")],
    );
    facewear.is_accessory = false;
    facewear.eqp = None;

    // Facewear alone never hides hair/ears.
    let fw_only = plan_dressed_concealment(&customize(1), &body, std::slice::from_ref(&facewear));
    assert!(fw_only.body_hidden_meshes.is_empty());
    assert!(fw_only.body_hidden_attributes.is_empty());
    assert!(fw_only.hidden_pieces.is_empty());

    // Helmet + facewear coexist: helmet applies its own EQP without hiding facewear.
    let both = plan_dressed_concealment(&customize(1), &body, &[helmet.clone(), facewear.clone()]);
    assert!(both.body_hidden_attributes.contains(&"atr_top".to_string()));
    assert!(both.hidden_pieces.is_empty());

    // Full-head mascot body (BODY_SHOW_HEAD off) hides both met and facewear.
    let mascot_top = piece(4, eqp_bits(&[E::BODY_SHOW_LEG]), None, vec![]);
    let hidden = plan_dressed_concealment(&customize(1), &body, &[helmet, mascot_top, facewear]);
    assert!(hidden.hidden_pieces.contains(&(3, 3)));
    assert!(hidden.hidden_pieces.contains(&(100, 100)));
    assert!(hidden.hidden_notes.contains(&"facewear:gear".to_string()));
}

#[test]
fn concealment_plan_maps_imc_variant_bits_to_enabled_names() {
    // IMC 0x3FE (bit 0 = 0 -> atr_tv_a 隐藏, bit 1 = 1 -> atr_tv_b 启用)：
    // MDL 本地序把非变体位 atr_lod 放在 bit 0、atr_tv_b 放在 bit 1、atr_tv_a 放在 bit 2。
    let piece = piece(
        4,
        0,
        Some(0x3FE),
        vec![mesh_with_attributes(
            "chara/equipment/e0672/model/c0201e0672_top.mdl",
            "a0001",
            &["atr_lod", "atr_tv_b", "atr_tv_a", "atr_ude"],
        )],
    );

    let plan = plan_dressed_concealment(
        &customize(6),
        &piece_model(Vec::new()),
        std::slice::from_ref(&piece),
    );

    assert_eq!(
        plan.piece_enabled_attributes,
        vec![(
            (4, 4),
            vec![
                "atr_lod".to_string(),
                "atr_tv_b".to_string(),
                "atr_ude".to_string(),
            ]
        )]
    );
}

#[test]
fn glove_cuff_uses_body_eqp_for_its_length_independently_of_imc() {
    use EquipmentParameterEntry as E;
    let glove = piece(
        5,
        eqp_bits(&[E::HAND_HIDE_ELBOW]),
        Some(0),
        vec![mesh_with_attributes("glv.mdl", "glove", &["atr_arm", "atr_gv_a"])],
    );
    for (hide, shown) in [(E::BODY_HIDE_SHORT_GLOVES, false), (E::BODY_HIDE_LONG_GLOVES, true)] {
        let top = piece(4, eqp_bits(&[E::BODY_SHOW_HAND, hide]), None, vec![]);
        let plan = plan_dressed_concealment(
            &customize(6), &piece_model(vec![]), &[glove.clone(), top],
        );
        let enabled = &plan.piece_enabled_attributes[0].1;
        assert_eq!(enabled.iter().any(|name| name == "atr_arm"), shown);
        assert!(!enabled.iter().any(|name| name == "atr_gv_a"));
    }
}

#[test]
fn concealment_plan_hides_all_hair_when_head_piece_demands_it() {
    let body = piece_model(vec![
        body_mesh("chara/human/c0101/obj/hair/h0001/h0001.mdl", "b0001"),
        mesh_with_attributes(
            "chara/human/c0101/obj/hair/h0001/bang.mdl",
            "b0001",
            &["atr_top"],
        ),
    ]);
    let met = piece(
        3,
        eqp_bits(&[EquipmentParameterEntry::HEAD_HIDE_HAIR]),
        None,
        Vec::new(),
    );

    let plan = plan_dressed_concealment(&customize(6), &body, std::slice::from_ref(&met));

    assert_eq!(plan.body_hidden_meshes, vec![0, 1]);
    assert!(plan.hidden_notes.contains(&"hair:all".to_string()));
}

#[test]
fn concealment_plan_gates_earring_piece_by_race_group() {
    use EquipmentParameterEntry as E;
    let earring_meshes = || {
        vec![body_mesh(
            "chara/accessory/a0043/model/c1301a0043_ear.mdl",
            "a0001",
        )]
    };
    // 敖龙（耳饰位 49）：met 清 49 → 耳饰件整件隐藏。
    let met = piece(
        3,
        eqp_bits(&[E::HEAD_SHOW_EARRINGS_HYUR_ROE]),
        None,
        Vec::new(),
    );
    let earring = piece(9, 0, None, earring_meshes());
    let plan =
        plan_dressed_concealment(&customize(6), &piece_model(Vec::new()), &[met, earring]);
    assert_eq!(plan.hidden_pieces, vec![(9, 9)]);
    assert!(plan.hidden_notes.contains(&"ear:gear".to_string()));

    // 中原（耳饰位 46）：同一 met（置 46）→ 显示。
    let met = piece(
        3,
        eqp_bits(&[E::HEAD_SHOW_EARRINGS_HYUR_ROE]),
        None,
        Vec::new(),
    );
    let earring = piece(9, 0, None, earring_meshes());
    let plan =
        plan_dressed_concealment(&customize(1), &piece_model(Vec::new()), &[met, earring]);
    assert!(plan.hidden_pieces.is_empty());

    // 无 met（BodyShowHead 未关）→ 显示。
    let earring = piece(9, 0, None, earring_meshes());
    let plan = plan_dressed_concealment(&customize(6), &piece_model(Vec::new()), &[earring]);
    assert!(plan.hidden_pieces.is_empty());
}

#[test]
fn concealment_plan_ear_geometry_by_race_mechanism() {
    use EquipmentParameterEntry as E;
    // 敖龙角：脸部 atr_hrn 进入隐藏名单；其余脸部名保留。
    let body = piece_model(vec![
        mesh_with_attributes(
            "chara/human/c1401/obj/face/f0001/fac.mdl",
            "b0001",
            &["atr_kao", "atr_hrn"],
        ),
        mesh_with_attributes(
            "chara/human/c1401/obj/face/f0001/horn.mdl",
            "b0001",
            &["atr_hrn"],
        ),
    ]);
    let met = piece(3, eqp_bits(&[E::HEAD_HIDE_SCALP]), None, Vec::new());
    let plan = plan_dressed_concealment(&customize(6), &body, std::slice::from_ref(&met));
    assert_eq!(plan.body_hidden_attributes, vec!["atr_hrn".to_string()]);
    assert!(plan.body_hidden_meshes.is_empty());
    assert!(plan.hidden_notes.contains(&"face:atr_hrn".to_string()));

    // 维埃拉耳：zear 网格整网格隐藏。
    let body = piece_model(vec![body_mesh(
        "chara/human/c1801/obj/zear/z0001/model/c1801z0001_zer.mdl",
        "a0001",
    )]);
    let met = piece(3, eqp_bits(&[E::HEAD_HIDE_SCALP]), None, Vec::new());
    let plan = plan_dressed_concealment(&customize(8), &body, std::slice::from_ref(&met));
    assert_eq!(plan.body_hidden_meshes, vec![0]);
    assert!(plan.hidden_notes.contains(&"zear:all".to_string()));

    // 猫魅耳：无 attribute 隔离 → 仅诊断。
    let body = piece_model(vec![body_mesh(
        "chara/human/c0801/obj/face/f0001/fac.mdl",
        "b0001",
    )]);
    let met = piece(3, eqp_bits(&[E::HEAD_HIDE_SCALP]), None, Vec::new());
    let plan = plan_dressed_concealment(&customize(4), &body, std::slice::from_ref(&met));
    assert!(plan.body_hidden_meshes.is_empty());
    assert!(plan.body_hidden_attributes.is_empty());
    assert!(
        plan.hidden_notes
            .contains(&"face:ear-miqo-unsupported".to_string())
    );
}

#[test]
fn concealment_plan_body_show_head_clear_hides_face_and_drives_head_rules() {
    use EquipmentParameterEntry as E;
    // 全身套装（top 清 BodyShowHead + 置 41/42）：脸部/头发整体隐藏。
    let body = piece_model(vec![
        mesh_with_attributes(
            "chara/human/c1401/obj/face/f0001/fac.mdl",
            "b0001",
            &["atr_kao"],
        ),
        body_mesh("chara/human/c1401/obj/hair/h0001/h0001.mdl", "a0001"),
    ]);
    let top = piece(
        4,
        eqp_bits(&[E::HEAD_HIDE_SCALP, E::HEAD_HIDE_HAIR]),
        None,
        Vec::new(),
    );
    let plan = plan_dressed_concealment(&customize(6), &body, std::slice::from_ref(&top));
    assert_eq!(plan.body_hidden_meshes, vec![0, 1]);
    assert!(plan.hidden_notes.contains(&"face:all".to_string()));
    assert!(plan.hidden_notes.contains(&"hair:all".to_string()));

    // top 清 BodyShowHead 且头发位全清：met 的 HEAD_HIDE_HAIR 不再生效。
    let body = piece_model(vec![body_mesh(
        "chara/human/c1401/obj/hair/h0001/h0001.mdl",
        "a0001",
    )]);
    let top = piece(4, eqp_bits(&[E::BODY_SHOW_LEG]), None, Vec::new());
    let met = piece(3, eqp_bits(&[E::HEAD_HIDE_HAIR]), None, Vec::new());
    let plan = plan_dressed_concealment(&customize(6), &body, &[top, met]);
    assert!(plan.body_hidden_meshes.is_empty());
    assert_eq!(plan.hidden_pieces, vec![(3, 3)]);
}

#[test]
fn concealment_plan_tail_gated_by_top_or_leg_entry() {
    use EquipmentParameterEntry as E;
    let tail_body = || {
        piece_model(vec![body_mesh(
            "chara/human/c0801/obj/tail/t0001/model/c0801t0001_til.mdl",
            "b0001",
        )])
    };
    // top 清 ShowTail → 尾隐藏。
    let top = piece(
        4,
        eqp_bits(&[E::BODY_SHOW_LEG, E::LEG_SHOW_TAIL]),
        None,
        Vec::new(),
    );
    let plan =
        plan_dressed_concealment(&customize(4), &tail_body(), std::slice::from_ref(&top));
    assert_eq!(plan.body_hidden_meshes, vec![0]);
    assert!(plan.hidden_notes.contains(&"tail:all".to_string()));

    // top 置 13、dwn 清 22 → 任一关闭即藏。
    let top = piece(
        4,
        eqp_bits(&[E::BODY_SHOW_TAIL, E::BODY_SHOW_LEG]),
        None,
        Vec::new(),
    );
    let dwn = piece(7, eqp_bits(&[E::LEG_SHOW_FOOT]), None, Vec::new());
    let plan = plan_dressed_concealment(&customize(4), &tail_body(), &[top, dwn]);
    assert_eq!(plan.body_hidden_meshes, vec![0]);

    // 两件都置位 → 保留；无尾种族（中原）位全清也不藏。
    let top = piece(
        4,
        eqp_bits(&[E::BODY_SHOW_TAIL, E::BODY_SHOW_LEG]),
        None,
        Vec::new(),
    );
    let dwn = piece(7, eqp_bits(&[E::LEG_SHOW_TAIL]), None, Vec::new());
    let plan = plan_dressed_concealment(&customize(4), &tail_body(), &[top, dwn]);
    assert!(plan.body_hidden_meshes.is_empty());
    let top = piece(4, eqp_bits(&[]), None, Vec::new());
    let plan =
        plan_dressed_concealment(&customize(1), &tail_body(), std::slice::from_ref(&top));
    assert!(plan.body_hidden_meshes.is_empty());
}

#[test]
fn concealment_plan_skips_weapon_pieces() {
    // 武器件不参与遮蔽：不进 piece_enabled_attributes（渲染层全显示），
    // 也不影响身体隐藏（武器槽位无任何 EQP 遮蔽位）。
    let body = piece_model(vec![body_mesh(
        "chara/equipment/e0001_top/top_cloth.mdl",
        "a0001",
    )]);
    let mut weapon = piece(
        1,
        0,
        None,
        vec![mesh_with_attributes(
            "chara/weapon/w0001/obj/body/b0001/model/w0001b0001.mdl",
            "a0001",
            &["atr_wp"],
        )],
    );
    weapon.attach = Some(WeaponAttachInfo::default());

    let plan = plan_dressed_concealment(&customize(6), &body, std::slice::from_ref(&weapon));

    assert!(plan.body_hidden_meshes.is_empty());
    assert!(plan.body_hidden_attributes.is_empty());
    assert!(plan.piece_enabled_attributes.is_empty());
    assert!(plan.hidden_notes.is_empty());
}

#[test]
fn weapon_attach_bake_forces_single_joint_and_reports_articulation() {
    let skinned_vertex = |first: u8, second: u8, w2: f32| ModelVertex {
        position: [0.0; 3],
        blend_weights: Some(ModelBlendWeights {
            count: 2,
            values: [1.0 - w2, w2, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        }),
        blend_indices: Some(ModelBlendIndices {
            count: 2,
            values: [first, second, 0, 0, 0, 0, 0, 0],
        }),
        normal: [0.0, 1.0, 0.0],
        uv0: [0.0; 2],
        uv1: [0.0; 2],
        uv2: [0.0; 2],
        uv3: [0.0; 2],
        texcoord2: None,
        texcoord5: None,
        bitangent: [0.0; 4],
        normal1: None,
        bitangent1: None,
        color: [0.0; 4],
        color1: None,
        flow0: None,
        flow1: None,
    };
    let mut meshes = vec![
        // 刚性网格：全部顶点只引用骨 0（即使 bone table 有多根骨）。
        body_mesh("w_rigid", "a"),
        // 内部可动网格：顶点蒙皮到骨 0+1（单骨化丢失内部动画）。
        {
            let mut mesh = body_mesh("w_articulated", "a");
            mesh.vertices = vec![skinned_vertex(0, 1, 0.25), skinned_vertex(0, 0, 0.0)];
            mesh
        },
    ];

    let articulated = bake_weapon_attach(&mut meshes, WEAPON_ATTACH_BONE_MAIN_HAND);

    assert_eq!(articulated, 1, "only the multi-bone mesh is reported");
    for mesh in &meshes {
        let bone_table = mesh.bone_table.as_ref().expect("bone table baked");
        assert_eq!(bone_table.bone_count, 1);
        assert_eq!(
            bone_table.bone_names,
            vec![Some(WEAPON_ATTACH_BONE_MAIN_HAND.to_string())]
        );
        for vertex in &mesh.vertices {
            let weights = vertex.blend_weights.expect("weights forced");
            let indices = vertex.blend_indices.expect("indices forced");
            assert_eq!(weights.count, 1);
            assert_eq!(weights.values[0], 1.0);
            assert!(weights.values[1..].iter().all(|weight| *weight == 0.0));
            assert_eq!(indices.count, 1);
            assert!(indices.values.iter().all(|index| *index == 0));
        }
    }
}

#[test]
fn merged_and_cached_outfits_agree_on_variants_cuffs_and_boots() {
    use super::outfit::{DressedPieceLoad, apply_dressed_visibility};
    use EquipmentParameterEntry as E;

    let customize = customize(6);
    let mut defaults = Vec::new();
    for level in 0..3 {
        for (slot, attr) in [("top", "atr_ude"), ("dwn", "atr_sne")] {
            let mut mesh = mesh_with_attributes(&format!("e0001_{slot}"), "b0001", &[attr]);
            mesh.lod.level = level;
            defaults.push(mesh);
        }
    }
    let body = piece_model(defaults);
    let attributes = |path: &str, names: &[&str]| {
        names
            .iter()
            .map(|name| mesh_with_attributes(path, "b0001", &[name]))
            .collect()
    };
    let short = eqp_bits(&[E::HAND_HIDE_ELBOW]);
    let mid = eqp_bits(&[E::HAND_HIDE_FOREARM]);
    let long = eqp_bits(&[E::HAND_HIDE_ELBOW, E::HAND_HIDE_FOREARM]);
    let ankle = eqp_bits(&[E::FOOT_HIDE_ANKLE, E::FOOT_HIDE_KNEE]);
    let calf = eqp_bits(&[E::FOOT_HIDE_ANKLE, E::FOOT_HIDE_CALF]);
    let boots = eqp_bits(&[E::FOOT_HIDE_ANKLE, E::FOOT_HIDE_CALF, E::FOOT_HIDE_KNEE]);
    for (item, variant, letter) in [(30690, 0x3fe, "atr_tv_b"), (30685, 0x3fd, "atr_tv_a")] {
        for glove in [short, mid, long] {
            for shoe in [0, ankle, calf, boots] {
                let mut top = piece(
                    4,
                    eqp_bits(&[E::BODY_SHOW_HAND, E::BODY_SHOW_LEG, E::BODY_SHOW_HEAD]),
                    Some(variant),
                    attributes("e0672_top", &["atr_tv_a", "atr_tv_b", "atr_ude", "atr_hij"]),
                );
                top.item_id = item;
                let pieces = [
                    top,
                    piece(5, glove, None, attributes("glove", &["atr_arm"])),
                    piece(
                        7,
                        0,
                        None,
                        attributes("skirt", &["atr_leg", "atr_sne", "atr_hiz"]),
                    ),
                    piece(8, shoe, None, vec![body_mesh("shoe", "cloth")]),
                ];
                let plan = plan_dressed_concealment(&customize, &body, &pieces);
                assert_eq!(plan.body_hidden_meshes, (0..6).collect::<Vec<_>>());
                assert!(plan.body_hidden_attributes.is_empty());
                let mut merged = body.meshes.clone();
                let mut ranges = Vec::new();
                let mut visible = Vec::new();
                for piece in &pieces {
                    let start = merged.len();
                    merged.extend_from_slice(&piece.model.meshes);
                    ranges.push(DressedPieceLoad {
                        item_id: piece.item_id,
                        equip_slot_category: piece.equip_slot_category,
                        is_accessory: false,
                        imc_mask: piece.imc_mask,
                        eqp: piece.eqp,
                        material_start: 0,
                        material_end: 0,
                        mesh_start: start,
                        mesh_end: merged.len(),
                    });
                    let key = (piece.equip_slot_category, piece.item_id);
                    let (_, enabled) = plan
                        .piece_enabled_attributes
                        .iter()
                        .find(|(k, _)| *k == key)
                        .unwrap();
                    visible.extend(
                        piece
                            .model
                            .meshes
                            .iter()
                            .filter(|mesh| {
                                mesh.submesh.as_ref().is_none_or(|s| {
                                    s.attribute_names.iter().all(|a| enabled.contains(a))
                                })
                            })
                            .cloned(),
                    );
                }
                let notes =
                    apply_dressed_visibility(&mut merged, body.meshes.len(), &ranges, &customize);
                assert_eq!(notes, plan.hidden_notes);
                assert_eq!(merged, visible);
                let names: Vec<_> = merged
                    .iter()
                    .filter_map(|m| m.submesh.as_ref())
                    .flat_map(|s| s.attribute_names.iter().map(String::as_str))
                    .collect();
                let mut expected = vec![letter];
                if glove == short {
                    expected.extend(["atr_ude", "atr_hij"]);
                } else if glove == mid {
                    expected.push("atr_ude");
                }
                expected.push("atr_arm");
                if shoe == 0 || shoe == ankle {
                    expected.extend(["atr_sne", "atr_hiz"]);
                } else if shoe == calf {
                    expected.push("atr_hiz");
                }
                assert_eq!(names, expected);
            }
        }
    }
}
