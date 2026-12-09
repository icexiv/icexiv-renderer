//! Audit CPU playback against a fixed action host for one second at 30 Hz.
//! Read (u64 id, u32 size, AVFX bytes) records in little endian from stdin.
//! Pass --admission-only to check construction and the first zero-time input.
//! Emit one JSON line per input, in order. Type arrays preserve definition indices.

use icexiv_avfx::*;
use icexiv_data::avfx::{AssetLimits, Avfx, DataView, ParameterValue};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, BufRead, Read, Write},
    panic::{AssertUnwindSafe, catch_unwind},
    sync::Arc,
};

#[derive(Debug)]
struct EmptyGround;

impl VfxGroundRaycast for EmptyGround {
    fn hit_segment(&self, _: [f32; 3], _: [f32; 3]) -> Option<VfxGroundHit> {
        None
    }
}

#[derive(Default, Serialize)]
struct Record {
    id: u64,
    parse_error: Option<String>,
    audit_error: Option<String>,
    warnings: Vec<String>,
    unknown_root_blocks: BTreeMap<String, usize>,
    data_view_gaps: BTreeSet<String>,
    data_view_error: Option<String>,
    emitter_types: Vec<Option<String>>,
    particle_types: Vec<Option<String>>,
    binder_types: Vec<u32>,
    effector_types: Vec<u32>,
    first_fallback: Option<String>,
    ticks_completed: u32,
    quads: u64,
    meshes: u64,
    nonfinite_packets: u64,
}

// This records the pinned data reader's explicit Unknown variants at the Data
// node and its immediate parameters. Each tag starts in logical byte order.
fn inspect_data_views(raw: &[u8], row: &mut Record) {
    let file = match Avfx::parse(raw) {
        Ok(file) => file,
        Err(error) => {
            row.data_view_error = Some(error.to_string());
            return;
        }
    };
    for node in file.nodes {
        let view = match node.data_view(AssetLimits::default()) {
            Ok(view) => view,
            Err(error) => {
                row.data_view_error.get_or_insert_with(|| {
                    format!("{:?} at {:#x}: {error}", node.kind, node.block.offset)
                });
                continue;
            }
        };
        let label = |variant: Option<i32>| {
            let variant = variant.map_or_else(|| "missing".to_owned(), |v| v.to_string());
            format!("{:?}({variant}).Data", node.kind)
        };
        match view {
            DataView::Absent => {}
            DataView::Unknown { variant, .. } => {
                row.data_view_gaps.insert(label(variant));
            }
            DataView::Known { parameters, .. } => {
                for parameter in parameters {
                    if let ParameterValue::Unknown(block) = parameter.value {
                        let name = &block.name;
                        let start = name.iter().position(|&v| v != 0).unwrap_or(0);
                        let end = name.iter().rposition(|&v| v != 0).map_or(0, |i| i + 1);
                        let tag: String = name[start..end]
                            .iter()
                            .copied()
                            .flat_map(std::ascii::escape_default)
                            .map(char::from)
                            .collect();
                        // A Known view already decoded the same discriminator.
                        let variant = node.variant().expect("previously parsed Data variant");
                        row.data_view_gaps
                            .insert(format!("{}.{tag}", label(variant)));
                    }
                }
            }
        }
    }
}

fn fixed_host(file: &AvfxFile) -> Result<VfxRuntime, String> {
    let identity = VfxBinderMatrix::IDENTITY;
    let points: Vec<_> = (0..=100)
        .map(|id| VfxBinderTargetSnapshot {
            id,
            matrix: identity,
        })
        .collect();
    let target = VfxBinderTargetObjectSnapshot {
        object: Some(VfxBinderObjectSnapshot::IDENTITY),
        targets: points.clone(),
        vfx_scale: 1.0,
    };
    let camera = VfxBinderCameraSnapshot {
        basis: identity.basis,
        parallel_direction: [0.0, 0.0, 1.0],
        position: [0.0, 2.0, 9.0],
    };
    let damage = VfxDamageCircleSource::Model(Arc::new(VfxDamageCircleModel {
        center: [0.0, 1.0, 0.0],
        rotation: [0.0, 0.0, 0.0, 1.0],
        bounds: VfxDamageCircleGeometry::BoneBoxes(vec![VfxDamageCircleBox {
            min: [-0.5, 0.0, -0.5],
            max: [0.5, 2.0, 0.5],
            transform: identity,
        }]),
    }));
    let mut runtime = VfxRuntime::new(file)
        .with_client_binder_random_state(
            VfxClientRandomState::from_words([123456789, 362436069, 521288629, 88675123]),
            VfxClientTrigMode::Sse2,
        )
        .with_client_color_curve_defaults(VfxClientColorCurveDefaults {
            empty_random_type: 0,
            empty_rgba: [1.0; 4],
        })
        .with_binder_listener(VfxBinderListener::Action {
            caster_point: -1,
            target_points: Vec::new(),
            command_matrix: identity,
            collision: Arc::new(EmptyGround),
        })?
        .with_client_particle_constructor()
        .with_binder_object_snapshot(VfxBinderObjectSnapshot::IDENTITY)?
        .with_binder_target_snapshot(&points)?
        .with_binder_target_objects(&[target])?
        .with_binder_camera_snapshot(camera)?
        .with_damage_circle_sources(Some(damage.clone()), vec![Some(damage)])
        .with_preview_camera_host_rotation([0.0; 3])?
        .with_preview_camera_view(VfxCameraViewSnapshot {
            inverse_view: VfxBinderMatrix {
                position: camera.position,
                ..identity
            },
            camera,
            screen_height: 720,
        })?;
    if file.binders.iter().any(|binder| binder.binder_type <= 4) {
        runtime = runtime.with_client_binder_curve_defaults(VfxClientBinderCurveDefaults {
            empty_scalar_random_type: 0,
            vector_random_fallback: [0.0; 3],
        });
    }
    Ok(runtime)
}

