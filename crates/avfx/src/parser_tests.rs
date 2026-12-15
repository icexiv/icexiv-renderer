use super::*;

#[test]
fn element_target_matrix_applies_each_euler_axis_before_local_translation() {
    let point = VfxBindPoint {
        id: 3,
        parent_bone: None,
        translate: [4.0, -5.0, 6.0],
        rotate: [0.7, -0.4, 1.2],
    };
    let (sx, cx) = point.rotate[0].sin_cos();
    let (sy, cy) = point.rotate[1].sin_cos();
    let (sz, cz) = point.rotate[2].sin_cos();
    let input = [1.2, -0.4, 0.8];
    let x = [
        input[0],
        cx * input[1] - sx * input[2],
        sx * input[1] + cx * input[2],
    ];
    let y = [cy * x[0] + sy * x[2], x[1], -sy * x[0] + cy * x[2]];
    let rotated = [cz * y[0] - sz * y[1], sz * y[0] + cz * y[1], y[2]];
    let matrix = point.local_matrix();
    for row in 0..3 {
        let actual = matrix[row] * input[0]
            + matrix[4 + row] * input[1]
            + matrix[8 + row] * input[2]
            + matrix[12 + row];
        assert!((actual - rotated[row] - point.translate[row]).abs() < 1e-5);
    }
}


fn block(name: &str, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut reversed: Vec<u8> = name.bytes().collect();
    while reversed.len() < 4 {
        reversed.push(b' ');
    }
    reversed.reverse();
    out.extend_from_slice(&reversed[..4]);
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(payload);
    while out.len() % 4 != 0 {
        out.push(0);
    }
    out
}

fn u32_block(name: &str, value: u32) -> Vec<u8> {
    block(name, &value.to_le_bytes())
}

fn i32_block(name: &str, value: i32) -> Vec<u8> {
    u32_block(name, value as u32)
}

fn container(name: &str, children: Vec<Vec<u8>>) -> Vec<u8> {
    block(name, &children.concat())
}

fn key_bytes(time: i16, interpolation: u16, x: f32, y: f32, z: f32) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&time.to_le_bytes());
    out.extend_from_slice(&interpolation.to_le_bytes());
    out.extend_from_slice(&x.to_le_bytes());
    out.extend_from_slice(&y.to_le_bytes());
    out.extend_from_slice(&z.to_le_bytes());
    out
}

/// 单轴曲线容器（KeyC/BvPr/BvPo/RanT/Keys）。
fn curve(name: &str, keys: Vec<Vec<u8>>, post_behavior: u32) -> Vec<u8> {
    container(
        name,
        vec![
            u32_block("KeyC", keys.len() as u32),
            u32_block("BvPr", BEHAVIOR_CONST),
            u32_block("BvPo", post_behavior),
            u32_block("RanT", 0),
            block("Keys", &keys.concat()),
        ],
    )
}

/// 三轴曲线容器：x/y/z 各自的键列表（None = 轴缺省）。
fn curve3(
    name: &str,
    x: Option<Vec<Vec<u8>>>,
    y: Option<Vec<Vec<u8>>>,
    z: Option<Vec<Vec<u8>>>,
) -> Vec<u8> {
    let mut children = vec![u32_block("ACT", 0), u32_block("ACTR", 0)];
    for (axis, keys) in [("X", x), ("Y", y), ("Z", z)] {
        if let Some(keys) = keys {
            children.push(curve(axis, keys, 0));
        }
    }
    container(name, children)
}

/// 颜色曲线容器（RGB/A/Bri 子曲线）。
fn color_curve(
    name: &str,
    rgb: Vec<Vec<u8>>,
    alpha: Option<Vec<Vec<u8>>>,
    brightness: Option<Vec<Vec<u8>>>,
) -> Vec<u8> {
    let mut children = vec![curve("RGB", rgb, 0)];
    if let Some(alpha) = alpha {
        children.push(curve("A", alpha, 0));
    }
    if let Some(brightness) = brightness {
        children.push(curve("Bri", brightness, 0));
    }
    container(name, children)
}

fn scheduler_item(enabled: u32, start: i32, timeline: i32) -> Vec<u8> {
    vec![
        u32_block("bEna", enabled),
        i32_block("StTm", start),
        i32_block("TlNo", timeline),
    ]
    .concat()
}

#[test]
fn scheduler_enable_uses_compiled_low_two_bits() {
    for (raw, enabled) in [
        (0, false),
        (1, true),
        (2, true),
        (3, true),
        (4, false),
        (5, true),
        (65536, false),
        (u32::MAX, true),
    ] {
        let bytes = container(
            "AVFX",
            vec![container(
                "Schd",
                vec![
                    u32_block("ItCn", 1),
                    container("Item", vec![scheduler_item(raw, 0, 0)]),
                    u32_block("TrCn", 1),
                    container("Trgr", vec![scheduler_item(raw, 0, 0)]),
                ],
            )],
        );
        let file = AvfxFile::parse(&bytes).unwrap();
        assert_eq!(
            file.schedulers[0].items[0].enabled, enabled,
            "ordinary raw {raw}"
        );
        assert_eq!(
            file.schedulers[0].triggers[0].enabled, enabled,
            "trigger raw {raw}"
        );
    }
}

#[test]
#[ignore = "CPU: generate original Scheduler mapping/count reader observations first"]
fn compare_original_scheduler_mapping_parser() {
    use serde_json::{Value, json};
    let output =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/weapon-vfx-audit");
    let original: Value = serde_json::from_slice(
        &std::fs::read(output.join("scheduler-ordinary-client-probe.json")).unwrap(),
    )
    .unwrap();
    let cases = original["packingCases"].as_array().unwrap();
    for (ordinal, case) in cases.iter().enumerate() {
        let enabled = case["enabledRaw"].as_i64().unwrap() as u32;
        let start = case["startRaw"].as_i64().unwrap() as i32;
        let timeline = case["timelineRaw"].as_i64().unwrap() as i32;
        let bytes = container(
            "AVFX",
            vec![container(
                "Schd",
                vec![
                    u32_block("ItCn", 1),
                    container("Item", vec![scheduler_item(enabled, start, timeline)]),
                    u32_block("TrCn", 12),
                    container("Trgr", vec![scheduler_item(enabled, start, timeline); 12]),
                ],
            )],
        );
        let file = AvfxFile::parse(&bytes).unwrap();
        assert_eq!(file.schedulers[0].item_count, Some(1));
        for (item, word) in [
            (&file.schedulers[0].items[0], "word"),
            (&file.schedulers[0].triggers[0], "triggerWord"),
        ] {
            assert_eq!(
                item.enabled,
                case[word].as_u64().unwrap() & 3 != 0,
                "enabled {ordinal}"
            );
            assert_eq!(item.start_time, start, "raw start {ordinal}");
            assert_eq!(item.timeline_index, timeline, "raw timeline {ordinal}");
            assert_eq!(
                i32::from(item.timeline_index as i16),
                case["timeline"].as_i64().unwrap() as i32
            );
            assert_eq!(
                (item.start_time as u16).wrapping_shl(2),
                case[word].as_u64().unwrap() as u16 & !3
            );
        }
    }
    for case in original["countCases"].as_array().unwrap() {
        let raw = case["raw"].as_i64().unwrap() as i32;
        let bytes = container(
            "AVFX",
            vec![container("Schd", vec![i32_block("ItCn", raw)])],
        );
        let file = AvfxFile::parse(&bytes).unwrap();
        assert_eq!(file.schedulers[0].item_count, Some(raw));
        assert_eq!(raw as u8, case["byte"].as_u64().unwrap() as u8);
    }
    std::fs::write(output.join("scheduler-ordinary-parser-comparison.json"),serde_json::to_vec_pretty(&json!({"mappingCases":cases.len(),"mappingReaders":2,"countCases":13,"differences":0,"scope":"Actual public AvfxFile parser enabled low bits and preservation of raw StTm/TlNo/ItCn, with compiled word/index cast checked against both original mapping readers. No malformed cumulative container memory behavior, host or GPU."})).unwrap()).unwrap();
}

fn timeline_item(emitter: i32, end: i32) -> Vec<u8> {
    vec![
        u32_block("bEna", 1),
        i32_block("StTm", 0),
        i32_block("EdTm", end),
        i32_block("BdNo", -1),
        i32_block("EfNo", -1),
        i32_block("EmNo", emitter),
        i32_block("Plfm", 0),
        i32_block("ClNo", -1),
    ]
    .concat()
}

fn emitter_item() -> Vec<u8> {
    vec![
        u32_block("bEnb", 1),
        i32_block("TgtB", 0),
        i32_block("LoDr", 0),
        i32_block("CrTm", 1),
        i32_block("CrCn", 4),
        i32_block("CrPr", 100),
        i32_block("PICd", 0),
        i32_block("PICo", 0),
        u32_block("ICbS", 0),
        u32_block("ICbR", 0),
        u32_block("ICbP", 1),
        u32_block("ICbB", 0),
        block("ICSK", &0.0_f32.to_le_bytes()),
        u32_block("IPbV", 0),
        u32_block("IPbL", 0),
        u32_block("bOvr", 0),
        i32_block("OvrV", 60),
        i32_block("OvrR", 0),
        i32_block("PrLk", -1),
        i32_block("StFr", 0),
        u32_block("bStN", 0),
        block("BIAX", &0.0_f32.to_le_bytes()),
        block("BIAY", &0.0_f32.to_le_bytes()),
        block("BIAZ", &0.0_f32.to_le_bytes()),
        i32_block("GenD", 0),
        u32_block("bGD", 0),
    ]
    .concat()
}

/// 最小合成武器特效：1 scheduler（1 常驻 item + 12 trigger）→
/// 1 timeline（1 item）→ 1 cone emitter → 1 quad particle（1 uvset +
/// TC1 贴图）+ 1 binder + 1 模型（发射顶点 + 绘制网格共存）+ 1 tex 路径。
fn synthetic_avfx() -> Vec<u8> {
    // 累积式写序：前面是空容器，最后一个容器含全部条目。
    let scheduler = container(
        "Schd",
        vec![
            u32_block("ItCn", 1),
            u32_block("TrCn", 12),
            container("Item", Vec::new()),
            container("Item", vec![scheduler_item(1, 0, 0)]),
            container("Trgr", Vec::new()),
            container(
                "Trgr",
                (0..12)
                    .map(|_| scheduler_item(0, 0, -1))
                    .collect::<Vec<_>>(),
            ),
        ],
    );

    let timeline = container(
        "TmLn",
        vec![
            u32_block("LpSt", 0),
            u32_block("LpEd", 120),
            i32_block("BnNo", 0),
            u32_block("TICn", 1),
            u32_block("CpCn", 0),
            container("Item", Vec::new()),
            container("Item", vec![timeline_item(0, 120)]),
        ],
    );

    let cone_data = container(
        "Data",
        vec![
            u32_block("ROT", 0),
            curve("AnX", vec![key_bytes(0, 1, 0.0, 0.0, 0.5)], 0),
            curve("InS", vec![key_bytes(0, 1, 0.0, 0.0, 0.1)], 0),
            curve("OuS", vec![key_bytes(0, 1, 0.0, 0.0, 0.6)], 0),
            curve("IjS", vec![key_bytes(0, 1, 0.0, 0.0, 0.02)], 0),
            curve("IjA", vec![key_bytes(0, 1, 0.0, 0.0, 0.0)], 0),
        ],
    );
    // Life：size>4 = 启用（嵌套 Val/ValR/Type），否则 4 字节 -1 哨兵。
    let life = container(
        "Life",
        vec![
            block("Val", &30.0_f32.to_le_bytes()),
            block("ValR", &0.0_f32.to_le_bytes()),
            u32_block("Type", 0),
        ],
    );
    let emitter = container(
        "Emit",
        vec![
            block("SdNm", &[0]),
            u32_block("SdNo", 0),
            u32_block("LpSt", 0),
            u32_block("LpEd", 120),
            i32_block("ClCn", 128),
            i32_block("EfNo", -1),
            u32_block("EVT", 1),
            u32_block("ROT", 2),
            u32_block("PrCn", 1),
            u32_block("EmCn", 0),
            life,
            curve("CrC", vec![key_bytes(0, 1, 0.0, 0.0, 1.0)], 0),
            curve(
                "CrI",
                vec![
                    key_bytes(0, 1, 0.0, 0.0, 15.0),
                    key_bytes(60, 1, 0.0, 0.0, 30.0),
                ],
                0,
            ),
            color_curve("Col", vec![key_bytes(0, 1, 1.0, 0.5, 0.25)], None, None),
            curve3(
                "Pos",
                None,
                Some(vec![key_bytes(0, 1, 0.0, 0.0, 0.5)]),
                None,
            ),
            curve3("Rot", None, None, None),
            curve3(
                "Scl",
                Some(vec![key_bytes(0, 1, 0.0, 0.0, 2.0)]),
                None,
                None,
            ),
            cone_data,
            container("ItPr", vec![emitter_item()]),
        ],
    );

    let uv_set = container(
        "UvSt",
        vec![
            u32_block("CUvT", 0),
            container(
                "Scl",
                vec![
                    u32_block("ACT", 0),
                    u32_block("ACTR", 0),
                    curve("X", vec![key_bytes(0, 1, 0.0, 0.0, 0.5)], 0),
                ],
            ),
            container(
                "Scr",
                vec![
                    u32_block("ACT", 0),
                    u32_block("ACTR", 0),
                    curve("Y", vec![key_bytes(0, 1, 0.0, 0.0, 0.25)], 0),
                ],
            ),
            curve("Rot", vec![key_bytes(0, 1, 0.0, 0.0, 0.0)], 0),
        ],
    );
    let tc1 = container(
        "TC1",
        vec![
            u32_block("bEna", 1),
            u32_block("bC2A", 0),
            i32_block("UvSN", 0),
            block("TLst", &[0u8]),
            u32_block("TCCT", 0),
            u32_block("TCAT", 0),
        ],
    );
    let quad_data = container("Data", vec![u32_block("SS", 1), u32_block("bMP", 0)]);
    let particle = container(
        "Ptcl",
        vec![
            u32_block("LpSt", 0),
            u32_block("LpEd", 30),
            u32_block("PrVT", 8),
            i32_block("RMT", 2),
            i32_block("RBDT", 6),
            u32_block("DsDt", 1),
            u32_block("DsDw", 0),
            block("Life", &(-1_i32).to_le_bytes()),
            curve3(
                "Scl",
                Some(vec![key_bytes(0, 1, 0.0, 0.0, 0.2)]),
                None,
                None,
            ),
            curve3("Rot", None, None, None),
            curve3("Pos", None, None, None),
            color_curve(
                "Col",
                vec![
                    key_bytes(0, 1, 1.0, 0.8, 0.4),
                    key_bytes(30, 1, 0.2, 0.1, 0.0),
                ],
                Some(vec![
                    key_bytes(0, 1, 0.0, 0.0, 0.0),
                    key_bytes(30, 1, 0.0, 0.0, 1.0),
                ]),
                Some(vec![key_bytes(0, 1, 0.0, 0.0, 2.0)]),
            ),
            tc1,
            uv_set,
            quad_data,
        ],
    );

    let binder = container(
        "Bind",
        vec![u32_block("BnVr", 0), container("Data", vec![])],
    );

    // 单 Modl 块同时携带发射顶点与绘制网格。
    let mut emit_vertex = Vec::new();
    emit_vertex.extend_from_slice(&0.1_f32.to_le_bytes());
    emit_vertex.extend_from_slice(&0.2_f32.to_le_bytes());
    emit_vertex.extend_from_slice(&0.3_f32.to_le_bytes());
    emit_vertex.extend_from_slice(&0.0_f32.to_le_bytes());
    emit_vertex.extend_from_slice(&1.0_f32.to_le_bytes());
    emit_vertex.extend_from_slice(&0.0_f32.to_le_bytes());
    emit_vertex.extend_from_slice(&[255, 128, 64, 255]);
    let mut draw_vertex = Vec::new();
    for value in [0.5_f32, -0.5, 0.25, 1.0] {
        draw_vertex.extend_from_slice(&half::f16::from_f32(value).to_le_bytes());
    }
    draw_vertex.extend_from_slice(&[0u8; 8]);
    draw_vertex.extend_from_slice(&[255, 255, 255, 255]);
    for value in [0.25_f32, 0.75, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0] {
        draw_vertex.extend_from_slice(&half::f16::from_f32(value).to_le_bytes());
    }
    let mut index_triple = Vec::new();
    for value in [0_i16, 1, 2] {
        index_triple.extend_from_slice(&value.to_le_bytes());
    }
    let model = container(
        "Modl",
        vec![
            block("VEmt", &emit_vertex),
            block("VNum", &[0, 0]),
            block("VDrw", &draw_vertex.repeat(3)),
            block("VIdx", &index_triple),
        ],
    );

    let root_children = vec![
        u32_block("Ver", 0x2011_0913),
        u32_block("ScCn", 1),
        u32_block("TlCn", 1),
        u32_block("EmCn", 1),
        u32_block("PrCn", 1),
        u32_block("EfCn", 0),
        u32_block("BdCn", 1),
        u32_block("TxCn", 1),
        u32_block("MdCn", 1),
        block("Tex", b"vfx/eff/vws_test.atex\0"),
        scheduler,
        timeline,
        emitter,
        particle,
        binder,
        model,
    ];
    container("AVFX", root_children)
}

#[test]
fn integer_literals_use_declared_width_without_reinterpreting_floats() {
    for (payload, expected) in [
        (vec![0], 0),
        (vec![128], 128),
        (vec![255], 255),
        ((-2_i16).to_le_bytes().to_vec(), -2),
        (i16::MIN.to_le_bytes().to_vec(), i32::from(i16::MIN)),
        ((-1_i32).to_le_bytes().to_vec(), -1),
        (i32::MAX.to_le_bytes().to_vec(), i32::MAX),
    ] {
        let bytes = container("AVFX", vec![block("Val", &payload)]);
        let root = AvfxNodeView::parse_root(&bytes).unwrap();
        let fields = Fields::walk(root.payload());
        assert_eq!(root.scalar_i32("Val"), Some(expected), "{payload:?}");
        assert_eq!(fields.i32("Val"), Some(expected), "{payload:?}");
        if payload.len() < 4 {
            assert_eq!(root.f32("Val"), None);
            assert_eq!(fields.f32("Val"), None);
        }
    }
}

#[test]
fn special_sampler_curve_diagnostics_detect_nonfinite_keys_without_rewriting_data() {
    let finite = AvfxCurve {
        keys: vec![AvfxCurveKey {
            time: 0,
            interpolation: AvfxCurveKey::INTERPOLATION_LINEAR,
            x: 0.0,
            y: 0.0,
            z: 1.0,
        }],
        ..Default::default()
    };
    assert!(!curve_has_nonfinite_key(&finite));
    let mut invalid = finite.clone();
    invalid.keys[0].z = f32::NAN;
    assert!(curve_has_nonfinite_key(&invalid));
    let color = AvfxColorCurve {
        rgb: Some(invalid.clone()),
        ..Default::default()
    };
    assert!(color_curve_has_nonfinite_key(&color));
    let axes = AvfxCurve3Axis {
        x: Some(invalid.clone()),
        ..Default::default()
    };
    assert!(curve3_has_nonfinite_key(&axes));
    assert!(invalid.keys[0].z.is_nan());
}

#[test]
fn decal_sampler_scalar_diagnostics_preserve_nonfinite_values() {
    let decal = AvfxParticleData::Decal(AvfxParticleDataDecal {
        scaling_scale: f32::NAN,
        ..Default::default()
    });
    let AvfxParticleData::Decal(data) = &decal else {
        unreachable!()
    };
    assert!(!data.scaling_scale.is_finite());
    let ring = AvfxParticleData::DecalRing(AvfxParticleDataDecalRing {
        ring_fan: f32::INFINITY,
        ..Default::default()
    });
    let AvfxParticleData::DecalRing(data) = &ring else {
        unreachable!()
    };
    assert!(!data.ring_fan.is_finite());
}

#[test]
fn emitter_curve_diagnostics_identify_nonfinite_shape_fields() {
    let mut curve = AvfxCurve::default();
    curve.keys.push(AvfxCurveKey {
        time: 0,
        interpolation: AvfxCurveKey::INTERPOLATION_LINEAR,
        x: 0.0,
        y: 0.0,
        z: f32::INFINITY,
    });
    assert_eq!(
        emitter_curve_fields([("Rad", &curve), ("IjS", &AvfxCurve::default())]),
        ["Rad"]
    );
}

#[test]
fn byte_light_model_index_survives_parsing_and_mesh_sampling() {
    for index in [0_u8, 1, 126, 127, 128, 254, 255] {
        let mut children = vec![
            container("TmLn", vec![block("Item", &timeline_item(0, -1))]),
            container(
                "Emit",
                vec![
                    curve("CrI", vec![key_bytes(0, 1, 0.0, 0.0, 1.0)], 0),
                    block("ItPr", &emitter_item()),
                ],
            ),
            container(
                "Ptcl",
                vec![
                    u32_block("PrVT", 13),
                    container("Data", vec![block("MNO", &[index])]),
                ],
            ),
        ];
        for model_index in 0..=usize::from(index) {
            let geometry = if model_index == usize::from(index) {
                vec![
                    block("VDrw", &[0; 36 * 3]),
                    block("VIdx", &[0, 0, 1, 0, 2, 0]),
                ]
            } else {
                Vec::new()
            };
            children.push(container("Modl", geometry));
        }
        let file = AvfxFile::parse(&container("AVFX", children)).unwrap();
        assert!(file.warnings.is_empty(), "{:?}", file.warnings);
        assert_eq!(
            file.particles[0].data,
            AvfxParticleData::LightModel {
                model_index: i32::from(index),
            }
        );
        let runtime = crate::sim::VfxRuntime::new(&file);
        let mut meshes = Vec::new();
        runtime.sample_mesh(0.0, &mut meshes);
        assert_eq!(!meshes.is_empty(), index < 127, "MNO={index}");
        assert!(
            meshes
                .iter()
                .all(|mesh| mesh.model_index == usize::from(index))
        );
        let mut quads = Vec::new();
        runtime.sample(0.0, &mut quads);
        assert!(quads.is_empty());
    }
}

#[test]
fn soft_particle_flag_is_preserved_and_diagnosed_by_particle_index() {
    let enabled = AvfxFile::parse(&container(
        "AVFX",
        vec![container("Ptcl", vec![u32_block("DsSp", 1)])],
    ))
    .unwrap();
    assert!(enabled.particles[0].is_soft_particle);
    assert_eq!(
        enabled.warnings,
        vec![
            "Ptcl[0].DsSp=1 requests soft-particle scene-depth fade; this particle type is not connected to scene depth/screen-copy sampling and is rendered without that fade"
                .to_owned()
        ]
    );

    for (raw_type, supported) in [(8, true), (5, true), (6, true)] {
        let file = AvfxFile::parse(&container(
            "AVFX",
            vec![container(
                "Ptcl",
                vec![u32_block("PrVT", raw_type), u32_block("DsSp", 1)],
            )],
        ))
        .unwrap();
        let has_soft_warning = file
            .warnings
            .iter()
            .any(|warning| warning.contains("DsSp=1 requests soft-particle"));
        assert_eq!(
            has_soft_warning, !supported,
            "PrVT={raw_type} warnings: {:?}",
            file.warnings
        );
    }

    let disabled = AvfxFile::parse(&container(
        "AVFX",
        vec![container("Ptcl", vec![u32_block("DsSp", 0)])],
    ))
    .unwrap();
    assert!(!disabled.particles[0].is_soft_particle);
    assert!(disabled.warnings.is_empty(), "{:?}", disabled.warnings);
}

#[test]
fn tc1_builtin_texture_sources_only_diagnose_missing_portrait_resource() {
    for (fields, expected_warning) in [
        (vec![u32_block("bUSC", 1)], false),
        (vec![u32_block("bUSC", 1), u32_block("bPFC", 1)], false),
        (vec![u32_block("bUOS", 1)], true),
    ] {
        let mut texture_fields = vec![u32_block("bEna", 1)];
        texture_fields.extend(fields);
        let file = AvfxFile::parse(&container(
            "AVFX",
            vec![container(
                "Ptcl",
                vec![u32_block("PrVT", 8), container("TC1", texture_fields)],
            )],
        ))
        .unwrap();
        assert_eq!(
            file.warnings
                .iter()
                .any(|warning| warning.contains("character-portrait (-5) source")),
            expected_warning,
            "unexpected built-in texture diagnostics: {:?}",
            file.warnings
        );
    }
}

