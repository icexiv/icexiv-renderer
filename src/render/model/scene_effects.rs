use super::{CameraUniform, GpuLight, PostUniform};
use crate::assets::{VfxSceneEffect, VfxSceneEffectKind as Effect, VfxScreenMask};
use glam::{EulerRot, Mat4, Quat, Vec3};

fn distance_gain(effect: &VfxSceneEffect, eye: Vec3) -> f32 {
    let Some([near, far]) = effect.fade_distances else {
        return 1.;
    };
    let reference = effect.distance_reference.map_or(eye, Vec3::from);
    let distance = reference.distance(effect.origin.into());
    if far > near {
        ((far - distance) / (far - near)).clamp(0., 1.)
    } else if far <= 0. || distance <= near {
        1.
    } else {
        0.
    }
}

pub(super) fn apply_quake<'a>(
    camera: &mut CameraUniform,
    effects: impl Iterator<Item = &'a VfxSceneEffect>,
) {
    let eye = Vec3::from_slice(&camera.camera_position);
    let mut delta = Mat4::IDENTITY;
    for e in effects {
        if let Effect::CameraQuake {
            translation,
            rotation_radians,
            attenuation,
        } = e.kind
        {
            let weight = distance_gain(e, eye) * attenuation;
            let t = Vec3::from(translation) * weight;
            let r = Vec3::from(rotation_radians) * weight;
            if t.is_finite() && r.is_finite() {
                delta *= Mat4::from_rotation_translation(
                    Quat::from_euler(EulerRot::XYZ, r.x, r.y, r.z),
                    t,
                );
            }
        }
    }
    if delta == Mat4::IDENTITY {
        return;
    }
    let world = Mat4::from_cols(
        camera.view_right.into(),
        camera.view_up.into(),
        camera.view_dir.into(),
        eye.extend(1.),
    );
    let shaken = world * delta;
    let view_proj = Mat4::from_cols_array_2d(&camera.view_proj) * world * shaken.inverse();
    if !view_proj.is_finite() {
        return;
    }
    camera.view_proj = view_proj.to_cols_array_2d();
    camera.inverse_view_proj = view_proj.inverse().to_cols_array_2d();
    camera.camera_position = shaken.w_axis.to_array();
    camera.view_right = shaken.x_axis.to_array();
    camera.view_up = shaken.y_axis.to_array();
    camera.view_dir = shaken.z_axis.to_array();
}

fn donut_mask(mask: VfxScreenMask) -> [f32; 3] {
    let inner = mask.inner_radius.max(0.);
    let outer = if mask.outer_radius > inner {
        mask.outer_radius
    } else {
        inner + 0.01
    };
    [inner * 0.5, outer * 0.5, 0.5 / mask.gradation.max(0.001)]
}

fn screen_filter(effect: &VfxSceneEffect, camera: &CameraUniform) -> Option<PostUniform> {
    let [near, far] = effect.fade_distances.unwrap_or([50., 75.]);
    let far = far.max(near + 0.01);
    let eye = Vec3::from_slice(&camera.camera_position);
    let distance = effect
        .distance_reference
        .map_or(eye, Vec3::from)
        .distance(effect.origin.into());
    if distance > far {
        return None;
    }
    let gain = if distance < near {
        1.
    } else {
        1. - (distance - near) / (far - near)
    };
    let aspect = camera.viewport[0] / camera.viewport[1];
    let clip = Mat4::from_cols_array_2d(&camera.view_proj) * Vec3::from(effect.origin).extend(1.);
    if clip.w <= 0. || !clip.is_finite() {
        return None;
    }
    let ndc = clip.truncate() / clip.w;
    // All three blur callbacks attenuate Len toward either screen edge.
    let blur_gain = gain * (1. - (ndc.x.abs() * 0.5).min(1.)) * (1. - (ndc.y.abs() * 0.5).min(1.));
    let (kind, strength, region, filter) = match effect.kind {
        Effect::CameraQuake { .. } => return None,
        Effect::GaussianBlur {
            length,
            strength,
            mask,
        } => (
            1.,
            strength,
            donut_mask(mask),
            [length * blur_gain, 0., 0., 0.],
        ),
        Effect::RadialBlur {
            length,
            strength,
            mask,
        } => (
            2.,
            strength,
            donut_mask(mask),
            [length * blur_gain, 0., 0., 0.],
        ),
        Effect::DirectionalBlur {
            length,
            strength,
            angle_radians,
            angle_strength,
            one_side,
        } => {
            let (sin, cos) = angle_radians.sin_cos();
            (
                3.,
                strength,
                [angle_strength, 1., 0.],
                [
                    length * blur_gain,
                    cos,
                    -sin,
                    if one_side { 1. } else { 0. },
                ],
            )
        }
        Effect::ChromaticAberration {
            refraction,
            separation,
            effect_strength,
            strength,
            mask,
        } => {
            // The renderer's full-resolution target uses a dynamic viewport scale of one.
            let mask = donut_mask(mask);
            let span = 2. * (mask[1] - mask[0]);
            let shift = refraction * 0.05 * span;
            (
                4.,
                strength,
                mask,
                [
                    effect_strength,
                    (0.5 * separation * span).clamp(-1., 1.),
                    shift * aspect,
                    shift,
                ],
            )
        }
        _ => return None,
    };
    let [inner, outer, gradation] = region;
    let mask = [inner, outer, gradation, aspect];
    let params = [kind, strength, 0.5 + ndc.x * 0.5, 0.5 - ndc.y * 0.5];
    params
        .into_iter()
        .chain(mask)
        .chain(filter)
        .all(f32::is_finite)
        .then_some(PostUniform {
            params,
            mask,
            filter,
        })
}

