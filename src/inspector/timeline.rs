use super::resources::{ClipClock, Event, PoseCurves, Record};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Ui, pos2, vec2};
use std::time::Instant;

const PLAYHEAD: Color32 = Color32::from_rgb(255, 187, 99);
const LANE: Color32 = Color32::from_rgb(57, 114, 125);
const TMB_UNITS_PER_SECOND: f64 = 30.;
const AXES: [(&str, Color32); 4] = [
    ("X", Color32::from_rgb(237, 132, 118)),
    ("Y", Color32::from_rgb(125, 204, 152)),
    ("Z", Color32::from_rgb(125, 176, 240)),
    ("W", Color32::from_rgb(212, 170, 227)),
];

pub struct Transport {
    pub time: f64,
    pub duration: f64,
    clock: ClipClock,
    playing: bool,
    looping: bool,
    speed: f64,
    range: [f64; 2],
    zoom: f64,
    start: f64,
    snap: bool,
    frame_labels: bool,
    curves: PoseCurves,
    show_curves: bool,
    bone: usize,
    channel: usize,
    pub event: Option<usize>,
    last: Instant,
}

impl Default for Transport {
    fn default() -> Self {
        Self {
            time: 0.,
            duration: 0.,
            clock: ClipClock::default(),
            playing: false,
            looping: true,
            speed: 1.,
            range: [0.; 2],
            zoom: 1.,
            start: 0.,
            snap: false,
            frame_labels: false,
            curves: PoseCurves::default(),
            show_curves: false,
            bone: 0,
            channel: 1,
            event: None,
            last: Instant::now(),
        }
    }
}

impl Transport {
    pub fn set_record(&mut self, record: Option<&Record>) {
        self.clock = record.map(|r| r.clock).unwrap_or_default();
        let event_end = record
            .into_iter()
            .flat_map(|r| &r.events)
            .map(|e| (f64::from(e.tick) + f64::from(e.duration.max(1))) / TMB_UNITS_PER_SECOND)
            .fold(0., f64::max);
        self.duration = self.clock.duration.max(event_end);
        self.curves = PoseCurves::default();
        self.bone = 0;
        self.time = 0.;
        self.range = [0., self.duration];
        self.zoom = 1.;
        self.start = 0.;
        self.event = None;
        self.playing = false;
        self.last = Instant::now();
    }

    pub fn advance(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        if self.playing {
            self.advance_by(now.duration_since(self.last).as_secs_f64());
            ctx.request_repaint();
        }
        self.last = now;
    }

    pub fn set_curves(&mut self, curves: PoseCurves) {
        // Open on a moving bone rather than on an often static root transform.
        let components = [0..3, 3..7, 7..10][self.channel].clone();
        self.bone = curves
            .bones
            .iter()
            .position(|b| {
                b.values.first().is_some_and(|first| {
                    b.values
                        .iter()
                        .any(|v| components.clone().any(|n| (first[n] - v[n]).abs() > 0.01))
                })
            })
            .unwrap_or(0);
        self.curves = curves;
    }

    fn advance_by(&mut self, seconds: f64) {
        let [a, b] = self.range;
        let next = self.time + seconds * self.speed;
        if next >= b {
            if self.looping && b > a {
                self.time = a + (next - a).rem_euclid(b - a);
            } else {
                self.time = b;
                self.playing = false;
            }
        } else {
            self.time = next.max(a);
        }
    }

    fn fps(&self) -> f64 {
        if self.clock.frame_step > 0. {
            1. / self.clock.frame_step
        } else {
            TMB_UNITS_PER_SECOND
        }
    }
    fn seek(&mut self, seconds: f64) {
        self.playing = false;
        self.time = seconds.clamp(0., self.duration);
    }
    pub fn select_event(&mut self, index: usize, event: &Event) {
        self.event = Some(index);
        self.seek(f64::from(event.tick) / TMB_UNITS_PER_SECOND);
    }
    fn step(&mut self, n: f64) {
        let frame = self.time * self.fps();
        let base = if n > 0. {
            (frame + 1e-6).floor()
        } else {
            (frame - 1e-6).ceil()
        };
        self.seek((base + n) / self.fps());
    }
    fn toggle(&mut self) {
        if !self.playing && (self.time >= self.range[1] || self.time < self.range[0]) {
            self.time = self.range[0];
        }
        self.playing = !self.playing && self.range[1] > self.range[0];
        self.last = Instant::now();
    }