#[test]
fn uv_calculation_modes_are_preserved_and_unknown_values_are_diagnosed() {
    let file = AvfxFile::parse(&container(
        "AVFX",
        vec![container(
            "Ptcl",
            vec![
                container("UvSt", vec![u32_block("CUvT", 1)]),
                container("UvSt", vec![u32_block("CUvT", 7)]),
            ],
        )],
    ))
    .unwrap();

    assert_eq!(file.particles[0].uv_sets[0].calculate_uv, 1);
    assert_eq!(file.particles[0].uv_sets[1].calculate_uv, 7);
    assert!(
        file.warnings
            .iter()
            .any(|warning| { warning.contains("Ptcl[0].UvSt[1].CUvT=7 is unknown") })
    );
    assert!(
        !file
            .warnings
            .iter()
            .any(|warning| { warning.contains("Ptcl[0].UvSt[0]") })
    );
}

#[test]
fn polyline_unsupported_paths_are_diagnosed_without_rejecting_typed_data() {
    let parse = |fields: Vec<Vec<u8>>| {
        AvfxFile::parse(&container(
            "AVFX",
            vec![container(
                "Ptcl",
                vec![u32_block("PrVT", 6), container("Data", fields)],
            )],
        ))
        .unwrap()
    };
    let continuous_spline = parse(vec![
        u32_block("bSpl", 1),
        u32_block("PnC", 5),
        u32_block("BWpT", 2),
        u32_block("TagN", 1),
    ]);
    assert!(matches!(
        &continuous_spline.particles[0].data,
        AvfxParticleData::Polyline(_)
    ));
    assert!(
        !continuous_spline
            .warnings
            .iter()
            .any(|warning| warning.contains("Polyline configuration is unsupported"))
    );

    let bound = parse(vec![
        u32_block("BdWp", 1),
        u32_block("LnCT", 1),
        u32_block("PnC", 5),
    ]);
    assert!(
        !bound
            .warnings
            .iter()
            .any(|warning| warning.contains("weapon endpoints are unavailable"))
    );

    for fields in [
        vec![i32_block("LnCT", -1)],
        vec![i32_block("PnC", 1)],
        vec![u32_block("bEdg", 0)],
    ] {
        let file = parse(fields);
        assert!(
            file.warnings
                .iter()
                .any(|warning| warning.contains("Polyline configuration is unsupported"))
        );
    }

    let staged_spline = parse(vec![
        u32_block("LnCT", 1),
        u32_block("bSpl", 1),
        u32_block("bLcl", 1),
        u32_block("bCtg", 1),
        u32_block("PnC", 2),
    ]);
    assert!(
        !staged_spline
            .warnings
            .iter()
            .any(|warning| warning.contains("Polyline configuration is unsupported"))
    );

    let static_non_edge = parse(vec![
        i32_block("LnCT", 0),
        i32_block("PnC", 6),
        u32_block("bEdg", 0),
        u32_block("bLcl", 1),
        i32_block("PnED", 1),
    ]);
    assert!(
        !static_non_edge
            .warnings
            .iter()
            .any(|warning| warning.contains("Polyline configuration is unsupported"))
    );
}

#[test]
fn explicit_zero_revised_scale_does_not_become_default_identity() {
    assert_eq!(AvfxGlobalParameters::default().revised_scale, [1.0; 3]);
    let file = AvfxFile::parse(&container(
        "AVFX",
        vec![
            block("RvSx", &0.0_f32.to_le_bytes()),
            block("RvSy", &0.0_f32.to_le_bytes()),
            block("RvSz", &0.0_f32.to_le_bytes()),
        ],
    ))
    .unwrap();
    assert_eq!(file.global.revised_scale, [0.0; 3]);
    let document = crate::VfxDocumentTransform::new(
        file.global.revised_rotation,
        file.global.revised_scale,
        file.global.revised_position,
        crate::VfxBinderMatrix::IDENTITY,
        None,
    );
    assert_eq!(document.scale, [0.0; 3]);
    assert_eq!(document.auxiliary_matrix.basis, [[0.0; 3]; 3]);
}

#[test]
fn revised_scale_and_color_default_to_identity_and_preserve_explicit_values() {
    let identity = AvfxFile::parse(&container("AVFX", Vec::new())).unwrap();
    assert_eq!(identity.global.revised_position, [0.0; 3]);
    assert_eq!(identity.global.revised_rotation, [0.0; 3]);
    assert_eq!(identity.global.revised_scale, [1.0; 3]);
    assert_eq!(identity.global.revised_color, [1.0; 3]);

    let explicit = AvfxFile::parse(&container(
        "AVFX",
        vec![
            block("RvPx", &2.0_f32.to_le_bytes()),
            block("RvRy", &0.25_f32.to_le_bytes()),
            block("RvSz", &3.0_f32.to_le_bytes()),
            block("RvR", &0.5_f32.to_le_bytes()),
        ],
    ))
    .unwrap();
    assert_eq!(explicit.global.revised_position, [2.0, 0.0, 0.0]);
    assert_eq!(explicit.global.revised_rotation, [0.0, 0.25, 0.0]);
    assert_eq!(explicit.global.revised_scale, [1.0, 1.0, 3.0]);
    assert_eq!(explicit.global.revised_color, [0.5, 1.0, 1.0]);
}

#[test]
fn draw_layer_defaults_to_base_and_preserves_authored_values() {
    let absent = AvfxFile::parse(&container("AVFX", vec![])).unwrap();
    assert_eq!(absent.global.draw_layer, 2);
    for value in [0, 2, 10, 11, 31, 32, 257, -1] {
        let explicit =
            AvfxFile::parse(&container("AVFX", vec![i32_block("DwLy", value)])).unwrap();
        assert_eq!(explicit.global.draw_layer, value);
    }
}

#[test]
fn aura_priority_preserves_root_apri_independently_of_dpri() {
    let file = AvfxFile::parse(&container(
        "AVFX",
        vec![i32_block("APri", 0x102), i32_block("DPri", -3)],
    ))
    .unwrap();
    assert_eq!(file.global.a_pri, 0x102);
    assert_eq!(file.global.d_pri, -3);
    assert_eq!(file.global.a_pri as u8, 2);
}

#[test]
fn unsupported_scene_parameters_are_diagnosed_without_dropping_fields() {
    let file = AvfxFile::parse(&container(
        "AVFX",
        vec![
            u32_block("AFXe", 1),
            block("AFXi", &1.0_f32.to_le_bytes()),
            block("AFXo", &2.0_f32.to_le_bytes()),
            u32_block("bGFE", 1),
            block("GFIM", &0.25_f32.to_le_bytes()),
            u32_block("bCmS", 1),
            u32_block("bFEL", 1),
            u32_block("bLTS", 1),
            u32_block("DLST", 2),
            block("NCB", &1.0_f32.to_le_bytes()),
            block("NCE", &2.0_f32.to_le_bytes()),
            container(
                "Ptcl",
                vec![
                    u32_block("bAFg", 1),
                    u32_block("bNea", 1),
                    block("NeSt", &3.0_f32.to_le_bytes()),
                    block("NeEd", &4.0_f32.to_le_bytes()),
                    u32_block("bFar", 1),
                    block("FaSt", &5.0_f32.to_le_bytes()),
                    block("FaEd", &6.0_f32.to_le_bytes()),
                    i32_block("DOTy", 2),
                    block("DpOf", &0.125_f32.to_le_bytes()),
                    u32_block("bATM", 1),
                    i32_block("EnvT", 1),
                    i32_block("DirT", 2),
                ],
            ),
        ],
    ))
    .unwrap();
    assert!(file.particles[0].is_apply_fog);
    assert!(file.particles[0].clip_near_enable);
    assert!(file.particles[0].clip_far_enable);
    assert_eq!(file.particles[0].depth_offset_type, 2);
    for needle in [
        "AvfxMain.AFXe=1 distance fade",
        "AvfxMain.bGFE=1 global fog",
        "AvfxMain.NCB/NCE",
        "AvfxMain.bCmS=1",
        "AvfxMain.bFEL=1",
        "AvfxMain.bLTS=1",
        "AvfxMain.DLST/PL1S/PL2S",
        "Ptcl[0].bAFg=1",
        "Ptcl[0].bNea=1",
        "Ptcl[0].bFar=1",
        "Ptcl[0].DOTy/DpOf",
        "Ptcl[0].bATM=1",
        "Ptcl[0].EnvT/DirT",
    ] {
        assert!(
            file.warnings.iter().any(|warning| warning.contains(needle)),
            "missing {needle:?} in {:?}",
            file.warnings
        );
    }
}

#[test]
fn root_ags_defaults_false_and_uses_last_full_dword_write() {
    assert!(
        !AvfxFile::parse(&container("AVFX", vec![]))
            .unwrap()
            .global
            .ags_enabled
    );
    for (words, expected) in [
        (vec![0, 0x8000_0000], true),
        (vec![0x8000_0000, 0], false),
        (vec![0, 0x100, 0x10000], true),
    ] {
        let file = AvfxFile::parse(&container(
            "AVFX",
            words
                .into_iter()
                .map(|word| u32_block("bAGS", word))
                .collect(),
        ))
        .unwrap();
        assert_eq!(file.global.ags_enabled, expected);
    }
}

#[test]
fn root_ags_short_records_consume_alignment_slot_and_last_write() {
    for width in 1_u32..=4 {
        for word in [0_u32, 1, 0x100, 0x10000, 0x80000000] {
            let mut leaf = u32_block("bAGS", word);
            leaf[4..8].copy_from_slice(&width.to_le_bytes());
            let file =
                AvfxFile::parse(&container("AVFX", vec![leaf, block("bAGS", &[0])])).unwrap();
            assert!(!file.global.ags_enabled, "last byte write clears the slot");
            let mut leaf = u32_block("bAGS", word);
            leaf[4..8].copy_from_slice(&width.to_le_bytes());
            let file =
                AvfxFile::parse(&container("AVFX", vec![block("bAGS", &[0]), leaf])).unwrap();
            assert_eq!(
                file.global.ags_enabled,
                word != 0,
                "width {width}, word {word:#x}"
            );
        }
    }
}

#[test]
fn root_ags_diagnostic_identifies_auxiliary_transform_without_lighting() {
    let file = AvfxFile::parse(&container("AVFX", vec![u32_block("bAGS", 1)])).unwrap();
    assert!(file.global.ags_enabled);
    assert!(!file.global.lts_enabled);
    assert!(
        file.warnings
            .iter()
            .any(|warning| warning.contains("AvfxMain.bAGS=1 root revision")
                && warning.contains("auxiliary-matrix"))
    );
    assert!(
        !file
            .warnings
            .iter()
            .any(|warning| warning.contains("lighting"))
    );
}

#[test]
fn depth_offset_diagnostics_follow_supported_particle_types_and_modes() {
    for (particle_type, offset_type, warned) in [
        (8, 0, false),
        (8, 1, false),
        (5, 1, false),
        (1, 1, false),
        (8, 2, true),
        (12, 0, true),
    ] {
        let file = AvfxFile::parse(&container(
            "AVFX",
            vec![container(
                "Ptcl",
                vec![
                    u32_block("PrVT", particle_type),
                    i32_block("DOTy", offset_type),
                    block("DpOf", &0.125_f32.to_le_bytes()),
                ],
            )],
        ))
        .unwrap();
        assert_eq!(file.particles[0].depth_offset_type, offset_type);
        assert_eq!(file.particles[0].depth_offset, 0.125);
        assert_eq!(
            file.warnings
                .iter()
                .any(|warning| warning.contains("DOTy/DpOf")),
            warned,
            "PrVT={particle_type}, DOTy={offset_type}: {:?}",
            file.warnings
        );
    }
}

#[test]
fn nonfinite_soft_particle_range_is_diagnosed_without_rewriting_value() {
    let file = AvfxFile::parse(&container(
        "AVFX",
        vec![block("SPFR", &f32::NAN.to_le_bytes())],
    ))
    .unwrap();
    assert!(file.global.soft_particle_fade_range.is_nan());
    assert!(
        file.warnings
            .iter()
            .any(|warning| warning.contains("AvfxMain.SPFR=NaN is nonfinite"))
    );
    assert_eq!(file.global.effective_soft_particle_fade_range(), 1.0);
}

#[test]
fn finite_negative_soft_particle_range_is_preserved_for_upload() {
    let file = AvfxFile::parse(&container(
        "AVFX",
        vec![block("SPFR", &(-0.8_f32).to_le_bytes())],
    ))
    .unwrap();
    assert_eq!(file.global.soft_particle_fade_range, -0.8);
    assert_eq!(file.global.effective_soft_particle_fade_range(), -0.8);
    assert!(!file.warnings.iter().any(|warning| warning.contains("SPFR")));
}

#[test]
fn resource_references_report_all_slots_and_use_local_clip_tables() {
    let mut particle = vec![
        u32_block("PrVT", 5),
        container("Data", vec![block("MdNo", &[255, 0, 1, 254])]),
        u32_block("bSCt", 1),
        container("Smpl", vec![i32_block("IJMN", 1), i32_block("VBMN", 2)]),
    ];
    let mut expected = vec![
        ("TmLn[0].Item[0].ClNo".to_owned(), 0, "TmLn[0].Clip", 0),
        ("Emit[0].Data.MdNo".to_owned(), 1, "Modl", 1),
        ("Ptcl[0].Data.MdNo[2]".to_owned(), 1, "Modl", 1),
        ("Ptcl[0].Smpl.IJMN".to_owned(), 1, "Modl", 1),
        ("Ptcl[0].Smpl.VBMN".to_owned(), 2, "Modl", 1),
        ("Ptcl[0].TC1.TLst[2]".to_owned(), 1, "Tex", 1),
        ("Ptcl[1].Data.MNO".to_owned(), 3, "Modl", 1),
    ];
    for layer in ["TC1", "TC2", "TC3", "TC4", "TN", "TD", "TR", "TP"] {
        let mut fields = vec![u32_block("bEna", 1), i32_block("TxNo", 255)];
        if layer != "TC1" {
            expected.push((format!("Ptcl[0].{layer}.TxNo"), 255, "Tex", 1));
        }
        if !matches!(layer, "TR" | "TP") {
            fields.push(i32_block("UvSN", 4));
            expected.push((format!("Ptcl[0].{layer}.UvSN"), 4, "Ptcl[0].UV slots", 4));
        }
        if layer == "TC1" {
            fields.push(block("TLst", &[255, 0, 1]));
            fields.push(curve("TxN", vec![key_bytes(0, 1, 0.0, 0.0, 2.0)], 0));
        }
        particle.push(container(layer, fields));
    }
    let bytes = container(
        "AVFX",
        vec![
            container(
                "TmLn",
                vec![container(
                    "Item",
                    vec![u32_block("bEna", 1), i32_block("ClNo", 0)],
                )],
            ),
            container("TmLn", vec![block("Clip", &[0; 164])]),
            container(
                "Emit",
                vec![
                    u32_block("EVT", 5),
                    container("Data", vec![i32_block("MdNo", 1)]),
                ],
            ),
            container("Ptcl", particle),
            container(
                "Ptcl",
                vec![
                    u32_block("PrVT", 13),
                    container("Data", vec![block("MNO", &[3])]),
                    container("UvSt", Vec::new()),
                ],
            ),
            block("Tex", b"test.atex\0"),
            container("Modl", Vec::new()),
        ],
    );
    let file = AvfxFile::parse(&bytes).unwrap();
    let mut expected: Vec<_> = expected
        .into_iter()
        .map(|(path, index, target, count)| {
            format!(
                "AVFX reference {path}: index {index} outside {target} table ({count} entries)"
            )
        })
        .collect();
    let mut actual = file.warnings.clone();
    expected.sort();
    actual.sort();
    assert_eq!(actual, expected);
    assert_eq!(
        file.particles[0]
            .texture_color1
            .as_ref()
            .unwrap()
            .texture_list,
        [255, 0, 1]
    );
    assert!(
        matches!(&file.particles[0].data, AvfxParticleData::Model { model_indexes, .. } if model_indexes == &[255, 0, 1, 254])
    );
}

#[test]
fn uv_set_reference_diagnostics_use_client_low_three_bits() {
    let file = AvfxFile::parse(&container(
        "AVFX",
        vec![container(
            "Ptcl",
            vec![
                u32_block("PrVT", 5),
                container("TC1", vec![u32_block("bEna", 1), i32_block("UvSN", 9)]),
                container("TC2", vec![u32_block("bEna", 1), i32_block("UvSN", 12)]),
                container("TN", vec![u32_block("bEna", 1), i32_block("UvSN", 8)]),
                container("TD", vec![u32_block("bEna", 1), i32_block("UvSN", 15)]),
            ],
        )],
    ))
    .unwrap();
    let particle = &file.particles[0];
    assert_eq!(particle.texture_color1.as_ref().unwrap().uv_set_index, 9);
    assert_eq!(particle.texture_color2.as_ref().unwrap().uv_set_index, 12);
    assert_eq!(particle.texture_normal.as_ref().unwrap().uv_set_index, 8);
    assert_eq!(
        particle.texture_distortion.as_ref().unwrap().uv_set_index,
        15
    );
    assert_eq!(
        file.warnings,
        [
            "AVFX reference Ptcl[0].TC2.UvSN: index 4 outside Ptcl[0].UV slots table (4 entries)",
            "AVFX reference Ptcl[0].TD.UvSN: index 7 outside Ptcl[0].UV slots table (4 entries)",
        ]
    );
}

#[test]
fn resource_reference_validation_accepts_forward_targets_and_skips_disabled_fields() {
    let mut active = vec![
        u32_block("PrVT", 5),
        container("Data", vec![block("MdNo", &[255, 0])]),
        container("UvSt", Vec::new()),
        u32_block("bSCt", 1),
        container("Smpl", vec![i32_block("IJMN", 0), i32_block("VBMN", -1)]),
    ];
    let mut disabled = vec![
        u32_block("bSCt", 0),
        container(
            "Smpl",
            vec![i32_block("IJMN", i32::MAX), i32_block("VBMN", i32::MAX)],
        ),
    ];
    for layer in ["TC1", "TC2", "TC3", "TC4", "TN", "TD", "TR", "TP"] {
        let mut fields = vec![
            u32_block("bEna", 1),
            i32_block("TxNo", 0),
            i32_block("UvSN", 3),
        ];
        if layer == "TC1" {
            fields.push(block("TLst", &[255, 0]));
        }
        active.push(container(layer, fields));
        disabled.push(container(
            layer,
            vec![
                u32_block("bEna", 0),
                i32_block("TxNo", i32::MAX),
                i32_block("UvSN", i32::MAX),
                block("TLst", &[254]),
            ],
        ));
    }
    let file = AvfxFile::parse(&container(
        "AVFX",
        vec![
            container("Ptcl", active),
            container("Ptcl", disabled),
            container(
                "Emit",
                vec![
                    u32_block("EVT", 5),
                    container("Data", vec![i32_block("MdNo", 0)]),
                ],
            ),
            container(
                "TmLn",
                vec![
                    container(
                        "Item",
                        vec![
                            u32_block("bEna", 1),
                            i32_block("ClNo", 0),
                            u32_block("bEna", 0),
                            i32_block("ClNo", i32::MAX),
                        ],
                    ),
                    block("Clip", &[0; 164]),
                ],
            ),
            block("Tex", b"test.atex\0"),
            container("Modl", Vec::new()),
        ],
    ))
    .unwrap();
    assert!(file.warnings.is_empty(), "{:?}", file.warnings);
}

#[test]
fn powder_model_reference_diagnostics_use_signed_low_byte() {
    let file = AvfxFile::parse(&container(
        "AVFX",
        vec![
            container(
                "Ptcl",
                vec![
                    u32_block("PrVT", 1),
                    u32_block("bSCt", 1),
                    container("Smpl", vec![i32_block("IJMN", 256), i32_block("VBMN", 257)]),
                ],
            ),
            container(
                "Ptcl",
                vec![
                    u32_block("PrVT", 1),
                    u32_block("bSCt", 1),
                    container("Smpl", vec![i32_block("IJMN", 255), i32_block("VBMN", 258)]),
                ],
            ),
            container("Modl", Vec::new()),
            container("Modl", Vec::new()),
        ],
    ))
    .unwrap();
    let first = file.particles[0].simple.as_ref().unwrap();
    let second = file.particles[1].simple.as_ref().unwrap();
    assert_eq!(first.injection_model_index, 256);
    assert_eq!(second.injection_model_index, 255);
    assert_eq!(
        file.warnings,
        ["AVFX reference Ptcl[1].Smpl.VBMN: index 2 outside Modl table (2 entries)"]
    );
}

#[test]
fn texture_and_model_byte_lists_only_diagnose_runtime_references() {
    let file = AvfxFile::parse(&container(
        "AVFX",
        vec![
            container(
                "Ptcl",
                vec![
                    u32_block("PrVT", 5),
                    container("Data", vec![block("MdNo", &[0, 127, 128, 254, 255])]),
                    container(
                        "TC1",
                        vec![
                            u32_block("bEna", 1),
                            i32_block("TxNo", 99),
                            block("TLst", &[0, 127, 128, 253, 255]),
                            curve("TxN", vec![key_bytes(0, 1, 0.0, 0.0, 1.0)], 0),
                        ],
                    ),
                    container(
                        "TC2",
                        vec![
                            u32_block("bEna", 1),
                            i32_block("TxNo", 1),
                            block("TLst", &[99]),
                        ],
                    ),
                ],
            ),
            block("Tex", b"test.atex\0"),
            container("Modl", Vec::new()),
        ],
    ))
    .unwrap();
    assert_eq!(
        file.warnings,
        [
            "AVFX reference Ptcl[0].TC1.TLst[1]: index 127 outside Tex table (1 entries)",
            "AVFX reference Ptcl[0].TC2.TxNo: index 1 outside Tex table (1 entries)",
            "AVFX reference Ptcl[0].Data.MdNo[1]: index 127 outside Modl table (1 entries)",
        ]
    );
    assert_eq!(
        file.particles[0]
            .texture_color1
            .as_ref()
            .unwrap()
            .texture_list,
        [0, 127, 128, 253, 255]
    );
    let mut mask = file.particles[0].texture_color1.as_ref().unwrap().clone();
    mask.mask_texture_index = 128;
    assert!(!mask.is_shape_mask());
}

#[test]
fn tc1_reference_diagnostics_only_check_addressable_list_entries() {
    let parse = |list: Vec<u8>, extra: Vec<Vec<u8>>| {
        let mut tc1 = vec![u32_block("bEna", 1), block("TLst", &list)];
        tc1.extend(extra);
        AvfxFile::parse(&container(
            "AVFX",
            vec![
                container("Ptcl", vec![container("TC1", tc1)]),
                block("Tex", b"test.atex\0"),
            ],
        ))
        .unwrap()
    };
    let dynamic = || curve("TxN", vec![key_bytes(0, 1, 0.0, 0.0, 1.0)], 0);
    let refs = |file: &AvfxFile| {
        file.warnings
            .iter()
            .filter(|warning| warning.contains("AVFX reference Ptcl[0].TC1.TLst"))
            .cloned()
            .collect::<Vec<_>>()
    };

    assert!(refs(&parse(vec![0, 4], vec![])).is_empty());
    assert_eq!(
        refs(&parse(vec![0, 4], vec![dynamic()])),
        ["AVFX reference Ptcl[0].TC1.TLst[1]: index 4 outside Tex table (1 entries)"]
    );
    for source_flag in ["bUSC", "bUOS"] {
        assert!(
            refs(&parse(vec![4], vec![u32_block(source_flag, 1), dynamic()])).is_empty(),
            "{source_flag} overrides TLst"
        );
    }

    let mut wrapped = vec![0; 258];
    wrapped[1] = 4;
    wrapped[257] = 4;
    assert!(refs(&parse(wrapped[..256].to_vec(), vec![dynamic()])).is_empty());
    assert_eq!(
        refs(&parse(wrapped, vec![dynamic()])),
        ["AVFX reference Ptcl[0].TC1.TLst[1]: index 4 outside Tex table (1 entries)"]
    );
}

#[test]
fn reflection_screen_source_does_not_diagnose_unused_file_index() {
    let reflection = |enabled, screen_copy| {
        container(
            "Ptcl",
            vec![
                u32_block("PrVT", 5),
                container(
                    "TR",
                    vec![
                        u32_block("bEna", enabled),
                        u32_block("bUSC", screen_copy),
                        i32_block("TxNo", 7),
                    ],
                ),
            ],
        )
    };
    let file = AvfxFile::parse(&container(
        "AVFX",
        vec![
            reflection(1, 1),
            reflection(1, 0),
            reflection(0, 0),
            container(
                "Ptcl",
                vec![
                    u32_block("PrVT", 8),
                    container("TR", vec![u32_block("bEna", 1), i32_block("TxNo", 7)]),
                    container("TN", vec![u32_block("bEna", 1), i32_block("TxNo", 7)]),
                ],
            ),
            block("Tex", b"test.atex\0"),
        ],
    ))
    .unwrap();
    let references = file
        .warnings
        .iter()
        .filter(|warning| warning.contains(".TR.TxNo"))
        .map(String::as_str)
        .collect::<Vec<_>>();
    assert_eq!(
        references,
        ["AVFX reference Ptcl[1].TR.TxNo: index 7 outside Tex table (1 entries)"]
    );
    assert!(
        !file
            .warnings
            .iter()
            .any(|warning| warning.contains("Ptcl[3].TN.TxNo"))
    );
    assert_eq!(
        file.particles[0]
            .texture_reflection
            .as_ref()
            .unwrap()
            .texture_index,
        7
    );
}