fn audit(data: &[u8], row: &mut Record) -> Result<(), String> {
    inspect_data_views(data, row);
    let mut file = match AvfxFile::parse(data) {
        Ok(file) => file,
        Err(error) => {
            row.parse_error = Some(error.to_string());
            return Ok(());
        }
    };
    row.warnings = std::mem::take(&mut file.warnings);
    row.unknown_root_blocks = std::mem::take(&mut file.unknown_blocks);
    row.emitter_types = file
        .emitters
        .iter()
        .map(|e| e.emitter_type.map(|t| format!("{t:?}")))
        .collect();
    row.particle_types = file
        .particles
        .iter()
        .map(|p| p.particle_type.map(|t| format!("{t:?}")))
        .collect();
    row.binder_types = file.binders.iter().map(|b| b.binder_type).collect();
    row.effector_types = file.effectors.iter().map(|e| e.raw_effector_type).collect();

    let mut playback = VfxPlayback::new(fixed_host(&file)?);
    let (mut quads, mut meshes) = (Vec::new(), Vec::new());
    for tick in 0..=30 {
        if playback.fallback_reason().is_some() {
            break;
        }
        playback.advance(if tick == 0 { 0.0 } else { 1.0 / 30.0 })?;
        if playback.fallback_reason().is_some() {
            break;
        }
        playback.sample(&mut quads, &mut meshes);
        row.ticks_completed += 1;
        row.quads += quads.len() as u64;
        row.meshes += meshes.len() as u64;
        row.nonfinite_packets += quads
            .iter()
            .filter(|q| {
                q.position
                    .iter()
                    .chain(&q.size)
                    .chain(&q.color)
                    .any(|x| !x.is_finite())
            })
            .count() as u64;
        row.nonfinite_packets += meshes
            .iter()
            .filter(|m| m.position.iter().any(|x| !x.is_finite()))
            .count() as u64;
    }
    row.first_fallback = playback.fallback_reason().map(str::to_owned);
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let admission_only = std::env::args().nth(1).as_deref() == Some("--admission-only");
    let mut input = io::stdin().lock();
    let mut output = io::BufWriter::new(io::stdout().lock());
    while !input.fill_buf()?.is_empty() {
        let mut header = [0; 12];
        input.read_exact(&mut header)?;
        let id = u64::from_le_bytes(header[..8].try_into()?);
        let size = u32::from_le_bytes(header[8..].try_into()?);
        let mut data = Vec::new();
        input.by_ref().take(size.into()).read_to_end(&mut data)?;
        if data.len() != size as usize {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                format!("truncated AVFX record {id}"),
            )
            .into());
        }
        let mut row = Record {
            id,
            ..Default::default()
        };
        let inspect = || {
            if admission_only {
                let file = AvfxFile::parse(&data).map_err(|error| error.to_string())?;
                let mut playback = VfxPlayback::new(fixed_host(&file)?);
                playback.advance(0.)?;
                row.first_fallback = playback.fallback_reason().map(str::to_owned);
                Ok(())
            } else {
                audit(&data, &mut row)
            }
        };
        match catch_unwind(AssertUnwindSafe(inspect)) {
            Ok(Ok(())) => {}
            Ok(Err(error)) => row.audit_error = Some(error),
            Err(panic) => {
                row.audit_error = Some(
                    panic
                        .downcast_ref::<String>()
                        .map(String::as_str)
                        .or_else(|| panic.downcast_ref::<&str>().copied())
                        .unwrap_or("audit panicked")
                        .to_owned(),
                );
            }
        }
        if admission_only {
            serde_json::to_writer(&mut output, &(id, row.first_fallback, row.audit_error))?;
        } else {
            serde_json::to_writer(&mut output, &row)?;
        }
        output.write_all(b"\n")?;
        output.flush()?;
    }
    Ok(())
}