    pub fn show(&mut self, ui: &mut Ui, record: Option<&Record>) {
        let Some(record) = record else {
            ui.heading("Motion timeline");
            ui.weak("Select a model, then an animation package and record in Motion.");
            return;
        };
        if !ui.ctx().egui_wants_keyboard_input() && self.duration > 0. {
            ui.input(|i| {
                if i.key_pressed(egui::Key::Space) {
                    self.toggle()
                }
                if i.key_pressed(egui::Key::ArrowLeft) {
                    self.step(-1.)
                }
                if i.key_pressed(egui::Key::ArrowRight) {
                    self.step(1.)
                }
                if i.key_pressed(egui::Key::Home) {
                    self.seek(0.)
                }
                if i.key_pressed(egui::Key::End) {
                    self.seek(self.duration)
                }
            });
        }
        ui.horizontal_wrapped(|ui| {
            ui.strong("Motion timeline");
            if ui.button("|<").on_hover_text("Clip start · Home").clicked() {
                self.seek(0.);
            }
            if ui
                .button("<")
                .on_hover_text("Previous source frame · Left")
                .clicked()
            {
                self.step(-1.);
            }
            if ui
                .button(if self.playing { "Pause" } else { "Play" })
                .on_hover_text("Space")
                .clicked()
            {
                self.toggle();
            }
            if ui
                .button(">")
                .on_hover_text("Next source frame · Right")
                .clicked()
            {
                self.step(1.);
            }
            if ui.button(">|").on_hover_text("Clip end · End").clicked() {
                self.seek(self.duration);
            }
            let mut t = self.time;
            if ui
                .add(
                    egui::DragValue::new(&mut t)
                        .speed(1. / self.fps())
                        .range(0.0..=self.duration)
                        .fixed_decimals(3)
                        .suffix(" s"),
                )
                .changed()
            {
                self.seek(t)
            }
            ui.monospace(format!("/ {:.3} s", self.duration));
            ui.checkbox(&mut self.looping, "Loop");
            egui::ComboBox::from_id_salt("rate")
                .selected_text(format!("{}×", self.speed))
                .width(60.)
                .show_ui(ui, |ui| {
                    for speed in [0.1, 0.25, 0.5, 1., 1.5, 2., 4.] {
                        ui.selectable_value(&mut self.speed, speed, format!("{speed}×"));
                    }
                });
            ui.checkbox(&mut self.snap, "Snap")
                .on_hover_text("Snap scrubbing to source frames");
            ui.checkbox(&mut self.frame_labels, "Frames");
        });
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.show_curves, false, "Events");
            ui.selectable_value(&mut self.show_curves, true, "Bone curves");
            if self.clock.frames > 0 {
                ui.weak(format!(
                    "F {} / {} · {:.2} fps",
                    ((self.time * self.fps()).round() as usize).min(self.clock.frames - 1),
                    self.clock.frames - 1,
                    self.fps()
                ));
            }
            if ui.small_button("Set in").clicked() && self.time < self.range[1] {
                self.range[0] = self.time;
            }
            if ui.small_button("Set out").clicked() && self.time > self.range[0] {
                self.range[1] = self.time;
            }
            if ui.small_button("Full range").clicked() {
                self.range = [0., self.duration];
            }
            ui.weak(format!("{:.2}–{:.2} s", self.range[0], self.range[1]));
            ui.separator();
            if ui.small_button("−").clicked() {
                self.zoom_at(0.5, self.time);
            }
            if ui.small_button("+").clicked() {
                self.zoom_at(2., self.time);
            }
            if ui.small_button("Fit").clicked() {
                self.zoom = 1.;
                self.start = 0.;
            }
        });
        if let Some(note) = &record.note {
            ui.colored_label(PLAYHEAD, note);
        }
        if self.duration <= 0. {
            return;
        }
        let curve = self.show_curves && !self.curves.bones.is_empty();
        if self.show_curves {
            if !curve {
                ui.weak("No sampled bone tracks. Bind a compatible skeleton to inspect curves.");
            } else {
                ui.horizontal_wrapped(|ui| {
                    egui::ComboBox::from_id_salt("curve bone")
                        .selected_text(&self.curves.bones[self.bone].name)
                        .show_ui(ui, |ui| {
                            for (i, bone) in self.curves.bones.iter().enumerate() {
                                ui.selectable_value(&mut self.bone, i, &bone.name);
                            }
                        });
                    for (i, title) in ["Translation", "Rotation", "Scale"].iter().enumerate() {
                        ui.selectable_value(&mut self.channel, i, *title);
                    }
                    for &(axis, color) in &AXES[..if self.channel == 1 { 4 } else { 3 }] {
                        ui.colored_label(color, axis);
                    }
                    ui.weak(format!("{} sampled frames", self.curves.seconds.len()));
                });
            }
        }
        let mut tracks = std::collections::BTreeMap::<_, Vec<usize>>::new();
        for (i, e) in record.events.iter().enumerate() {
            tracks.entry((e.actor, e.track)).or_default().push(i);
        }
        egui::ScrollArea::vertical()
            .id_salt("timeline lanes")
            .show(ui, |ui| {
                let height = if curve {
                    ui.available_height().max(92.)
                } else {
                    (2 + tracks.len()) as f32 * 24. + 8.
                };
                let (whole, hit) = ui.allocate_exact_size(
                    vec2(ui.available_width(), height),
                    Sense::click_and_drag(),
                );
                let rect = Rect::from_min_max(pos2(whole.left() + 108., whole.top()), whole.max);
                if rect.width() < 10. {
                    return;
                }
                let span = self.duration / self.zoom;
                let seconds =
                    |p: Pos2| self.start + span * ((p.x - rect.left()) / rect.width()) as f64;
                let pointer = hit.interact_pointer_pos().filter(|p| p.x >= rect.left());
                let painter = ui.painter_at(rect);
                let x = |s: f64| rect.left() + ((s - self.start) / span) as f32 * rect.width();
                let label = |row: usize, s: &str| {
                    ui.painter().text(
                        pos2(whole.left() + 3., whole.top() + row as f32 * 24. + 12.),
                        Align2::LEFT_CENTER,
                        s,
                        FontId::monospace(11.),
                        Color32::LIGHT_GRAY,
                    );
                };
                label(0, "Time");
                painter.rect_filled(rect, 0., Color32::from_gray(29));
                let range = Rect::from_min_max(
                    pos2(x(self.range[0]), rect.top()),
                    pos2(x(self.range[1]), rect.top() + 3.),
                );
                painter.rect_filled(range, 0., PLAYHEAD);
                let target = span * 80. / rect.width() as f64
                    * if self.frame_labels { self.fps() } else { 1. };
                let power = 10f64.powf(target.log10().floor());
                let step = [1., 2., 5., 10.]
                    .into_iter()
                    .map(|m| m * power)
                    .find(|&v| v >= target)
                    .unwrap_or(power * 10.);
                let step = if self.frame_labels {
                    step.max(1.) / self.fps()
                } else {
                    step
                };
                let first = (self.start / step).ceil() as i64;
                let last = ((self.start + span) / step).floor() as i64;
                for i in first..=last {
                    let t = i as f64 * step;
                    let px = x(t);
                    painter.vline(
                        px,
                        rect.y_range(),
                        Stroke::new(1.0_f32, Color32::from_gray(53)),
                    );
                    let tick = if self.frame_labels {
                        format!("{:.0}", t * self.fps())
                    } else {
                        format!("{t:.2}")
                    };
                    painter.text(
                        pos2(px + 3., rect.top() + 5.),
                        Align2::LEFT_TOP,
                        tick,
                        FontId::monospace(10.),
                        Color32::LIGHT_GRAY,
                    );
                }
                let stripe = |row, a, b| {
                    Rect::from_min_max(
                        pos2(x(a), rect.top() + row as f32 * 24. + 2.),
                        pos2(x(b).max(x(a) + 4.), rect.top() + row as f32 * 24. + 22.),
                    )
                };
                let mut selected = None;
                if curve {
                    let plot = Rect::from_min_max(pos2(rect.left(), rect.top() + 24.), rect.max);
                    let values = &self.curves.bones[self.bone].values;
                    let channels = [0..3, 3..7, 7..10][self.channel].clone();
                    let (lo, hi) = values
                        .iter()
                        .flat_map(|v| &v[channels.clone()])
                        .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), &v| {
                            (lo.min(v), hi.max(v))
                        });
                    label(1, &format!("max {hi:.4}"));
                    label(2, &format!("min {lo:.4}"));
                    let y = |v: f32| {
                        if hi > lo {
                            plot.bottom() - 4. - (v - lo) / (hi - lo) * (plot.height() - 8.)
                        } else {
                            plot.center().y
                        }
                    };
                    for (axis, component) in channels.clone().enumerate() {
                        let points = self
                            .curves
                            .seconds
                            .iter()
                            .zip(values)
                            .map(|(&t, v)| pos2(x(t), y(v[component])))
                            .collect();
                        painter.add(egui::Shape::line(
                            points,
                            Stroke::new(1.5_f32, AXES[axis].1),
                        ));
                    }
                    if let Some(p) = hit.hover_pos().filter(|p| plot.contains(*p))
                        && !values.is_empty()
                    {
                        let t = seconds(p);
                        let times = &self.curves.seconds;
                        let mut i = times.partition_point(|&s| s < t).min(times.len() - 1);
                        if i > 0 && (t - times[i - 1]).abs() <= (t - times[i]).abs() {
                            i -= 1;
                        }
                        hit.clone().on_hover_ui(|ui| {
                            ui.strong(format!(
                                "Frame {:.0} · {:.4} s",
                                times[i] * self.fps(),
                                times[i]
                            ));
                            for (axis, component) in channels.enumerate() {
                                let (label, color) = AXES[axis];
                                ui.colored_label(
                                    color,
                                    format!("{label}  {:.5}", values[i][component]),
                                );
                            }
                        });
                    }
                } else {
                    label(1, "Skeletal clip");
                    let clip_rect = stripe(1, 0., self.clock.duration);
                    painter.rect_filled(clip_rect, 2., LANE);
                    painter.text(
                        pos2(rect.left() + 6., clip_rect.center().y),
                        Align2::LEFT_CENTER,
                        &record.name,
                        FontId::proportional(12.),
                        Color32::WHITE,
                    );
                    for (row, ((actor, track), indices)) in tracks.into_iter().enumerate() {
                        label(row + 2, &format!("A{actor} / T{track}"));
                        for i in indices {
                            let e = &record.events[i];
                            let bar = stripe(
                                row + 2,
                                f64::from(e.tick) / TMB_UNITS_PER_SECOND,
                                (f64::from(e.tick) + f64::from(e.duration.max(0)))
                                    / TMB_UNITS_PER_SECOND,
                            );
                            let bar = bar.intersect(rect);
                            if !bar.is_positive() {
                                continue;
                            }
                            let tint = match e.tag.as_str() {
                                "C012" => Color32::from_rgb(133, 93, 157),
                                "C063" => Color32::from_rgb(87, 120, 89),
                                _ => Color32::from_rgb(86, 101, 133),
                            };
                            painter.rect_filled(
                                bar,
                                2.,
                                if self.event == Some(i) {
                                    PLAYHEAD
                                } else {
                                    tint
                                },
                            );
                            if bar.width() > 40. {
                                painter.with_clip_rect(bar).text(
                                    bar.left_center() + vec2(3., 0.),
                                    Align2::LEFT_CENTER,
                                    format!("{}  {}", e.tag, e.name),
                                    FontId::monospace(11.),
                                    Color32::WHITE,
                                );
                            }
                            if pointer.is_some_and(|p| bar.contains(p)) && hit.clicked() {
                                selected = Some((i, f64::from(e.tick) / TMB_UNITS_PER_SECOND));
                            }
                        }
                    }
                }
                let px = x(self.time);
                painter.vline(px, rect.y_range(), Stroke::new(2.0_f32, PLAYHEAD));
                painter.circle_filled(pos2(px, rect.top() + 5.), 4., PLAYHEAD);
                if let Some((i, time)) = selected {
                    self.event = Some(i);
                    self.seek(time);
                } else if let Some(p) = pointer {
                    let time = seconds(p);
                    if hit.dragged_by(egui::PointerButton::Middle) {
                        self.start = (self.start
                            - hit.drag_motion().x as f64 * span / rect.width() as f64)
                            .clamp(0., self.duration - span);
                    } else if hit.clicked() || hit.dragged_by(egui::PointerButton::Primary) {
                        self.seek(if self.snap {
                            (time * self.fps()).round() / self.fps()
                        } else {
                            time
                        });
                    }
                }
            });
    }

    fn zoom_at(&mut self, factor: f64, t: f64) {
        let old_span = self.duration / self.zoom;
        self.zoom = (self.zoom * factor).clamp(1., 128.);
        let span = self.duration / self.zoom;
        self.start = if old_span > 0. {
            (t - (t - self.start) / old_span * span).clamp(0., self.duration - span)
        } else {
            0.
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn playback_and_seeking_preserve_the_endpoint_and_source_frame_rate() {
        let mut t = Transport::default();
        t.set_record(Some(&Record {
            name: "clip".into(),
            additive: false,
            tracks: vec![],
            events: vec![],
            note: None,
            clock: ClipClock {
                duration: 2.,
                frames: 49,
                frame_step: 1. / 24.,
            },
        }));
        t.seek(2.);
        t.step(-1.);
        assert!((t.time - 47. / 24.).abs() < 1e-9);
        t.seek(2.7 / 24.);
        t.step(1.);
        assert_eq!(t.time, 3. / 24.);
        t.seek(2.);
        t.range = [0.5, 1.5];
        t.toggle();
        t.advance_by(3.25);
        assert_eq!(t.time, 0.75);
        t.looping = false;
        t.advance_by(1.);
        assert_eq!(t.time, 1.5);
        assert!(!t.playing);
    }
}
