//! Smpl model prefill, slot initialization and the separate Powder lifetime array.
use super::{
    SimpleSlot, normalize_injection_direction, pack_angle, packed_position, truncate_i32, uv_cells,
};
use crate::parser::{AvfxParticleSimple, VfxModelGeometry};
use crate::sim::VfxClientRandomState;

#[derive(Clone, Copy, Debug)]
pub(in crate::sim) struct Constructor {
    source: Option<VfxClientRandomState>,
    binding: Option<VfxClientRandomState>,
    slots: VfxClientRandomState,
    life: Option<VfxClientRandomState>,
}

fn reserve(random: &mut VfxClientRandomState, count: usize) -> VfxClientRandomState {
    let start = *random;
    for _ in 0..count {
        random.next_u16();
    }
    start
}

fn range(random: &mut VfxClientRandomState, min: f32, max: f32) -> f32 {
    (max - min) * f32::from(random.next_u16()) / 65535.0 + min
}

pub(super) fn integer(random: &mut VfxClientRandomState, min: i32, max: i32) -> i32 {
    let word = i32::from(random.next_u16());
    min + word.wrapping_mul(max - min + 1) / 65536
}

impl Constructor {
    pub(in crate::sim) fn capture(
        simple: &AvfxParticleSimple,
        models: &[VfxModelGeometry],
        random: &mut VfxClientRandomState,
    ) -> Self {
        let count = (simple.create_count as i16).max(0) as usize;
        let blocks = count.div_ceil((simple.block_num as i8).max(1) as usize);
        let model_available = |raw| {
            crate::sim::document_model_index(raw, models.len())
                .is_some_and(|i| !models[i].emit_vertex_numbers.is_empty())
        };
        let position = simple.injection_position_type as i8;
        let source = (position == 1 && model_available(simple.injection_model_index))
            .then(|| reserve(random, 3 * blocks));
        let binding = (position != 2 && model_available(simple.injection_vertex_bind_model_index))
            .then(|| reserve(random, 3 * blocks));
        // SIDT=0/1 draws a direction for siblings too. Even equal floating
        // endpoints consume a word. Disabled integer ranges skip their draw.
        let per_slot = 1
            + usize::from(!simple.scale_random_link)
            + usize::from(simple.uv_no_random as i8 != 0)
            + if matches!(simple.injection_direction_type as i8, 0 | 1) {
                2
            } else {
                0
            };
        let per_block = 7
            + usize::from(simple.create_interval_random as i8 != 0)
            + usize::from(simple.uv_reverse)
            + if position == 0 { 3 } else { 0 };
        let slots = reserve(random, per_slot * count + per_block * blocks);
        Self {
            source,
            binding,
            slots,
            life: None,
        }
    }

    pub(in crate::sim) fn capture_powder_life(
        &mut self,
        simple: &AvfxParticleSimple,
        random: &mut VfxClientRandomState,
    ) {
        self.life = Some(reserve(
            random,
            (simple.create_count as i16).max(0) as usize,
        ));
    }

