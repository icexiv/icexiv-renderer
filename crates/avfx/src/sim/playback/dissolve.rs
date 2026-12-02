use super::*;

/// One character's most recently accepted Dissolve registration.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VfxDissolveInstance {
    pub particle_index: usize,
    pub instance_id: u64,
    pub target_selector: i32,
    pub registered_target_slots: u8,
    pub creation_order: u64,
    pub parameters: [[f32; 4]; 23],
    pub texture_indices: [i32; 2],
}

impl VfxPlayback {
    pub fn observed_dissolve_instances(&self) -> impl Iterator<Item = &VfxDissolveInstance> {
        self.state.iter().flat_map(|state| state.dissolve_observed.values().map(|(_, packet)| packet))
    }
}

pub(super) fn observe(state: &mut StagedPlayback, runtime: &VfxRuntime) {
    let mut observed = std::mem::take(&mut state.dissolve_observed);
    state.visit_particles(runtime, |ctx, item, definition, particle| {
        let AvfxParticleData::Dissolve(data) = &definition.data else { return };
        let Some(revision) = particle.model_skin_numeric_revision.filter(|v| *v > 0) else { return };
        let selector = particle.model_skin_selector.unwrap_or(-1);
        let key = (particle.definition, selector);
        let previous = observed.get(&key);
        if previous.is_some_and(|(last, p)| p.instance_id < particle.id || (p.instance_id == particle.id && *last == revision)) {
            return;
        }

        let ages = CurveAges { local: particle.age, total: particle.total_age };
        let scalar = |curve: &AvfxCurve, default| curve.value_at(ages.local, ages.total, default);
        let mut registers = [[0.; 4]; 23];
        let brightness = scalar(&data.color.brightness, 1.);
        let rgb_scale = [&data.color.scale_r, &data.color.scale_g, &data.color.scale_b]
            .map(|curve| scalar(curve, 1.) * brightness);
        for (row, curve) in [&data.color.start, &data.color.middle, &data.color.end].into_iter().enumerate() {
            registers[row] = color_curve_seeded_at(curve, ages, ctx.seed);
            for (channel, scale) in registers[row].iter_mut().zip(rgb_scale) {
                *channel *= scale;
            }
        }
        let width = scalar(&data.end_color_width, 0.);
        registers[3] = [
            scalar(&data.erosion_rate, 0.), width,
            scalar(&data.start_color_width, 0.), scalar(&data.mid_color_width, 0.)
        ];
        registers[4] = [1., scalar(&data.intensity, 0.), 0., 0.];
        let tc1 = definition.texture_color1.as_ref().filter(|texture| texture.enabled);
        let td = definition.texture_distortion.as_ref().filter(|texture| texture.enabled);
        let texture_indices = [
            tc1.map_or(-1, |t| super::super::tc1_texture_index(t, ages, ctx.seed)),
            td.map_or(-1, |t| t.texture_index),
        ];
        if let Some(td) = td.filter(|_| texture_indices[1] >= 0) {
            registers[4][3] = scalar(&td.power, 0.);
        }
        let transform = particle_draw_transform_at(ctx, item, definition, ctx.curve_ages());
        let basis = basis_mul(transform.parent_basis, rotation_scale_basis(transform.orientation, transform.scale));
        let mut shape = previous.filter(|(_, p)| p.instance_id == particle.id)
            .map_or(data.bst as u32 & 3, |(_, p)| p.parameters[5][0].to_bits());
        let mut scale = basis.map(|v| v.iter().map(|x| x*x).sum::<f32>().sqrt());
        if shape != 0 {
            let minimum = (width * 0.5).max(0.02);
            if scale.iter().any(|v| v.abs() < minimum) {
                shape = 0;
                registers[3][0] = 0.;
            }
            scale = scale.map(|v| v.max(minimum));
        }
        registers[5] = [f32::from_bits(shape), f32::from_bits(td.is_some() as u32), 0., f32::from_bits(data.reverse as u32)];
        registers[6] = [scale[0], scale[1], scale[2], 1.];
        let inverse = super::super::motion::inverse_basis(basis);
        let translation = basis_transform(inverse, transform.position.map(|v| -v));
        for (dst, basis) in registers[9..12].iter_mut().zip(inverse) {
            dst[..3].copy_from_slice(&basis);
        }
        registers[12] = [translation[0], translation[1], translation[2], 1.];
        // The client converts the view-space fragment position back to world.
        // Our surface fragment input already holds world coordinates.
        for i in 0..4 { registers[13+i][i] = 1.; }
        for i in 0..2 {
            let row = 17 + i * 2;
            registers[row][0] = 1.;
            registers[row+1][1] = 1.;
            if let Some(set) = definition.uv_sets.get(i) {
                let uv = model_skin_uv_rows(runtime, &particle, i as i32, ages, ctx.seed);
                registers[row..row+2].copy_from_slice(&uv);
                if i == 0 {
                    let uv_seed = SplitMix64::seeded(ctx.seed, 0, 0x5556, 0).next_u64();
                    registers[4][0] = particle.client_model_skin_uv.as_ref()
                        .and_then(|c| c.first().copied().flatten()).map_or_else(
                            || super::super::eval2_seeded_at(&set.scale, ages, 1., uv_seed ^ 0x5C1E)[0],
                            |c| c.scale[0]);
                }
            }
        }
        registers[22] = [width / scale[0], width / scale[1], width / scale[2], 0.];
        observed.insert(key, (revision, VfxDissolveInstance {
            particle_index: particle.definition, instance_id: particle.id,
            target_selector: selector,
            registered_target_slots: particle.model_skin_numeric_targets.unwrap_or(0),
            creation_order: particle.model_skin_creation_serial.unwrap_or(particle.id),
            parameters: registers, texture_indices,
        }));
    });
    state.dissolve_observed = observed;
}
