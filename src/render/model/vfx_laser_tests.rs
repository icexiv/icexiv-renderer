use glam::{Mat4, Vec4};
use super::*;
use crate::assets::{
    VfxDecal, VfxDisc, VfxLaser, VfxLine, VfxPolygon, VfxPolyline, VfxQuad,
};

pub(in crate::render::model) fn laser_quad(mode: i32) -> VfxQuad {
    VfxQuad {
        particle_type: Some(crate::assets::avfx::ParticleType::Laser),
        particle_index: 17,
        soft_particle: false,
        soft_particle_fade_range: 1.0,
        depth_offset_type: 0,
        depth_offset: 0.0,
        parallel_blur_mask: None,
        powder_single: false,
        windmill_uv_type: 0,
        disc: None,
        polygon: None,
        laser: Some(VfxLaser {
            length: 5.0,
            width: 2.0,
            scale: [5.0, 6.0, 7.0],
        }),
        line: None,
        polyline: None,
        decal: None,
        position: [0.0; 3],
        size: [0.5; 2],
        orientation: [0.0, 0.0, 0.0, 1.0],
        parent_basis: [[2.0, 0.0, 0.0], [0.0, 3.0, 0.0], [0.0, 0.0, -4.0]],
        movement_direction: [0.0; 3],
        facing_parent_basis: crate::assets::VFX_IDENTITY_BASIS,
        rotation_direction_base: mode,
        color: [1.0; 4],
        draw_layer: 0,
        soft_key_offset: 0.0,
        draw_priority: 0,
        draw_order: None,
        pivot: [0.0; 2],
        texture_indexes: [-1; 4],
        texture_uv_sets: [0; 4],
        uv_by_pixel_position: [false; 4],
        combine_mode_tc1: [0; 2],
        combine_modes: [[0; 2]; 3],
        color_to_alpha: [false; 4],
        uv_origins: [[0.0; 2]; 4],
        uv_scales: [[1.0; 2]; 4],
        uv_rotations: [0.0; 4],
        texture_borders: [[0; 2]; 4],
        texture_filters: [0; 4],
        texture1_is_shape_mask: false,
        texture1_enabled: false,
        texture1_use_screen_copy: false,
        draw_mode: 0,
        depth_test: true,
        depth_write: false,
        cull_mode: 3,
        texture_distortion_index: -1,
        distortion_power: 0.0,
        distortion_targets: 0,
        uvd_origin: [0.0; 2],
        uvd_scale: [1.0; 2],
        uvd_rotation: 0.0,
        distortion_uv_set: 0,
        uvd_by_pixel_position: false,
        distortion_borders: [0; 2],
        distortion_filter: 0,
        texture_palette_index: -1,
        palette_offset: 0.0,
        palette_border: 0,
        palette_filter: 0,
    }
}

#[cfg(all(feature = "gpu-tests", not(target_arch = "wasm32")))]
#[test]
#[ignore = "requires explicit native GPU opt-in"]
fn browser_device_limits_support_all_vfx_pipelines_and_buffers() {
    crate::render::test_support::require_gpu_test_opt_in().expect("explicit native GPU test opt-in");
    pollster::block_on(async {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::VULKAN,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .expect("native Vulkan adapter");
        eprintln!("browser-limit regression adapter: {:?}", adapter.get_info());
        let mut old_limits = ModelRenderContext::required_limits(adapter.limits());
        // Isolate the insufficient binding count from storage-buffer byte limits.
        old_limits.max_storage_buffers_per_shader_stage = 1;
        let (old_device, old_queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_limits: old_limits,
                ..Default::default()
            })
            .await
            .expect("old browser device limits");
        let scope = old_device.push_error_scope(wgpu::ErrorFilter::Validation);
        let old_context = ModelRenderContext::new_with_msaa(
            old_device,
            old_queue,
            wgpu::TextureFormat::Rgba8UnormSrgb,
            1,
        );
        let error = scope
            .pop()
            .await
            .expect("old browser limits reject VFX pipelines");
        let message = error.to_string();
        assert!(message.contains("StorageBuffers"), "{message}");
        eprintln!("old browser limits reproduced: {message}");
        drop(old_context);

        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_limits: ModelRenderContext::required_limits(adapter.limits()),
                ..Default::default()
            })
            .await
            .expect("shared browser/native device limits");
        for msaa in [1, 4] {
            let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
            let mut context = ModelRenderContext::new_with_msaa(
                device.clone(),
                queue.clone(),
                wgpu::TextureFormat::Rgba8UnormSrgb,
                msaa,
            );
            let mut batch = context.create_vfx_particles(&[], &[]);
            let mut quad = laser_quad(0);
            quad.particle_type = Some(crate::assets::avfx::ParticleType::Quad);
            quad.laser = None;
            quad.soft_particle = true;
            quad.soft_particle_fade_range = 2.;
            batch.update(&context, &[quad]);
            assert!(!batch.bind_groups.is_empty());
            let size = [16, 16];
            let target = crate::render::test_support::create_target_texture(&device, 16, 16, context.format());
            let depth = crate::render::test_support::create_depth_texture(&device, 16, 16, msaa);
            context.render_scene_with_vfx_batches(
                &[], &target.create_view(&Default::default()), &depth.create_view(&Default::default()),
                size, 0., 0., 1., [0.; 2], Default::default(), &[&batch], &[], &[],
            );
            let error = scope.pop().await;
            assert!(error.is_none(), "MSAA {msaa}: invalid browser limits: {error:?}");
        }
    });
}

#[cfg(all(feature = "gpu-tests", not(target_arch = "wasm32")))]
#[test]
#[ignore = "requires a native GPU adapter"]
fn draw_batches_preserve_layer_boundaries() {
    crate::render::test_support::require_gpu_test_opt_in().expect("explicit native GPU test opt-in");
    pollster::block_on(async {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::PRIMARY,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .expect("native adapter");
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_limits: wgpu::Limits::downlevel_defaults()
                    .using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await
            .expect("native device");
        let context =
            ModelRenderContext::new(device, queue, wgpu::TextureFormat::Rgba8UnormSrgb);
        let mut batch = context.create_vfx_particles(&[], &[]);
        for decal in [false, true] {
            let quads: Vec<_> = [4, 4, 10, 4]
                .into_iter()
                .enumerate()
                .map(|(order, layer)| {
                    let mut quad = laser_quad(0);
                    quad.laser = None;
                    quad.particle_type = Some(crate::assets::avfx::ParticleType::Quad);
                    quad.draw_layer = layer;
                    quad.draw_order = Some(order as u64);
                    if decal {
                        quad.decal = Some(VfxDecal {
                            ring: false,
                            scaling_scale: 1.0,
                            depth_type: 0,
                            ring_width: 0.0,
                            ring_fan: 0.0,
                            scale_z: 1.0,
                        });
                    }
                    quad
                })
                .collect();
            batch.update(&context, &quads);
            let ranges: Vec<_> = if decal {
                batch
                    .decal_draw_ranges
                    .iter()
                    .map(|r| (r.draw_layer, r.start, r.count))
                    .collect()
            } else {
                batch
                    .draw_ranges
                    .iter()
                    .map(|r| (r.draw_layer, r.start, r.count))
                    .collect()
            };
            assert_eq!(ranges, [(4, 0, 2), (10, 2, 1), (4, 3, 1)]);
        }
    });
}