    pub(in crate::sim) fn build(
        mut self,
        simple: &AvfxParticleSimple,
        mut model_normal: impl FnMut(usize) -> Option<[f32; 3]>,
    ) -> Vec<SimpleSlot> {
        let count = (simple.create_count as i16).max(0) as usize;
        let block = (simple.block_num as i8).max(1) as usize;
        let direction_type = simple.injection_direction_type as i8;
        let position_type = simple.injection_position_type as i8;
        let area = simple.create_area;
        let cells = uv_cells(simple);
        let mut slots: Vec<SimpleSlot> = Vec::with_capacity(count);
        for index in 0..count {
            let head = index - index % block;
            let random = &mut self.slots;
            let polar = |y: f32, angle: f32| {
                let radius = y.acos().sin();
                [radius * angle.sin(), y, radius * angle.cos()]
            };
            let radial = if direction_type == 1 {
                let [start, end] = simple.injection_radial_dir.map(f32::cos);
                let y = start - (start - end) * range(random, 0., 1.);
                polar(y, range(random, 0., std::f32::consts::TAU))
            } else {
                [0.; 3]
            };
            // IJMN and VBMN prefill iterate the whole pool independently, Z/Y/X.
            let model_scatter = |stream: &mut VfxClientRandomState| {
                let [z, y, x] = [2, 1, 0].map(|axis| range(stream, -area[axis], area[axis]));
                [x, y, z]
            };
            let (birth_offset, binding_offset) = if index != head {
                (slots[head].birth_offset, slots[head].binding_offset)
            } else {
                let birth = match position_type {
                    0 if direction_type == 1 => {
                        std::array::from_fn(|axis| range(random, 0., area[axis]) * radial[axis])
                    }
                    0 => area.map(|a| range(random, -a, a)),
                    1 => self.source.as_mut().map_or([0.; 3], model_scatter),
                    _ => [0.; 3],
                };
                (birth, self.binding.as_mut().map_or([0.; 3], model_scatter))
            };
            let direction = match direction_type {
                0 => {
                    let y = 1. - range(random, 0., 2.);
                    polar(y, range(random, 0., std::f32::consts::TAU))
                }
                1 => radial,
                2 => [1., 0., 0.],
                3 => [0., 1., 0.],
                4 => [0., 0., 1.],
                _ => model_normal(head).unwrap_or([0.; 3]),
            };
            let uv_max = i32::from(simple.uv_no_random as i8);
            let uv_start = if uv_max != 0 {
                (integer(random, 0, uv_max) as u32 % (cells[0] * cells[1])) & 0x7fff
            } else {
                0
            };
            let scale = |r: &mut VfxClientRandomState, [min, max]: [f32; 2]| {
                truncate_i32(range(r, min, max) * 50.) as i8
            };
            let sx = scale(random, simple.scale_rand_x);
            let sy = if simple.scale_random_link {
                sx
            } else {
                scale(random, simple.scale_rand_y)
            };
            let (velocity, mut rotation_start, rotation_velocity, first_birth, uv_flip) = if index
                == head
            {
                let speed = range(random, simple.velocity_min, simple.velocity_max);
                let rotation = |r: &mut VfxClientRandomState, base: [f32; 3], spread: [f32; 3]| {
                    std::array::from_fn(|i| pack_angle(range(r, -spread[i], spread[i]) + base[i]))
                };
                let start = rotation(random, simple.rotation_start, simple.rotation_base);
                let velocity = packed_position(
                    normalize_injection_direction(direction).map(|v| v * speed),
                    true,
                );
                let spin = rotation(random, simple.rotation_add, simple.rotation_velocity);
                let event = head / block / (simple.create_interval_count as i16).max(1) as usize;
                let jitter = i32::from(simple.create_interval_random as i8);
                let delay = event as i16 as i32 * i32::from(simple.create_interval as i8)
                    + if jitter != 0 {
                        integer(random, 0, jitter)
                    } else {
                        0
                    };
                (
                    velocity,
                    start,
                    spin,
                    (delay as i16).max(0) as f32,
                    simple.uv_reverse && integer(random, 0, 1) != 0,
                )
            } else {
                let first = &slots[head];
                (
                    first.velocity,
                    first.rotation_start,
                    first.rotation_velocity,
                    first.first_birth,
                    first.uv_flip,
                )
            };
            rotation_start[2] = rotation_start[2]
                .wrapping_sub(truncate_i32((index % block) as f32 / block as f32 * -1024.) as i16);
            let amplitude = i32::from(simple.create_life_random as i16);
            let life_offset = self
                .life
                .as_mut()
                .map_or(0, |r| integer(r, -amplitude, amplitude));
            slots.push(SimpleSlot {
                birth_offset,
                binding_offset,
                velocity,
                first_birth,
                life_offset,
                life: super::slot_life(simple, life_offset, uv_start, self.life.is_none()),
                captured_position: None,
                captured_binding: None,
                scale: [sx, sy],
                rotation_start,
                rotation_velocity,
                uv_start,
                uv_flip,
            });
        }
        slots
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::VfxEmitVertex;

    #[derive(serde::Deserialize)]
    struct Case {
        input: (i32, i32, i32, i32, f32, f32, bool),
        seed: [u32; 4],
        end: [u32; 4],
        powder_end: [u32; 4],
        powder_life: Vec<i32>,
        slots: Vec<Expected>,
    }

    #[derive(serde::Deserialize)]
    struct Expected {
        velocity: [f32; 3],
        position: [f32; 3],
        binding: [f32; 3],
        uv: [u32; 2],
        scale: [i8; 2],
        rotation: [i16; 6],
        delay: i16,
    }

    #[test]
    fn original_prefill_and_initialization_preserve_slots_and_final_tls() {
        let cases: Vec<Case> =
            serde_json::from_str(include_str!("../fixtures/simple-slot-construction.json"))
                .unwrap();
        let model = VfxModelGeometry {
            emit_vertex_numbers: vec![2, 0, 1],
            emit_vertices: [
                ([2., 1., 3.], [0., -4., 3.]),
                ([0., 5., 2.], [0., 0., -1.]),
                ([-1., 3., 2.], [3., 4., 0.]),
            ]
            .map(|(position, normal)| VfxEmitVertex {
                position,
                normal,
                ..Default::default()
            })
            .into(),
            draw: None,
        };
        let vertex = |i| crate::sim::powder_emit_vertex(&model, i).unwrap();
        for (case_index, case) in cases.into_iter().enumerate() {
            let (p, d, source, binding, lo, hi, linked) = case.input;
            let simple = AvfxParticleSimple {
                injection_position_type: p,
                injection_direction_type: d,
                injection_model_index: source,
                injection_vertex_bind_model_index: binding,
                injection_radial_dir: [lo, hi],
                scale_random_link: linked,
                create_count: 5,
                create_interval_count: 1,
                block_num: 2,
                create_interval_life: 60,
                create_life_random: 5,
                uv_cell: [3, 2],
                uv_no_random: 4,
                create_interval: 2,
                create_interval_random: 3,
                uv_reverse: true,
                create_area: [3., 4., 5.],
                velocity_min: -0.75,
                velocity_max: 2.5,
                scale_rand_x: [-0.8, 1.1],
                scale_rand_y: [-0.5, 0.9],
                rotation_start: [0.25, -0.5, 0.75],
                rotation_add: [1.5, -1.25, 2.25],
                rotation_base: [0.7, 1.2, 0.4],
                rotation_velocity: [0.3, 0.5, 0.7],
                ..Default::default()
            };
            let mut random = VfxClientRandomState::from_words(case.seed);
            let mut state =
                Constructor::capture(&simple, std::slice::from_ref(&model), &mut random);
            assert_eq!(random.words(), case.end, "case {case_index} TLS");
            state.capture_powder_life(&simple, &mut random);
            assert_eq!(
                random.words(),
                case.powder_end,
                "case {case_index} Powder TLS"
            );
            let slots = state.build(&simple, |i| {
                (source == 0).then(|| vertex(i as u64 / 2).normal)
            });
            for (i, (slot, expected)) in slots.into_iter().zip(case.slots).enumerate() {
                assert_eq!(slot.life_offset, case.powder_life[i]);
                let assert_point = |actual: [f32; 3], expected: [f32; 3], label| {
                    assert!(
                        actual
                            .iter()
                            .zip(expected)
                            .all(|(a, b)| (a - b).abs() < 0.00001),
                        "case {case_index} slot {i} {label}: {actual:?} != {expected:?}"
                    );
                };
                let add = |a: [f32; 3], b: [f32; 3]| std::array::from_fn(|k| a[k] + b[k]);
                let source_point = if p == 1 && source == 0 {
                    vertex(i as u64 / 2).position
                } else {
                    [0.; 3]
                };
                let bound_point = if binding == 0 {
                    vertex((i / 2 * 2) as u64).position
                } else {
                    [0.; 3]
                };
                assert_point(
                    packed_position(add(source_point, slot.birth_offset), binding != -1),
                    expected.position,
                    "birth",
                );
                assert_point(
                    packed_position(add(bound_point, slot.binding_offset), true),
                    expected.binding,
                    "bound",
                );
                assert_point(slot.velocity, expected.velocity, "velocity");
                assert_eq!([slot.uv_start, u32::from(slot.uv_flip)], expected.uv);
                assert_eq!(slot.scale, expected.scale);
                assert_eq!(slot.first_birth, f32::from(expected.delay));
                assert_eq!(slot.rotation_start, expected.rotation[..3]);
                assert_eq!(slot.rotation_velocity, expected.rotation[3..]);
            }
        }
    }
}