#[test]
fn timeline_and_uv_counts_are_checked_against_parsed_tables() {
    let file = AvfxFile::parse(&container(
        "AVFX",
        vec![
            container(
                "TmLn",
                vec![
                    i32_block("TICn", 2),
                    i32_block("CpCn", -1),
                    block("Item", &timeline_item(-1, 30)),
                    block("Clip", &[0; 164]),
                ],
            ),
            container(
                "Ptcl",
                vec![i32_block("UvSN", i32::MAX), container("UvSt", Vec::new())],
            ),
        ],
    ))
    .unwrap();
    assert_eq!(
        file.warnings,
        [
            "TmLn.TICn: declared 2, parsed 1",
            "TmLn.CpCn: declared -1, parsed 1",
            "Ptcl.UvSN: declared 2147483647, parsed 1",
        ]
    );
}

#[test]
fn timeline_clip_control_switches_follow_signed_comparisons_and_wrapping_selectors() {
    assert_eq!(
        AvfxTimelineClipTarget::from_signed_selector(i32::MIN),
        Some(AvfxTimelineClipTarget::SchedulerTrigger { index: i32::MAX })
    );
    assert_eq!(AvfxTimelineClipTarget::from_signed_selector(0), None);
    let trigger = AvfxTimelineClipTarget::from_signed_selector(-10).unwrap();
    assert!(trigger.matches_identity(-1, 9));
    assert!(
        !trigger.matches_identity(9, 4),
        "mapped Timeline4 is not trigger slot9"
    );
    for value in [-2.0, -f32::MIN_POSITIVE, -0.0, 0.0, 2.0, f32::NAN] {
        let mut payload = Vec::new();
        payload.extend_from_slice(&0x4b494c4cu32.to_le_bytes());
        for int in [7i32, -1, 0, 1] {
            payload.extend_from_slice(&int.to_le_bytes());
        }
        for float in [value, value, value, f32::NAN] {
            payload.extend_from_slice(&float.to_le_bytes());
        }
        payload.resize(164, 0);
        let file = AvfxFile::parse(&container(
            "AVFX",
            vec![container("TmLn", vec![block("Clip", &payload)])],
        ))
        .unwrap();
        assert_eq!(
            file.timelines[0].clips[0].parameters,
            Some(AvfxTimelineClipParameters::Kill {
                fade_out_duration: 7,
                targets: [
                    Some(AvfxTimelineClipTarget::SchedulerTrigger { index: 0 }),
                    None,
                    Some(AvfxTimelineClipTarget::SchedulerItem { index: 0 })
                ],
                fade_mode: if value < 0.0 { 2 } else { 3 },
                fade_flag: value < 0.0,
                end_document_on_retire: value < 0.0,
            })
        );
        assert_eq!(file.timelines[0].clips[0].raw_payload, payload);
    }
}

#[test]
fn timeline_clips_decode_fixed_fields_and_preserve_opaque_bytes() {
    let clip_payload = |raw_type: u32| {
        let mut payload = Vec::new();
        payload.extend_from_slice(&raw_type.to_le_bytes());
        for value in [-3_i32, 5, 0, 7] {
            payload.extend_from_slice(&value.to_le_bytes());
        }
        for value in [1.25_f32, -2.5, 0.0, 3.75] {
            payload.extend_from_slice(&value.to_le_bytes());
        }
        payload.extend_from_slice(&[0xa5; 128]);
        payload
    };
    let tags = [
        (0x4B49_4C4C, Some(AvfxTimelineClipType::Kill)),
        (0x5245_5354, Some(AvfxTimelineClipType::Reset)),
        (0x454E_4420, Some(AvfxTimelineClipType::End)),
        (0x4641_4449, Some(AvfxTimelineClipType::FadeIn)),
        (0x554C_4C50, Some(AvfxTimelineClipType::UnlockLoopPoint)),
        (0x5452_4720, Some(AvfxTimelineClipType::Trigger)),
        (0x5254_5247, Some(AvfxTimelineClipType::RandomTrigger)),
        (0xDEAD_BEEF, None),
    ];
    let mut fields = vec![u32_block("CpCn", tags.len() as u32)];
    fields.extend(
        tags.iter()
            .map(|(raw_type, _)| block("Clip", &clip_payload(*raw_type))),
    );
    let file = AvfxFile::parse(&container("AVFX", vec![container("TmLn", fields)])).unwrap();
    assert!(file.warnings.is_empty(), "{:?}", file.warnings);
    assert_eq!(file.timelines[0].clip_count, tags.len());
    for (clip, &(raw_type, clip_type)) in file.timelines[0].clips.iter().zip(&tags) {
        assert_eq!(clip.raw_type, Some(raw_type));
        assert_eq!(clip.clip_type, clip_type);
        assert_eq!(clip.raw_ints, Some([-3, 5, 0, 7]));
        assert_eq!(clip.raw_floats, Some([1.25, -2.5, 0.0, 3.75]));
        assert_eq!(clip.raw_payload, clip_payload(raw_type));
        let expected = match clip_type {
            Some(AvfxTimelineClipType::Kill) => Some(AvfxTimelineClipParameters::Kill {
                fade_out_duration: -3,
                targets: [
                    Some(AvfxTimelineClipTarget::SchedulerItem { index: 4 }),
                    None,
                    Some(AvfxTimelineClipTarget::SchedulerItem { index: 6 }),
                ],
                fade_mode: 2,
                fade_flag: false,
                end_document_on_retire: false,
            }),
            Some(AvfxTimelineClipType::Reset) => Some(AvfxTimelineClipParameters::Reset {
                document: true,
                scheduler_items: [4, -1, 6],
            }),
            Some(AvfxTimelineClipType::End) => Some(AvfxTimelineClipParameters::End),
            Some(AvfxTimelineClipType::FadeIn) => Some(AvfxTimelineClipParameters::FadeIn {
                duration: -3,
                targets: [
                    Some(AvfxTimelineClipTarget::SchedulerItem { index: 4 }),
                    None,
                    Some(AvfxTimelineClipTarget::SchedulerItem { index: 6 }),
                ],
            }),
            Some(AvfxTimelineClipType::UnlockLoopPoint) => {
                Some(AvfxTimelineClipParameters::UnlockLoopPoint {
                    all_scheduler: true,
                    targets: [
                        Some(AvfxTimelineClipTarget::SchedulerItem { index: 4 }),
                        None,
                        Some(AvfxTimelineClipTarget::SchedulerItem { index: 6 }),
                    ],
                })
            }
            Some(AvfxTimelineClipType::Trigger) => {
                Some(AvfxTimelineClipParameters::Trigger { trigger: -3 })
            }
            Some(AvfxTimelineClipType::RandomTrigger) => {
                Some(AvfxTimelineClipParameters::RandomTrigger {
                    minimum_trigger: -3,
                    maximum_trigger: 5,
                })
            }
            _ => None,
        };
        assert_eq!(clip.parameters, expected);
    }
    let serialized = serde_json::to_value(&file).unwrap();
    assert_eq!(serialized["timelines"][0]["clipCount"], tags.len());
    assert_eq!(
        serialized["timelines"][0]["clips"]
            .as_array()
            .unwrap()
            .len(),
        tags.len()
    );
    assert_eq!(
        serialized["timelines"][0]["clips"][5]["parameters"]["trigger"]["trigger"],
        -3
    );
    assert_eq!(
        serialized["timelines"][0]["clips"][6]["parameters"]["randomTrigger"]["minimumTrigger"],
        -3
    );

    let mut kill_payload = clip_payload(0x4B49_4C4C);
    kill_payload[16..20].copy_from_slice(&1_i32.to_le_bytes());
    kill_payload[20..24].copy_from_slice(&(-1.0_f32).to_le_bytes());
    kill_payload[24..28].copy_from_slice(&(-1.0_f32).to_le_bytes());
    let file = AvfxFile::parse(&container(
        "AVFX",
        vec![container("TmLn", vec![block("Clip", &kill_payload)])],
    ))
    .unwrap();
    assert_eq!(
        file.timelines[0].clips[0].parameters,
        Some(AvfxTimelineClipParameters::Kill {
            fade_out_duration: -3,
            targets: [
                Some(AvfxTimelineClipTarget::SchedulerItem { index: 4 }),
                None,
                Some(AvfxTimelineClipTarget::SchedulerItem { index: 0 })
            ],
            fade_mode: 2,
            fade_flag: false,
            end_document_on_retire: true,
        })
    );

    let mut extended = clip_payload(0xDEAD_BEEF);
    extended.extend_from_slice(&[1, 2, 3]);
    let file = AvfxFile::parse(&container(
        "AVFX",
        vec![container("TmLn", vec![block("Clip", &extended)])],
    ))
    .unwrap();
    assert!(file.warnings.is_empty(), "{:?}", file.warnings);
    assert_eq!(file.timelines[0].clips[0].raw_payload, extended);

    let mut truncated = clip_payload(0x4B49_4C4C);
    truncated.truncate(28);
    let file = AvfxFile::parse(&container(
        "AVFX",
        vec![container("TmLn", vec![block("Clip", &truncated)])],
    ))
    .unwrap();
    let clip = &file.timelines[0].clips[0];
    assert_eq!(clip.clip_type, Some(AvfxTimelineClipType::Kill));
    assert_eq!(clip.parameters, None);
    assert_eq!(clip.raw_ints, Some([-3, 5, 0, 7]));
    assert_eq!(clip.raw_floats, None);
    assert_eq!(clip.raw_payload, truncated);
    assert_eq!(file.warnings.len(), 1);
    assert_eq!(
        file.warnings[0],
        "TmLn[0].Clip[0]: expected 164 bytes, found 28"
    );

    let mut truncated_trigger = clip_payload(0x5254_5247);
    truncated_trigger.truncate(20);
    let file = AvfxFile::parse(&container(
        "AVFX",
        vec![container("TmLn", vec![block("Clip", &truncated_trigger)])],
    ))
    .unwrap();
    assert_eq!(
        file.timelines[0].clips[0].parameters,
        Some(AvfxTimelineClipParameters::RandomTrigger {
            minimum_trigger: -3,
            maximum_trigger: 5,
        })
    );
    assert_eq!(
        file.warnings,
        ["TmLn[0].Clip[0]: expected 164 bytes, found 20"]
    );
}

#[test]
fn coordinate_inheritance_diagnostics_preserve_raw_modes_and_options() {
    for shape in [3, 4] {
        for kind in ["ItPr", "ItEm"] {
            for mode in 0..10 {
                let file = AvfxFile::parse(&container(
                    "AVFX",
                    vec![container(
                        "Emit",
                        vec![
                            u32_block("EVT", shape),
                            container("Data", vec![i32_block("GeMT", 2)]),
                            container(
                                kind,
                                vec![
                                    u32_block("bEnb", 1),
                                    i32_block("PICd", mode),
                                    u32_block("ICbP", 1),
                                ],
                            ),
                        ],
                    )],
                ))
                .unwrap();
                let item = match kind {
                    "ItPr" => file.emitters[0].particle_items[0],
                    _ => file.emitters[0].emitter_items[0],
                };
                assert_eq!(item.parent_influence_coord, mode);
                assert!(item.influence_coord_pos);
                assert!(!item.influence_coord_rot);
                assert_eq!(
                    file.warnings
                        .iter()
                        .any(|warning| warning.contains("ground height queries")),
                    matches!(mode, 4..=7 | 9)
                );
                assert!(!file.warnings.iter().any(|warning| {
                    warning.starts_with(&format!("emitter[0].{kind}[0]: ICbP shape binding"))
                }));
            }
        }
    }
}

#[test]
fn coordinate_inheritance_diagnostics_omit_inactive_unstickiness() {
    let file = AvfxFile::parse(&container(
        "AVFX",
        vec![container(
            "Emit",
            vec![container(
                "ItPr",
                vec![
                    u32_block("bEnb", 1),
                    i32_block("PICd", 1),
                    u32_block("IPbV", 1),
                    u32_block("ICSK", 0x3f00_0000),
                ],
            )],
        )],
    ))
    .unwrap();
    assert!(
        !file
            .warnings
            .iter()
            .any(|warning| warning.contains("ICSK=0.5"))
    );
    assert!(!file.warnings.iter().any(|warning| warning.contains("IPbV")));
}

#[test]
fn validates_node_references_after_reading_forward_targets() {
    let file = AvfxFile::parse(&synthetic_avfx()).unwrap();
    assert!(
        file.warnings
            .iter()
            .all(|warning| !warning.starts_with("AVFX reference")),
        "{:?}",
        file.warnings
    );
}

#[test]
fn invalid_node_references_report_their_owner_without_reindexing() {
    let scheduler_item = |index| [u32_block("bEna", 1), u32_block("TlNo", index)].concat();
    let mut triggers = scheduler_item(u32::MAX).repeat(11);
    triggers.extend(scheduler_item(4));
    let bytes = container(
        "AVFX",
        vec![
            container(
                "Schd",
                vec![block("Item", &scheduler_item(1)), block("Trgr", &triggers)],
            ),
            container(
                "TmLn",
                vec![
                    u32_block("BnNo", 2),
                    container(
                        "Item",
                        vec![
                            u32_block("bEna", 1),
                            u32_block("EmNo", 1),
                            u32_block("BdNo", 3),
                            u32_block("EfNo", i32::MAX as u32),
                        ],
                    ),
                ],
            ),
            container(
                "Emit",
                vec![
                    u32_block("EfNo", 5),
                    container("ItPr", vec![u32_block("bEnb", 1), u32_block("TgtB", 7)]),
                    container(
                        "ItEm",
                        vec![
                            u32_block("bEnb", 1),
                            u32_block("TgtB", 7),
                            u32_block("bEnb", 1),
                            u32_block("TgtB", 1),
                        ],
                    ),
                ],
            ),
        ],
    );
    let file = AvfxFile::parse(&bytes).unwrap();
    let references: Vec<_> = file
        .warnings
        .iter()
        .filter(|warning| warning.starts_with("AVFX reference"))
        .collect();
    assert_eq!(references.len(), 8, "{references:?}");
    for (path, index, target, count) in [
        ("Schd[0].Item[0].TlNo", 1, "TmLn", 1),
        ("Schd[0].Trgr[11].TlNo", 4, "TmLn", 1),
        ("TmLn[0].BnNo", 2, "Bind", 0),
        ("TmLn[0].Item[0].EmNo", 1, "Emit", 1),
        ("TmLn[0].Item[0].BdNo", 3, "Bind", 0),
        ("Emit[0].EfNo", 5, "Efct", 0),
        ("Emit[0].ItPr[0].TgtB", 7, "Ptcl", 0),
        ("Emit[0].ItEm[0].TgtB", 1, "Emit", 1),
    ] {
        assert!(file.warnings.contains(&format!(
            "AVFX reference {path}: index {index} outside {target} table ({count} entries)"
        )));
    }
    assert_eq!(file.schedulers[0].items[0].timeline_index, 1);
    assert_eq!(file.timelines[0].items[0].emitter_index, 1);
    assert_eq!(file.timelines[0].items[0].effector_index, i32::MAX);
    assert_eq!(file.emitters[0].particle_items[0].target_index, 7);
    let mut quads = Vec::new();
    crate::sim::VfxRuntime::new(&file).sample(0.0, &mut quads);
    assert!(quads.is_empty());
}

#[test]
fn unassigned_and_disabled_node_references_do_not_warn() {
    let bytes = container(
        "AVFX",
        vec![
            container(
                "Schd",
                vec![container(
                    "Item",
                    vec![
                        u32_block("bEna", 1),
                        u32_block("TlNo", u32::MAX),
                        u32_block("bEna", 0),
                        u32_block("TlNo", 42),
                    ],
                )],
            ),
            container(
                "TmLn",
                vec![container(
                    "Item",
                    vec![
                        u32_block("bEna", 1),
                        u32_block("BdNo", (-2_i32) as u32),
                        u32_block("bEna", 0),
                        u32_block("EmNo", 42),
                        u32_block("BdNo", 42),
                        u32_block("EfNo", 42),
                    ],
                )],
            ),
            container(
                "Emit",
                vec![container(
                    "ItPr",
                    vec![
                        u32_block("bEnb", 1),
                        u32_block("TgtB", u32::MAX),
                        u32_block("bEnb", 0),
                        u32_block("TgtB", 42),
                    ],
                )],
            ),
        ],
    );
    let file = AvfxFile::parse(&bytes).unwrap();
    assert!(file.warnings.is_empty(), "{:?}", file.warnings);
    assert_eq!(file.timelines[0].items[0].binder_index, -2);
}

#[test]
fn timeline_binder_reference_diagnostics_use_signed_low_byte() {
    for (raw_timeline, raw_item, expected) in [
        (255, 254, Vec::<String>::new()),
        (
            256,
            257,
            vec![
                "AVFX reference TmLn[0].BnNo: index 0 outside Bind table (0 entries)"
                    .to_owned(),
                "AVFX reference TmLn[0].Item[0].BdNo: index 1 outside Bind table (0 entries)"
                    .to_owned(),
            ],
        ),
    ] {
        let bytes = container(
            "AVFX",
            vec![container(
                "TmLn",
                vec![
                    u32_block("BnNo", raw_timeline),
                    container(
                        "Item",
                        vec![u32_block("bEna", 1), u32_block("BdNo", raw_item)],
                    ),
                ],
            )],
        );
        let file = AvfxFile::parse(&bytes).unwrap();
        assert_eq!(file.timelines[0].binder_index, raw_timeline as i32);
        assert_eq!(file.timelines[0].items[0].binder_index, raw_item as i32);
        assert_eq!(file.warnings, expected);
    }
}

#[test]
fn timeline_item_target_diagnostics_use_signed_low_byte() {
    for (raw_emitter, raw_effector, raw_clip, target, expected) in [
        (255, 254, 253, AvfxTimelineItemTarget::None, Vec::<String>::new()),
        (
            256,
            257,
            258,
            AvfxTimelineItemTarget::Effector(1),
            vec![
                "AVFX reference TmLn[0].Item[0].EfNo: index 1 outside Efct table (0 entries)"
                    .to_owned(),
            ],
        ),
        (
            256,
            254,
            258,
            AvfxTimelineItemTarget::Emitter(0),
            vec![
                "AVFX reference TmLn[0].Item[0].EmNo: index 0 outside Emit table (0 entries)"
                    .to_owned(),
            ],
        ),
        (
            255,
            254,
            258,
            AvfxTimelineItemTarget::Clip(2),
            vec![
                "AVFX reference TmLn[0].Item[0].ClNo: index 2 outside TmLn[0].Clip table (0 entries)"
                    .to_owned(),
            ],
        ),
    ] {
        let bytes = container(
            "AVFX",
            vec![container(
                "TmLn",
                vec![container(
                    "Item",
                    vec![
                        u32_block("bEna", 1),
                        u32_block("EmNo", raw_emitter),
                        u32_block("EfNo", raw_effector),
                        u32_block("ClNo", raw_clip),
                    ],
                )],
            )],
        );
        let file = AvfxFile::parse(&bytes).unwrap();
        let item = file.timelines[0].items[0];
        assert_eq!(item.emitter_index, raw_emitter as i32);
        assert_eq!(item.effector_index, raw_effector as i32);
        assert_eq!(item.clip_index, raw_clip as i32);
        assert_eq!(item.target(), target);
        assert_eq!(file.warnings, expected);
    }
}

#[test]
fn model_morph_flag_is_the_low_bit_of_the_first_byte() {
    for (payload, expected) in [
        (&[][..], false),
        (&[2], false),
        (&[0, 1, 0, 0], false),
        (&[1], true),
        (&[255, 255, 255, 255], true),
    ] {
        let bytes = container(
            "AVFX",
            vec![container(
                "Ptcl",
                vec![
                    u32_block("PrVT", 5),
                    container("Data", vec![block("bShp", payload)]),
                ],
            )],
        );
        let file = AvfxFile::parse(&bytes).unwrap();
        let AvfxParticleData::Model { is_morph, .. } = file.particles[0].data else {
            unreachable!()
        };
        assert_eq!(is_morph, expected);
    }
}

#[test]
fn preserves_unsigned_list_indexes_and_resolves_null_mask() {
    for scalar_texture in [-1, 3, 255] {
        let bytes = container(
            "AVFX",
            vec![container(
                "Ptcl",
                vec![
                    u32_block("PrVT", 5),
                    container(
                        "TC1",
                        vec![
                            u32_block("bEna", 1),
                            i32_block("TxNo", scalar_texture),
                            block("TLst", &[255, 0, 127, 128, 254]),
                        ],
                    ),
                    container("Data", vec![block("MdNo", &[255, 0, 127, 128, 254])]),
                ],
            )],
        );
        let file = AvfxFile::parse(&bytes).unwrap();
        let particle = &file.particles[0];
        let texture = particle.texture_color1.as_ref().unwrap();
        assert_eq!(texture.texture_list, [255, 0, 127, 128, 254]);
        assert_eq!(texture.mask_texture_index, 255);
        assert_eq!(texture.effective_texture(), scalar_texture);
        assert_eq!(texture.tc1_static_texture(), -1);
        assert!(!texture.is_shape_mask());
        let AvfxParticleData::Model { model_indexes, .. } = &particle.data else {
            panic!("expected model data");
        };
        assert_eq!(model_indexes, &[255, 0, 127, 128, 254]);
    }
}

#[test]
fn parses_synthetic_file() {
    let file = AvfxFile::parse(&synthetic_avfx()).expect("synthetic avfx should parse");
    assert_eq!(file.version, 0x2011_0913);
    assert_eq!(file.schedulers.len(), 1);
    assert_eq!(file.timelines.len(), 1);
    assert_eq!(file.emitters.len(), 1);
    assert_eq!(file.particles.len(), 1);
    assert_eq!(file.binders.len(), 1);
    assert_eq!(
        file.texture_paths,
        vec!["vfx/eff/vws_test.atex".to_string()]
    );

    let scheduler = &file.schedulers[0];
    assert_eq!(scheduler.items.len(), 1);
    assert_eq!(scheduler.items[0].timeline_index, 0);
    assert_eq!(scheduler.triggers.len(), 12);

    let timeline = &file.timelines[0];
    assert_eq!(timeline.loop_end, 120);
    assert_eq!(timeline.items.len(), 1);
    assert_eq!(timeline.items[0].emitter_index, 0);

    let emitter = &file.emitters[0];
    assert_eq!(emitter.emitter_type, Some(EmitterType::Cone));
    assert_eq!(emitter.particle_items.len(), 1);
    assert_eq!(emitter.particle_items[0].create_count, 4);
    assert_eq!(emitter.life.value, 30.0);
    assert_eq!(emitter.rotation_order, 2);
    // 容器曲线：发射器 Pos.Y = 0.5、Scl.X = 2，缺省轴取默认。
    assert!((emitter.position.evaluate(0.0, 0.0)[1] - 0.5).abs() < 1.0e-6);
    assert!((emitter.position.evaluate(0.0, 0.0)[0]).abs() < 1.0e-6);
    assert!((emitter.scale.evaluate(0.0, 1.0)[0] - 2.0).abs() < 1.0e-6);
    assert!((emitter.scale.evaluate(0.0, 1.0)[1] - 1.0).abs() < 1.0e-6);
    match emitter.data.as_ref() {
        Some(AvfxEmitterData::Cone(cone)) => {
            assert!((cone.inner_size.evaluate(0.0)[2] - 0.1).abs() < 1.0e-6);
            assert_eq!(cone.rotation.angles[0].value(0.0, 0.0), 0.5);
        }
        other => panic!("expected cone emitter data, got {other:?}"),
    }

    let particle = &file.particles[0];
    assert_eq!(particle.particle_type, Some(ParticleType::Quad));
    assert_eq!(particle.draw_mode, 2);
    assert!(particle.is_billboard());
    // 颜色容器：RGB × Bri，alpha 包络。
    let rgba = particle.color.rgba(0.0);
    assert!((rgba[0] - 2.0).abs() < 1.0e-6); // 1.0 × Bri 2.0
    assert!((rgba[1] - 1.6).abs() < 1.0e-6); // 0.8 × 2.0
    assert!((rgba[2] - 0.8).abs() < 1.0e-6); // 0.4 × 2.0
    assert!((rgba[3] - 0.0).abs() < 1.0e-6);
    assert!((particle.color.rgba(30.0)[3] - 1.0).abs() < 1.0e-6);
    // 三轴曲线容器：Scl.X = 0.2，缺省轴默认。
    assert!((particle.scale.evaluate(0.0, 1.0)[0] - 0.2).abs() < 1.0e-6);
    assert!((particle.scale.evaluate(0.0, 1.0)[1] - 1.0).abs() < 1.0e-6);
    // 格式层便利值仍让 TLst 优先；TC1 客户端运行时不会回退 TxNo。
    let tc1 = particle.texture_color1.as_ref().expect("TC1");
    assert!(tc1.enabled);
    assert_eq!(tc1.mask_texture_index, 0);
    assert_eq!(tc1.effective_texture(), 0);
    assert_eq!(tc1.tc1_static_texture(), 0);
    // UvSt 两轴容器：Scl.X=0.5、Y 缺省 1；Scr.Y=0.25、X 缺省 0。
    assert_eq!(particle.uv_sets.len(), 1);
    let uv = &particle.uv_sets[0];
    assert!((uv.scale.evaluate(0.0, 1.0)[0] - 0.5).abs() < 1.0e-6);
    assert!((uv.scale.evaluate(0.0, 1.0)[1] - 1.0).abs() < 1.0e-6);
    assert!((uv.scroll.evaluate(0.0, 0.0)[1] - 0.25).abs() < 1.0e-6);
    assert!((uv.scroll.evaluate(0.0, 0.0)[0]).abs() < 1.0e-6);
    // Quad Data。
    assert_eq!(
        particle.data,
        AvfxParticleData::Quad {
            scaling_scale: 1,
            is_movement_particle: false,
        }
    );
    // 单 Modl 共存的发射顶点与绘制网格。
    assert_eq!(file.models.len(), 1);
    let model = &file.models[0];
    assert_eq!(model.emit_vertices.len(), 1);
    assert_eq!(model.emit_vertices[0].position, [0.1, 0.2, 0.3]);
    assert_eq!(model.emit_vertices[0].normal, [0.0, 1.0, 0.0]);
    assert_eq!(model.emit_vertices[0].color, [255, 128, 64, 255]);
    let draw = model.draw.as_ref().expect("draw model");
    assert_eq!(draw.vertices.len(), 3);
    assert!((draw.vertices[0].position[0] - 0.5).abs() < 1.0e-3);
    assert!((draw.vertices[0].uvs[0][0] - 0.25).abs() < 1.0e-3);
    assert_eq!(draw.indices, vec![0, 1, 2]);

    assert!(file.warnings.is_empty(), "{:?}", file.warnings);
    assert_eq!(file.unknown_blocks.len(), 0);
}