#[test]
fn soft_particle_alpha_matches_inverse_projection_distance_fade() {
    let identity = Mat4::IDENTITY.to_cols_array_2d();
    let alpha = soft_particle_alpha([0.5, 0.5], 0.75, [0.0, 0.0, 0.5, 1.0], identity, 0.5, 1.0);
    // distance=.25, range=.5, then the client squares the normalized fade.
    assert!((alpha - 0.25).abs() < 1.0e-6);
}

#[test]
fn soft_particle_alpha_saturates_beyond_fade_range_and_clamps_base_alpha() {
    let identity = Mat4::IDENTITY.to_cols_array_2d();
    assert_eq!(
        soft_particle_alpha([0.5, 0.5], 2.0, [0.0, 0.0, 0.0, 1.0], identity, 0.5, 2.0,),
        1.0
    );
    assert_eq!(
        soft_particle_alpha([0.5, 0.5], 0.0, [0.0, 0.0, 0.0, 1.0], identity, 0.5, -1.0,),
        0.0
    );
}

#[test]
fn soft_particle_metadata_uses_reserved_quad_attribute_slot() {
    let mut quad = laser_quad(0);
    quad.particle_type = Some(crate::assets::avfx::ParticleType::Quad);
    quad.laser = None;
    quad.soft_particle = true;
    quad.soft_particle_fade_range = 2.5;
    let gpu = GpuVfxQuad::from(&quad);
    assert_eq!(gpu.disc_color_outer, [2.5, 1.0, 0.0, 0.0]);
}

#[test]
fn special_geometry_soft_metadata_keeps_evaluated_colors() {
    let mut particle = laser_quad(0);
    particle.soft_particle = true;
    particle.soft_particle_fade_range = 2.5;
    let laser = GpuVfxQuad::from(&particle);
    assert_eq!(laser.disc_color_outer[..2], [2.5, 1.0]);

    particle.particle_type = Some(crate::assets::avfx::ParticleType::Line);
    particle.laser = None;
    particle.line = Some(VfxLine {
        scale: [1.0; 3],
        length: 1.0,
        endpoint_offset: None,
        color_begin: [1.0, 0.0, 0.0, 1.0],
        color_end: [0.0, 0.0, 1.0, 1.0],
    });
    let line = GpuVfxQuad::from(&particle);
    assert_eq!(line.color, [2.5, 1.0, 0.0, 0.0]);
    assert_eq!(line.disc_color_inner, particle.line.unwrap().color_begin);
    assert_eq!(line.disc_color_outer, particle.line.unwrap().color_end);

    particle.particle_type = Some(crate::assets::avfx::ParticleType::Disc);
    particle.line = None;
    particle.disc = Some(VfxDisc {
        counts: [1, 2, 3],
        angle: 0.0,
        radius: [1.0; 2],
        width: [0.2; 2],
        height_inner: [0.0; 2],
        height_outer: [0.0; 2],
        color_inner: [1.0, 0.0, 0.0, 1.0],
        color_outer: [0.0, 0.0, 1.0, 1.0],
        point_interval_factor: 0.0,
        scaling_scale: 1.0,
        scale_z: 1.0,
    });
    let disc = GpuVfxQuad::from(&particle);
    assert_eq!(disc.color, [2.5, 1.0, 0.0, 0.0]);
    assert_eq!(disc.disc_color_inner, particle.disc.unwrap().color_inner);
    assert_eq!(disc.disc_color_outer, particle.disc.unwrap().color_outer);
}

#[test]
fn decal_gpu_instance_keeps_affine_axes_inverse_and_projection_parameters() {
    let mut quad = laser_quad(0);
    quad.particle_type = Some(crate::assets::avfx::ParticleType::DecalRing);
    quad.laser = None;
    quad.decal = Some(VfxDecal {
        ring: true,
        scaling_scale: 0.75,
        depth_type: 2,
        ring_width: 0.125,
        ring_fan: 0.5,
        scale_z: -5.0,
    });
    quad.position = [7.0, 8.0, 9.0];
    quad.size = [2.0, -3.0];
    quad.parent_basis = [[2.0, 0.0, 0.0], [1.0, 3.0, 0.0], [0.0, 0.0, 4.0]];
    quad.depth_offset_type = 1;
    quad.depth_offset = -0.25;
    quad.uvd_rotation = 1.2;

    let gpu = GpuVfxDecalInstance::from_quad_with_clip(&quad, 1.0).unwrap();
    assert_eq!(gpu.world[0], [8.0, 0.0, 0.0, 0.0]);
    assert_eq!(gpu.world[1], [-6.0, -18.0, 0.0, 0.0]);
    assert_eq!(gpu.world[2], [0.0, 0.0, -20.0, 0.0]);
    assert_eq!(gpu.world[3], [7.0, 8.0, 9.0, 1.0]);
    let correction = 0.75 + 0.25 / 14.0;
    assert_eq!(gpu.projection, [1.2, 0.125 * correction, 0.5, 1.0]);
    assert_eq!(gpu.metadata[0], 2);
    assert_eq!(gpu.metadata[1], (-0.25f32).to_bits() as i32);
    assert_eq!(gpu.metadata[2], 1.0f32.to_bits() as i32);
    let identity = glam::Mat4::from_cols_array_2d(&gpu.world)
        * glam::Mat4::from_cols_array_2d(&gpu.inverse_world);
    assert!(identity.abs_diff_eq(glam::Mat4::IDENTITY, 1.0e-6));
}

#[test]
fn decal_gpu_instance_applies_client_ss_correction_to_local_xz() {
    let mut quad = laser_quad(0);
    quad.particle_type = Some(crate::assets::avfx::ParticleType::Decal);
    quad.laser = None;
    quad.decal = Some(VfxDecal {
        ring: false,
        scaling_scale: 0.5,
        depth_type: 0,
        ring_width: 0.0,
        ring_fan: 0.0,
        scale_z: 4.0,
    });
    quad.size = [1.0, 1.5];
    quad.parent_basis = crate::assets::VFX_IDENTITY_BASIS;

    let gpu = GpuVfxDecalInstance::from_quad_with_clip(&quad, 1.0).unwrap();
    // Mean X/Z axis length is 3, so SS + (1 - SS) / distance = 2/3.
    assert!((gpu.world[0][0] - 4.0 / 3.0).abs() < 1.0e-6);
    assert_eq!(gpu.world[1], [0.0, 3.0, 0.0, 0.0]);
    assert!((gpu.world[2][2] - 8.0 / 3.0).abs() < 1.0e-6);
    assert_eq!(gpu.projection, [quad.uvd_rotation, 0.0, 0.0, 0.0]);
    let identity = glam::Mat4::from_cols_array_2d(&gpu.world)
        * glam::Mat4::from_cols_array_2d(&gpu.inverse_world);
    assert!(identity.abs_diff_eq(glam::Mat4::IDENTITY, 1.0e-6));
}

#[test]
fn decal_gpu_instance_rejects_noninvertible_projection_volume() {
    let mut quad = laser_quad(0);
    quad.laser = None;
    quad.decal = Some(VfxDecal {
        ring: false,
        scaling_scale: 1.0,
        depth_type: 0,
        ring_width: 0.0,
        ring_fan: 0.0,
        scale_z: 0.0,
    });
    assert!(GpuVfxDecalInstance::from_quad_with_clip(&quad, 1.0).is_none());
}

