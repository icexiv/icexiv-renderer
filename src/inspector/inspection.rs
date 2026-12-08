use super::{
    resources::Model,
    viewport::{CHANNELS, Output, Viewport},
};
use crate::animation::PapPose;
use eframe::egui::{self, Color32, TextureHandle, Ui};
use crate::render::model::PipelineInspection;

#[derive(Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Frame,
    Mesh,
    Textures,
    Rig,
}

#[derive(Default)]
pub struct Inspector {
    pub tab: Tab,
    draw: usize,
    mesh: usize,
    solo: bool,
    vertex: usize,
    triangle: usize,
    tex: usize,
    layer: usize,
    channel: usize,
    image: Option<([usize; 3], TextureHandle)>,
    pub bone: usize,
}

impl Inspector {
    pub fn show(
        &mut self,
        ui: &mut Ui,
        view: &mut Viewport,
        model: &Model,
        pose: Option<&PapPose>,
    ) {
        ui.heading("Inspector");
        ui.horizontal_wrapped(|ui| {
            for (tab, label) in [
                (Tab::Frame, "Frame"),
                (Tab::Mesh, "Mesh"),
                (Tab::Textures, "Textures"),
                (Tab::Rig, "Rig"),
            ] {
                ui.selectable_value(&mut self.tab, tab, label);
            }
        });
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt("inspection details")
            .show(ui, |ui| match self.tab {
                Tab::Frame => self.frame(ui, view, model),
                Tab::Mesh => self.mesh(ui, view, model, pose),
                Tab::Textures => self.textures(ui, model),
                Tab::Rig => self.rig(ui, view, model, pose),
            });
    }