/// Apricot keeps one blur and one chromatic aberration. Each callback replaces
/// its slot on an equal or higher active-list index. The blur runs first.
pub(super) fn screen_filters(
    batches: &[&super::VfxParticles],
    camera: &CameraUniform,
) -> (Vec<PostUniform>, Option<(usize, u32)>) {
    let mut slots = [None, None];
    for (batch_index, batch) in batches.iter().enumerate() {
        for (serial, document, effect) in &batch.scene_effects {
            let Some(index) = document.get() else {
                continue;
            };
            let Some(filter) = screen_filter(effect, camera) else {
                continue;
            };
            let slot = &mut slots[usize::from(filter.params[0] == 4.)];
            if slot
                .as_ref()
                .is_none_or(|(priority, _, _)| index >= *priority)
            {
                *slot = Some((index, (batch_index, *serial), filter));
            }
        }
    }
    let mut selected_parallel_document = None;
    let mut filters = Vec::new();
    for (_, document, mut filter) in slots.into_iter().flatten() {
        if filter.params[0] != 4. && filter.filter[0] * filter.params[1] < 0. {
            continue;
        }
        filter.params[1] = filter.params[1].clamp(0., 1.);
        if filter.params[0] == 3. {
            selected_parallel_document = Some(document);
            if batches.iter().all(|batch| batch.parallel_mask_ranges.is_empty()) {
                // With no writer this frame, only the authored coverage outside the
                // mask contributes. The reusable mask texture can contain an older frame.
                filter.params[1] *= filter.mask[0].clamp(0., 1.);
                if filter.params[1] == 0. {
                    continue;
                }
                filter.mask[0] = 1.;
            }
        }
        filters.push(filter);
    }
    (filters, selected_parallel_document)
}

#[derive(Default)]
pub(super) struct SceneLightCameras {
    // Slot zero is the VFX camera for documents receiving only shared lights.
    slots: Vec<(wgpu::Buffer, wgpu::BindGroup)>,
    local_slots: std::collections::HashMap<(usize, u32), usize>,
    active: bool,
}

pub(super) fn vfx_camera_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    buffer: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("AVFX camera"),
        layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: buffer.as_entire_binding(),
        }],
    })
}