#[test]
fn decal_gpu_instance_selects_the_three_main_view_pass_masks() {
    let mut quad = laser_quad(0);
    quad.laser = None;
    for depth_type in [-1, 0, 1, 2, 3, 4, 5, 6] {
        quad.decal = Some(VfxDecal {
            ring: false,
            scaling_scale: 1.0,
            depth_type,
            ring_width: 0.0,
            ring_fan: 0.0,
            scale_z: 1.0,
        });
        assert_eq!(
            GpuVfxDecalInstance::from_quad_with_clip(&quad, 1.0).is_some(),
            matches!(depth_type, 0 | 1 | 2 | 3 | 5),
            "DDTT={depth_type}"
        );
    }
}

#[test]
fn decal_cube_matches_client_vertex_and_index_counts() {
    assert_eq!(VFX_DECAL_CUBE_VERTICES.len(), 8);
    assert_eq!(VFX_DECAL_CUBE_INDICES.len(), 36);
    assert!(VFX_DECAL_CUBE_VERTICES.iter().all(|vertex| {
        vertex.position[3] == 1.0 && vertex.position[..3].iter().all(|value| value.abs() == 0.5)
    }));
    assert!(
        VFX_DECAL_CUBE_INDICES
            .iter()
            .all(|index| usize::from(*index) < VFX_DECAL_CUBE_VERTICES.len())
    );
    for triangle in VFX_DECAL_CUBE_INDICES.chunks_exact(3) {
        let positions = [triangle[0], triangle[1], triangle[2]].map(|index| {
            let [x, y, z, _] = VFX_DECAL_CUBE_VERTICES[usize::from(index)].position;
            Vec3::new(x, y, z)
        });
        let normal = (positions[1] - positions[0]).cross(positions[2] - positions[0]);
        assert!(
            normal.dot(positions[0]) > 0.0,
            "triangle {triangle:?} points inward"
        );
    }
}

#[test]
fn decal_shaders_keep_single_and_per_sample_depth_paths() {
    let single = include_str!(concat!(env!("OUT_DIR"), "/vfx_decal_1x.wgsl"));
    let multisample = include_str!(concat!(env!("OUT_DIR"), "/vfx_decal_4x.wgsl"));
    let common = include_str!(concat!(env!("OUT_DIR"), "/vfx_decal_1x.wgsl"));
    assert!(single.contains("texture_depth_2d"));
    assert!(single.contains("fn fs_decal_multiply(input: DecalVertexOutput)"));
    assert!(multisample.contains("texture_depth_multisampled_2d"));
    assert!(multisample.contains("@builtin(sample_index)"));
    assert!(common.contains("inverse_view_proj"));
    assert!(common.contains("0.5 - local.x"));
    assert!(common.contains("normalized_z + 2.0 * instance.projection.z"));
}

#[test]
fn laser_gpu_instance_keeps_three_axes_and_perpendicular_width_scale() {
    for (mode, expected_width) in [(0, 46.0), (1, 38.0), (2, 28.0)] {
        let gpu = GpuVfxQuad::from(&laser_quad(mode));
        assert_eq!(gpu.axis_x[..3], [10.0, 0.0, 0.0]);
        assert_eq!(gpu.axis_y[..3], [0.0, 18.0, 0.0]);
        assert_eq!(gpu.disc_axis_z[..3], [0.0, 0.0, -28.0]);
        assert_eq!(gpu.disc_dimensions, [5.0, expected_width, 0.0, 0.0]);
        assert_eq!(gpu.pivot_offset[3], 6.0);
    }
}

#[test]
fn laser_uses_eighteen_vertices_and_quad_double_grouping() {
    let quad = laser_quad(1);
    assert_eq!(vfx_quad_vertex_count(&quad), 18);
    assert_eq!(vfx_quad_double_group(&quad), Some(17));

    let mut unsupported = quad;
    unsupported.laser = None;
    assert_eq!(vfx_quad_vertex_count(&unsupported), 6);
}