    fn frame(&mut self, ui: &mut Ui, view: &mut Viewport, model: &Model) {
        let [w, h] = view.size();
        ui.strong("Pass outputs");
        ui.weak(format!("{w} × {h}  ·  single sample"));
        for output in Output::ALL {
            ui.selectable_value(&mut view.output, output, output.name());
        }
        ui.label(view.output.io());
        if matches!(view.output, Output::Scene | Output::BloomX | Output::BloomY) {
            ui.add(egui::Slider::new(&mut view.exposure, -6.0..=8.).text("Display EV"));
        }
        if let Some(frame) = view.context.frame_attachments() {
            let pipeline = match view.output {
                Output::BloomX | Output::BloomY => Some(frame.bloom_pipeline),
                Output::Compose => Some(frame.compose_pipeline),
                _ => None,
            };
            if let Some(pipeline) = pipeline {
                ui.collapsing("Fullscreen draw · 3 vertices", |ui| {
                    pipeline_details(ui, pipeline)
                });
            }
        }
        let draws = view.context.surface_draws();
        if !draws.is_empty() {
            self.draw = self.draw.min(draws.len() - 1);
            ui.collapsing(format!("Scene submission · {} draws", draws.len()), |ui| {
                ui.add(
                    egui::DragValue::new(&mut self.draw)
                        .prefix("Draw #")
                        .range(0..=draws.len() - 1),
                );
                let draw = &draws[self.draw];
                ui.monospace(format!(
                    "Instance {} · batch {} · LOD {}\n{} IB [{}..{})",
                    draw.instance,
                    draw.batch,
                    draw.lod,
                    if draw.sorted { "Sorted" } else { "Source" },
                    draw.indices.start,
                    draw.indices.end
                ));
                pipeline_details(ui, &draw.pipeline);
                if let Some(batch) = view
                    .instance
                    .as_ref()
                    .and_then(|i| i.batches().nth(draw.batch))
                    && let Some(material) = model.data.materials.get(batch.material_slot)
                {
                    ui.label(format!(
                        "Material {} · {}",
                        batch.material_slot, material.name
                    ))
                    .on_hover_text(material.path.as_deref().unwrap_or(&material.name));
                    self.material_textures(ui, model, &material.texture_indices);
                }
            });
        }
        ui.separator();
        egui::ComboBox::from_label("Model LOD")
            .selected_text(view.options.lod_override.map_or_else(|| "Auto".into(), |l| l.to_string()))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut view.options.lod_override, None, "Auto");
                for level in 0..=2 {
                    ui.selectable_value(&mut view.options.lod_override, Some(level), level.to_string());
                }
            });
        ui.strong("Material evaluation");
        egui::ComboBox::from_id_salt("shading")
            .selected_text(format!("{:?}", view.options.debug_mode))
            .show_ui(ui, |ui| {
                for &mode in CHANNELS {
                    ui.selectable_value(&mut view.options.debug_mode, mode, format!("{mode:?}"));
                }
            });
        ui.checkbox(&mut view.options.normal_mapping, "Normal mapping");
        ui.checkbox(&mut view.options.bloom, "Bloom in compose");
        ui.add(
            egui::Slider::new(&mut view.options.bloom_strength, 0.0..=2.).text("Bloom strength"),
        );
        ui.separator();
        let Some(instance) = &view.instance else {
            return;
        };
        let sizes = instance.buffer_sizes();
        ui.strong("GPU buffers");
        egui::Grid::new("gpu sizes").show(ui, |ui| {
            for (name, bytes) in [
                "Vertices",
                "Indices · u32",
                "Sorted indices",
                "Skin palette",
            ]
            .into_iter()
            .zip(sizes)
            {
                ui.label(name);
                ui.monospace(format!("{bytes} B"));
                ui.end_row();
            }
        });
        ui.strong(format!("{} surface batches", instance.batches().len()));
        for (i, b) in instance.batches().enumerate() {
            let title = format!(
                "#{i}  LOD {} · {:?}  ·  {} indices",
                b.lod, b.material.render_pass,
                b.indices.len()
            );
            ui.collapsing(title, |ui| {
                ui.monospace(format!(
                    "Source IB [{}..{})\nMaterial slot {} · {:?}",
                    b.indices.start, b.indices.end, b.material_slot, b.material.shader_family
                ));
                if let Some(m) = model.data.materials.get(b.material_slot) {
                    ui.label(m.path.as_deref().unwrap_or(&m.name));
                }
                ui.monospace(format!(
                    "Alpha: {:?}\nMaterial depth mode: {:?}\nDither prepass: {} · Outline: {}",
                    b.material.alpha_policy.source,
                    b.material.alpha_policy.draw_depth_mode,
                    b.dither_depth,
                    b.outline
                ));
                ui.collapsing("Texture bindings", |ui| {
                    ui.monospace(format!("{:#?}", b.material.texture_bindings));
                });
            });
        }
    }

    fn mesh(&mut self, ui: &mut Ui, view: &mut Viewport, model: &Model, pose: Option<&PapPose>) {
        let meshes = &model.data.meshes;
        ui.strong(format!("{} meshes", meshes.len()));
        let old = (self.solo, self.mesh);
        egui::ComboBox::from_id_salt("mesh")
            .selected_text(format!("Mesh {}", self.mesh))
            .show_ui(ui, |ui| {
                for (i, m) in meshes.iter().enumerate() {
                    ui.selectable_value(
                        &mut self.mesh,
                        i,
                        format!("#{i} · LOD {} · {} indices", m.lod.level, m.indices.len()),
                    );
                }
            });
        ui.checkbox(&mut self.solo, "Isolate selected mesh");
        if old.0 != self.solo || self.solo && old.1 != self.mesh {
            view.set_model(model, self.solo.then_some(self.mesh));
            view.skin(pose);
        }
        let m = &meshes[self.mesh];
        ui.label(&m.path);
        ui.monospace(format!(
            "Part {} · {}\n{} vertices · {} triangles\nMaterial slot {}",
            m.part_index,
            m.mesh_category.as_deref().unwrap_or("normal"),
            m.vertices.len(),
            m.indices.len() / 3,
            m.material_slot
        ));
        if let Some(material) = model.data.materials.get(m.material_slot) {
            ui.strong("Material");
            ui.label(material.path.as_deref().unwrap_or(&material.name));
            ui.monospace(format!(
                "{}\n{:?} · {:?}",
                material
                    .shader_package_name
                    .as_deref()
                    .unwrap_or("unresolved SHPK"),
                material.alpha_mode,
                material.render_mode
            ));
            self.material_textures(ui, model, &material.texture_indices);
        }
        if !m.vertices.is_empty() {
            ui.separator();
            self.vertex = self.vertex.min(m.vertices.len() - 1);
            ui.add(
                egui::DragValue::new(&mut self.vertex)
                    .range(0..=m.vertices.len() - 1)
                    .prefix("Vertex "),
            );
            let v = &m.vertices[self.vertex];
            ui.monospace(format!(
                "P  {:.4?}\nN  {:.4?}\nUV0 {:.4?}\nC  {:.3?}",
                v.position, v.normal, v.uv0, v.color
            ));
            ui.collapsing("Additional vertex channels", |ui| {
                ui.monospace(format!(
                    "UV1 {:.4?}\nUV2 {:.4?}\nUV3 {:.4?}\nBitangent {:.4?}",
                    v.uv1, v.uv2, v.uv3, v.bitangent
                ));
                for (name, values) in [
                    ("Normal 1", v.normal1.as_ref().map(|v| v.as_slice())),
                    ("Bitangent 1", v.bitangent1.as_ref().map(|v| v.as_slice())),
                    ("Color 1", v.color1.as_ref().map(|v| v.as_slice())),
                    ("Flow 0", v.flow0.as_ref().map(|v| v.as_slice())),
                    ("Flow 1", v.flow1.as_ref().map(|v| v.as_slice())),
                ] {
                    if let Some(values) = values {
                        ui.monospace(format!("{name} {values:.4?}"));
                    }
                }
            });
            if let (Some(w), Some(j)) = (&v.blend_weights, &v.blend_indices) {
                ui.monospace(format!(
                    "Joints {:?}\nWeights {:.3?}",
                    &j.values[..usize::from(j.count).min(8)],
                    &w.values[..usize::from(w.count).min(8)]
                ));
            }
        }
        let count = m.indices.len() / 3;
        if count > 0 {
            self.triangle = self.triangle.min(count - 1);
            ui.add(
                egui::DragValue::new(&mut self.triangle)
                    .range(0..=count - 1)
                    .prefix("Triangle "),
            );
            ui.monospace(format!(
                "Indices {:?}",
                &m.indices[self.triangle * 3..self.triangle * 3 + 3]
            ));
        }
        ui.collapsing("Loaded resources", |ui| {
            for p in &model.data.loaded_paths {
                ui.label(p);
            }
        });
        for note in &model.notes {
            ui.colored_label(Color32::LIGHT_YELLOW, note);
        }
    }

    fn material_textures(&mut self, ui: &mut Ui, model: &Model, indices: &[usize]) {
        if indices.is_empty() {
            return;
        }
        ui.collapsing(format!("Material textures · {}", indices.len()), |ui| {
            for &index in indices {
                let Some(texture) = model.data.textures.get(index) else {
                    continue;
                };
                if ui
                    .link(format!("#{index}  {:?}", texture.kind))
                    .on_hover_text(&texture.path)
                    .clicked()
                {
                    self.tex = index;
                    self.layer = 0;
                    self.tab = Tab::Textures;
                    ui.ctx().request_repaint();
                }
            }
        });
    }

    fn textures(&mut self, ui: &mut Ui, model: &Model) {
        ui.strong(format!("{} prepared textures", model.data.textures.len()));
        ui.horizontal_wrapped(|ui| {
            for (c, name) in ["RGB", "R", "G", "B", "A"].iter().enumerate() {
                ui.selectable_value(&mut self.channel, c, *name);
            }
        });
        for (i, t) in model.data.textures.iter().enumerate() {
            if ui
                .selectable_label(
                    self.tex == i,
                    format!("#{i}  {:?}  {}×{}", t.kind, t.width, t.height),
                )
                .on_hover_text(&t.path)
                .clicked()
            {
                self.tex = i;
                self.layer = 0;
            }
        }
        if let Some(t) = model.data.textures.get(self.tex) {
            ui.separator();
            ui.label(&t.path);
            let payload_info = if !t.cube_mips.is_empty() {
                format!("Cube · 6 faces · {} RGBA8 mips", t.cube_mips.len())
            } else if let Some(bc) = &t.bc {
                let bytes: usize = bc.mips.iter().map(|m| m.data.len()).sum();
                format!("{:?} · {:?} ({} mips, {} B)", t.texel_layout, bc.format, bc.mips.len(), bytes)
            } else {
                format!("{:?} · {} B RGBA8", t.texel_layout, t.rgba.len())
            };
            ui.monospace(payload_info);
            if t.array_size > 1 {
                ui.add(
                    egui::DragValue::new(&mut self.layer)
                        .prefix(if t.cube_mips.is_empty() { "Array layer " } else { "Cube face " })
                        .range(0..=usize::from(t.array_size - 1)),
                );
            }
            ui.weak("Hover over the image to inspect a source texel.");
        }
    }

    pub fn texture_view(&mut self, ui: &mut Ui, model: &Model) {
        let Some(tex) = model.data.textures.get(self.tex) else {
            ui.label("This model has no resolved textures.");
            return;
        };
        let w = usize::from(tex.width);
        let h = usize::from(if tex.array_size > 1 {
            tex.array_layer_height
        } else {
            tex.height
        });
        let offset = self.layer * w * h;
        let decoded_rgba = tex.decoded_rgba();
        let Some(data) = decoded_rgba
            .get(4 * offset..4 * (offset + w * h))
            .filter(|_| w > 0 && h > 0)
        else {
            ui.label("Texture pixels unavailable.");
            return;
        };
        let key = [self.tex, self.layer, self.channel];
        if self.image.as_ref().is_none_or(|(old, _)| *old != key) {
            let limit = ui.input(|i| i.max_texture_side).max(1);
            let stride = w.max(h).div_ceil(limit).max(1);
            let size = [w.div_ceil(stride), h.div_ceil(stride)];
            let mut pixels = Vec::with_capacity(size[0] * size[1]);
            for y in (0..h).step_by(stride) {
                for x in (0..w).step_by(stride) {
                    let p = &data[4 * (y * w + x)..];
                    pixels.push(if self.channel == 0 {
                        Color32::from_rgb(p[0], p[1], p[2])
                    } else {
                        Color32::from_gray(p[self.channel - 1])
                    });
                }
            }
            self.image = Some((
                key,
                ui.ctx().load_texture(
                    "Inspected texture",
                    egui::ColorImage::new(size, pixels),
                    egui::TextureOptions::NEAREST,
                ),
            ));
        }
        ui.horizontal_wrapped(|ui| {
            ui.strong("Texture");
            ui.label(format!("{:?}  ·  {w} × {h}", tex.kind));
        });
        let area = ui.available_size();
        let scale = (area.x / w as f32).min((area.y - 28.) / h as f32).max(0.01);
        let r = ui.image((
            self.image.as_ref().unwrap().1.id(),
            egui::vec2(w as f32 * scale, h as f32 * scale),
        ));
        if let Some(p) = r.hover_pos() {
            let x = (((p.x - r.rect.left()) / scale) as usize).min(w - 1);
            let y = (((p.y - r.rect.top()) / scale) as usize).min(h - 1);
            let i = y * w + x;
            let float = tex
                .rgba_f32
                .as_ref()
                .and_then(|f| f.get(offset + i))
                .map(|v| format!("  float {v:.4?}"))
                .unwrap_or_default();
            ui.monospace(format!(
                "({x}, {y})   RGBA {:?}{float}",
                &data[i * 4..i * 4 + 4]
            ));
        }
    }

    fn rig(&mut self, ui: &mut Ui, view: &mut Viewport, model: &Model, pose: Option<&PapPose>) {
        let Some(sk) = &model.skeleton else {
            ui.label("No base skeleton resolved. Select an SKLB in Motion.");
            return;
        };
        ui.checkbox(&mut view.bones, "Show bones in viewport");
        ui.label(&sk.path);
        ui.strong(format!("{} bones", sk.data.bone_names.len()));
        if let Some(name) = sk.data.bone_names.get(self.bone) {
            ui.monospace(name);
            let rest = sk.data.rest_pose[self.bone];
            let trs = pose.and_then(|p| p.local_pose([name.as_bytes()]).ok());
            let (t, r, s) = trs
                .as_ref()
                .map(|v| (&v[..3], &v[3..7], &v[7..]))
                .unwrap_or((&rest.translation, &rest.rotation, &rest.scale));
            ui.monospace(format!("T  {t:.4?}\nQ  {r:.4?}\nS  {s:.4?}"));
        }
        for (i, name) in sk.data.bone_names.iter().enumerate() {
            let parent = sk.data.parent_indices[i];
            ui.selectable_value(&mut self.bone, i, format!("{i:3}  {name}"))
                .on_hover_text(if parent < 0 {
                    "Root".into()
                } else {
                    format!("Parent: {}", sk.data.bone_names[parent as usize])
                });
        }
    }
}