impl SceneLightCameras {
    pub(super) fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
        camera: &mut CameraUniform,
        batches: &[&super::VfxParticles],
    ) -> LocalShadows {
        self.local_slots.clear();
        let lights: Vec<_> = batches
            .iter()
            .enumerate()
            .flat_map(|(batch, vfx)| {
                vfx.scene_effects
                    .iter()
                    .filter(|(_, _, e)| {
                        matches!(
                            e.kind,
                            Effect::PointLight { .. } | Effect::DirectionalLight { .. }
                        )
                    })
                    .map(move |(serial, _, e)| ((batch, *serial), e))
            })
            .collect();
        self.active = !lights.is_empty();
        if !self.active {
            return scene_shadows(camera);
        }
        let base = *camera;
        let shadows = apply_lights(
            camera,
            lights
                .iter()
                .filter(|(_, e)| e.affect_game)
                .map(|(_, e)| *e),
        );
        let mut shared = base;
        apply_lights(
            &mut shared,
            lights
                .iter()
                .filter(|(_, e)| e.affect_other_vfx)
                .map(|(_, e)| *e),
        );
        self.write_slot(0, &shared, device, queue, layout);
        for &(key, effect) in &lights {
            if effect.affect_other_vfx || self.local_slots.contains_key(&key) {
                continue;
            }
            let mut local = base;
            // Own lights take the available slots first. Other active documents
            // contribute only their bAOV lights.
            let selected = lights.iter().filter(|(k, _)| *k == key).chain(
                lights
                    .iter()
                    .filter(|(k, e)| *k != key && e.affect_other_vfx),
            );
            apply_lights(&mut local, selected.map(|(_, e)| *e));
            let slot = self.local_slots.len() + 1;
            self.write_slot(slot, &local, device, queue, layout);
            self.local_slots.insert(key, slot);
        }
        shadows
    }

    fn write_slot(
        &mut self,
        slot: usize,
        camera: &CameraUniform,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
    ) {
        use wgpu::util::DeviceExt;
        if let Some((buffer, _)) = self.slots.get(slot) {
            queue.write_buffer(buffer, 0, bytemuck::bytes_of(camera));
        } else {
            let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("AVFX document lighting"),
                contents: bytemuck::bytes_of(camera),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            });
            let group=vfx_camera_group(device,layout,&buffer);
            self.slots.push((buffer, group));
        }
    }

    pub(super) fn group(
        &self,
        index: usize,
        batch: &super::VfxParticles,
        order: Option<u64>,
    ) -> Option<&wgpu::BindGroup> {
        if !self.active {
            return None;
        }
        let slot = order
            .and_then(|order| {
                let ranges = &batch.document_sort_ranges;
                let i = ranges.partition_point(|r| r.order_end <= order);
                let r = ranges.get(i)?;
                (r.order_start <= order)
                    .then(|| self.local_slots.get(&(index, r.registration_serial)))
                    .flatten()
            })
            .copied()
            .unwrap_or(0);
        Some(&self.slots[slot].1)
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Projection {
    Omni,
    Spot { direction: Vec3, outer: f32 },
}

#[derive(Clone, Copy, Debug)]
pub(super) struct LocalShadow {
    pub light_index: usize,
    pub projection: Projection,
    pub settings: crate::assets::VfxPointShadow,
}

pub(super) type LocalShadows = [Option<LocalShadow>; 4];

fn scene_shadows(camera: &CameraUniform) -> LocalShadows {
    let mut slots = [None; 4];
    for (light_index, l) in camera.local_lights[..camera.local_counts[0] as usize]
        .iter()
        .enumerate()
    {
        let Some(slot) = slots.get_mut(l.shadow_slot as usize) else {
            continue;
        };
        *slot = Some(LocalShadow {
            light_index,
            projection: if l.cone[3] < 0. {
                Projection::Omni
            } else {
                Projection::Spot {
                    direction: Vec3::from_slice(&l.cone),
                    outer: l.cone[3].acos(),
                }
            },
            settings: crate::assets::VfxPointShadow {
                character: true,
                map: true,
                moving: true,
                near: l.radius * 0.001,
                far: l.radius,
            },
        });
    }
    slots
}

pub(super) fn apply_lights<'a>(
    camera: &mut CameraUniform,
    effects: impl Iterator<Item = &'a VfxSceneEffect>,
) -> LocalShadows {
    let mut shadows = scene_shadows(camera);
    let mut directional = 0;
    for e in effects {
        match e.kind {
            Effect::PointLight {
                intensity,
                reach,
                decay,
                shadow,
            } => {
                if !finite_rgb(intensity)
                    || !Vec3::from(e.origin).is_finite()
                    || !reach.is_finite()
                    || reach <= 0.
                    || !decay.is_finite()
                {
                    continue;
                }
                let gpu = GpuLight::point(
                    Vec3::from(e.origin).extend(decay).into(),
                    Vec3::from(intensity).extend(reach).into(),
                );
                let Some(light_index) = camera.push_light(gpu) else {
                    continue;
                };
                if let Some(settings) = shadow
                    && let Some(slot) = shadows.iter().position(Option::is_none)
                {
                    camera.local_lights[light_index].shadow_slot = slot as u32;
                    shadows[slot] = Some(LocalShadow {
                        light_index,
                        projection: Projection::Omni,
                        settings,
                    });
                }
            }
            Effect::DirectionalLight {
                direction,
                ambient,
                intensity,
            } => {
                if directional == camera.directional_color.len() {
                    continue;
                }
                let direction = Vec3::from(direction).try_normalize().unwrap_or(Vec3::Z);
                if !finite_rgb(ambient) && !finite_rgb(intensity) {
                    continue;
                }
                if Vec3::from(ambient).is_finite() && Vec3::from(intensity).is_finite() {
                    let prev_vec_w = camera.directional_vector[directional][3];
                    let prev_col_w = camera.directional_color[directional][3];
                    camera.directional_vector[directional] = direction.extend(prev_vec_w).into();
                    camera.directional_color[directional] =
                        Vec3::from(intensity).extend(prev_col_w).into();
                    camera.directional_ambient[directional] = Vec3::from(ambient).extend(0.).into();
                    directional += 1;
                }
            }
            _ => {}
        }
    }
    shadows
}

fn finite_rgb(rgb: [f32; 3]) -> bool {
    let v = Vec3::from(rgb);
    v.is_finite() && v != Vec3::ZERO
}