#[test]
fn polyline_stream_expands_each_segment_to_two_edge_quads() {
    let mut quad = laser_quad(1);
    quad.particle_type = Some(crate::assets::avfx::ParticleType::Polyline);
    quad.laser = None;
    let polyline = VfxPolyline {
        weapon_edges: None,
        point_count: 3,
        point_count_center: 1,
        uv_precision: 2,
        use_edge: true,
        not_billboard_axis: None,
        reverse_uv: false,
        uv_span: 1.0,
        positions: {
            let mut points = [[0.0; 3]; 64];
            points[..3].copy_from_slice(&[[0.0, 0.0, 0.0], [1.0, 1.0, 0.0], [2.0, 0.0, 0.0]]);
            points
        },
        end_distortion: {
            let mut values = [u8::MAX; 64];
            values[..3].copy_from_slice(&[0, 127, 255]);
            values
        },
        widths: [1.0, 2.0, 3.0],
        colors: [[1.0, 0.0, 0.0, 1.0]; 3],
        edge_colors: [[0.0, 0.0, 1.0, 0.5]; 3],
    };
    quad.polyline = Some(Box::new(polyline.clone()));
    let vertices = gpu_polyline_vertices(&quad, &polyline);
    assert_eq!(vertices.len(), 24);
    assert_eq!(
        vertices[..12]
            .iter()
            .map(|vertex| vertex.center_width)
            .collect::<Vec<_>>(),
        vec![
            [0.0, 0.0, 0.0, -1.0],
            [0.0, 0.0, 0.0, 0.0],
            [1.0, 1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0, -2.0],
            [0.0, 0.0, 0.0, -1.0],
            [0.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
            [1.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
            [1.0, 1.0, 0.0, 2.0],
            [1.0, 1.0, 0.0, 0.0],
        ]
    );
    assert_eq!(vertices[0].base_uv[..2], [0.0, 0.0]);
    assert_eq!(vertices[0].base_uv[3], 2.0);
    assert_eq!(vertices[0].previous[3], 0.0);
    assert_eq!(vertices[2].previous[3], 127.0 / 255.0);
    assert_eq!(vertices[1].base_uv[..2], [0.5, 0.0]);
    assert_eq!(vertices[2].base_uv[..2], [0.5, 0.5]);
    assert_eq!(vertices[0].color, [0.0, 0.0, 1.0, 0.5]);
    assert_eq!(vertices[1].color, [1.0, 0.0, 0.0, 1.0]);
}

#[test]
fn weapon_ribbon_gpu_records_use_the_posed_columns_without_view_expansion() {
    let quad = laser_quad(1);
    let rows = [
        [[1., 2., 3.], [10., 6., 5.], [-6., 7., 8.]],
        [[4., 5., 6.], [10., 8., 5.], [-10., 8., 9.]],
    ];
    for use_edge in [false, true] {
        let mut positions = [[0.; 3]; 64];
        positions[..2].copy_from_slice(&rows.map(|r| r[1]));
        let line = VfxPolyline {
            point_count: 2,
            point_count_center: 0,
            uv_precision: 1,
            use_edge,
            not_billboard_axis: None,
            reverse_uv: false,
            uv_span: 1.,
            positions,
            weapon_edges: Some([rows.map(|r| r[0]).to_vec(), rows.map(|r| r[2]).to_vec()]),
            end_distortion: [u8::MAX; 64],
            widths: [18.; 3],
            colors: [[1., 0., 0., 1.]; 3],
            edge_colors: [[0., 0., 1., 1.]; 3],
        };
        let stream = gpu_polyline_vertices(&quad, &line);
        assert_eq!(stream.len(), if use_edge { 12 } else { 6 });
        for v in stream {
            let side = (v.base_uv[0] * 2.) as usize;
            assert_eq!(v.center_width[..3], rows[v.base_uv[1] as usize][side]);
            assert_eq!(v.center_width[3], 0.);
            assert_eq!(
                v.color,
                if use_edge && side != 1 {
                    line.edge_colors[0]
                } else {
                    line.colors[0]
                }
            );
        }
    }
}

#[test]
fn connected_reverse_writes_uvs_backwards_across_and_along_the_ribbon() {
    let mut quad = laser_quad(1);
    quad.particle_type = Some(crate::assets::avfx::ParticleType::Polyline);
    quad.laser = None;
    let polyline = VfxPolyline {
        weapon_edges: None,
        point_count: 3,
        point_count_center: 1,
        uv_precision: 0,
        use_edge: false,
        not_billboard_axis: None,
        reverse_uv: true,
        uv_span: -0.5,
        positions: {
            let mut points = [[0.0; 3]; 64];
            points[..3].copy_from_slice(&[[0.0, 0.0, 0.0], [1.0, 2.0, 0.0], [3.0, 4.0, 0.0]]);
            points
        },
        end_distortion: {
            let mut values = [u8::MAX; 64];
            values[..3].copy_from_slice(&[17, 127, 239]);
            values
        },
        widths: [1.0, 2.0, 3.0],
        colors: [
            [1.0, 0.0, 0.0, 1.0],
            [0.0, 1.0, 0.0, 1.0],
            [0.0, 0.0, 1.0, 1.0],
        ],
        edge_colors: [[0.0; 4]; 3],
    };

    let vertices = gpu_polyline_vertices(&quad, &polyline);
    assert_eq!(vertices[0].center_width, [0.0, 0.0, 0.0, -1.0]);
    assert_eq!(vertices[0].previous[..3], [0.0, 0.0, 0.0]);
    assert_eq!(vertices[0].next[..3], [1.0, 2.0, 0.0]);
    assert_eq!(vertices[0].previous[3], 17.0 / 255.0);
    assert_eq!(vertices[0].color, [1.0, 0.0, 0.0, 1.0]);
    assert_eq!(vertices[0].base_uv[..2], [1.0, -0.5]);
    assert_eq!(vertices[2].center_width, [1.0, 2.0, 0.0, 2.0]);
    assert_eq!(vertices[2].previous[3], 127.0 / 255.0);
    assert_eq!(vertices[2].color, [0.0, 1.0, 0.0, 1.0]);
    assert_eq!(vertices[2].base_uv[..2], [0.0, -0.25]);
}

#[test]
fn non_edge_polyline_stream_uses_two_main_color_columns() {
    assert_eq!(std::mem::size_of::<GpuVfxPolylineVertex>(), 208);
    assert_eq!(
        std::mem::offset_of!(GpuVfxPolylineVertex, soft_particle_params),
        192
    );
    let mut quad = laser_quad(1);
    quad.particle_type = Some(crate::assets::avfx::ParticleType::Polyline);
    quad.laser = None;
    quad.soft_particle = true;
    quad.soft_particle_fade_range = 2.75;
    let polyline = VfxPolyline {
        weapon_edges: None,
        point_count: 2,
        point_count_center: 1,
        uv_precision: 0,
        use_edge: false,
        not_billboard_axis: Some([0.0, 3.0, 4.0]),
        reverse_uv: false,
        uv_span: 1.0,
        positions: {
            let mut points = [[0.0; 3]; 64];
            points[..2].copy_from_slice(&[[0.0; 3], [1.0, 0.0, 0.0]]);
            points
        },
        end_distortion: [u8::MAX; 64],
        widths: [2.0; 3],
        colors: [[1.0, 0.0, 0.0, 1.0]; 3],
        edge_colors: [[0.0, 0.0, 1.0, 1.0]; 3],
    };
    let vertices = gpu_polyline_vertices(&quad, &polyline);
    assert_eq!(vertices.len(), 6);
    assert!(
        vertices
            .iter()
            .all(|vertex| vertex.width_axis == [0.0, 3.0, 4.0, 1.0])
    );
    assert_eq!(
        vertices
            .iter()
            .map(|vertex| vertex.center_width[3])
            .collect::<Vec<_>>(),
        [-2.0, 2.0, 2.0, 2.0, -2.0, -2.0]
    );
    assert!(
        vertices
            .iter()
            .all(|vertex| vertex.color == [1.0, 0.0, 0.0, 1.0])
    );
    assert_eq!(vertices[0].base_uv[..2], [0.0, 0.0]);
    assert_eq!(vertices[1].base_uv[..2], [1.0, 0.0]);
    assert_eq!(vertices[2].base_uv[..2], [1.0, 1.0]);
    assert!(
        vertices
            .iter()
            .all(|vertex| vertex.soft_particle_params == [2.75, 1.0, 0.0, 0.0])
    );
}

#[test]
fn palette_state_is_grouped_and_packed_without_changing_td_targets() {
    let mut quad = laser_quad(1);
    quad.particle_type = Some(crate::assets::avfx::ParticleType::Quad);
    quad.texture_palette_index = 3;
    quad.palette_offset = 63.0 / 255.0;
    quad.palette_border = 2;
    quad.palette_filter = 1;
    quad.distortion_targets = 5;
    let key = VfxGroupKey::of_quad(&quad);
    assert_eq!(key.texture_p, 3);
    assert_eq!(key.palette_border, 2);
    assert_eq!(key.palette_filter, 1);
    let gpu = GpuVfxQuad::from(&quad);
    assert_eq!(gpu.distortion[1] & 15, 5);
    assert_eq!((gpu.distortion[1] >> 8) & 255, 63);

    quad.particle_type = Some(crate::assets::avfx::ParticleType::Powder);
    assert_eq!(VfxGroupKey::of_quad(&quad).texture_p, -1);
    quad.particle_type = Some(crate::assets::avfx::ParticleType::Line);
    quad.line = Some(VfxLine {
        scale: [1.0; 3],
        length: 1.0,
        endpoint_offset: None,
        color_begin: [1.0; 4],
        color_end: [1.0; 4],
    });
    assert_eq!(VfxGroupKey::of_quad(&quad).texture_p, -1);
}

#[test]
fn shader_applies_palette_after_tc1_gating_and_before_tc2() {
    let compiled = include_str!(concat!(env!("OUT_DIR"), "/vfx.wgsl"));
    let module = wgpu::naga::front::wgsl::parse_str(compiled).unwrap();
    wgpu::naga::valid::Validator::new(
        wgpu::naga::valid::ValidationFlags::all(),
        wgpu::naga::valid::Capabilities::all(),
    )
    .validate(&module)
    .unwrap();
    let layout = module
        .types
        .iter()
        .find_map(|(_, ty)| {
            (ty.name.as_deref() == Some("VfxMeshInstance")).then_some(&ty.inner)
        })
        .unwrap();
    let wgpu::naga::TypeInner::Struct { members, span } = layout else {
        panic!("mesh storage must be a struct");
    };
    assert_eq!(*span as usize, std::mem::size_of::<GpuVfxMeshInstance>());
    let texture_params = members
        .iter()
        .find(|m| m.name.as_deref() == Some("normal_params"))
        .unwrap();
    assert_eq!(
        texture_params.offset as usize,
        std::mem::offset_of!(GpuVfxMeshInstance, normal_params)
    );
    let source = include_str!("../../../shaders/vfx.wesl");
    let compose = source
        .split_once("fn particle_base_color(")
        .unwrap()
        .1
        .split_once("fn compose_color(")
        .unwrap()
        .0;
    let gate = compose
        .find("select(vec3<f32>(1.0), tex_color.rgb")
        .unwrap();
    let palette = compose.find("textureSampleBias(vfx_texture_p").unwrap();
    let tc2 = compose[palette..].find("vfx_texture2,").unwrap() + palette;
    assert!(gate < palette && palette < tc2);
}

#[test]
fn shader_selects_current_and_previous_scene_sources_before_tc1_gating() {
    let source = include_str!("../../../shaders/vfx.wesl");
    let compose = source
        .split_once("fn particle_base_color(")
        .unwrap()
        .1
        .split_once("fn compose_color(")
        .unwrap()
        .0;
    let current = compose.find("textureSample(vfx_screen_copy").unwrap();
    let previous = compose.find("textureSample(vfx_previous_scene").unwrap();
    let file_texture = compose
        .find("sample_layer(\n                vfx_texture1")
        .unwrap();
    let gate = compose
        .find("select(vec3<f32>(1.0), tex_color.rgb")
        .unwrap();
    assert!(current < previous && previous < file_texture && file_texture < gate);
}

#[test]
fn shader_selects_file_or_provider_cube_with_tft_bias() {
    let source = include_str!("../../../shaders/vfx.wesl");
    assert!(source.contains("var vfx_reflection_cube: texture_cube<f32>"));
    assert!(source.contains("var vfx_reflection_sampler: sampler"));
    assert!(source.contains("var vfx_file_reflection_cube: texture_cube<f32>"));
    assert!(source.contains("textureSampleBias(\n                vfx_file_reflection_cube"));
    assert!(source.contains("vfx_params.auxiliary_lod_bias.w"));
}

#[test]
fn client_texture_filter_modes_map_to_sampler_and_lod_bias() {
    let expected = [
        (wgpu::FilterMode::Nearest, wgpu::FilterMode::Nearest, 1, 0.0),
        (wgpu::FilterMode::Linear, wgpu::FilterMode::Linear, 1, -0.5),
        (wgpu::FilterMode::Linear, wgpu::FilterMode::Linear, 4, -1.0),
        (wgpu::FilterMode::Linear, wgpu::FilterMode::Linear, 8, -1.5),
        (wgpu::FilterMode::Linear, wgpu::FilterMode::Linear, 16, -2.0),
    ];
    for (filter, (mag, min, anisotropy, bias)) in expected.into_iter().enumerate() {
        let descriptor = vfx_sampler_descriptor([0, 1], filter as i32);
        assert_eq!(descriptor.mag_filter, mag);
        assert_eq!(descriptor.min_filter, min);
        assert_eq!(descriptor.mipmap_filter, wgpu::MipmapFilterMode::Linear);
        assert_eq!(descriptor.anisotropy_clamp, anisotropy);
        assert_eq!(vfx_texture_lod_bias(filter as i32), bias);
        assert_eq!(descriptor.address_mode_u, wgpu::AddressMode::Repeat);
        assert_eq!(descriptor.address_mode_v, wgpu::AddressMode::ClampToEdge);
    }
}

#[test]
fn source_authored_vfx_mips_preserve_levels_and_reject_invalid_layouts() {
    let mut texture = VfxTextureInput {
        rgba: vec![0; 4 * 4 * 4],
        width: 4,
        height: 4,
        authored_mips: Some(vec![
            VfxTextureMipInput {
                rgba: vec![10; 4 * 4 * 4],
                width: 4,
                height: 4,
            },
            VfxTextureMipInput {
                rgba: vec![20; 2 * 2 * 4],
                width: 2,
                height: 2,
            },
            VfxTextureMipInput {
                rgba: vec![30; 4],
                width: 1,
                height: 1,
            },
        ]),
        rgba16f_mips: None,
        cube_mips: None,
        cube_format: crate::assets::VfxTextureCubeFormat::Rgba8Unorm,
    };
    let levels = vfx_authored_mip_levels(&texture).expect("valid authored levels");
    assert_eq!(
        levels.iter().map(|level| level.width).collect::<Vec<_>>(),
        [4, 2, 1]
    );
    assert_eq!(levels[0].rgba, [10; 64]);
    assert_eq!(levels[1].rgba, [20; 16]);
    assert_eq!(levels[2].rgba, [30; 4]);

    texture.authored_mips.as_mut().unwrap()[1].width = 3;
    assert!(vfx_authored_mip_levels(&texture).is_none());
    texture.authored_mips.as_mut().unwrap()[1].width = 2;
    texture
        .authored_mips
        .as_mut()
        .unwrap()
        .push(VfxTextureMipInput {
            rgba: vec![40; 4],
            width: 1,
            height: 1,
        });
    assert!(vfx_authored_mip_levels(&texture).is_none());
}

#[test]
fn authored_cube_requires_six_complete_square_faces_per_mip() {
    let mut texture = VfxTextureInput {
        rgba: vec![0; 64],
        width: 4,
        height: 4,
        authored_mips: None,
        rgba16f_mips: None,
        cube_mips: Some(vec![
            VfxTextureCubeMipInput {
                width: 4,
                height: 4,
                faces: std::array::from_fn(|_| vec![10; 64]),
            },
            VfxTextureCubeMipInput {
                width: 2,
                height: 2,
                faces: std::array::from_fn(|_| vec![20; 16]),
            },
        ]),
        cube_format: crate::assets::VfxTextureCubeFormat::Rgba8Unorm,
    };
    assert_eq!(vfx_authored_cube_mips(&texture).unwrap().len(), 2);
    texture.cube_mips.as_mut().unwrap()[1].faces[5].pop();
    assert!(vfx_authored_cube_mips(&texture).is_none());
    texture.cube_mips.as_mut().unwrap()[1].faces[5].push(20);
    texture.cube_mips.as_mut().unwrap()[1].width = 3;
    assert!(vfx_authored_cube_mips(&texture).is_none());
    texture.cube_mips.as_mut().unwrap()[1].width = 2;
    texture.height = 2;
    assert!(vfx_authored_cube_mips(&texture).is_none());

    texture.height = 4;
    texture.cube_format = crate::assets::VfxTextureCubeFormat::Rgba16Float;
    assert!(vfx_authored_cube_mips(&texture).is_none());
    for level in texture.cube_mips.as_mut().unwrap() {
        for face in &mut level.faces {
            face.resize((level.width * level.height * 8) as usize, 0);
        }
    }
    assert_eq!(vfx_authored_cube_mips(&texture).unwrap().len(), 2);
}

#[test]
fn authored_hdr_2d_requires_complete_half_float_mips() {
    let mut texture = fallback_vfx_texture_rgba();
    texture.width = 4;
    texture.height = 2;
    texture.rgba16f_mips = Some(vec![
        VfxTextureMipRgba16fInput {
            rgba16f: vec![0; 4 * 2 * 8],
            width: 4,
            height: 2,
        },
        VfxTextureMipRgba16fInput {
            rgba16f: vec![0; 2 * 8],
            width: 2,
            height: 1,
        },
    ]);
    assert_eq!(vfx_authored_rgba16f_mips(&texture).unwrap().len(), 2);
    texture.rgba16f_mips.as_mut().unwrap()[1].rgba16f.pop();
    assert!(vfx_authored_rgba16f_mips(&texture).is_none());
    texture.rgba16f_mips.as_mut().unwrap()[1].rgba16f.push(0);
    texture.rgba16f_mips.as_mut().unwrap()[1].width = 3;
    assert!(vfx_authored_rgba16f_mips(&texture).is_none());
}

#[test]
fn decoded_hdr_cube_retains_format_through_render_input() {
    let face_zero = [0x4000_u16, 0, 0, 0x3c00]
        .into_iter()
        .flat_map(u16::to_le_bytes)
        .collect::<Vec<_>>();
    let source = crate::assets::VfxTextureRgba {
        width: 1,
        height: 1,
        rgba: vec![255, 0, 0, 255],
        rgba16f_mips: vec![crate::assets::VfxTextureMipRgba16f {
            width: 1,
            height: 1,
            rgba16f: face_zero.clone(),
        }],
        is_cube: true,
        cube_format: crate::assets::VfxTextureCubeFormat::Rgba16Float,
        cube_mips: vec![crate::assets::VfxTextureCubeMipRgba {
            width: 1,
            height: 1,
            faces: std::array::from_fn(|_| face_zero.clone()),
        }],
        ..Default::default()
    };
    let input = VfxTextureInput::from(&source);
    assert_eq!(
        input.cube_format,
        crate::assets::VfxTextureCubeFormat::Rgba16Float
    );
    assert_eq!(vfx_authored_cube_mips(&input).unwrap()[0].faces[0].len(), 8);
    assert_eq!(
        vfx_authored_rgba16f_mips(&input).unwrap()[0].rgba16f,
        face_zero
    );
}

#[test]
fn decoded_hdr_2d_retains_half_float_mips_through_render_input() {
    let source = crate::assets::VfxTextureRgba {
        width: 1,
        height: 1,
        rgba: vec![255, 0, 0, 255],
        rgba16f_mips: vec![crate::assets::VfxTextureMipRgba16f {
            width: 1,
            height: 1,
            rgba16f: [0x4000_u16, 0, 0, 0x3c00]
                .into_iter()
                .flat_map(u16::to_le_bytes)
                .collect(),
        }],
        ..Default::default()
    };
    let input = VfxTextureInput::from(&source);
    assert!(input.cube_mips.is_none());
    assert_eq!(
        vfx_authored_rgba16f_mips(&input).unwrap()[0].rgba16f[0..2],
        0x4000_u16.to_le_bytes()
    );
}

#[test]
fn vfx_group_params_keeps_shader_uniform_layout() {
    assert_eq!(std::mem::size_of::<VfxGroupParams>(), 112);
    assert_eq!(std::mem::align_of::<VfxGroupParams>(), 4);
}

#[test]
fn polyline_shader_applies_per_point_end_distortion() {
    let source = include_str!("../../../shaders/vfx.wesl");
    let polyline = &source[source.find("fn vs_polyline").unwrap()..];
    assert!(polyline.contains("output.distortion_power *= vertex.previous.w;"));
}

#[test]
fn line_gpu_instance_keeps_axes_endpoint_colors_and_line_topology() {
    let mut quad = laser_quad(2);
    quad.particle_type = Some(crate::assets::avfx::ParticleType::Line);
    quad.laser = None;
    quad.line = Some(VfxLine {
        scale: [-2.0, 0.5, 3.0],
        length: -3.0,
        endpoint_offset: None,
        color_begin: [1.0, 2.0, 3.0, 4.0],
        color_end: [5.0, 6.0, 7.0, 8.0],
    });
    let gpu = GpuVfxQuad::from(&quad);
    assert_eq!(gpu.axis_x[..3], [-4.0, 0.0, 0.0]);
    assert_eq!(gpu.axis_y[..3], [0.0, 1.5, 0.0]);
    assert_eq!(gpu.disc_axis_z[..3], [0.0, 0.0, -12.0]);
    assert_eq!(gpu.disc_dimensions, [-3.0, 0.0, 0.0, 0.0]);
    assert_eq!(
        gpu.disc_color_inner,
        crate::assets::avfx::apricot_vertex_color([1.0, 2.0, 3.0, 4.0]),
    );
    assert_eq!(
        gpu.disc_color_outer,
        crate::assets::avfx::apricot_vertex_color([5.0, 6.0, 7.0, 8.0]),
    );
    assert_eq!(gpu.pivot_offset[3], 7.0);
    assert_eq!(vfx_quad_vertex_count(&quad), 2);
    assert_eq!(vfx_quad_double_group(&quad), None);
    let key = VfxGroupKey::of_quad(&quad);
    assert_eq!(key.textures, [-1; 4]);
    assert_eq!(key.texture_d, -1);
    assert!(!key.texture1_enabled);
    assert_eq!(key.texture1_channels, [false; 2]);
}

#[test]
fn polygon_gpu_instance_keeps_three_scaled_axes_and_fan_count() {
    let mut quad = laser_quad(1);
    quad.particle_type = Some(crate::assets::avfx::ParticleType::Polygon);
    quad.laser = None;
    quad.polygon = Some(VfxPolygon {
        count: 7,
        scale_z: 5.0,
    });
    let gpu = GpuVfxQuad::from(&quad);
    assert_eq!(gpu.axis_x[..3], [1.0, 0.0, 0.0]);
    assert_eq!(gpu.axis_y[..3], [0.0, 1.5, 0.0]);
    assert_eq!(gpu.disc_axis_z, [0.0, 0.0, -10.0, 7.0]);
    assert_eq!(gpu.pivot_offset[3], 8.0);
    assert_eq!(vfx_quad_vertex_count(&quad), 21);
    assert_eq!(vfx_quad_double_group(&quad), None);
}

#[test]
fn line_gpu_instance_accepts_world_space_endpoint_offset() {
    let mut quad = laser_quad(2);
    quad.particle_type = Some(crate::assets::avfx::ParticleType::Line);
    quad.laser = None;
    quad.line = Some(VfxLine {
        scale: [-2.0, 0.5, 3.0],
        length: 99.0,
        endpoint_offset: Some([1.25, -2.5, 3.75]),
        color_begin: [1.0; 4],
        color_end: [0.5; 4],
    });

    let gpu = GpuVfxQuad::from(&quad);
    assert_eq!(gpu.position_facing[3], 0.0);
    assert_eq!(gpu.axis_x[..3], [1.25, -2.5, 3.75]);
    assert_eq!(gpu.axis_y[..3], [0.0; 3]);
    assert_eq!(gpu.disc_axis_z[..3], [0.0; 3]);
    assert_eq!(gpu.disc_dimensions, [1.0, 0.0, 0.0, 0.0]);
}

#[test]
fn depth_offset_uses_reserved_gpu_lanes_and_rejects_unknown_types() {
    let mut quad = laser_quad(0);
    quad.laser = None;
    quad.particle_type = Some(crate::assets::avfx::ParticleType::Quad);
    quad.depth_offset = 0.125;
    let gpu = GpuVfxQuad::from(&quad);
    assert_eq!(gpu.disc_color_outer[2..], [0.125, 0.0]);

    quad.depth_offset_type = 1;
    let gpu = GpuVfxQuad::from(&quad);
    assert_eq!(gpu.disc_color_outer[2..], [0.125, 1.0]);

    quad.depth_offset_type = 2;
    assert_eq!(GpuVfxQuad::from(&quad).disc_color_outer[2..], [0.0, 0.0]);
    quad.depth_offset_type = 0;
    quad.particle_type = Some(crate::assets::avfx::ParticleType::Windmill);
    assert_eq!(GpuVfxQuad::from(&quad).disc_color_outer[2..], [0.125, 0.0]);
}

#[test]
fn clip_fade_matches_near_far_and_effect_own_ramps() {
    let camera = Some([0.0, 0.0, 0.0]);
    let mut style = VfxParticleStyle {
        clip_near: Some([1.0, 10.0]),
        ..Default::default()
    };
    assert_eq!(vfx_clip_fade(&style, [1.0, 0.0, 0.0], [0.; 3], camera), 0.0);
    assert!((vfx_clip_fade(&style, [5.5, 0.0, 0.0], [0.; 3], camera) - (1.0 - 0.5_f32.powf(1.5))).abs() < 1.0e-6);
    assert_eq!(vfx_clip_fade(&style, [10.0, 0.0, 0.0], [0.; 3], camera), 1.0);

    style.clip_near = None;
    style.clip_far = Some([3.0, 6.0]);
    assert_eq!(vfx_clip_fade(&style, [3.0, 0.0, 0.0], [0.; 3], camera), 1.0);
    assert!((vfx_clip_fade(&style, [4.5, 0.0, 0.0], [0.; 3], camera) - 0.5_f32.powf(1.5)).abs() < 1.0e-6);
    assert_eq!(vfx_clip_fade(&style, [6.0, 0.0, 0.0], [0.; 3], camera), 0.0);

    style.clip_far = None;
    style.clip_from_caster = true;
    style.clip_far = Some([3.0, 6.0]);
    assert_eq!(vfx_clip_fade(&style, [4.5, 0.0, 0.0], [0.; 3], None), 0.5_f32.powf(1.5));

    let own = VfxParticleStyle {
        own_clip: Some([0.0, 1.0, 50.0, 60.0]),
        ..Default::default()
    };
    assert!((vfx_clip_fade(&own, [0.5, 0.0, 0.0], [0.; 3], camera) - 0.5).abs() < 1.0e-6);
    assert_eq!(vfx_clip_fade(&own, [0.0, 0.0, 0.0], [0.; 3], camera), 0.0);
}

#[test]
fn ordinary_vertex_colors_match_the_native_short_writer_before_clip_fade() {
    use crate::assets::avfx::ParticleType;

    let mut quad = laser_quad(0);
    quad.laser = None;
    for kind in [ParticleType::Quad, ParticleType::Laser, ParticleType::Polygon,
                 ParticleType::Windmill, ParticleType::Powder] {
        quad.particle_type = Some(kind);
        for (alpha, short) in [
            (f32::from_bits(0xffc00000), 10000), (-0.084, 0), (-0.004, 0),
            (0.000999, 0), (0.001, 1), (0.99975, 999), (11.0, 10000),
        ] {
            quad.color = [0.31862748, 0.7401961, 1.25, alpha];
            let gpu = GpuVfxQuad::from_with_clip(&quad, 0.5);
            let expected = [318, 740, 1250, short].map(|v| v as f32 * 0.001 * 0.5);
            assert_eq!(gpu.color, expected);
            assert_eq!(quad.color[3].to_bits(), alpha.to_bits());
        }
    }
}

#[test]
fn clip_fade_scales_quad_line_and_mesh_colors() {
    let mut quad = laser_quad(0);
    quad.particle_type = Some(crate::assets::avfx::ParticleType::Quad);
    quad.laser = None;
    quad.color = [1.0, 0.8, 0.6, 1.0];
    let faded = GpuVfxQuad::from_with_clip(&quad, 0.25);
    assert_eq!(faded.color, [0.25, 0.2, 0.15, 0.25]);

    let mut line = laser_quad(0);
    line.particle_type = Some(crate::assets::avfx::ParticleType::Line);
    line.laser = None;
    line.particle_type = None;
    line.disc = None;
    line.polygon = None;
    line.color = [1.0, 1.0, 1.0, 1.0];
    let mut l = line;
    l.line = Some(crate::assets::VfxLine {
        scale: [1.0; 3],
        length: 1.0,
        endpoint_offset: None,
        color_begin: [1.0, 0.5, 0.25, 1.0],
        color_end: [0.5, 0.25, 0.125, 0.5],
    });
    let faded = GpuVfxQuad::from_with_clip(&l, 0.5);
    assert_eq!(faded.disc_color_inner, [0.5, 0.25, 0.125, 0.5]);
    assert_eq!(faded.disc_color_outer, [0.25, 0.125, 0.0625, 0.25]);
}

#[test]
fn decal_soft_fade_metadata_uses_fourth_lane() {
    let mut quad = laser_quad(0);
    quad.laser = None;
    quad.particle_type = Some(crate::assets::avfx::ParticleType::Decal);
    quad.decal = Some(crate::assets::VfxDecal {
        ring: false,
        scaling_scale: 1.0,
        depth_type: 0,
        ring_width: 0.0,
        ring_fan: 0.0,
        scale_z: 1.0,
    });
    quad.soft_particle = true;
    quad.soft_particle_fade_range = 0.25;
    let gpu = GpuVfxDecalInstance::from_quad_with_clip(&quad, 1.0).unwrap();
    assert_eq!(gpu.metadata[3], 0.25_f32.to_bits() as i32);
    quad.soft_particle = false;
    let gpu = GpuVfxDecalInstance::from_quad_with_clip(&quad, 1.0).unwrap();
    assert_eq!(gpu.metadata[3], 0);
}

/// Reproduce the client's confirmed soft-particle alpha stage.
///
/// The `apricot_powder` `ps24` shader reconstructs the scene position from
/// screen UV + sampled depth with the inverse view-projection matrix, compares
/// it with the particle position, and applies `min(distance / SPFR, 1)^2` to
/// alpha. Keeping this as a pure function makes the formula testable before a
/// separate sampleable depth pass is connected to the ordinary VFX pass.
fn soft_particle_alpha(
    screen_uv: [f32; 2],
    scene_depth: f32,
    particle_clip_position: [f32; 4],
    inverse_view_projection: [[f32; 4]; 4],
    fade_range: f32,
    base_alpha: f32,
) -> f32 {
    let inverse = Mat4::from_cols_array_2d(&inverse_view_projection);
    let scene_ndc = Vec4::new(
        screen_uv[0] * 2.0 - 1.0,
        screen_uv[1] * -2.0 + 1.0,
        scene_depth,
        1.0,
    );
    let scene_clip = inverse * scene_ndc;
    let scene_world = scene_clip.truncate() / scene_clip.w;
    let particle_clip = Vec4::from_array(particle_clip_position);
    let particle_world = particle_clip.truncate() / particle_clip.w;
    let normalized_distance = scene_world.distance(particle_world) / fade_range;
    let fade = normalized_distance.min(1.0).powi(2);
    (base_alpha * fade).clamp(0.0, 1.0)
}

/// Mirror of `shaders/vfx.wesl::apply_depth_offset` for projective equivalence tests.
fn apply_forward_depth_offset(
    view_proj: Mat4,
    camera_position: glam::Vec3,
    clip: Vec4,
    forward_depth_offset: f32,
    offset_type: i32,
) -> Vec4 {
    const FFXIV_CAMERA_NEAR: f32 = 0.1;
    let mut adjusted = clip;
    if clip.w > 0.0 {
        let eye_clip = view_proj * camera_position.extend(1.0);
        let proj_b = -eye_clip.z;
        let depth_scale = if eye_clip.w.abs() < 0.5 && proj_b > 0.0 {
            proj_b / FFXIV_CAMERA_NEAR
        } else {
            1.0
        };
        let raw_delta = if offset_type > 0 {
            forward_depth_offset * clip.w
        } else {
            forward_depth_offset / clip.w
        };
        adjusted.z = (clip.z + raw_delta * depth_scale).clamp(0.0, clip.w);
    }
    adjusted
}

#[test]
fn forward_depth_offset_matches_retail_reverse_z_world_depth() {
    let eye = glam::Vec3::new(1.5, 2.0, 3.0);
    let target = glam::Vec3::new(0.0, 0.9, 0.0);
    let view = Mat4::look_at_rh(eye, target, glam::Vec3::Y);
    let forward_dir = (target - eye).normalize();

    // Retail FFXIV uses Reverse-Z infinite projection with near = 0.1:
    // z_ndc_rev = 0.1 / d, clip.z_rev = 0.1, clip.w = d.
    let ffxiv_near = 0.1_f32;

    for near in [0.01_f32, 0.05, 0.1] {
        let far = 200.0_f32;
        let proj = Mat4::perspective_rh(45.0_f32.to_radians(), 1.0, near, far);
        let vp = proj * view;
        let inv_vp = vp.inverse();

        // Also verify planar-reflection mirror camera (`mirror * mirror = I`).
        let mirror = Mat4::from_scale(glam::Vec3::new(1.0, -1.0, 1.0));
        let mirror_vp = proj * view * mirror;
        let mirror_eye = (mirror * eye.extend(1.0)).truncate();

        for (case_vp, case_eye, transform) in [
            (vp, eye, Mat4::IDENTITY),
            (mirror_vp, mirror_eye, mirror),
        ] {
            let case_inv_vp = case_vp.inverse();
            for offset_type in [0_i32, 1] {
                for authored_dpof in [-0.05_f32, 0.0, 0.0004, 0.02, 0.04, 0.15] {
                    for dist in [1.0_f32, 2.88, 8.0] {
                        let world = (transform * (eye + forward_dir * dist).extend(1.0)).truncate();
                        let clip = case_vp * world.extend(1.0);
                        // prepare_forward_depth negates authored DpOf for Forward-Z.
                        let adjusted = apply_forward_depth_offset(
                            case_vp,
                            case_eye,
                            clip,
                            -authored_dpof,
                            offset_type,
                        );
                        let ndc = adjusted.truncate() / adjusted.w;
                        let reconstructed = case_inv_vp * ndc.extend(1.0);
                        let forward_shifted_dist =
                            (reconstructed.truncate() / reconstructed.w).distance(case_eye);

                        // Retail Reverse-Z calculation:
                        let rev_delta = if offset_type > 0 {
                            authored_dpof * dist
                        } else {
                            authored_dpof / dist
                        };
                        let rev_clip_z = (ffxiv_near + rev_delta).clamp(0.0, dist);
                        let rev_ndc_z = rev_clip_z / dist;
                        let retail_shifted_dist = if rev_ndc_z > 0.0 {
                            ffxiv_near / rev_ndc_z
                        } else {
                            far
                        };

                        // Unclamped cases must match retail FFXIV shifted distance closely.
                        if rev_clip_z > 0.0 && rev_clip_z < dist && adjusted.z > 0.0 && adjusted.z < clip.w {
                            assert!(
                                (forward_shifted_dist - retail_shifted_dist).abs() < 2.0e-3,
                                "near={near} DOTy={offset_type} DpOf={authored_dpof} d={dist}: forward={forward_shifted_dist} retail={retail_shifted_dist}"
                            );
                        }
                    }
                }
            }
        }
        let _ = inv_vp;
    }
}

#[test]
fn forward_depth_offset_occludes_omajinai_hands_behind_back_and_clamps_safely() {
    let eye = glam::Vec3::new(0.0, 0.9, -2.5);
    let view = Mat4::look_at_rh(eye, glam::Vec3::new(0.0, 0.9, 0.0), glam::Vec3::Y);
    let proj = Mat4::perspective_rh(45.0_f32.to_radians(), 1.0, 0.01, 20.0);
    let vp = proj * view;

    // Back surface at d = 2.40m, hands VFX at d = 2.88m with em_omajinai0f.avfx DpOf = 0.0388.
    let back_clip = vp * glam::Vec4::new(0.0, 0.9, -0.10, 1.0);
    let hands_clip = vp * glam::Vec4::new(0.0, 0.9, 0.38, 1.0);
    let adjusted_hands = apply_forward_depth_offset(vp, eye, hands_clip, -0.0388, 0);
    let back_ndc_z = back_clip.z / back_clip.w;
    let hands_ndc_z = adjusted_hands.z / adjusted_hands.w;
    assert!(
        hands_ndc_z > back_ndc_z,
        "hands VFX ({hands_ndc_z}) must stay behind back torso ({back_ndc_z}) in Forward-Z"
    );

    // Extreme positive DpOf (e.g. em_om_shoot0f.avfx DpOf = 1.0) at close range clamps to near=0.0, never < 0.
    let close_clip = vp * glam::Vec4::new(0.0, 0.9, -2.2, 1.0);
    let clamped = apply_forward_depth_offset(vp, eye, close_clip, -1.0, 0);
    assert!(clamped.z >= 0.0 && clamped.z <= clamped.w);

    // Orthographic matrix has eye_clip.w == 1.0, so it falls back to depth_scale = 1.0.
    let ortho = Mat4::orthographic_rh(-1.0, 1.0, -1.0, 1.0, 0.01, 20.0) * view;
    let ortho_clip = ortho * glam::Vec4::new(0.0, 0.9, 0.0, 1.0);
    let ortho_adj = apply_forward_depth_offset(ortho, eye, ortho_clip, -0.05, 0);
    assert!((ortho_adj.z - (ortho_clip.z - 0.05 / ortho_clip.w)).abs() < 1.0e-6);
}