fn pipeline_details(ui: &mut Ui, pipeline: &PipelineInspection) {
    ui.label(&pipeline.label);
    let primitive = &pipeline.primitive;
    let cull = match primitive.cull_mode {
        Some(eframe::wgpu::Face::Back) => "back",
        Some(eframe::wgpu::Face::Front) => "front",
        None => "none",
    };
    let mask = pipeline.target.write_mask;
    use eframe::wgpu::ColorWrites;
    let channels: String = [
        (ColorWrites::RED, 'R'),
        (ColorWrites::GREEN, 'G'),
        (ColorWrites::BLUE, 'B'),
        (ColorWrites::ALPHA, 'A'),
    ]
    .into_iter()
    .filter_map(|(flag, channel)| mask.contains(flag).then_some(channel))
    .collect();
    ui.monospace(format!(
        "VS {} · FS {}\n{:?} · {:?} · cull {cull}\n{:?} · {} sample(s)\nWrite mask {}",
        pipeline.vertex,
        pipeline.fragment,
        primitive.topology,
        primitive.front_face,
        pipeline.target.format,
        pipeline.samples,
        if channels.is_empty() {
            "none"
        } else {
            &channels
        }
    ));
    if let Some(depth) = &pipeline.depth {
        let compare = depth
            .depth_compare
            .map_or_else(|| "disabled".into(), |op| format!("{op:?}"));
        ui.monospace(format!(
            "{:?} · {compare} · write {}",
            depth.format,
            depth.depth_write_enabled.unwrap_or(false)
        ));
    } else {
        ui.monospace("No depth attachment");
    }
    match &pipeline.target.blend {
        Some(blend) => {
            for (label, c) in [("RGB", blend.color), ("Alpha", blend.alpha)] {
                ui.monospace(format!(
                    "{label}: {:?}({:?}, {:?})",
                    c.operation, c.src_factor, c.dst_factor
                ));
            }
        }
        None => {
            ui.monospace("Blending disabled");
        }
    }
    if !pipeline.attributes.is_empty() {
        ui.collapsing(
            format!("Vertex layout · {} B stride", pipeline.vertex_stride),
            |ui| {
                for a in &pipeline.attributes {
                    ui.monospace(format!(
                        "@{}  +{}  {:?}",
                        a.shader_location, a.offset, a.format
                    ));
                }
            },
        );
    }
}