#[test]
fn emit_vertex_numbers_preserve_signed_values_and_file_order() {
    let values = [2_i16, 0, 1, i16::MIN, i16::MAX, -1, 2];
    let numbers: Vec<_> = values.into_iter().flat_map(i16::to_le_bytes).collect();
    let mut vertices = vec![0; 28 * values.len()];
    for (index, vertex) in vertices.chunks_exact_mut(28).enumerate() {
        vertex[..4].copy_from_slice(&(index as f32).to_le_bytes());
    }
    for numbers_first in [false, true] {
        let mut fields = vec![block("VEmt", &vertices), block("VNum", &numbers)];
        if numbers_first {
            fields.reverse();
        }
        let file =
            AvfxFile::parse(&container("AVFX", vec![container("Modl", fields)])).unwrap();
        let geometry = &file.models[0];
        assert_eq!(geometry.emit_vertex_numbers, values);
        let positions: Vec<_> = geometry
            .emit_vertices
            .iter()
            .map(|v| v.position[0])
            .collect();
        assert_eq!(positions, [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
        assert_eq!(
            file.warnings,
            ["Modl[0].VNum: 3 indexes outside VEmt; model births selecting them are skipped"]
        );
    }
}

#[test]
fn emit_vertex_number_count_mismatches_are_diagnosed_without_dropping_values() {
    for (vertex_count, number_count) in [(0, 1), (2, 1), (1, 2), (1, 0)] {
        let file = AvfxFile::parse(&container(
            "AVFX",
            vec![container(
                "Modl",
                vec![
                    block("VEmt", &vec![0; 28 * vertex_count]),
                    block("VNum", &vec![0; 2 * number_count]),
                ],
            )],
        ))
        .unwrap();
        assert_eq!(file.models[0].emit_vertices.len(), vertex_count);
        assert_eq!(file.models[0].emit_vertex_numbers.len(), number_count);
        assert!(file.warnings.contains(&format!(
            "Modl[0].VNum: {number_count} entries for {vertex_count} VEmt vertices"
        )));
    }
}

#[test]
fn missing_emit_vertex_numbers_are_diagnosed() {
    let file = AvfxFile::parse(&container(
        "AVFX",
        vec![container("Modl", vec![block("VEmt", &[0; 28])])],
    ))
    .unwrap();
    assert_eq!(
        file.warnings,
        ["Modl[0].VNum: 0 entries for 1 VEmt vertices"]
    );
    assert_eq!(file.models[0].emit_vertices.len(), 1);
    assert!(file.models[0].emit_vertex_numbers.is_empty());
}

#[test]
fn model_shape_rotation_and_optional_position_no_longer_warn_as_unsupported() {
    let file = AvfxFile::parse(&container(
        "AVFX",
        vec![container(
            "Emit",
            vec![
                u32_block("EVT", 5),
                container(
                    "Data",
                    vec![
                        i32_block("GeMT", 3),
                        curve("AnX", vec![key_bytes(0, 1, 0.0, 0.0, 0.5)], 0),
                        curve("AnZR", vec![key_bytes(0, 1, 0.0, 0.0, 0.3)], 0),
                    ],
                ),
                container(
                    "ItPr",
                    vec![
                        u32_block("bEnb", 1),
                        i32_block("PICd", 1),
                        u32_block("ICbP", 1),
                    ],
                ),
            ],
        )],
    ))
    .unwrap();
    assert!(file.warnings.is_empty(), "{:?}", file.warnings);
}

#[test]
fn draw_vertices_preserve_homogeneous_position_and_raw_directions() {
    let mut bytes = Vec::new();
    for value in [0.5_f32, -0.5, 0.25, 2.0] {
        bytes.extend_from_slice(&half::f16::from_f32(value).to_le_bytes());
    }
    bytes.extend_from_slice(&[0, 127, 128, 255, 254, 129, 64, 1]);
    bytes.extend_from_slice(&[32, 96, 160, 224]);
    for value in [0.25_f32, 0.75, -1.0, 2.0, 0.5, -0.5, 3.0, 4.0] {
        bytes.extend_from_slice(&half::f16::from_f32(value).to_le_bytes());
    }
    let file = AvfxFile::parse(&container(
        "AVFX",
        vec![container("Modl", vec![block("VDrw", &bytes)])],
    ))
    .unwrap();
    let vertex = &file.models[0].draw.as_ref().unwrap().vertices[0];
    assert_eq!(vertex.position, [0.5, -0.5, 0.25]);
    assert_eq!(vertex.position_w, 2.0);
    assert_eq!(vertex.normal, [0, 127, 128, 255]);
    assert_eq!(vertex.tangent, [254, 129, 64, 1]);
    assert_eq!(vertex.color, [32, 96, 160, 224]);
    assert_eq!(
        vertex.uvs,
        [[0.25, 0.75], [-1.0, 2.0], [0.5, -0.5], [3.0, 4.0]]
    );
}

#[test]
fn nested_truncation_and_curve_record_counts_are_diagnosed() {
    let truncated_header = container(
        "AVFX",
        vec![container("Emit", vec![block("CrI", &[0, 1, 2])])],
    );
    let file = AvfxFile::parse(&truncated_header).unwrap();
    assert!(
        file.warnings
            .iter()
            .any(|warning| warning.starts_with("AVFX.Emit.CrI at")
                && warning.contains("truncated block header"))
    );

    let mut truncated_keys = block("Keys", &[]);
    truncated_keys[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
    let bytes = container(
        "AVFX",
        vec![container(
            "Ptcl",
            vec![container(
                "Pos",
                vec![container("Y", vec![u32_block("KeyC", 1), truncated_keys])],
            )],
        )],
    );
    let file = AvfxFile::parse(&bytes).unwrap();
    assert!(
        file.warnings
            .iter()
            .any(|warning| warning.starts_with("AVFX.Ptcl.Pos.Y.Keys at")
                && warning.contains("declares 4294967295 bytes"))
    );
    assert!(
        file.warnings
            .iter()
            .any(|warning| warning.contains("KeyC") && warning.contains("parsed 0"))
    );

    for remainder in 1..16 {
        let bytes = container(
            "AVFX",
            vec![container(
                "Ptcl",
                vec![container(
                    "UvSt",
                    vec![container(
                        "Rot",
                        vec![
                            i32_block("KeyC", 2),
                            block("Keys", &vec![0; 16 + remainder]),
                        ],
                    )],
                )],
            )],
        );
        let file = AvfxFile::parse(&bytes).unwrap();
        assert_eq!(file.particles[0].uv_sets[0].rotation.keys.len(), 1);
        assert!(
            file.warnings
                .iter()
                .any(|warning| warning.starts_with("AVFX.Ptcl.UvSt.Rot.Keys")
                    && warning.contains("trailing bytes"))
        );
        assert!(
            file.warnings
                .iter()
                .any(|warning| warning.starts_with("AVFX.Ptcl.UvSt.Rot.KeyC")
                    && warning.contains("declared 2, parsed 1"))
        );
    }
}

#[test]
fn validation_distinguishes_containers_from_opaque_and_disabled_fields() {
    let bytes = container(
        "AVFX",
        vec![
            block("Futr", &[0xff; 13]),
            container("TmLn", vec![block("Clip", &[0xff; 164])]),
            container("Ptcl", vec![i32_block("Life", -1), i32_block("TC1", -1)]),
            container("Bind", vec![i32_block("Life", 60)]),
        ],
    );
    let file = AvfxFile::parse(&bytes).unwrap();
    assert!(file.warnings.is_empty(), "{:?}", file.warnings);
    assert_eq!(file.unknown_blocks["Futr"], 1);

    let mut missing_padding = block("bEnb", &[1]);
    missing_padding.truncate(9);
    let bytes = container(
        "AVFX",
        vec![container("Emit", vec![block("ItPr", &missing_padding)])],
    );
    let file = AvfxFile::parse(&bytes).unwrap();
    assert!(
        file.warnings
            .iter()
            .any(|warning| warning.starts_with("AVFX.Emit.ItPr")
                && warning.contains("missing block padding"))
    );
}

#[test]
fn global_boolean_options_keep_byte_payloads_and_missing_defaults() {
    let names = [
        "bDFP", "bFG", "bTS", "bASH", "bCBC", "bCul", "bCmS", "bFEL", "bOSE", "bOSt", "AFXe",
        "AFYe", "AFZe", "bGFE", "bLTS", "bAGS", "bSAB", "bSBV", "bSSV",
    ];
    for payload in [vec![0], vec![1], vec![1, 0, 0, 0], vec![]] {
        let file = AvfxFile::parse(&container(
            "AVFX",
            names.iter().map(|name| block(name, &payload)).collect(),
        ))
        .unwrap();
        let g = &file.global;
        let actual = [
            g.is_delay_fast_particle,
            g.is_fit_ground,
            g.is_transform_skip,
            g.is_all_stop_on_hide,
            g.can_be_clipped_out,
            g.clip_box_enabled,
            g.is_camera_space,
            g.is_full_env_light,
            g.ose,
            g.is_clip_own_setting,
            g.fade_enabled[0],
            g.fade_enabled[1],
            g.fade_enabled[2],
            g.global_fog_enabled,
            g.lts_enabled,
            g.ags_enabled,
            g.sab_enabled,
            g.sbv_enabled,
            g.ssv_enabled,
        ];
        assert_eq!(
            actual,
            [payload.first() == Some(&1); 19],
            "payload={payload:?}"
        );
    }
    assert_eq!(
        AvfxFile::parse(&container("AVFX", vec![])).unwrap().global,
        AvfxFile::parse(&container(
            "AVFX",
            names.iter().map(|name| block(name, &[0])).collect()
        ))
        .unwrap()
        .global
    );
}

#[test]
fn particle_boolean_options_keep_explicit_byte_zero_and_one() {
    let names = [
        "DsDt", "DsDw", "DsSp", "bS11", "bE24", "bATM", "bAFg", "bNea", "bFar", "bSCt",
    ];
    for payload in [vec![0], vec![1], vec![1, 0, 0, 0]] {
        let file = AvfxFile::parse(&container(
            "AVFX",
            vec![container(
                "Ptcl",
                names.iter().map(|name| block(name, &payload)).collect(),
            )],
        ))
        .unwrap();
        let p = &file.particles[0];
        assert_eq!(
            [
                p.depth_test,
                p.depth_write,
                p.is_soft_particle,
                p.s11_enabled,
                p.e24_enabled,
                p.is_apply_tone_map,
                p.is_apply_fog,
                p.clip_near_enable,
                p.clip_far_enable,
                p.simple_anim_enable,
            ],
            [payload[0] != 0; 10],
            "payload={payload:?}"
        );
    }
    for fields in [vec![], names.iter().map(|name| block(name, &[])).collect()] {
        let file =
            AvfxFile::parse(&container("AVFX", vec![container("Ptcl", fields)])).unwrap();
        let p = &file.particles[0];
        assert!(p.depth_test);
        assert!(!p.depth_write && !p.is_soft_particle);
    }
}

#[test]
fn effector_boolean_options_keep_byte_payloads() {
    for payload in [vec![0], vec![1], vec![1, 0, 0, 0]] {
        let file = AvfxFile::parse(&container(
            "AVFX",
            vec![
                container(
                    "Efct",
                    vec![
                        u32_block("EfVT", 0),
                        block("bAOV", &payload),
                        block("bAGm", &payload),
                        container(
                            "Data",
                            ["bSdw", "bChS", "bMpS", "bMvS"]
                                .iter()
                                .map(|name| block(name, &payload))
                                .collect(),
                        ),
                    ],
                ),
                container(
                    "Efct",
                    vec![
                        u32_block("EfVT", 5),
                        container("Data", vec![block("bOS", &payload)]),
                    ],
                ),
            ],
        ))
        .unwrap();
        let expected = payload[0] != 0;
        let effect = &file.effectors[0];
        assert_eq!([effect.affect_other_vfx, effect.affect_game], [expected; 2]);
        let Some(AvfxEffectorData::PointLight {
            enable_shadow,
            enable_character_shadow,
            enable_map_shadow,
            enable_move_shadow,
            ..
        }) = &effect.data
        else {
            panic!("missing PointLight");
        };
        assert_eq!(
            [
                *enable_shadow,
                *enable_character_shadow,
                *enable_map_shadow,
                *enable_move_shadow
            ],
            [expected; 4]
        );
        let Some(AvfxEffectorData::DirectionalBlur(blur)) = &file.effectors[1].data else {
            panic!("missing DirectionalBlur");
        };
        assert_eq!(blur.one_side, expected);
    }
}

#[test]
fn binder_missing_ring_progress_retains_native_zero_while_authored_one_is_preserved() {
    for value in [None, Some(1), Some(-1), Some(65535)] {
        let mut fields = vec![u32_block("bRng", 1)];
        if let Some(value) = value {
            fields.push(i32_block("RnPT", value));
        }
        let file = AvfxFile::parse(&container(
            "AVFX",
            vec![container(
                "Bind",
                vec![u32_block("BnVr", 2), container("Prp1", fields)],
            )],
        ))
        .unwrap();
        let properties = file.binders[0].properties_1.as_ref().unwrap();
        assert!(properties.ring_enabled);
        assert_eq!(properties.ring_progress_time, value.unwrap_or(0));
    }
}

#[test]
fn binder_boolean_options_keep_byte_and_wide_payloads() {
    let names = [
        "bStG", "bVSc", "bVSd", "bVSi", "bTSd", "bTSi", "bFTO", "bDSE", "bATS", "bIFY", "bBET",
    ];
    for payload in [
        vec![0],
        vec![255],
        vec![1, 0],
        vec![0, 0, 0],
        vec![0, 1, 0, 0],
    ] {
        let file = AvfxFile::parse(&container(
            "AVFX",
            vec![container(
                "Bind",
                names.iter().map(|name| block(name, &payload)).collect(),
            )],
        ))
        .unwrap();
        let binder = &file.binders[0];
        let actual = [
            binder.start_to_global_direction,
            binder.vfx_scale_enabled,
            binder.vfx_scale_depth_offset,
            binder.vfx_scale_interpolation,
            binder.transform_scale_depth_offset,
            binder.transform_scale_interpolation,
            binder.following_target_orientation,
            binder.document_scale_enabled,
            binder.adjust_to_screen_enabled,
            binder.ify,
            binder.bet,
        ];
        let expected = payload.iter().any(|value| *value != 0);
        assert_eq!(actual, [expected; 11], "payload={payload:?}");
        if expected {
            assert!(file.warnings.iter().any(|warning| warning.contains("bFTO")));
        }
    }
}

#[test]
fn camera_binder_diagnostics_follow_its_distance_and_root_inputs() {
    let distance = container("Data", vec![curve("Dst", vec![key_bytes(0, 1, 0.0, 0.0, 2.0)], 0)]);
    for (root_ags, data, expected) in [
        (false, Some(distance.clone()), None),
        (true, Some(distance), Some("uses the live view and bAGS")),
        (false, None, Some("needs compatible distance")),
    ] {
        let mut binder = vec![i32_block("BnVr", 3)];
        binder.extend(data);
        let file = AvfxFile::parse(&container("AVFX", vec![u32_block("bAGS", u32::from(root_ags)), container("Bind", binder)])).unwrap();
        let warning = file.warnings.iter().find(|s| s.starts_with("Bind[0]: Camera binder"));
        assert_eq!(warning.is_some(), expected.is_some());
        if let Some(expected) = expected {
            assert!(warning.unwrap().contains(expected));
        }
    }
}

#[test]
fn binder_transform_options_are_not_silent_when_enabled() {
    let file = AvfxFile::parse(&container(
        "AVFX",
        vec![container(
            "Bind",
            vec![
                i32_block("RoTp", 2),
                u32_block("bFTO", 1),
                u32_block("bDSE", 1),
                i32_block("bTSc", 1),
            ],
        )],
    ))
    .unwrap();
    assert!(
        file.warnings
            .iter()
            .any(|warning| warning.contains("bFTO, bDSE, bTSc"))
    );
    assert!(
        file.warnings
            .iter()
            .any(|warning| warning.contains("RoTp=2"))
    );
}

#[test]
fn binder_depth_offset_scale_flags_are_preserved_and_diagnosed() {
    let file = AvfxFile::parse(&container(
        "AVFX",
        vec![container(
            "Bind",
            vec![u32_block("bVSd", 1), u32_block("bTSd", 1)],
        )],
    ))
    .unwrap();
    assert!(file.binders[0].vfx_scale_depth_offset);
    assert!(file.binders[0].transform_scale_depth_offset);
    assert!(
        file.warnings
            .iter()
            .any(|warning| { warning.contains("Bind[0]") && warning.contains("bVSd, bTSd") })
    );

    let disabled = AvfxFile::parse(&container(
        "AVFX",
        vec![container(
            "Bind",
            vec![u32_block("bVSd", 0), u32_block("bTSd", 0)],
        )],
    ))
    .unwrap();
    assert!(!disabled.binders[0].vfx_scale_depth_offset);
    assert!(!disabled.binders[0].transform_scale_depth_offset);
    assert!(
        !disabled
            .warnings
            .iter()
            .any(|warning| { warning.contains("bVSd") || warning.contains("bTSd") })
    );
}

#[test]
fn binder_data_preserves_known_curves_and_opaque_fields() {
    let point_payload = [
        curve("SpS", vec![key_bytes(0, 1, 0.0, 0.0, 2.0)], 0),
        curve("SpSR", vec![key_bytes(0, 1, 0.0, 0.0, 0.5)], 0),
        block("Xtra", &[1, 2, 3, 4, 5]),
    ]
    .concat();
    let file = AvfxFile::parse(&container(
        "AVFX",
        vec![
            container(
                "Bind",
                vec![u32_block("BnVr", 0), block("Data", &point_payload)],
            ),
            container(
                "Bind",
                vec![
                    u32_block("BnVr", 1),
                    container(
                        "Data",
                        vec![curve("COF", vec![key_bytes(0, 1, 0.0, 0.0, 0.75)], 0)],
                    ),
                ],
            ),
            container(
                "Bind",
                vec![
                    u32_block("BnVr", 3),
                    container(
                        "Data",
                        vec![curve("DstR", vec![key_bytes(0, 1, 0.0, 0.0, 4.0)], 0)],
                    ),
                ],
            ),
        ],
    ))
    .unwrap();
    let point = file.binders[0].data.as_ref().unwrap();
    assert_eq!(point.spring_strength.as_ref().unwrap().value(0.0, 0.0), 2.0);
    assert_eq!(
        point
            .spring_strength_random
            .as_ref()
            .unwrap()
            .value(0.0, 0.0),
        0.5
    );
    assert_eq!(point.source.raw_payload, point_payload);
    assert!(point.source.curves.contains_key("SpS"));
    assert_eq!(
        file.binders[1]
            .data
            .as_ref()
            .unwrap()
            .carry_over_factor
            .as_ref()
            .unwrap()
            .value(0.0, 0.0),
        0.75
    );
    assert_eq!(
        file.binders[2]
            .data
            .as_ref()
            .unwrap()
            .distance_random
            .as_ref()
            .unwrap()
            .value(0.0, 0.0),
        4.0
    );
    assert!(
        file.warnings
            .iter()
            .any(|warning| warning.contains("Bind[0].Data"))
    );
    assert!(
        !file.warnings
            .iter()
            .any(|warning| warning.contains("Bind[1].Data"))
    );
    assert!(
        !file.warnings
            .iter()
            .any(|warning| warning.contains("Bind[2].Data"))
    );
}

#[test]
fn binder_data_curves_receive_nested_structure_diagnostics() {
    let file = AvfxFile::parse(&container(
        "AVFX",
        vec![container(
            "Bind",
            vec![
                u32_block("BnVr", 0),
                container(
                    "Data",
                    vec![container(
                        "SpS",
                        vec![u32_block("KeyC", 1), block("Keys", &[0; 3])],
                    )],
                ),
            ],
        )],
    ))
    .unwrap();
    assert!(file.warnings.iter().any(|warning| {
        warning.contains("AVFX.Bind.Data.SpS.Keys") && warning.contains("trailing bytes")
    }));
}

#[test]
fn effector_data_decodes_type_specific_fields_and_retains_payload() {
    let light_data = vec![
        color_curve("Col", vec![key_bytes(0, 1, 0.25, 0.5, 0.75)], None, None),
        curve("DstS", vec![key_bytes(0, 1, 0.0, 0.0, 2.0)], 0),
        curve3(
            "Pos",
            Some(vec![key_bytes(0, 1, 0.0, 0.0, 3.0)]),
            None,
            None,
        ),
        i32_block("Attn", 2),
        u32_block("bSdw", 1),
        u32_block("SCDN", 4.5_f32.to_bits()),
        block("Blob", &[0xff; 5]),
        i32_block("Dupe", 1),
        i32_block("Dupe", 2),
    ];
    let quake_data = vec![
        i32_block("Xtra", 1),
        curve("Att", vec![key_bytes(0, 1, 0.0, 0.0, 0.5)], 0),
        curve("RdOR", vec![key_bytes(0, 1, 0.0, 0.0, 8.0)], 0),
        curve3(
            "Rot",
            None,
            Some(vec![key_bytes(0, 1, 0.0, 0.0, 30.0)]),
            None,
        ),
    ];
    let file = AvfxFile::parse(&container(
        "AVFX",
        vec![
            container(
                "Efct",
                vec![u32_block("EfVT", 0), container("Data", light_data.clone())],
            ),
            container(
                "Efct",
                vec![u32_block("EfVT", 6), container("Data", quake_data.clone())],
            ),
            container(
                "Efct",
                vec![u32_block("EfVT", 9), container("Data", quake_data)],
            ),
        ],
    ))
    .unwrap();
    let light = &file.effectors[0];
    assert_eq!(light.data_payload, light_data.concat());
    let Some(AvfxEffectorData::PointLight {
        color,
        distance_scale,
        position,
        attenuation,
        enable_shadow,
        shadow_create_distance_near,
        ..
    }) = &light.data
    else {
        panic!("expected point light data");
    };
    assert_eq!(color.rgb.as_ref().unwrap().keys[0].x, 0.25);
    assert_eq!(distance_scale.as_ref().unwrap().value(0.0, 0.0), 2.0);
    assert_eq!(
        position
            .as_ref()
            .unwrap()
            .x
            .as_ref()
            .unwrap()
            .value(0.0, 0.0),
        3.0
    );
    assert_eq!(*attenuation, Some(2));
    assert!(*enable_shadow);
    assert_eq!(*shadow_create_distance_near, Some(4.5));
    for effector in &file.effectors[1..] {
        let Some(AvfxEffectorData::CameraQuake {
            attenuation,
            radius_out_random,
            rotation,
            ..
        }) = &effector.data
        else {
            panic!("expected camera quake data");
        };
        assert_eq!(attenuation.as_ref().unwrap().value(0.0, 0.0), 0.5);
        assert_eq!(radius_out_random.as_ref().unwrap().value(0.0, 0.0), 8.0);
        assert_eq!(
            rotation
                .as_ref()
                .unwrap()
                .y
                .as_ref()
                .unwrap()
                .value(0.0, 0.0),
            30.0
        );
    }
    assert_eq!(
        file.warnings
            .iter()
            .filter(|warning| warning.contains(".Data: effector data"))
            .count(),
        1
    );
    assert_eq!(file.warnings.iter().filter(|w| w.ends_with("unhandled field Xtra")).count(), 2);
}

#[test]
fn effector_data_maps_blur_light_and_unknown_types() {
    let payload = vec![
        curve("Len", vec![key_bytes(0, 1, 0.0, 0.0, 2.0)], 0),
        curve("AStr", vec![key_bytes(0, 1, 0.0, 0.0, 3.0)], 0),
        curve("Ang", vec![key_bytes(0, 1, 0.0, 0.0, 4.0)], 0),
        curve("Gra", vec![key_bytes(0, 1, 0.0, 0.0, 5.0)], 0),
        curve("IRad", vec![key_bytes(0, 1, 0.0, 0.0, 6.0)], 0),
        curve("ORad", vec![key_bytes(0, 1, 0.0, 0.0, 7.0)], 0),
        u32_block("FSDc", 1.5_f32.to_bits()),
        u32_block("bOS", 1),
    ];
    let fields = [1, 3, 4, 5, 7, 8, 99]
        .into_iter()
        .map(|raw_type| {
            container(
                "Efct",
                vec![
                    u32_block("EfVT", raw_type),
                    container("Data", payload.clone()),
                ],
            )
        })
        .collect();
    let file = AvfxFile::parse(&container("AVFX", fields)).unwrap();
    assert!(matches!(
        file.effectors[0].data,
        Some(AvfxEffectorData::DirectionalLight { .. })
    ));
    assert!(matches!(
        file.effectors[1].data,
        Some(AvfxEffectorData::ChromaticAberration { .. })
    ));
    assert!(matches!(
        file.effectors[2].data,
        Some(AvfxEffectorData::GaussianBlur(_))
    ));
    assert!(matches!(
        file.effectors[3].data,
        Some(AvfxEffectorData::DirectionalBlur(_))
    ));
    assert!(matches!(
        file.effectors[4].data,
        Some(AvfxEffectorData::RadialBlur(_))
    ));
    assert!(matches!(
        file.effectors[5].data,
        Some(AvfxEffectorData::Other)
    ));
    assert!(matches!(
        file.effectors[6].data,
        Some(AvfxEffectorData::Other)
    ));
    let Some(AvfxEffectorData::DirectionalBlur(blur)) = &file.effectors[3].data else {
        unreachable!();
    };
    assert_eq!(blur.angle_strength.as_ref().unwrap().value(0.0, 0.0), 3.0);
    assert_eq!(blur.angle.as_ref().unwrap().value(0.0, 0.0), 4.0);
    assert_eq!(blur.fade_start_distance, Some(1.5));
    assert!(blur.one_side);
    assert!(blur.gradation.is_none());
    assert!(blur.inner_radius.is_none());
    assert!(blur.outer_radius.is_none());
    for effector in [&file.effectors[2], &file.effectors[4]] {
        let blur = match effector.data.as_ref().unwrap() {
            AvfxEffectorData::GaussianBlur(blur) | AvfxEffectorData::RadialBlur(blur) => blur,
            _ => unreachable!(),
        };
        assert_eq!(blur.gradation.as_ref().unwrap().value(0.0, 0.0), 5.0);
        assert_eq!(blur.inner_radius.as_ref().unwrap().value(0.0, 0.0), 6.0);
        assert_eq!(blur.outer_radius.as_ref().unwrap().value(0.0, 0.0), 7.0);
        assert!(blur.angle_strength.is_none());
        assert!(blur.angle.is_none());
        assert!(!blur.one_side);
    }
    assert!(
        file.effectors
            .iter()
            .all(|effector| effector.data_payload == payload.concat())
    );
}

#[test]
fn effector_data_curves_receive_nested_structure_diagnostics() {
    let file = AvfxFile::parse(&container(
        "AVFX",
        vec![
            container(
                "Efct",
                vec![
                    u32_block("EfVT", 1),
                    container(
                        "Data",
                        vec![container(
                            "Amb",
                            vec![container(
                                "RGB",
                                vec![
                                    i32_block("KeyC", 2),
                                    block("Keys", &key_bytes(0, 1, 1.0, 1.0, 1.0)),
                                ],
                            )],
                        )],
                    ),
                ],
            ),
            container(
                "Ptcl",
                vec![
                    u32_block("PrVT", 0),
                    container("Data", vec![u32_block("Str", 1)]),
                ],
            ),
        ],
    ))
    .unwrap();
    assert!(file.warnings.iter().any(|warning| {
        warning.contains("AVFX.Efct.Data.Amb.RGB.KeyC")
            && warning.contains("declared 2, parsed 1")
    }));
    assert!(
        file.warnings
            .iter()
            .all(|warning| !warning.contains("AVFX.Ptcl.Data.Str"))
    );
}

#[test]
fn emitter_shape_data_preserves_rotation_random_curves_and_raw_fields() {
    let names = [
        "AnX", "AnY", "AnZ", "AnXR", "AnYR", "AnZR", "IjSR", "InS", "InSR", "OuS", "OuSR",
        "Rad", "RadR", "Rads", "IjS", "IjA", "IjAR", "Len",
    ];
    let mut expected = BTreeMap::new();
    let mut fields = vec![
        block("ROT", &[5]),
        i32_block("GeMT", 7),
        i32_block("DivX", 8),
        i32_block("DivY", 9),
        i32_block("MdNo", -1),
    ];
    for (index, name) in names.into_iter().enumerate() {
        let value = index as f32 + 0.25;
        let keys = vec![
            key_bytes(-5, 0, 0.2, 0.7, value),
            key_bytes(13, 2, 0.3, 0.8, -value),
        ];
        fields.push(container(
            name,
            vec![
                i32_block("KeyC", 2),
                u32_block("BvPr", BEHAVIOR_REPEAT),
                u32_block("BvPo", BEHAVIOR_ADD),
                u32_block("RanT", 5),
                block("Keys", &keys.concat()),
            ],
        ));
        expected.insert(
            name,
            AvfxCurve {
                pre_behavior: BEHAVIOR_REPEAT,
                post_behavior: BEHAVIOR_ADD,
                random_type: 5,
                keys: vec![
                    AvfxCurveKey {
                        time: -5,
                        interpolation: 0,
                        x: 0.2,
                        y: 0.7,
                        z: value,
                    },
                    AvfxCurveKey {
                        time: 13,
                        interpolation: 2,
                        x: 0.3,
                        y: 0.8,
                        z: -value,
                    },
                ],
            },
        );
    }
    fields.extend([
        block("Blob", &[0xff; 13]),
        i32_block("Dupe", 1),
        i32_block("Dupe", 2),
    ]);
    for raw_type in [0, 1, 2, 3, 4, 5, 999] {
        let file = AvfxFile::parse(&container(
            "AVFX",
            vec![container(
                "Emit",
                vec![
                    u32_block("EVT", raw_type),
                    container("Data", fields.clone()),
                ],
            )],
        ))
        .unwrap();
        let emitter = &file.emitters[0];
        assert_eq!(emitter.data_payload, fields.concat(), "type {raw_type}");
        let (rotation, speed, speed_random) = match &emitter.data {
            Some(AvfxEmitterData::Cone(data)) => {
                assert_eq!(data.inner_size, expected["InS"]);
                assert_eq!(data.inner_size_random, expected["InSR"]);
                assert_eq!(data.outer_size, expected["OuS"]);
                assert_eq!(data.outer_size_random, expected["OuSR"]);
                assert_eq!(data.injection_angle, expected["IjA"]);
                assert_eq!(data.injection_angle_random, expected["IjAR"]);
                (
                    &data.rotation,
                    &data.injection_speed,
                    &data.injection_speed_random,
                )
            }
            Some(AvfxEmitterData::ConeModel(data)) => {
                assert_eq!(
                    (data.generate_method, data.divide_x, data.divide_y),
                    (7, 8, 9)
                );
                assert_eq!(data.radius, expected["Rad"]);
                assert_eq!(data.radius_random, expected["RadR"]);
                assert_eq!(data.injection_angle, expected["IjA"]);
                assert_eq!(data.injection_angle_random, expected["IjAR"]);
                (
                    &data.rotation,
                    &data.injection_speed,
                    &data.injection_speed_random,
                )
            }
            Some(AvfxEmitterData::SphereModel(data)) => {
                assert_eq!(
                    (data.generate_method, data.divide_x, data.divide_y),
                    (7, 8, 9)
                );
                assert_eq!(data.radius, expected["Rads"]);
                (
                    &data.rotation,
                    &data.injection_speed,
                    &data.injection_speed_random,
                )
            }
            Some(AvfxEmitterData::CylinderModel(data)) => {
                assert_eq!(
                    (data.generate_method, data.divide_x, data.divide_y),
                    (7, 8, 9)
                );
                assert_eq!(data.radius, expected["Rad"]);
                assert_eq!(data.length, expected["Len"]);
                (
                    &data.rotation,
                    &data.injection_speed,
                    &data.injection_speed_random,
                )
            }
            Some(AvfxEmitterData::Model(data)) => {
                assert_eq!((data.model_index, data.generate_method), (-1, 7));
                (
                    &data.rotation,
                    &data.injection_speed,
                    &data.injection_speed_random,
                )
            }
            None if raw_type == 0 || raw_type == 999 => continue,
            other => panic!("unexpected type {raw_type}: {other:?}"),
        };
        assert_eq!(rotation.order, 5);
        for (axis, name) in ["AnX", "AnY", "AnZ"].into_iter().enumerate() {
            assert_eq!(rotation.angles[axis], expected[name]);
        }
        for (axis, name) in ["AnXR", "AnYR", "AnZR"].into_iter().enumerate() {
            assert_eq!(rotation.angles_random[axis], expected[name]);
        }
        assert_eq!(*speed, expected["IjS"]);
        assert_eq!(*speed_random, expected["IjSR"]);
    }
}

#[test]
fn emitter_vr_preserves_base_and_random_curves_and_reports_motion_scope() {
    for (index, field) in ["VRX", "VRY", "VRZ", "VRXR", "VRYR", "VRZR"]
        .into_iter()
        .enumerate()
    {
        let file = AvfxFile::parse(&container(
            "AVFX",
            vec![container(
                "Emit",
                vec![container(
                    field,
                    vec![
                        i32_block("KeyC", 1),
                        u32_block("BvPr", BEHAVIOR_REPEAT),
                        u32_block("BvPo", BEHAVIOR_ADD),
                        u32_block("RanT", 5),
                        block("Keys", &key_bytes(7, 2, 0.2, 0.8, -0.5)),
                    ],
                )],
            )],
        ))
        .unwrap();
        let emitter = &file.emitters[0];
        let curves: Vec<_> = emitter
            .rotation_velocity
            .iter()
            .chain(&emitter.rotation_velocity_random)
            .collect();
        for (axis, curve) in curves.iter().enumerate() {
            assert_eq!(curve.keys.len(), usize::from(axis == index), "{field}");
        }
        assert_eq!(curves[index].keys[0].time, 7);
        assert_eq!(curves[index].keys[0].z, -0.5);
        assert_eq!(curves[index].keys[0].interpolation, 2);
        assert_eq!(curves[index].keys[0].x, 0.2);
        assert_eq!(curves[index].keys[0].y, 0.8);
        assert_eq!(curves[index].random_type, 5);
        assert_eq!(curves[index].pre_behavior, BEHAVIOR_REPEAT);
        assert_eq!(curves[index].post_behavior, BEHAVIOR_ADD);
        assert_eq!(
            file.warnings,
            [format!(
                "Emit[0]: nonzero {field} steer this emitter's injected velocity at each staged motion callback; the continuous sampler integrates the curves"
            )]
        );

        let malformed = AvfxFile::parse(&container(
            "AVFX",
            vec![container(
                "Emit",
                vec![container(
                    field,
                    vec![i32_block("KeyC", 1), block("Keys", &[])],
                )],
            )],
        ))
        .unwrap();
        assert!(
            malformed
                .warnings
                .iter()
                .any(|warning| { warning.contains(field) && warning.contains("KeyC") }),
            "{field}: {:?}",
            malformed.warnings
        );
    }
}

#[test]
fn particle_vr_diagnostics_identify_approximate_direction_curves() {
    for field in ["VRX", "VRY", "VRZ", "VRXR", "VRYR", "VRZR"] {
        let file = AvfxFile::parse(&container(
            "AVFX",
            vec![
                container("Ptcl", vec![u32_block("PrVT", 8)]),
                container(
                    "Ptcl",
                    vec![
                        u32_block("PrVT", 8),
                        curve(field, vec![key_bytes(0, 1, 1.0, 1.0, -0.5)], 0),
                    ],
                ),
            ],
        ))
        .unwrap();
        assert_eq!(
            file.warnings,
            [format!(
                "Ptcl[1]: nonzero {field} direction curves use continuous integration; client update clocks and full coordinate inheritance remain approximate"
            )]
        );
        let particle = &file.particles[1];
        assert_eq!(
            particle
                .rotation_velocity
                .iter()
                .chain(&particle.rotation_velocity_random)
                .flat_map(|curve| &curve.keys)
                .map(|key| key.z)
                .collect::<Vec<_>>(),
            [-0.5]
        );
    }
    let file = AvfxFile::parse(&container(
        "AVFX",
        vec![container(
            "Ptcl",
            vec![
                u32_block("PrVT", 8),
                curve("VRX", vec![key_bytes(0, 0, 1.0, 1.0, 0.0)], 0),
                curve("VRY", vec![], 0),
                curve("VRZR", vec![key_bytes(0, 1, 1.0, 1.0, 0.0)], 0),
            ],
        )],
    ))
    .unwrap();
    assert!(file.warnings.is_empty(), "{:?}", file.warnings);
}

#[test]
fn cone_model_binding_diagnostics_only_report_active_always_curves() {
    for kind in ["ItPr", "ItEm"] {
        for mode in [1, 4, 12, 6] {
            for follow in [false, true] {
                let file = AvfxFile::parse(&container(
                    "AVFX",
                    vec![container(
                        "Emit",
                        vec![
                            u32_block("EVT", 2),
                            container(
                                "Data",
                                vec![
                                    i32_block("GeMT", 3),
                                    container(
                                        "AnXR",
                                        vec![
                                            u32_block("RanT", mode),
                                            u32_block("KeyC", 1),
                                            block("Keys", &key_bytes(0, 1, 0.0, 0.0, 0.5)),
                                        ],
                                    ),
                                ],
                            ),
                            container(
                                kind,
                                vec![
                                    u32_block("bEnb", 1),
                                    i32_block("PICd", 1),
                                    u32_block("ICbP", u32::from(follow)),
                                ],
                            ),
                        ],
                    )],
                ))
                .unwrap();
                if follow && matches!(mode, 4 | 12) {
                    assert_eq!(
                        file.warnings,
                        [format!(
                            "emitter[0].{kind}[0]: ICbP ConeModel AnXR Always curves use integer-frame random samples; client callback caches are unsupported"
                        )]
                    );
                } else {
                    assert!(file.warnings.is_empty(), "{:?}", file.warnings);
                }
            }
        }
    }
}

#[test]
fn sphere_model_defaults_signed_divisions_and_binding_diagnostics() {
    for kind in ["ItPr", "ItEm"] {
        for (fields, expected) in [
            (vec![], None),
            (vec![i32_block("DivY", 254)], None),
            (vec![i32_block("DivX", 260), i32_block("GeMT", 263)], None),
            (
                vec![i32_block("DivX", 128)],
                Some("nonpositive signed-byte DivX"),
            ),
            (
                vec![i32_block("DivX", 256)],
                Some("nonpositive signed-byte DivX"),
            ),
            (vec![i32_block("DivY", 256)], Some("zero signed-byte DivY")),
            (
                vec![i32_block("GeMT", 8)],
                Some("unsupported; sphere-model births are skipped"),
            ),
        ] {
            let file = AvfxFile::parse(&container(
                "AVFX",
                vec![container(
                    "Emit",
                    vec![
                        u32_block("EVT", 3),
                        container("Data", fields.clone()),
                        container(
                            kind,
                            vec![
                                u32_block("bEnb", 1),
                                i32_block("PICd", 1),
                                u32_block("ICbP", 1),
                            ],
                        ),
                    ],
                )],
            ))
            .unwrap();
            let Some(AvfxEmitterData::SphereModel(data)) = &file.emitters[0].data else {
                unreachable!()
            };
            if fields.is_empty() {
                assert_eq!((data.divide_x, data.divide_y), (3, 3));
            }
            match expected {
                Some(text) => {
                    assert_eq!(file.warnings.iter().filter(|v| v.contains(text)).count(), 1)
                }
                None => assert!(file.warnings.is_empty(), "{:?}", file.warnings),
            }
        }
        for method in 0..8 {
            for mode in [0, 4, 12, 6] {
                for follow in [false, true] {
                    let file = AvfxFile::parse(&container(
                        "AVFX",
                        vec![container(
                            "Emit",
                            vec![
                                u32_block("EVT", 3),
                                container(
                                    "Data",
                                    vec![
                                        i32_block("GeMT", method),
                                        container(
                                            "AnXR",
                                            vec![
                                                u32_block("RanT", mode),
                                                u32_block("KeyC", 1),
                                                block("Keys", &key_bytes(0, 1, 0.0, 0.0, 0.5)),
                                            ],
                                        ),
                                    ],
                                ),
                                container(
                                    kind,
                                    vec![
                                        u32_block("bEnb", 1),
                                        i32_block("PICd", 1),
                                        u32_block("ICbP", u32::from(follow)),
                                    ],
                                ),
                            ],
                        )],
                    ))
                    .unwrap();
                    assert_eq!(
                        file.warnings.len(),
                        usize::from(follow && method & 2 != 0 && matches!(mode, 4 | 12)),
                        "{:?}",
                        file.warnings
                    );
                    assert!(
                        file.warnings
                            .iter()
                            .all(|v| v.contains("ICbP SphereModel AnXR Always curves"))
                    );
                }
            }
        }
    }
}

#[test]
fn cylinder_model_defaults_zero_y_and_binding_diagnostics_follow_client_fields() {
    for kind in ["ItPr", "ItEm"] {
        for (fields, expected) in [
            (vec![], None),
            (vec![i32_block("DivY", 0)], None),
            (vec![i32_block("DivX", 256)], Some("zero low-byte DivX")),
            (
                vec![i32_block("GeMT", 8)],
                Some("unsupported; cylinder-model births are skipped"),
            ),
            (vec![i32_block("GeMT", 259)], None),
            (
                vec![container(
                    "AnXR",
                    vec![
                        u32_block("RanT", 12),
                        u32_block("KeyC", 1),
                        block("Keys", &key_bytes(0, 1, 0.0, 0.0, 0.5)),
                    ],
                )],
                Some("ICbP CylinderModel AnXR Always curves"),
            ),
        ] {
            let file = AvfxFile::parse(&container(
                "AVFX",
                vec![container(
                    "Emit",
                    vec![
                        u32_block("EVT", 4),
                        container("Data", fields.clone()),
                        container(
                            kind,
                            vec![
                                u32_block("bEnb", 1),
                                i32_block("PICd", 1),
                                u32_block("ICbP", 1),
                            ],
                        ),
                    ],
                )],
            ))
            .unwrap();
            let Some(AvfxEmitterData::CylinderModel(data)) = &file.emitters[0].data else {
                panic!("CylinderModel")
            };
            if fields.is_empty() {
                assert_eq!((data.divide_x, data.divide_y), (3, 3));
            }
            match expected {
                Some(message) => assert!(
                    file.warnings.iter().any(|v| v.contains(message)),
                    "{:?}",
                    file.warnings
                ),
                None => assert!(file.warnings.is_empty(), "{:?}", file.warnings),
            }
        }
    }
}

#[test]
fn cone_model_defaults_and_degenerate_divisions_are_explicit() {
    for (fields, diagnostic) in [
        (vec![], None),
        (vec![i32_block("GeMT", 8)], Some("unsupported")),
        (vec![i32_block("DivX", 256)], Some("zero low-byte")),
        (vec![i32_block("DivY", 0)], Some("zero low-byte")),
        (vec![i32_block("GeMT", 260)], None),
    ] {
        let file = AvfxFile::parse(&container(
            "AVFX",
            vec![container(
                "Emit",
                vec![
                    u32_block("EVT", 2),
                    container("Data", fields.clone()),
                    container(
                        "ItPr",
                        vec![
                            u32_block("bEnb", 1),
                            i32_block("PICd", 1),
                            u32_block("ICbP", 1),
                        ],
                    ),
                ],
            )],
        ))
        .unwrap();
        let Some(AvfxEmitterData::ConeModel(data)) = &file.emitters[0].data else {
            panic!("ConeModel")
        };
        if fields.is_empty() {
            assert_eq!((data.divide_x, data.divide_y), (3, 3));
        }
        if let Some(diagnostic) = diagnostic {
            assert!(
                file.warnings
                    .iter()
                    .any(|warning| warning.contains(diagnostic)),
                "{:?}",
                file.warnings
            );
        } else {
            assert!(file.warnings.is_empty(), "{:?}", file.warnings);
        }
    }
}

#[test]
fn model_shape_byte_fields_preserve_raw_values_and_validate_effective_references() {
    for (index, effective) in [(256, 0), (-256, 0), (257, 1), (255, -1), (128, -128)] {
        let file = AvfxFile::parse(&container(
            "AVFX",
            vec![
                container("Modl", vec![]),
                container(
                    "Emit",
                    vec![
                        u32_block("EVT", 5),
                        container(
                            "Data",
                            vec![
                                i32_block("MdNo", index),
                                i32_block("GeMT", 259),
                                i32_block("ROT", 256),
                            ],
                        ),
                    ],
                ),
            ],
        ))
        .unwrap();
        let Some(AvfxEmitterData::Model(data)) = &file.emitters[0].data else {
            unreachable!()
        };
        assert_eq!(
            (data.model_index, data.generate_method, data.rotation.order),
            (index, 259, 256)
        );
        if effective == 1 {
            assert_eq!(file.warnings.len(), 1, "{:?}", file.warnings);
            assert_eq!(
                file.warnings[0],
                "AVFX reference Emit[0].Data.MdNo: index 1 outside Modl table (1 entries)"
            );
        } else {
            assert!(file.warnings.is_empty(), "{:?}", file.warnings);
        }
    }
}

#[test]
fn model_binding_diagnostics_only_report_on_vertex_always_angles() {
    for kind in ["ItPr", "ItEm"] {
        for method in 0..8 {
            for mode in [1, 4, 12, 6] {
                let file = AvfxFile::parse(&container(
                    "AVFX",
                    vec![container(
                        "Emit",
                        vec![
                            u32_block("EVT", 5),
                            container(
                                "Data",
                                vec![
                                    i32_block("GeMT", method + 256),
                                    container(
                                        "AnYR",
                                        vec![
                                            u32_block("RanT", mode),
                                            u32_block("KeyC", 1),
                                            block("Keys", &key_bytes(0, 1, 0.0, 0.0, 0.5)),
                                        ],
                                    ),
                                ],
                            ),
                            container(
                                kind,
                                vec![
                                    u32_block("bEnb", 1),
                                    i32_block("PICd", 1),
                                    u32_block("ICbP", 1),
                                ],
                            ),
                        ],
                    )],
                ))
                .unwrap();
                if method & 2 != 0 && matches!(mode, 4 | 12) {
                    assert_eq!(
                        file.warnings,
                        [format!(
                            "emitter[0].{kind}[0]: ICbP Model AnYR Always curves use integer-frame random samples; client callback caches are unsupported"
                        )]
                    );
                } else {
                    assert!(file.warnings.is_empty(), "{:?}", file.warnings);
                }
            }
        }
    }
}

#[test]
fn emitter_shape_diagnostics_accept_consumed_curves_and_report_unknown_types() {
    let zero = curve("AnX", vec![key_bytes(0, 0, 1.0, 1.0, 0.0)], 0);
    let nonzero = |name| curve(name, vec![key_bytes(0, 1, 0.0, 0.0, 0.5)], 0);
    for (raw_type, shape_field, supported) in [
        (1, "IjA", "InS"),
        (2, "RadR", "IjA"),
        (3, "AnZR", "Rads"),
        (4, "Len", "Rad"),
        (5, "AnYR", "IjS"),
    ] {
        let file = AvfxFile::parse(&container(
            "AVFX",
            vec![
                container("Emit", vec![u32_block("EVT", 0)]),
                container(
                    "Emit",
                    vec![
                        u32_block("EVT", raw_type),
                        container(
                            "Data",
                            vec![
                                zero.clone(),
                                nonzero(shape_field),
                                nonzero("IjSR"),
                                nonzero(supported),
                            ],
                        ),
                    ],
                ),
            ],
        ))
        .unwrap();
        assert!(file.warnings.is_empty(), "{:?}", file.warnings);
    }
    let file = AvfxFile::parse(&container(
        "AVFX",
        vec![container(
            "Emit",
            vec![
                u32_block("EVT", 1),
                container("Data", vec![zero, curve("IjSR", vec![], 0)]),
            ],
        )],
    ))
    .unwrap();
    assert!(file.warnings.is_empty(), "{:?}", file.warnings);

    for with_data in [false, true] {
        let mut fields = vec![u32_block("EVT", 999)];
        if with_data {
            fields.push(container("Data", vec![block("Blob", &[0xff; 13])]));
        }
        let file =
            AvfxFile::parse(&container("AVFX", vec![container("Emit", fields)])).unwrap();
        assert_eq!(
            file.warnings,
            ["emitter[0] EVT=999 is unsupported; sampler uses point fallback"]
        );
    }
}

#[test]
fn emitter_shape_rotation_and_random_curve_truncation_is_diagnosed() {
    for name in [
        "AnX", "AnY", "AnZ", "AnXR", "AnYR", "AnZR", "InSR", "OuSR", "IjSR", "IjAR", "RadR",
    ] {
        let file = AvfxFile::parse(&container(
            "AVFX",
            vec![container(
                "Emit",
                vec![
                    u32_block("EVT", 1),
                    container(
                        "Data",
                        vec![container(
                            name,
                            vec![u32_block("KeyC", 1), block("Keys", &[0; 15])],
                        )],
                    ),
                ],
            )],
        ))
        .unwrap();
        assert!(
            file.warnings.iter().any(|warning| {
                warning.starts_with(&format!("AVFX.Emit.Data.{name}.Keys at 0x"))
                    && warning.contains("15 trailing bytes")
            }),
            "{name}: {:?}",
            file.warnings
        );
        assert!(
            file.warnings.iter().any(|warning| {
                warning.starts_with(&format!("AVFX.Emit.Data.{name}.KeyC at 0x"))
                    && warning.contains("declared 1, parsed 0")
            }),
            "{name}: {:?}",
            file.warnings
        );
    }
}

#[test]
fn windmill_preserves_uv_type_and_diagnoses_unsupported_low_byte() {
    for raw in [None, Some(0), Some(1), Some(257), Some(2), Some(-1)] {
        let fields = raw
            .map(|value| i32_block("WUvT", value))
            .into_iter()
            .collect();
        let file = AvfxFile::parse(&container(
            "AVFX",
            vec![container(
                "Ptcl",
                vec![
                    u32_block("PrVT", 2),
                    i32_block("RBDT", 0),
                    container("Data", fields),
                ],
            )],
        ))
        .unwrap();
        assert_eq!(
            file.particles[0].data,
            AvfxParticleData::Windmill {
                uv_type: raw.unwrap_or(0)
            }
        );
        assert!(
            !file
                .warnings
                .iter()
                .any(|w| w.contains("quad approximation") || w.contains("RBDT"))
        );
        assert_eq!(
            file.warnings.iter().any(|w| w.contains("Windmill WUvT")),
            raw.unwrap_or(0) as u8 > 1
        );
    }
}

#[test]
fn texture_filters_preserve_known_advanced_modes_and_diagnose_unknown_values() {
    let texture = |name, enabled, filter| {
        container(
            name,
            vec![u32_block("bEna", enabled), i32_block("TFT", filter)],
        )
    };
    let file = AvfxFile::parse(&container(
        "AVFX",
        vec![
            container(
                "Ptcl",
                vec![
                    u32_block("PrVT", 5),
                    texture("TC1", 1, 2),
                    texture("TC2", 1, 3),
                    texture("TC3", 1, 9),
                    texture("TC4", 0, 4),
                    texture("TD", 1, 4),
                    texture("TP", 1, 2),
                    texture("TN", 1, 7),
                    texture("TR", 1, 8),
                ],
            ),
            container(
                "Ptcl",
                vec![
                    u32_block("PrVT", 5),
                    texture("TC1", 1, -2),
                    texture("TN", 1, 4),
                    container(
                        "TR",
                        vec![
                            u32_block("bEna", 1),
                            u32_block("bUSC", 1),
                            i32_block("TFT", 9),
                        ],
                    ),
                ],
            ),
            container(
                "Ptcl",
                vec![
                    u32_block("PrVT", 8),
                    texture("TN", 1, 7),
                    texture("TR", 1, 8),
                ],
            ),
            container(
                "Ptcl",
                vec![
                    u32_block("PrVT", 5),
                    texture("TN", 0, 7),
                    texture("TR", 0, 8),
                ],
            ),
        ],
    ))
    .unwrap();
    let particle = &file.particles[0];
    assert_eq!(particle.texture_color1.as_ref().unwrap().texture_filter, 2);
    assert_eq!(particle.texture_color2.as_ref().unwrap().texture_filter, 3);
    assert_eq!(particle.texture_color3.as_ref().unwrap().texture_filter, 9);
    assert_eq!(particle.texture_color4.as_ref().unwrap().texture_filter, 4);
    assert_eq!(
        particle.texture_distortion.as_ref().unwrap().texture_filter,
        4
    );
    assert_eq!(particle.texture_palette.as_ref().unwrap().texture_filter, 2);
    for needle in [
        "Ptcl[0].TC3.TFT=9 is unknown",
        "Ptcl[0].TN.TFT=7 is unknown",
        "Ptcl[0].TR.TFT=8 is unknown",
        "Ptcl[1].TC1.TFT=-2 is unknown",
    ] {
        assert!(
            file.warnings.iter().any(|warning| warning.contains(needle)),
            "missing {needle:?} in {:?}",
            file.warnings
        );
    }
    for layer in ["TC1", "TC2", "TC4", "TD", "TP"] {
        assert!(
            !file
                .warnings
                .iter()
                .any(|warning| warning.contains(&format!("Ptcl[0].{layer}.TFT")))
        );
    }
    for index in [1, 2, 3] {
        for layer in ["TN", "TR"] {
            assert!(
                !file
                    .warnings
                    .iter()
                    .any(|warning| warning.contains(&format!("Ptcl[{index}].{layer}.TFT")))
            );
        }
    }
}

#[test]
fn special_particle_data_preserves_typed_fields_and_opaque_bytes() {
    let fields = vec![
        i32_block("PrtC", 32),
        block("PIFU", &0.75_f32.to_le_bytes()),
        curve("Ang", vec![key_bytes(0, 1, 0.0, 0.0, 1.5)], 0),
        curve("Len", vec![key_bytes(0, 1, 0.0, 0.0, 3.0)], 0),
        curve3(
            "FrRt",
            Some(vec![key_bytes(0, 1, 0.0, 0.0, 0.25)]),
            None,
            None,
        ),
        color_curve("CEI", vec![key_bytes(0, 1, 0.1, 0.2, 0.3)], None, None),
        container(
            "CEO",
            vec![curve("A", vec![key_bytes(0, 1, 0.0, 0.0, 0.5)], 0)],
        ),
        block("Blob", &[0xff; 13]),
        i32_block("Dupe", 1),
        i32_block("Dupe", 2),
    ];
    for raw_type in [0, 3, 4, 6, 7, 9, 10, 11, 12, 14, 15, 999] {
        let file = AvfxFile::parse(&container(
            "AVFX",
            vec![container(
                "Ptcl",
                vec![
                    u32_block("PrVT", raw_type),
                    container("Data", fields.clone()),
                ],
            )],
        ))
        .unwrap();
        let Some(data) = file.particles[0].data.generic_data() else {
            panic!("type {raw_type} must retain its Data block");
        };
        assert_eq!(data.raw_payload, fields.concat());
        assert_eq!(data.scalars["PrtC"], 32);
        assert_eq!(f32::from_bits(data.scalars["PIFU"] as u32), 0.75);
        assert_eq!(data.curves["Ang"].value(0.0, 0.0), 1.5);
        assert_eq!(data.curves["Len"].value(0.0, 0.0), 3.0);
        assert_eq!(data.curve3s["FrRt"].evaluate(0.0, 0.0), [0.25, 0.0, 0.0]);
        assert_eq!(data.color_curves["CEI"].rgba(0.0), [0.1, 0.2, 0.3, 1.0]);
        assert_eq!(data.color_curves["CEO"].rgba(0.0)[3], 0.5);
        assert!(
            !file
                .warnings
                .iter()
                .any(|warning| warning.contains("quad approximation"))
        );
        assert_eq!(
            file.warnings
                .iter()
                .any(|warning| warning.contains("model-surface render resources")),
            raw_type == 14
        );
        assert_eq!(
            file.warnings
                .iter()
                .any(|warning| warning.contains("no client particle-object allocation")),
            raw_type == 7
        );
        assert_eq!(
            file.warnings
                .iter()
                .any(|warning| warning.contains("supplies PrLk animation")),
            raw_type == 0
        );
        assert_eq!(
            file.warnings
                .iter()
                .any(|warning| warning.contains("PrVT=999 is unknown")),
            raw_type == 999
        );
    }
}

#[test]
fn line_laser_and_polyline_data_have_typed_fields_without_losing_source() {
    let parse = |raw_type, fields: Vec<Vec<u8>>| {
        AvfxFile::parse(&container(
            "AVFX",
            vec![container(
                "Ptcl",
                vec![u32_block("PrVT", raw_type), container("Data", fields)],
            )],
        ))
        .unwrap()
    };
    let scalar_curve = |name, value| curve(name, vec![key_bytes(0, 1, 0.0, 0.0, value)], 0);
    let rgba = |name, value| {
        color_curve(
            name,
            vec![key_bytes(0, 1, value, value + 0.1, value + 0.2)],
            Some(vec![key_bytes(0, 1, 0.0, 0.0, value + 0.3)]),
            None,
        )
    };

    let line = parse(
        3,
        vec![
            i32_block("LnCT", 7),
            scalar_curve("Len", 2.0),
            scalar_curve("LenR", 0.25),
            rgba("ColB", 0.1),
            rgba("ColE", 0.5),
            block("Blob", &[0xaa; 5]),
        ],
    );
    let AvfxParticleData::Line(line) = &line.particles[0].data else {
        panic!("Line Data must be typed");
    };
    assert_eq!(line.line_count, 7);
    assert_eq!(line.length.value(0.0, 0.0), 2.0);
    assert_eq!(line.length_random.value(0.0, 0.0), 0.25);
    assert_eq!(line.color_begin.rgba(0.0), [0.1, 0.2, 0.3, 0.4]);
    assert_eq!(line.color_end.rgba(0.0), [0.5, 0.6, 0.7, 0.8]);
    assert!(
        line.source
            .raw_payload
            .ends_with(&block("Blob", &[0xaa; 5]))
    );

    let laser = parse(
        4,
        vec![
            scalar_curve("Len", 3.0),
            scalar_curve("LenR", 0.5),
            scalar_curve("Wdt", 1.5),
            scalar_curve("WdtR", 0.75),
            i32_block("Unkn", 91),
        ],
    );
    let AvfxParticleData::Laser(laser) = &laser.particles[0].data else {
        panic!("Laser Data must be typed");
    };
    assert_eq!(
        [
            laser.length.value(0.0, 0.0),
            laser.length_random.value(0.0, 0.0),
            laser.width.value(0.0, 0.0),
            laser.width_random.value(0.0, 0.0),
        ],
        [3.0, 0.5, 1.5, 0.75]
    );
    assert_eq!(laser.source.scalars["Unkn"], 91);

    let curve_names = [
        "CF", "CFR", "Wd", "WdR", "WdB", "WdBR", "WdC", "WdCR", "WdE", "WdER", "Len", "LenR",
        "Sft", "SftR", "PnDs",
    ];
    let mut fields = vec![
        i32_block("LnCT", 2),
        i32_block("NBBA", 3),
        i32_block("BWpT", 4),
        i32_block("PnC", 5),
        i32_block("PnCC", 6),
        i32_block("PnED", 7),
        i32_block("bEdg", 1),
        i32_block("bNtB", 1),
        i32_block("BdWp", 1),
        i32_block("bCtg", 1),
        i32_block("bCtr", 1),
        i32_block("TagN", 8),
        i32_block("bSpl", 1),
        i32_block("bLcl", 1),
    ];
    fields.extend(
        curve_names
            .iter()
            .enumerate()
            .map(|(index, name)| scalar_curve(name, index as f32 + 1.0)),
    );
    for (index, name) in ["ColB", "ColC", "ColE", "CoEB", "CoEC", "CoEE"]
        .into_iter()
        .enumerate()
    {
        fields.push(rgba(name, index as f32 * 0.1));
    }
    fields.push(block("Opaque", &[1, 2, 3]));
    let polyline_file = parse(6, fields);
    assert!(
        !polyline_file
            .warnings
            .iter()
            .any(|warning| warning.contains("quad approximation"))
    );
    let AvfxParticleData::Polyline(polyline) = &polyline_file.particles[0].data else {
        panic!("Polyline Data must be typed");
    };
    assert_eq!(
        [
            polyline.create_line_type,
            polyline.not_billboard_base_axis_type,
            polyline.bind_weapon_type,
            polyline.point_count,
            polyline.point_count_center,
            polyline.point_count_end_distortion,
            polyline.tag_number,
        ],
        [2, 3, 4, 5, 6, 7, 8]
    );
    assert!(
        [
            polyline.use_edge,
            polyline.not_billboard,
            polyline.bind_weapon,
            polyline.connect_target,
            polyline.connect_target_reverse,
            polyline.is_spline,
            polyline.is_local,
        ]
        .into_iter()
        .all(|value| value)
    );
    assert_eq!(
        [
            &polyline.cf,
            &polyline.cf_random,
            &polyline.width,
            &polyline.width_random,
            &polyline.width_begin,
            &polyline.width_begin_random,
            &polyline.width_center,
            &polyline.width_center_random,
            &polyline.width_end,
            &polyline.width_end_random,
            &polyline.length,
            &polyline.length_random,
            &polyline.softness,
            &polyline.softness_random,
            &polyline.point_distortion,
        ]
        .map(|curve| curve.value(0.0, 0.0)),
        std::array::from_fn::<_, 15, _>(|index| index as f32 + 1.0)
    );
    assert_eq!(polyline.color_center.rgba(0.0), [0.1, 0.2, 0.3, 0.4]);
    assert_eq!(polyline.color_edge_end.rgba(0.0), [0.5, 0.6, 0.7, 0.8]);
    assert!(
        polyline
            .source
            .raw_payload
            .ends_with(&block("Opaque", &[1, 2, 3]))
    );
}

#[test]
fn decal_data_has_typed_fields_without_losing_unknown_payload() {
    let parse = |raw_type, fields: Vec<Vec<u8>>| {
        AvfxFile::parse(&container(
            "AVFX",
            vec![container(
                "Ptcl",
                vec![u32_block("PrVT", raw_type), container("Data", fields)],
            )],
        ))
        .unwrap()
    };
    let scalar_curve = |name, value| curve(name, vec![key_bytes(0, 1, 0.0, 0.0, value)], 0);

    let decal = parse(
        10,
        vec![
            block("SS", &1.25_f32.to_le_bytes()),
            i32_block("DDTT", 3),
            block("Opaque", &[0xaa; 5]),
        ],
    );
    let AvfxParticleData::Decal(data) = &decal.particles[0].data else {
        panic!("Decal Data must be typed");
    };
    assert_eq!((data.scaling_scale, data.ddtt), (1.25, 3));
    assert!(
        data.source
            .raw_payload
            .ends_with(&block("Opaque", &[0xaa; 5]))
    );
    assert_eq!(f32::from_bits(data.source.scalars["SS"] as u32), 1.25);
    assert!(decal.warnings.iter().all(|warning| !warning.contains("DDTT=3")));

    let ring = parse(
        11,
        vec![
            scalar_curve("WID", 2.0),
            scalar_curve("WIDR", 0.5),
            block("SS", &0.75_f32.to_le_bytes()),
            block("RF", &0.25_f32.to_le_bytes()),
            i32_block("DDTT", 7),
            i32_block("Unkn", 91),
        ],
    );
    let AvfxParticleData::DecalRing(data) = &ring.particles[0].data else {
        panic!("DecalRing Data must be typed");
    };
    assert_eq!(data.width.value(0.0, 0.0), 2.0);
    assert_eq!(data.width_random.value(0.0, 0.0), 0.5);
    assert_eq!(
        (data.scaling_scale, data.ring_fan, data.ddtt),
        (0.75, 0.25, 7)
    );
    assert_eq!(data.source.scalars["Unkn"], 91);
    assert!(ring.warnings.iter().any(|warning| {
        warning == "Ptcl[0].Data.DDTT=7 is unsupported; particle is skipped"
    }));
}

#[test]
fn disc_data_has_typed_fields_without_losing_unknown_payload() {
    let scalar_curve = |name, value| curve(name, vec![key_bytes(0, 1, 0.0, 0.0, value)], 0);
    let rgba = |name, value| {
        color_curve(
            name,
            vec![key_bytes(0, 1, value, value + 0.1, value + 0.2)],
            Some(vec![key_bytes(0, 1, 0.0, 0.0, value + 0.3)]),
            None,
        )
    };
    let curve_names = [
        "Ang", "AngR", "HBI", "HBIR", "HEI", "HEIR", "HBO", "HBOR", "HEO", "HEOR", "WB", "WBR",
        "WE", "WER", "RB", "RBR", "RE", "RER",
    ];
    let mut fields = vec![
        i32_block("PrtC", 3),
        i32_block("PCnU", 4),
        i32_block("PCnV", 5),
        block("PIFU", &0.75_f32.to_le_bytes()),
        i32_block("SS", 25),
    ];
    fields.extend(
        curve_names
            .iter()
            .enumerate()
            .map(|(index, name)| scalar_curve(name, index as f32 + 1.0)),
    );
    fields.push(rgba("CEI", 0.1));
    fields.push(rgba("CEO", 0.5));
    fields.push(block("Opaque", &[0xaa; 5]));
    let file = AvfxFile::parse(&container(
        "AVFX",
        vec![container(
            "Ptcl",
            vec![u32_block("PrVT", 12), container("Data", fields)],
        )],
    ))
    .unwrap();
    let AvfxParticleData::Disc(data) = &file.particles[0].data else {
        panic!("Disc Data must be typed");
    };
    assert_eq!(
        (
            data.parts_count,
            data.parts_count_u,
            data.parts_count_v,
            data.point_interval_factor_v,
            data.scaling_scale,
        ),
        (3, 4, 5, 0.75, 25)
    );
    assert_eq!(
        [
            &data.angle,
            &data.angle_random,
            &data.height_begin_inner,
            &data.height_begin_inner_random,
            &data.height_end_inner,
            &data.height_end_inner_random,
            &data.height_begin_outer,
            &data.height_begin_outer_random,
            &data.height_end_outer,
            &data.height_end_outer_random,
            &data.width_begin,
            &data.width_begin_random,
            &data.width_end,
            &data.width_end_random,
            &data.radius_begin,
            &data.radius_begin_random,
            &data.radius_end,
            &data.radius_end_random,
        ]
        .map(|curve| curve.value(0.0, 0.0)),
        std::array::from_fn::<_, 18, _>(|index| index as f32 + 1.0)
    );
    assert_eq!(data.color_edge_inner.rgba(0.0), [0.1, 0.2, 0.3, 0.4]);
    assert_eq!(data.color_edge_outer.rgba(0.0), [0.5, 0.6, 0.7, 0.8]);
    assert!(
        data.source
            .raw_payload
            .ends_with(&block("Opaque", &[0xaa; 5]))
    );
}

#[test]
fn polygon_data_has_typed_fields_without_losing_unknown_payload() {
    let file = AvfxFile::parse(&container(
        "AVFX",
        vec![container(
            "Ptcl",
            vec![
                u32_block("PrVT", 9),
                container(
                    "Data",
                    vec![
                        curve("Cnt", vec![key_bytes(0, 1, 0.0, 0.0, 6.0)], 0),
                        curve("CntR", vec![key_bytes(0, 1, 0.0, 0.0, 2.0)], 0),
                        block("Opaque", &[1, 2, 3]),
                    ],
                ),
            ],
        )],
    ))
    .unwrap();
    let AvfxParticleData::Polygon(data) = &file.particles[0].data else {
        panic!("Polygon Data must be typed");
    };
    assert_eq!(data.count.value(0.0, 0.0), 6.0);
    assert_eq!(data.count_random.value(0.0, 0.0), 2.0);
    assert!(
        data.source
            .raw_payload
            .ends_with(&block("Opaque", &[1, 2, 3]))
    );
    assert!(
        !file
            .warnings
            .iter()
            .any(|warning| warning.contains("Polygon uses a dedicated client particle path"))
    );
}

#[test]
fn model_skin_data_has_typed_fields_without_losing_unknown_payload() {
    let scalar_curve = |name, value| curve(name, vec![key_bytes(0, 1, 0.0, 0.0, value)], 0);
    let rgba = |name, value| {
        color_curve(
            name,
            vec![key_bytes(0, 1, value, value + 0.1, value + 0.2)],
            Some(vec![key_bytes(0, 1, 0.0, 0.0, value + 0.3)]),
            None,
        )
    };
    let file = AvfxFile::parse(&container(
        "AVFX",
        vec![container(
            "Ptcl",
            vec![
                u32_block("PrVT", 14),
                container(
                    "Data",
                    vec![
                        i32_block("FrsT", 2),
                        i32_block("AuTT", 3),
                        i32_block("bCM", 4),
                        scalar_curve("FrC", 1.0),
                        scalar_curve("FrCR", 2.0),
                        curve3(
                            "FrRt",
                            Some(vec![key_bytes(0, 1, 0.0, 0.0, 3.0)]),
                            None,
                            None,
                        ),
                        rgba("ColB", 0.1),
                        rgba("ColE", 0.5),
                        scalar_curve("SEM", 4.0),
                        scalar_curve("SEMR", 5.0),
                        scalar_curve("EEM", 6.0),
                        scalar_curve("EEMR", 7.0),
                        curve3(
                            "UVPD",
                            None,
                            Some(vec![key_bytes(0, 1, 0.0, 0.0, 8.0)]),
                            None,
                        ),
                        block("Opaque", &[4, 5, 6]),
                    ],
                ),
            ],
        )],
    ))
    .unwrap();
    let AvfxParticleData::ModelSkin(data) = &file.particles[0].data else {
        panic!("ModelSkin Data must be typed");
    };
    assert_eq!((data.fresnel_type, data.aura_target, data.cm), (2, 3, 4));
    assert_eq!(
        [
            &data.fresnel_curve,
            &data.fresnel_curve_random,
            &data.sem,
            &data.sem_random,
            &data.eem,
            &data.eem_random,
        ]
        .map(|curve| curve.value(0.0, 0.0)),
        [1.0, 2.0, 4.0, 5.0, 6.0, 7.0]
    );
    assert_eq!(data.fresnel_rotation.evaluate(0.0, 0.0), [3.0, 0.0, 0.0]);
    assert_eq!(data.uv_point_density.evaluate(0.0, 0.0), [0.0, 8.0, 0.0]);
    assert_eq!(data.color_begin.rgba(0.0), [0.1, 0.2, 0.3, 0.4]);
    assert_eq!(data.color_end.rgba(0.0), [0.5, 0.6, 0.7, 0.8]);
    assert!(
        data.source
            .raw_payload
            .ends_with(&block("Opaque", &[4, 5, 6]))
    );
    assert!(
        file.warnings
            .iter()
            .any(|warning| warning.contains("model-surface render resources"))
    );
    assert!(
        !file
            .warnings
            .iter()
            .any(|warning| warning.contains("quad approximation"))
    );
}

#[test]
fn dissolve_data_has_typed_nested_color_without_losing_unknown_payload() {
    let scalar_curve = |name, value| curve(name, vec![key_bytes(0, 1, 0.0, 0.0, value)], 0);
    let rgba = |name, value| {
        color_curve(
            name,
            vec![key_bytes(0, 1, value, value + 0.1, value + 0.2)],
            Some(vec![key_bytes(0, 1, 0.0, 0.0, value + 0.3)]),
            None,
        )
    };
    let file = AvfxFile::parse(&container(
        "AVFX",
        vec![container(
            "Ptcl",
            vec![
                u32_block("PrVT", 15),
                container(
                    "Data",
                    vec![
                        i32_block("bRev", 1),
                        i32_block("BST", 2),
                        i32_block("NPT", 3),
                        i32_block("DTT", 4),
                        scalar_curve("EroR", 1.0),
                        scalar_curve("EdW", 2.0),
                        container(
                            "EdC",
                            vec![
                                rgba("StrC", 0.1),
                                rgba("MidC", 0.3),
                                rgba("EndC", 0.5),
                                scalar_curve("SclR", 3.0),
                                scalar_curve("SclG", 4.0),
                                scalar_curve("SclB", 5.0),
                                scalar_curve("Bri", 6.0),
                            ],
                        ),
                        scalar_curve("EdCW", 7.0),
                        scalar_curve("ECMP", 8.0),
                        scalar_curve("Int", 9.0),
                        block("Opaque", &[7, 8, 9]),
                    ],
                ),
            ],
        )],
    ))
    .unwrap();
    let AvfxParticleData::Dissolve(data) = &file.particles[0].data else {
        panic!("Dissolve Data must be typed");
    };
    assert!(data.reverse);
    assert_eq!((data.bst, data.npt, data.dissolve_target), (2, 3, 4));
    assert_eq!(
        [
            &data.erosion_rate,
            &data.end_color_width,
            &data.color.scale_r,
            &data.color.scale_g,
            &data.color.scale_b,
            &data.color.brightness,
            &data.mid_color_width,
            &data.start_color_width,
            &data.intensity,
        ]
        .map(|curve| curve.value(0.0, 0.0)),
        [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0]
    );
    assert_eq!(data.color.start.rgba(0.0), [0.1, 0.2, 0.3, 0.4]);
    assert_eq!(data.color.middle.rgba(0.0), [0.3, 0.4, 0.5, 0.6]);
    assert_eq!(data.color.end.rgba(0.0), [0.5, 0.6, 0.7, 0.8]);
    assert!(
        data.source
            .raw_payload
            .ends_with(&block("Opaque", &[7, 8, 9]))
    );
    assert!(!file.warnings.iter().any(|warning| warning.contains("skips the particle")));
}

#[test]
fn disc_degenerate_grids_and_nonfinite_interval_are_diagnosed() {
    for (name, raw, invalid) in [
        ("PrtC", 256, true),
        ("PCnU", 257, true),
        ("PCnV", 0, true),
        ("PIFU", f32::NAN.to_bits() as i32, true),
        ("PIFU", 0.75_f32.to_bits() as i32, false),
        ("PCnU", 258, false),
        ("PCnV", 255, false),
    ] {
        let file = AvfxFile::parse(&container(
            "AVFX",
            vec![container(
                "Ptcl",
                vec![
                    u32_block("PrVT", 12),
                    container("Data", vec![i32_block(name, raw)]),
                ],
            )],
        ))
        .unwrap();
        assert_eq!(
            file.warnings.iter().any(|warning| {
                warning.starts_with(&format!("Ptcl[0].Data.{name}:"))
                    && warning.ends_with("particle is skipped")
            }),
            invalid,
            "{name}={raw}: {:?}",
            file.warnings
        );
    }
}

#[test]
fn invalid_model_triangles_are_skipped_without_changing_model_slots() {
    let indexes: Vec<_> = [0_i16, 1, 2, -1, 1, 2, 0, 3, 2, 2, 1, 0]
        .into_iter()
        .flat_map(i16::to_le_bytes)
        .collect();
    let valid_model = container(
        "Modl",
        vec![block("VDrw", &[0; 36 * 3]), block("VIdx", &indexes)],
    );
    let bytes = container("AVFX", vec![container("Modl", vec![]), valid_model]);
    let file = AvfxFile::parse(&bytes).unwrap();
    assert_eq!(file.models.len(), 2);
    assert!(file.models[0].draw.is_none());
    assert_eq!(
        file.models[1].draw.as_ref().unwrap().indices,
        [0, 1, 2, 2, 1, 0]
    );
    assert_eq!(
        file.warnings,
        ["Modl[1].VIdx: skipped 2 triangles with invalid vertex indexes"]
    );
}

#[test]
fn incomplete_model_records_and_missing_vertices_are_diagnosed() {
    for (name, stride) in [("VEmt", 28), ("VNum", 2), ("VDrw", 36), ("VIdx", 6)] {
        for remainder in 1..stride {
            let bytes = container(
                "AVFX",
                vec![container(
                    "Modl",
                    vec![block(name, &vec![0; stride + remainder])],
                )],
            );
            let file = AvfxFile::parse(&bytes).unwrap();
            assert!(
                file.warnings
                    .iter()
                    .any(|warning| warning.contains("trailing bytes"))
            );
            if name == "VIdx" {
                assert!(
                    file.warnings
                        .iter()
                        .any(|warning| warning.contains("without VDrw"))
                );
            }
        }
    }
}

#[test]
fn declared_counts_are_checked_without_allocating_from_them() {
    let file = AvfxFile::parse(&container(
        "AVFX",
        vec![
            i32_block("MdCn", -1),
            i32_block("PrCn", i32::MAX),
            container("Emit", vec![i32_block("PrCn", 1), i32_block("EmCn", 2)]),
        ],
    ))
    .unwrap();
    assert!(file.models.is_empty());
    assert!(file.particles.is_empty());
    for field in ["AVFX.MdCn", "AVFX.PrCn", "Emit.PrCn", "Emit.EmCn"] {
        assert!(
            file.warnings
                .iter()
                .any(|warning| warning.starts_with(field)),
            "{field}"
        );
    }
}

#[test]
fn evaluates_linear_step_and_repeat_curves() {
    let curve = AvfxCurve {
        pre_behavior: BEHAVIOR_CONST,
        post_behavior: BEHAVIOR_CONST,
        random_type: 0,
        keys: vec![
            AvfxCurveKey {
                time: 0,
                interpolation: 1,
                x: 0.0,
                y: 0.0,
                z: 1.0,
            },
            AvfxCurveKey {
                time: 30,
                interpolation: 2,
                x: 0.0,
                y: 0.0,
                z: 3.0,
            },
            AvfxCurveKey {
                time: 60,
                interpolation: 1,
                x: 0.0,
                y: 0.0,
                z: 5.0,
            },
        ],
    };
    assert!((curve.evaluate(0.0)[2] - 1.0).abs() < 1.0e-6);
    // The right key selects the segment: 0..30 is Step, 30..60 is Linear.
    assert!((curve.evaluate(15.0)[2] - 1.0).abs() < 1.0e-6);
    assert!((curve.evaluate(30.0)[2] - 3.0).abs() < 1.0e-6);
    assert!((curve.evaluate(45.0)[2] - 4.0).abs() < 1.0e-6);
    assert_eq!(curve.color_at(15.0)[2], 1.0);
    assert_eq!(curve.color_at(30.0)[2], 3.0);
    assert_eq!(curve.color_at(45.0)[2], 4.0);
    assert!((curve.evaluate(70.0)[2] - 5.0).abs() < 1.0e-6);

    let mut repeat = curve.clone();
    repeat.post_behavior = BEHAVIOR_REPEAT;
    // 90 帧回绕到 30，取右键值 3。
    assert!((repeat.evaluate(90.0)[2] - 3.0).abs() < 1.0e-6);
}

#[test]
fn evaluates_color_curve_linearly() {
    let curve = AvfxCurve {
        keys: vec![
            AvfxCurveKey {
                time: 0,
                interpolation: 1,
                x: 1.0,
                y: 0.5,
                z: 0.25,
            },
            AvfxCurveKey {
                time: 30,
                interpolation: 0,
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
        ],
        ..Default::default()
    };
    // 颜色键不做样条：插值类型 0 也按线性。
    let mid = curve.color_at(15.0);
    assert!((mid[0] - 0.5).abs() < 1.0e-6);
    assert!((mid[1] - 0.25).abs() < 1.0e-6);
    assert!((mid[2] - 0.125).abs() < 1.0e-6);
}

#[test]
fn spline_curve_hits_keys_and_midpoints() {
    // Zero tangent weights give smoothstep, including a linear midpoint.
    let curve = AvfxCurve {
        keys: vec![
            AvfxCurveKey {
                time: 0,
                interpolation: 0,
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
            AvfxCurveKey {
                time: 30,
                interpolation: 0,
                x: 0.0,
                y: 0.0,
                z: 6.0,
            },
        ],
        ..Default::default()
    };
    assert!((curve.evaluate(15.0)[2] - 3.0).abs() < 1.0e-4);
    assert!((curve.evaluate(7.5)[2] - 0.9375).abs() < 1.0e-6);
    assert!((curve.evaluate(30.0)[2] - 6.0).abs() < 1.0e-6);
}

fn spline_keys(points: &[(i16, f32)]) -> AvfxCurve {
    AvfxCurve {
        keys: points
            .iter()
            .map(|&(time, z)| AvfxCurveKey {
                time,
                z,
                x: 0.0,
                y: 0.0,
                interpolation: AvfxCurveKey::INTERPOLATION_SPLINE,
            })
            .collect(),
        ..Default::default()
    }
}

#[test]
fn spline_uses_left_outgoing_and_right_incoming_tangents() {
    let mut curve = spline_keys(&[(0, 0.0), (8, 8.0)]);
    curve.keys[0].interpolation = AvfxCurveKey::INTERPOLATION_STEP;
    curve.keys[0].x = 1.0;
    curve.keys[0].y = 7.0;
    curve.keys[1].x = -3.0;
    assert_eq!(curve.value(2.0, 0.0), 2.375);
    assert_eq!(curve.value(4.0, 0.0), 5.0);
    curve.keys[1].y = 1.0;
    assert_eq!(curve.value(2.0, 0.0), 2.0);
    assert_eq!(curve.value(4.0, 0.0), 4.0);
}

#[test]
fn spline_tangents_include_neighbor_values_and_uneven_key_spacing() {
    let mut curve = spline_keys(&[(0, 1.0), (2, 4.0), (5, 2.0), (9, 8.0)]);
    curve.keys[1].x = 2.0;
    curve.keys[1].y = 1.0;
    curve.keys[2].x = 1.0;
    // Segment tangents are -3/5 and 18/7, not just the endpoint delta.
    assert!((curve.value(3.5, 0.0) - 729.0 / 280.0).abs() < 1e-6);
}

#[test]
fn spline_tangents_use_signed_byte_quantization() {
    let mut curve = spline_keys(&[(0, 0.0), (8, 8.0)]);
    curve.keys[0].x = 0.1;
    curve.keys[1].y = -0.1;
    assert!((curve.value(4.0, 0.0) - (4.0 + 2.0 / 15.0)).abs() < 1e-6);
    curve.keys[0].x = 9.0; // 135 wraps to signed byte -121.
    curve.keys[1].y = 0.0;
    assert!((curve.value(4.0, 0.0) - (4.0 - 121.0 / 15.0)).abs() < 1e-6);
    for invalid in [f32::NAN, f32::INFINITY, -f32::INFINITY, f32::MAX] {
        curve.keys[0].x = invalid;
        assert_eq!(curve.value(2.0, 0.0), 1.25);
    }
}

#[test]
fn duplicate_curve_times_select_first_equal_then_last_preceding_key() {
    let mut curve = spline_keys(&[(0, 0.0), (2, 2.0), (2, 6.0), (4, 8.0)]);
    for key in &mut curve.keys {
        key.interpolation = AvfxCurveKey::INTERPOLATION_LINEAR;
    }
    for (time, expected) in [(1.5, 1.5), (2.0, 2.0), (2.5, 6.5), (4.0, 8.0)] {
        assert_eq!(curve.value(time, 0.0), expected);
        if time == 2.0 {
            // Native RGB binary search visits the zero-span middle pair.
            assert!(curve.color_at(time)[2].is_nan());
        } else {
            assert_eq!(curve.color_at(time)[2], expected);
        }
    }
}

#[test]
fn scalar_and_rgb_key_times_use_distinct_packed_widths() {
    let mut curve = spline_keys(&[(16384, 1.0), (16392, 3.0)]);
    for key in &mut curve.keys {
        key.interpolation = AvfxCurveKey::INTERPOLATION_LINEAR;
    }
    assert_eq!(curve.value(4.0, 0.0), 2.0);
    assert_eq!(curve.color_at(4.0)[2], 1.0);
    assert_eq!(curve.keys[0].time, 16384);
    curve.keys[0].time = -1;
    curve.keys[0].z = 0.3;
    curve.keys[1].time = 0;
    curve.keys[1].z = 1.0;
    for time in [0.0, 20.0, 16382.0] {
        assert_eq!(curve.value(time, 0.0), 0.3);
    }
    assert_eq!(curve.value(16383.0, 0.0), 1.0);
    assert_eq!(curve.color_at(0.0)[2], 0.3);
    assert_eq!(curve.color_at(268_435_456.0)[2], 0.3);
    assert_eq!(curve.color_at(268_435_488.0)[2], 1.0);
    assert_eq!(curve.keys[0].time, -1);
}

#[test]
fn scalar_add_repeats_the_curve_and_accumulates_endpoint_delta() {
    let mut curve = spline_keys(&[(10, 1.0), (20, 5.0), (30, 3.0)]);
    for behavior in [BEHAVIOR_ADD, BEHAVIOR_ADD + 4] {
        curve.pre_behavior = behavior;
        curve.post_behavior = behavior;
        for (time, expected) in [
            (-10.0, -1.0),
            (-7.5, -0.375),
            (5.0, 2.0),
            (10.0, 1.0),
            (12.5, 1.625),
            (30.0, 3.0),
            (32.5, 3.625),
            (45.0, 6.0),
            (50.0, 5.0),
            (72.5, 7.625),
        ] {
            assert_eq!(curve.value(time, 0.0), expected, "{behavior} at {time}");
        }
    }
    for key in &mut curve.keys {
        key.interpolation = AvfxCurveKey::INTERPOLATION_STEP;
    }
    for (time, expected) in [(30.0, 3.0), (35.0, 3.0), (45.0, 7.0), (50.0, 5.0)] {
        assert_eq!(curve.value(time, 0.0), expected, "step at {time}");
    }
    curve.pre_behavior = BEHAVIOR_CONST;
    assert_eq!(curve.value(-7.5, 0.0), 1.0);
    curve.post_behavior = BEHAVIOR_CONST;
    assert_eq!(curve.value(45.0, 0.0), 3.0);
}

#[test]
fn runtime_scalar_clock_uses_total_age_only_for_add_modes() {
    let mut curve = spline_keys(&[(0, 0.0), (10, 10.0)]);
    for key in &mut curve.keys {
        key.interpolation = AvfxCurveKey::INTERPOLATION_LINEAR;
    }
    curve.post_behavior = BEHAVIOR_REPEAT;
    assert_eq!(curve.value_at(5.0, 25.0, 0.0), 5.0);
    curve.post_behavior = BEHAVIOR_ADD;
    assert_eq!(curve.value_at(5.0, 25.0, 0.0), 25.0);
    curve.post_behavior = 3;
    assert_eq!(curve.value_at(5.0, 25.0, 0.0), 10.0);
}

#[test]
fn repeat_uses_client_cycle_boundaries_for_scalar_and_rgb() {
    let mut curve = spline_keys(&[(10, 1.0), (30, 5.0)]);
    for key in &mut curve.keys {
        key.interpolation = AvfxCurveKey::INTERPOLATION_LINEAR;
        key.x = key.z;
        key.y = -key.z;
    }
    curve.pre_behavior = BEHAVIOR_REPEAT;
    curve.post_behavior = BEHAVIOR_REPEAT;
    for (time, expected) in [
        (-30.0, 5.0),
        (-10.0, 5.0),
        (10.0, 1.0),
        (30.0, 5.0),
        (50.0, 1.0),
    ] {
        assert_eq!(curve.value(time, 0.0), expected, "scalar at {time}");
    }
    for behavior in [BEHAVIOR_REPEAT, BEHAVIOR_ADD, BEHAVIOR_ADD + 4] {
        curve.pre_behavior = behavior;
        curve.post_behavior = behavior;
        for (time, expected) in [
            (-30.0, 5.0),
            (-10.0, 5.0),
            (0.0, 3.0),
            (10.0, 5.0),
            (30.0, 1.0),
            (40.0, 3.0),
            (50.0, 1.0),
        ] {
            assert_eq!(
                curve.color_at(time),
                [expected, -expected, expected],
                "RGB {behavior} at {time}"
            );
        }
    }
    curve.keys.truncate(1);
    assert_eq!(curve.color_at(30.0), [1.0, -1.0, 1.0]);
    assert_eq!(curve.value(30.0, 0.0), 1.0);
}

#[test]
fn each_emitter_container_compiles_its_last_fields_into_one_slot() {
    let bytes = container(
        "AVFX",
        vec![container(
            "Emit",
            vec![
                container("ItPr", vec![i32_block("TgtB", 2), i32_block("TgtB", 4)]),
                container("ItPr", vec![i32_block("TgtB", 3)]),
                container("ItEm", vec![i32_block("TgtB", 1)]),
            ],
        )],
    );
    let file = AvfxFile::parse(&bytes).unwrap();
    let emitter = &file.emitters[0];
    assert_eq!(
        emitter
            .particle_items
            .iter()
            .map(|i| (i.target_index, i.enabled))
            .collect::<Vec<_>>(),
        [(4, true), (3, true)]
    );
    assert_eq!(emitter.emitter_items.len(), 1);
    assert_eq!(emitter.emitter_items[0].target_index, 1);
}

#[test]
fn entry_boundaries_do_not_depend_on_total_payload_divisibility() {
    let old = emitter_item()[..288].to_vec();
    let mut fields = Vec::new();
    let mut blocks = Vec::new();
    for _ in 0..26 {
        fields.push(old.clone());
        blocks.push(container("ItPr", fields.clone()));
    }
    // The cumulative particle prefix is divisible by both 288 and 312.
    fields.push(emitter_item());
    blocks.push(container("ItEm", fields));
    let bytes = container("AVFX", vec![container("Emit", blocks)]);
    let file = AvfxFile::parse(&bytes).unwrap();
    assert_eq!(file.emitters[0].particle_items.len(), 26);
    assert_eq!(file.emitters[0].emitter_items.len(), 1);
    assert!(
        file.emitters[0]
            .particle_items
            .iter()
            .all(|item| { item.enabled && item.target_index == 0 && item.create_count == 4 })
    );
}

#[test]
fn timeline_entries_allow_optional_clip_index() {
    let bytes = container(
        "AVFX",
        vec![container(
            "TmLn",
            vec![container(
                "Item",
                vec![timeline_item(2, 30)[..84].to_vec(), timeline_item(7, 60)],
            )],
        )],
    );
    let file = AvfxFile::parse(&bytes).unwrap();
    let items = &file.timelines[0].items;
    assert_eq!(items.len(), 2);
    assert_eq!((items[0].emitter_index, items[0].clip_index), (2, -1));
    assert_eq!((items[1].emitter_index, items[1].end_time), (7, 60));
}

#[test]
fn curve_extrapolation_selects_each_side_with_distinct_scalar_and_rgb_endpoints() {
    let mut curve = AvfxCurve {
        pre_behavior: BEHAVIOR_CONST,
        post_behavior: BEHAVIOR_REPEAT,
        keys: vec![
            AvfxCurveKey {
                time: 10,
                interpolation: 1,
                x: 1.0,
                y: 2.0,
                z: 3.0,
            },
            AvfxCurveKey {
                time: 30,
                interpolation: 1,
                x: 5.0,
                y: 6.0,
                z: 7.0,
            },
        ],
        ..Default::default()
    };
    for (time, expected) in [(0.0, [1.0, 2.0, 3.0]), (40.0, [3.0, 4.0, 5.0])] {
        assert_eq!(curve.evaluate(time), expected);
        assert_eq!(curve.color_at(time), expected);
    }
    assert_eq!(curve.evaluate(30.0), [1.0, 2.0, 7.0]);
    assert_eq!(curve.color_at(30.0), [1.0, 2.0, 3.0]);
    curve.pre_behavior = BEHAVIOR_REPEAT;
    curve.post_behavior = BEHAVIOR_CONST;
    assert_eq!(curve.evaluate(0.0), [3.0, 4.0, 5.0]);
    assert_eq!(curve.color_at(0.0), [3.0, 4.0, 5.0]);
    assert_eq!(curve.evaluate(40.0), [5.0, 6.0, 7.0]);
}

#[test]
fn rejects_bad_roots() {
    assert_eq!(
        AvfxFile::parse(&[]),
        Err(AvfxParseError::TooShort { len: 0 })
    );
    let mut bad = Vec::new();
    bad.extend_from_slice(b"XXXX");
    bad.extend_from_slice(&4_u32.to_le_bytes());
    assert!(matches!(
        AvfxFile::parse(&bad),
        Err(AvfxParseError::BadRootName { .. })
    ));
    let mut truncated = container("AVFX", vec![i32_block("Ver", 1)]);
    truncated.pop();
    assert!(matches!(
        AvfxFile::parse(&truncated),
        Err(AvfxParseError::TruncatedRoot { .. })
    ));
}

#[test]
fn powder_external_point_source_is_reported_without_rewriting_the_type() {
    for raw_type in [0, 1, 2, 258] {
        let file = AvfxFile::parse(&container(
            "AVFX",
            vec![container(
                "Ptcl",
                vec![
                    u32_block("PrVT", 1),
                    u32_block("bSCt", 1),
                    container("Smpl", vec![i32_block("SIPT", raw_type)]),
                ],
            )],
        ))
        .unwrap();
        assert_eq!(
            file.particles[0]
                .simple
                .as_ref()
                .unwrap()
                .injection_position_type,
            raw_type
        );
        assert_eq!(
            file.warnings
                .iter()
                .any(|warning| warning.contains("external point source")),
            raw_type as i8 == 2
        );
    }
}

#[test]
fn powder_simple_preserves_nonpositive_uv_interval() {
    for interval in [0, -1, 2] {
        let file = AvfxFile::parse(&container(
            "AVFX",
            vec![container(
                "Ptcl",
                vec![
                    u32_block("PrVT", 1),
                    u32_block("bSCt", 1),
                    container("Smpl", vec![i32_block("UvIv", interval)]),
                ],
            )],
        ))
        .unwrap();
        assert_eq!(
            file.particles[0].simple.as_ref().unwrap().uv_interval,
            interval
        );
    }
}

#[test]
fn powder_missing_enabled_simple_payload_is_diagnosed() {
    for (enabled, payload, warn) in [
        (true, false, true),
        (false, false, false),
        (true, true, false),
    ] {
        let mut fields = vec![u32_block("PrVT", 1), u32_block("bSCt", u32::from(enabled))];
        if payload {
            fields.push(container("Smpl", vec![]));
        }
        let file =
            AvfxFile::parse(&container("AVFX", vec![container("Ptcl", fields)])).unwrap();
        assert_eq!(
            file.warnings
                .iter()
                .any(|warning| warning.contains("Smpl is missing")),
            warn
        );
    }
}

#[test]
fn line_simple_diagnostics_follow_the_slot_injection_modes() {
    for (simple_fields, expected) in [
        (Some(vec![]), None),
        (Some(vec![i32_block("IJMN", 0)]), None),
        (
            Some(vec![
                i32_block("SIPT", 1),
                i32_block("IJMN", 0),
                i32_block("VBMN", 1),
            ]),
            None,
        ),
        (
            Some(vec![i32_block("SIPT", 3)]),
            Some("injection/binding configuration is unsupported"),
        ),
        (Some(vec![u32_block("bBnP", 1)]), None),
        (None, Some("Smpl is missing")),
    ] {
        let mut fields = vec![
            u32_block("PrVT", 3),
            u32_block("bSCt", 1),
            container("Data", vec![]),
        ];
        if let Some(simple_fields) = simple_fields {
            fields.push(container("Smpl", simple_fields));
        }
        let file =
            AvfxFile::parse(&container("AVFX", vec![container("Ptcl", fields)])).unwrap();
        assert_eq!(
            file.warnings
                .iter()
                .any(|warning| expected.is_some_and(|text| warning.contains(text))),
            expected.is_some()
        );
        if expected.is_none() {
            assert!(
                !file
                    .warnings
                    .iter()
                    .any(|w| w.contains("injection/binding configuration is unsupported"))
            );
        }
        assert!(
            !file
                .warnings
                .iter()
                .any(|warning| warning.contains("quad approximation"))
        );
    }
}

#[test]
fn powder_single_ignores_rotation_base_without_fallback_warning() {
    for mode in [0, 1, 4, 7, 8, 99] {
        let file = AvfxFile::parse(&container(
            "AVFX",
            vec![container(
                "Ptcl",
                vec![
                    u32_block("PrVT", 1),
                    u32_block("bSCt", 0),
                    i32_block("RBDT", mode),
                ],
            )],
        ))
        .unwrap();
        assert_eq!(file.particles[0].rotation_direction_base, mode);
        assert!(
            !file
                .warnings
                .iter()
                .any(|warning| warning.contains("RBDT="))
        );
    }
}

#[test]
fn preserves_and_diagnoses_unsupported_draw_modes() {
    for draw_mode in (0..=12).chain([-1, 13, 1000]) {
        let bytes = container(
            "AVFX",
            vec![container("Ptcl", vec![i32_block("RMT", draw_mode)])],
        );
        let file = AvfxFile::parse(&bytes).unwrap();
        assert_eq!(file.particles[0].draw_mode, draw_mode);
        assert_eq!(
            file.warnings.iter().any(|warning| warning.contains("RMT=")),
            matches!(draw_mode, -1 | 13 | 1000),
        );
    }
}

#[test]
fn preserves_and_diagnoses_unsupported_facing_modes() {
    for mode in [-1, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 1000] {
        let bytes = container(
            "AVFX",
            vec![container("Ptcl", vec![i32_block("RBDT", mode)])],
        );
        let file = AvfxFile::parse(&bytes).unwrap();
        assert_eq!(file.particles[0].rotation_direction_base, mode);
        assert_eq!(
            file.warnings
                .iter()
                .any(|warning| warning.contains("RBDT=")),
            !matches!(mode, 0 | 1 | 2 | 4 | 5 | 6 | 8 | 9 | 10),
        );
    }
}

#[test]
fn ordinary_particles_accept_movement_direction_facing_modes() {
    for particle_type in [8, 5, 13] {
        for mode in [
            rotation_direction_base::MOVE_DIRECTION,
            rotation_direction_base::MOVE_DIRECTION_BILLBOARD,
        ] {
            let file = AvfxFile::parse(&container(
                "AVFX",
                vec![container(
                    "Ptcl",
                    vec![u32_block("PrVT", particle_type), i32_block("RBDT", mode)],
                )],
            ))
            .unwrap();
            assert!(
                !file
                    .warnings
                    .iter()
                    .any(|warning| warning.contains("RBDT=")),
                "PrVT={particle_type} mode={mode}: {:?}",
                file.warnings
            );
        }
    }
}

#[test]
fn laser_skips_unsupported_axis_modes_without_quad_fallback() {
    for mode in [-1, 0, 1, 2, 3, 10] {
        let file = AvfxFile::parse(&container(
            "AVFX",
            vec![container(
                "Ptcl",
                vec![
                    u32_block("PrVT", 4),
                    i32_block("RBDT", mode),
                    container("Data", vec![]),
                ],
            )],
        ))
        .unwrap();
        let skipped = file
            .warnings
            .iter()
            .any(|warning| warning.contains("Laser RBDT="));
        let facing = file
            .warnings
            .iter()
            .any(|warning| warning.starts_with("particle RBDT="));
        assert_eq!(skipped, !matches!(mode, 0..=2), "mode {mode}");
        assert_eq!(facing, matches!(mode, -1 | 3), "mode {mode}");
        assert!(
            !file
                .warnings
                .iter()
                .any(|warning| warning.contains("quad approximation"))
        );
    }
}

#[test]
fn child_walker_handles_invalid_names_and_oversized_lengths() {
    let mut payload = vec![0; 8 * 100_000];
    payload.extend(i32_block("Ver", 7));
    let root = block("AVFX", &payload);
    assert_eq!(AvfxFile::parse(&root).unwrap().version, 7);

    let mut payload = block("Ver", &[]);
    payload[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(child_blocks(&payload).next().is_none());
    for size in 0..8 {
        assert!(child_blocks(&payload[..size]).next().is_none());
    }
}

fn aura_test_texture(base: u8, mip: u8) -> VfxTextureRgba {
    VfxTextureRgba {
        width: 2,
        height: 2,
        rgba: vec![base; 16],
        mips: vec![VfxTextureMipRgba {
            width: 1,
            height: 1,
            rgba: vec![mip; 4],
        }],
        source_mip_count: 2,
        ..Default::default()
    }
}

#[test]
fn aura_array_packs_only_enabled_slots_in_mip_major_order() {
    let tc2 = aura_test_texture(10, 11);
    let td = aura_test_texture(30, 31);
    let packed = VfxAuraTextureArrayRgba::pack([Some(&tc2), None, Some(&td)]).unwrap();
    assert_eq!(
        (packed.width, packed.height, packed.layer_count()),
        (2, 2, 2)
    );
    assert_eq!(packed.slot_layers, [Some(0), None, Some(1)]);
    assert_eq!(packed.mips.len(), 2);
    assert_eq!((packed.mips[0].width, packed.mips[0].height), (2, 2));
    assert_eq!(packed.mips[0].rgba, [[10; 16], [30; 16]].concat());
    assert_eq!((packed.mips[1].width, packed.mips[1].height), (1, 1));
    assert_eq!(packed.mips[1].rgba, [[11; 4], [31; 4]].concat());
    let neutral = VfxAuraTextureArrayRgba::pack([None; 3]).unwrap();
    assert_eq!((neutral.width, neutral.height, neutral.layer_count()), (1, 1, 0));
    assert_eq!(neutral.slot_layers, [None; 3]);
    assert_eq!(neutral.mips.len(), 1);
    assert!(neutral.mips[0].rgba.is_empty());
}

#[test]
fn aura_array_rejects_incomplete_and_malformed_mips() {
    let valid = aura_test_texture(10, 11);
    let mut invalid = valid.clone();
    invalid.source_mip_count = 3;
    assert_eq!(
        VfxAuraTextureArrayRgba::pack([Some(&invalid), None, None]),
        Err(VfxAuraTextureArrayError::IncompleteSourceMips { slot: 0 })
    );
    invalid = valid.clone();
    invalid.rgba.pop();
    assert_eq!(
        VfxAuraTextureArrayRgba::pack([Some(&valid), Some(&invalid), None]),
        Err(VfxAuraTextureArrayError::InvalidMip { slot: 1, level: 0 })
    );
    invalid = valid.clone();
    invalid.mips[0].width = 2;
    assert_eq!(
        VfxAuraTextureArrayRgba::pack([Some(&invalid), None, None]),
        Err(VfxAuraTextureArrayError::InvalidMip { slot: 0, level: 1 })
    );
}

#[test]
fn aura_array_preserves_two_layouts_and_rejects_unsupported_sources() {
    let valid = aura_test_texture(10, 11);
    let mut incompatible = valid.clone();
    incompatible.mips.clear();
    incompatible.source_mip_count = 1;
    let split = VfxAuraTextureArrayRgba::pack([Some(&valid), Some(&incompatible), None]).unwrap();
    let (slot, levels) = split.separate.unwrap();
    assert_eq!(slot, 1);
    assert_eq!(levels[0].rgba, incompatible.rgba);
    assert_eq!(levels.len(), incompatible.source_mip_count as usize);
    incompatible = valid.clone();
    incompatible.width = 4;
    incompatible.rgba.resize(32, 12);
    incompatible.mips[0].width = 2;
    incompatible.mips[0].rgba.resize(8, 13);
    let split = VfxAuraTextureArrayRgba::pack([Some(&valid), Some(&incompatible), None]).unwrap();
    let (slot, levels) = split.separate.unwrap();
    assert_eq!(slot, 1);
    assert_eq!(levels[0].rgba, incompatible.rgba);
    assert_eq!(levels.len(), incompatible.source_mip_count as usize);
    let split = VfxAuraTextureArrayRgba::pack([Some(&incompatible), Some(&valid), Some(&valid)]).unwrap();
    assert_eq!(split.slot_layers, [None, Some(0), Some(1)]);
    assert_eq!(split.separate.as_ref().unwrap().0, 0);
    assert_eq!(split.separate.as_ref().unwrap().1[1], incompatible.mips[0]);
    let mut single_mip = valid.clone();
    single_mip.mips.clear();
    single_mip.source_mip_count = 1;
    assert_eq!(VfxAuraTextureArrayRgba::pack([Some(&valid), Some(&incompatible), Some(&single_mip)]),
               Err(VfxAuraTextureArrayError::IncompatibleLayout { slot: 2 }));
    let mut cube = valid.clone();
    cube.is_cube = true;
    assert_eq!(
        VfxAuraTextureArrayRgba::pack([Some(&cube), None, None]),
        Err(VfxAuraTextureArrayError::UnsupportedFormat { slot: 0 })
    );
    let mut hdr = valid;
    hdr.rgba16f_mips.push(VfxTextureMipRgba16f::default());
    assert_eq!(
        VfxAuraTextureArrayRgba::pack([Some(&hdr), None, None]),
        Err(VfxAuraTextureArrayError::UnsupportedFormat { slot: 0 })
    );
    let mut array = aura_test_texture(10, 11);
    array.source_type = VfxTextureSourceType::D2Array;
    assert_eq!(
        VfxAuraTextureArrayRgba::pack([Some(&array), None, None]),
        Err(VfxAuraTextureArrayError::UnsupportedFormat { slot: 0 })
    );
}

#[test]
fn aura_array_selects_model_skin_texture_slots_by_file_index() {
    let textures = vec![
        Some(aura_test_texture(30, 31)),
        None,
        Some(aura_test_texture(10, 11)),
    ];
    let mut particle = AvfxParticle {
        particle_type: Some(ParticleType::ModelSkin),
        data: AvfxParticleData::ModelSkin(Default::default()),
        texture_color2: Some(AvfxParticleTexture {
            enabled: true,
            texture_index: 2,
            ..Default::default()
        }),
        texture_color3: Some(AvfxParticleTexture {
            enabled: false,
            texture_index: 99,
            ..Default::default()
        }),
        texture_distortion: Some(AvfxParticleDistortion {
            enabled: true,
            texture_index: 0,
            ..Default::default()
        }),
        ..Default::default()
    };
    let packed = VfxAuraTextureArrayRgba::from_model_skin_particle(&particle, &textures)
        .expect("file-indexed Aura sources");
    assert_eq!(packed.slot_layers, [Some(0), None, Some(1)]);
    assert_eq!(packed.mips[0].rgba, [[10; 16], [30; 16]].concat());

    particle.texture_color2.as_mut().unwrap().texture_index = 1;
    assert_eq!(
        VfxAuraTextureArrayRgba::from_model_skin_particle(&particle, &textures),
        Err(VfxAuraTextureArrayError::MissingTexture { slot: 0, index: 1 })
    );
    particle.texture_color2.as_mut().unwrap().texture_index = 2;
    particle.texture_color2.as_mut().unwrap().use_screen_copy = true;
    assert_eq!(
        VfxAuraTextureArrayRgba::from_model_skin_particle(&particle, &textures),
        Err(VfxAuraTextureArrayError::UnsupportedSource { slot: 0 })
    );
    particle.data = AvfxParticleData::None;
    assert_eq!(
        VfxAuraTextureArrayRgba::from_model_skin_particle(&particle, &textures),
        Err(VfxAuraTextureArrayError::NotModelSkin)
    );
}

#[test]
fn truncated_atex_wrapper_is_rejected() {
    for len in 4..8 {
        let mut bytes = b"atex".to_vec();
        bytes.resize(len, 0);
        assert!(decode_atex_rgba(&bytes).is_none());
    }
}

fn synthetic_tex(
    format: u32,
    width: u16,
    height: u16,
    array_size: u8,
    levels: &[Vec<Vec<u8>>],
) -> Vec<u8> {
    assert!(!levels.is_empty() && levels.len() <= 13);
    let mut tex = vec![0_u8; 80];
    let attribute = if array_size > 1 {
        0x1000_0000_u32
    } else {
        0x0080_0000
    };
    tex[0..4].copy_from_slice(&attribute.to_le_bytes());
    tex[4..8].copy_from_slice(&format.to_le_bytes());
    tex[8..10].copy_from_slice(&width.to_le_bytes());
    tex[10..12].copy_from_slice(&height.to_le_bytes());
    tex[12..14].copy_from_slice(&1_u16.to_le_bytes());
    tex[14] = levels.len() as u8;
    tex[15] = array_size;
    let mut offset = 80_u32;
    for (index, slices) in levels.iter().enumerate() {
        assert_eq!(slices.len(), usize::from(array_size.max(1)));
        tex[28 + index * 4..32 + index * 4].copy_from_slice(&offset.to_le_bytes());
        for slice in slices {
            offset += slice.len() as u32;
        }
    }
    for slices in levels {
        for slice in slices {
            tex.extend_from_slice(slice);
        }
    }
    let mut atex = b"atex\0\0\0\0".to_vec();
    atex.extend_from_slice(&tex);
    atex
}

#[test]
fn atex_decoder_preserves_source_authored_mips() {
    let decoded = decode_atex_rgba(&synthetic_tex(
        0x1131,
        4,
        4,
        1,
        &[vec![vec![10; 16]], vec![vec![20; 4]], vec![vec![30; 1]]],
    ))
    .expect("decode A8 mip chain");
    assert_eq!((decoded.width, decoded.height), (4, 4));
    assert_eq!(decoded.source_mip_count, 3);
    assert_eq!(decoded.rgba, [10; 64]);
    assert_eq!(decoded.mips.len(), 2);
    assert_eq!((decoded.mips[0].width, decoded.mips[0].height), (2, 2));
    assert_eq!(decoded.mips[0].rgba, [20; 16]);
    assert_eq!((decoded.mips[1].width, decoded.mips[1].height), (1, 1));
    assert_eq!(decoded.mips[1].rgba, [30; 4]);
}

#[test]
fn atex_decoder_takes_array_slice_zero_at_each_mip() {
    let decoded = decode_atex_rgba(&synthetic_tex(
        0x1131,
        2,
        2,
        2,
        &[vec![vec![1; 4], vec![9; 4]], vec![vec![2; 1], vec![8; 1]]],
    ))
    .expect("decode A8 array mip chain");
    assert_eq!(decoded.source_type, VfxTextureSourceType::D2Array);
    assert_eq!(decoded.rgba, [1; 16]);
    assert_eq!(decoded.mips.len(), 1);
    assert_eq!(decoded.mips[0].rgba, [2; 4]);
}

#[test]
fn aura_array_rejects_atex_volume_sources() {
    let mut bytes = synthetic_tex(0x1131, 2, 2, 1, &[vec![vec![10; 4]]]);
    bytes[8..12].copy_from_slice(&0x0100_0000_u32.to_le_bytes());
    let decoded = decode_atex_rgba(&bytes).expect("decode first volume slice");
    assert_eq!(decoded.source_type, VfxTextureSourceType::Other);
    assert_eq!(
        VfxAuraTextureArrayRgba::pack([Some(&decoded), None, None]),
        Err(VfxAuraTextureArrayError::UnsupportedFormat { slot: 0 })
    );
}

#[test]
fn atex_decoder_preserves_all_cube_faces_at_each_mip() {
    let mut bytes = synthetic_tex(
        0x1131,
        2,
        2,
        6,
        &[
            (1..=6).map(|value| vec![value; 4]).collect(),
            (11..=16).map(|value| vec![value]).collect(),
        ],
    );
    bytes[8..12].copy_from_slice(&0x0200_0000_u32.to_le_bytes());
    let decoded = decode_atex_rgba(&bytes).expect("decode A8 cube mip chain");
    assert!(decoded.is_cube);
    assert_eq!(decoded.source_type, VfxTextureSourceType::Cube);
    assert!(decoded.has_complete_source_mips());
    assert_eq!(decoded.decoded_mip_count(), 2);
    assert_eq!(decoded.rgba, [1; 16]);
    assert_eq!(decoded.mips[0].rgba, [11; 4]);
    for (index, face) in decoded.cube_mips[0].faces.iter().enumerate() {
        assert_eq!(face, &vec![(index + 1) as u8; 16]);
    }
    for (index, face) in decoded.cube_mips[1].faces.iter().enumerate() {
        assert_eq!(face, &vec![(index + 11) as u8; 4]);
    }
    bytes[8..12].copy_from_slice(&0x1200_0000_u32.to_le_bytes());
    let mixed_flags = decode_atex_rgba(&bytes).expect("cube with array flag");
    assert_eq!(mixed_flags.source_type, VfxTextureSourceType::Cube);
    assert_eq!(mixed_flags.cube_mips.len(), 2);
}

#[test]
fn atex_decoder_preserves_block_compressed_cube_faces() {
    let bc4 = |value| vec![value, value, 0, 0, 0, 0, 0, 0];
    let mut bytes = synthetic_tex(
        0x6120,
        4,
        4,
        6,
        &[
            (1..=6).map(|value| bc4(value * 10)).collect(),
            (1..=6).map(|value| bc4(value * 10 + 5)).collect(),
        ],
    );
    bytes[8..12].copy_from_slice(&0x0200_0000_u32.to_le_bytes());
    let decoded = decode_atex_rgba(&bytes).expect("decode BC4 cube mip chain");
    assert!(decoded.has_complete_source_mips());
    for (index, face) in decoded.cube_mips[0].faces.iter().enumerate() {
        assert_eq!(face, &vec![((index + 1) * 10) as u8; 64]);
    }
    for (index, face) in decoded.cube_mips[1].faces.iter().enumerate() {
        assert_eq!(face, &vec![((index + 1) * 10 + 5) as u8; 16]);
    }
}

#[test]
fn atex_decoder_preserves_bc6h_cube_as_half_float_faces() {
    let mut bytes = synthetic_tex(
        0x6330,
        4,
        4,
        6,
        &[
            (0..6).map(|_| vec![0; 16]).collect(),
            (0..6).map(|_| vec![0; 16]).collect(),
        ],
    );
    bytes[8..12].copy_from_slice(&0x0200_0000_u32.to_le_bytes());
    let decoded = decode_atex_rgba(&bytes).expect("decode BC6H cube mip chain");
    assert_eq!(decoded.cube_format, VfxTextureCubeFormat::Rgba16Float);
    assert!(decoded.has_complete_source_mips());
    assert_eq!(decoded.decoded_mip_count(), 2);
    assert_eq!(decoded.rgba.len(), 4 * 4 * 4);
    assert_eq!(decoded.rgba16f_mips.len(), 2);
    assert_eq!(decoded.cube_mips[0].width, 4);
    assert_eq!(decoded.cube_mips[1].width, 2);
    for ((level, face_zero), size) in decoded
        .cube_mips
        .iter()
        .zip(&decoded.rgba16f_mips)
        .zip([4, 2])
    {
        assert_eq!(face_zero.rgba16f, level.faces[0]);
        for face in &level.faces {
            assert_eq!(face.len(), size * size * 8);
            assert!(face.chunks_exact(8).all(|pixel| pixel[6..8] == [0, 0x3c]));
        }
    }

    bytes.pop();
    let truncated = decode_atex_rgba(&bytes).expect("retain complete BC6H base cube");
    assert_eq!(truncated.decoded_mip_count(), 1);
    assert!(!truncated.has_complete_source_mips());
}

#[test]
fn atex_decoder_preserves_bc6h_2d_mips_as_half_float() {
    let decoded = decode_atex_rgba(&synthetic_tex(
        0x6330,
        4,
        4,
        1,
        &[vec![vec![0; 16]], vec![vec![0; 16]]],
    ))
    .expect("decode BC6H 2D mip chain");
    assert!(!decoded.is_cube);
    assert!(decoded.cube_mips.is_empty());
    assert!(decoded.has_complete_source_mips());
    assert_eq!(decoded.rgba16f_mips.len(), 2);
    assert_eq!(decoded.rgba16f_mips[0].rgba16f.len(), 4 * 4 * 8);
    assert_eq!(decoded.rgba16f_mips[1].rgba16f.len(), 2 * 2 * 8);
    assert_eq!(decoded.rgba16f_mips[1].rgba16f[6..8], [0, 0x3c]);
    assert_eq!(decoded.rgba.len(), 4 * 4 * 4);
}

#[test]
fn atex_decoder_preserves_uncompressed_half_float_2d_mips() {
    let pixel = [0x4000_u16, 0xb800, 0x3800, 0x3c00]
        .into_iter()
        .flat_map(u16::to_le_bytes)
        .collect::<Vec<_>>();
    let decoded = decode_atex_rgba(&synthetic_tex(
        0x2460,
        2,
        2,
        1,
        &[vec![pixel.repeat(4)], vec![pixel.clone()]],
    ))
    .expect("decode RGBA16F 2D mip chain");
    assert!(!decoded.is_cube);
    assert!(decoded.has_complete_source_mips());
    assert_eq!(decoded.rgba16f_mips.len(), 2);
    assert_eq!(decoded.rgba16f_mips[0].rgba16f, pixel.repeat(4));
    assert_eq!(decoded.rgba16f_mips[1].rgba16f, pixel);
    assert_eq!(decoded.rgba[0..4], [255, 0, 128, 255]);
}

#[test]
fn floating_atex_keeps_signed_and_hdr_channels_in_authored_mips() {
    let pixel = [-1.5_f32, 2.25, 0.25, 1.0];
    let raw: Vec<_> = pixel.into_iter().flat_map(f32::to_le_bytes).collect();
    let expected: Vec<_> = pixel.into_iter().flat_map(|v| f16::from_f32(v).to_le_bytes()).collect();
    let decoded = decode_atex_rgba(&synthetic_tex(0x2470, 1, 1, 1, &[vec![raw]])).unwrap();
    assert_eq!(decoded.rgba16f_mips[0].rgba16f, expected);
    assert_eq!(decoded.rgba, [0, 255, 64, 255]);
}

#[test]
fn atex_decoder_preserves_uncompressed_half_float_cube_faces() {
    let faces = [0x3800_u16, 0x3c00, 0x4000, 0x4200, 0xb800, 0]
        .into_iter()
        .map(|red| {
            [red, 0, 0, 0x3c00]
                .into_iter()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    let mut bytes = synthetic_tex(0x2460, 1, 1, 6, &[faces.clone()]);
    bytes[8..12].copy_from_slice(&0x0200_0000_u32.to_le_bytes());
    let decoded = decode_atex_rgba(&bytes).expect("decode RGBA16F cube");
    assert_eq!(decoded.cube_format, VfxTextureCubeFormat::Rgba16Float);
    assert!(decoded.has_complete_source_mips());
    assert_eq!(decoded.cube_mips[0].faces.as_slice(), faces);
    assert_eq!(decoded.rgba16f_mips[0].rgba16f, faces[0]);
}

#[test]
fn atex_decoder_does_not_expose_incomplete_cube_mips() {
    let mut bytes = synthetic_tex(
        0x1131,
        2,
        2,
        6,
        &[
            (1..=6).map(|value| vec![value; 4]).collect(),
            (11..=16).map(|value| vec![value]).collect(),
        ],
    );
    bytes[8..12].copy_from_slice(&0x0200_0000_u32.to_le_bytes());
    bytes.pop();
    let decoded = decode_atex_rgba(&bytes).expect("retain complete base cube");
    assert_eq!(decoded.decoded_mip_count(), 1);
    assert!(!decoded.has_complete_source_mips());
    assert_eq!(decoded.cube_mips[0].faces[5], [6; 16]);
}

#[test]
fn atex_decoder_preserves_block_compressed_mips() {
    let bc4 = |value| vec![value, value, 0, 0, 0, 0, 0, 0];
    let decoded = decode_atex_rgba(&synthetic_tex(
        0x6120,
        4,
        4,
        1,
        &[vec![bc4(40)], vec![bc4(90)]],
    ))
    .expect("decode BC4 mip chain");
    assert_eq!(decoded.rgba, [40; 64]);
    assert_eq!(decoded.mips.len(), 1);
    assert_eq!((decoded.mips[0].width, decoded.mips[0].height), (2, 2));
    assert_eq!(decoded.mips[0].rgba, [90; 16]);
}

#[test]
fn atex_decoder_reports_truncated_source_mip_chain() {
    let mut bytes = synthetic_tex(0x1131, 2, 2, 1, &[vec![vec![1; 4]], vec![vec![2; 1]]]);
    bytes.pop();
    let decoded = decode_atex_rgba(&bytes).expect("base level remains decodable");
    assert_eq!(decoded.source_mip_count, 2);
    assert!(decoded.mips.is_empty());
    assert_eq!(decoded.rgba, [1; 16]);
}

#[test]
fn atex_decoder_reports_levels_beyond_the_dimension_limit() {
    let decoded = decode_atex_rgba(&synthetic_tex(
        0x1131,
        1,
        1,
        1,
        &[vec![vec![1]], vec![vec![2]]],
    ))
    .expect("base level remains decodable");
    assert_eq!(decoded.source_mip_count, 2);
    assert_eq!(decoded.decoded_mip_count(), 1);
    assert!(!decoded.has_complete_source_mips());
}

#[test]
fn atex_decoder_keeps_base_when_a_later_surface_offset_is_invalid() {
    let mut bytes = synthetic_tex(0x1131, 2, 2, 1, &[vec![vec![3; 4]], vec![vec![4]]]);
    bytes[40..44].copy_from_slice(&79_u32.to_le_bytes());
    let decoded = decode_atex_rgba(&bytes).expect("base level remains decodable");
    assert_eq!(decoded.rgba, [3; 16]);
    assert_eq!(decoded.source_mip_count, 2);
    assert_eq!(decoded.decoded_mip_count(), 1);
}
