//! Native SqPack model, animation and frame inspector (`inspector` feature).
mod game;
mod inspection;
mod resources;
mod timeline;
mod viewport;

use crate::animation::PapPose;
use anyhow::{Context, Result};
use clap::Parser;
use eframe::{
    egui::{self, Color32, Ui},
    egui_wgpu::{RenderState, WgpuSetup},
    wgpu,
};
use game::{Asset, Game, Rig, Scan};
use inspection::{Inspector, Tab};
use resources::{Model, Package, PoseCurves};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, mpsc},
    thread,
};
use timeline::Transport;
use viewport::Viewport;

/// Initial selection for the desktop inspector. With no directory, the window
/// uses `FFXIV_GAME_DIR` if set, or lets the user choose an installation.
#[derive(Default, Parser)]
#[command(
    name = "icexiv-inspector",
    about = "Inspect models, animation timelines and GPU pass outputs directly from FFXIV SqPack"
)]
pub struct Options {
    /// Installation root, game, or game/sqpack. Also accepts FFXIV_GAME_DIR.
    pub directory: Option<PathBuf>,
    /// Open a logical MDL path as soon as the archive indexes are ready.
    #[arg(long)]
    pub model: Option<String>,
    /// Optional local list of logical paths (one per line) for naming hashed entries.
    #[arg(long)]
    pub paths: Option<PathBuf>,
}

/// Open the inspector and run its native event loop on the calling thread.
pub fn run(options: Options) -> eframe::Result {
    let mut native = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1440., 900.])
            .with_min_inner_size([860., 580.]),
        ..Default::default()
    };
    configure_gpu(&mut native.wgpu_options);
    eframe::run_native(
        "IceXIV · Model Inspector",
        native,
        Box::new(move |cc| Ok(Box::new(App::new(cc, options)?))),
    )
}

fn configure_gpu(config: &mut eframe::egui_wgpu::WgpuConfiguration) {
    if let WgpuSetup::CreateNew(setup) = &mut config.wgpu_setup {
        setup.device_descriptor = Arc::new(|adapter| wgpu::DeviceDescriptor {
            label: Some("IceXIV inspection device"),
            required_features: adapter.features() & wgpu::Features::TEXTURE_COMPRESSION_BC,
            required_limits: crate::render::ModelRenderContext::required_limits(adapter.limits()),
            ..Default::default()
        });
    }
}

enum Loaded {
    Model(Box<Model>),
    Package(Arc<Package>),
    Pose(Box<PapPose>, PoseCurves),
}
type Load = Box<dyn FnOnce() + Send>;
struct Pending {
    label: String,
    result: mpsc::Receiver<Result<Loaded>>,
}

#[derive(Default)]
struct Library {
    models: Vec<Asset>,
    packages: HashMap<Rig, Vec<Asset>>,
    matches: Vec<usize>,
    filter: String,
    category: String,
}

impl Library {
    fn matches(&self, asset: &Asset) -> bool {
        (asset.label.contains(&self.filter) || asset.entry.dat.contains(&self.filter))
            && asset
                .entry
                .dat
                .split('/')
                .nth(1)
                .is_some_and(|s| s.starts_with(&self.category))
    }
    fn add_models(&mut self, rows: Vec<Asset>) {
        for asset in rows {
            if self.matches(&asset) {
                self.matches.push(self.models.len());
            }
            self.models.push(asset);
        }
    }
    fn refilter(&mut self, query: &str) {
        self.filter = query.trim().to_ascii_lowercase();
        self.matches = self
            .models
            .iter()
            .enumerate()
            .filter(|(_, a)| self.matches(a))
            .map(|(i, _)| i)
            .collect();
    }
}

#[derive(Default)]
struct RelatedPackages {
    query: String,
    seen: usize,
    matches: Vec<usize>,
}

impl RelatedPackages {
    fn update(&mut self, query: &str, residents: &[Asset], scanned: &[Asset]) {
        if self.query != query {
            self.query = query.to_owned();
            self.matches.clear();
            self.seen = 0;
        }
        let query = query.to_ascii_lowercase();
        let len = residents.len() + scanned.len();
        for i in self.seen..len {
            let asset = if i < residents.len() {
                &residents[i]
            } else {
                let asset = &scanned[i - residents.len()];
                if residents.iter().any(|a| a.entry == asset.entry) {
                    continue;
                }
                asset
            };
            if query.is_empty() || asset.label.to_ascii_lowercase().contains(&query) {
                self.matches.push(i);
            }
        }
        self.seen = len;
    }
}

struct App {
    state: RenderState,
    ctx: egui::Context,
    directory: String,
    paths: Option<PathBuf>,
    initial_model: Option<String>,
    game: Option<Arc<Game>>,
    scanning: Option<mpsc::Receiver<Scan>>,
    progress: String,
    warnings: Vec<String>,
    library: Library,
    query: String,
    show_motion: bool,
    motion_search: String,
    related: RelatedPackages,
    record_search: String,
    sklb: String,
    pap: String,
    variant: u16,
    worker: mpsc::Sender<Load>,
    pending: Option<Pending>,
    error: Option<String>,
    model: Option<Model>,
    view: Option<Viewport>,
    inspector: Inspector,
    package: Option<Arc<Package>>,
    record: usize,
    pose: Option<Box<PapPose>>,
    sampled: Option<f64>,
    transport: Transport,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, options: Options) -> Result<Self> {
        let (tx, rx) = mpsc::channel::<Load>();
        thread::Builder::new()
            .name("asset loader".into())
            .spawn(move || {
                while let Ok(mut job) = rx.recv() {
                    // Only the most recently requested selection needs decoding.
                    for newer in rx.try_iter() {
                        job = newer;
                    }
                    job();
                }
            })?;
        let path = options
            .directory
            .or_else(|| std::env::var_os("FFXIV_GAME_DIR").map(PathBuf::from));
        let mut app = Self {
            state: cc
                .wgpu_render_state
                .clone()
                .context("The inspector requires wgpu")?,
            ctx: cc.egui_ctx.clone(),
            directory: String::new(),
            paths: options.paths,
            initial_model: options.model,
            game: None,
            scanning: None,
            progress: String::new(),
            warnings: vec![],
            library: Library::default(),
            query: String::new(),
            show_motion: false,
            motion_search: String::new(),
            related: RelatedPackages::default(),
            record_search: String::new(),
            sklb: String::new(),
            pap: String::new(),
            variant: 1,
            worker: tx,
            pending: None,
            error: None,
            model: None,
            view: None,
            inspector: Default::default(),
            package: None,
            record: 0,
            pose: None,
            sampled: None,
            transport: Default::default(),
        };
        if let Some(path) = path {
            app.open(path);
        }
        Ok(app)
    }

    fn open(&mut self, path: PathBuf) {
        self.directory = path.display().to_string();
        self.library = Library::default();
        self.query.clear();
        self.warnings.clear();
        self.pending = None;
        self.game = None;
        self.model = None;
        if let Some(v) = &mut self.view {
            v.instance = None;
        }
        self.inspector = Inspector::default();
        self.error = None;
        self.reset_motion();
        self.show_motion = false;
        self.progress = "Opening SqPack indexes…".into();
        let (tx, rx) = mpsc::channel();
        self.scanning = Some(rx); // dropping the old receiver cancels its scan
        let paths = self.paths.clone();
        let ctx = self.ctx.clone();
        thread::spawn(move || {
            let send = |event| {
                let ok = tx.send(event).is_ok();
                if ok {
                    ctx.request_repaint();
                }
                ok
            };
            let result = (|| -> Result<()> {
                let game = Arc::new(Game::open(&path)?);
                if send(Scan::Opened(game.clone())) {
                    game.scan(paths.as_deref(), &send)?;
                }
                Ok(())
            })();
            if let Err(e) = result {
                send(Scan::Warning(format!("{e:#}")));
            }
            send(Scan::Finished);
        });
    }

    fn load(&mut self, label: String, task: impl FnOnce() -> Result<Loaded> + Send + 'static) {
        self.error = None;
        let (tx, rx) = mpsc::channel();
        let ctx = self.ctx.clone();
        let _ = self.worker.send(Box::new(move || {
            let _ = tx.send(task());
            ctx.request_repaint();
        }));
        self.pending = Some(Pending { label, result: rx });
    }
    fn choose_model(&mut self, asset: Asset, sklb: Option<String>) {
        let Some(game) = self.game.clone() else {
            return;
        };
        let variant = self.variant;
        self.load(asset.label.clone(), move || {
            Ok(Loaded::Model(Box::new(Model::load(
                game, asset, variant, sklb,
            )?)))
        });
    }
    fn named_model(&mut self, path: &str) {
        let Some(game) = &self.game else { return };
        match game.named(path) {
            Ok(asset) => self.choose_model(asset, None),
            Err(e) => self.error = Some(format!("{e:#}")),
        }
    }
    fn choose_package(&mut self, asset: Asset) {
        let Some(game) = self.game.clone() else {
            return;
        };
        self.load(asset.label.clone(), move || {
            Ok(Loaded::Package(Arc::new(Package::load(&game, asset)?)))
        });
    }
    fn choose_record(&mut self, index: usize) {
        self.record = index;
        self.pose = None;
        let package = self.package.clone().unwrap();
        self.transport.set_record(Some(&package.records[index]));
        if let Some(view) = &mut self.view {
            view.skin(None);
        }
        let Some(sk) = self.model.as_ref().and_then(|m| m.skeleton.as_ref()) else {
            self.error = Some("Choose a matching SKLB in Motion to play this record.".into());
            return;
        };
        let sk = sk.clone();
        self.load(package.records[index].name.clone(), move || {
            let (pose, curves) = package.pose(&sk, index)?;
            Ok(Loaded::Pose(Box::new(pose), curves))
        });
    }
    fn reset_motion(&mut self) {
        self.package = None;
        self.pose = None;
        self.sampled = None;
        self.pap.clear();
        self.motion_search.clear();
        self.related = RelatedPackages::default();
        self.record_search.clear();
        self.sklb.clear();
        self.transport.set_record(None);
    }
    fn poll(&mut self) {
        while let Some(event) = self.scanning.as_ref().and_then(|r| r.try_recv().ok()) {
            match event {
                Scan::Opened(game) => {
                    self.game = Some(game);
                    if let Some(path) = self.initial_model.take() {
                        self.named_model(&path);
                    }
                }
                Scan::Rows { models, packages } => {
                    self.library.add_models(models);
                    for (rig, asset) in packages {
                        self.library.packages.entry(rig).or_default().push(asset);
                    }
                }
                Scan::Progress(s) => self.progress = s,
                Scan::Warning(s) => {
                    if self.game.is_none() {
                        self.error = Some(s.clone());
                    }
                    self.warnings.push(s);
                }
                Scan::Finished => {
                    self.scanning = None;
                    self.progress = if self.game.is_none() {
                        "Not connected"
                    } else if self.warnings.is_empty() {
                        "Indexed"
                    } else {
                        "Indexed with warnings"
                    }
                    .into();
                }
            }
        }
        let Some(pending) = &self.pending else { return };
        let result = match pending.result.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err(anyhow::anyhow!("Asset loader stopped")),
        };
        let label = self.pending.take().unwrap().label;
        match result {
            Err(e) => self.error = Some(format!("{label}: {e:#}")),
            Ok(Loaded::Model(model)) => {
                let same_asset = self
                    .model
                    .as_ref()
                    .is_some_and(|old| old.asset.entry == model.asset.entry);
                let rebind = same_asset
                    && self
                        .model
                        .as_ref()
                        .and_then(|m| m.skeleton.as_ref().map(|s| &s.path))
                        != model.skeleton.as_ref().map(|s| &s.path);
                if !same_asset {
                    self.reset_motion();
                }
                self.related = RelatedPackages::default();
                let view = self
                    .view
                    .get_or_insert_with(|| Viewport::new(self.state.clone()));
                view.set_model(&model, None);
                if same_asset && !rebind {
                    view.skin(self.pose.as_deref());
                }
                if !same_asset {
                    view.reset_camera();
                }
                self.sklb = model
                    .skeleton
                    .as_ref()
                    .map(|s| s.path.clone())
                    .unwrap_or_default();
                self.inspector = Inspector::default();
                self.model = Some(*model);
                if rebind && self.package.is_some() {
                    self.choose_record(self.record);
                }
            }
            Ok(Loaded::Package(package)) => {
                self.record_search.clear();
                self.pap = package.asset.path.clone().unwrap_or_default();
                self.package = Some(package);
                self.choose_record(0);
            }
            Ok(Loaded::Pose(pose, curves)) => {
                self.transport.set_curves(curves);
                self.pose = Some(pose);
                self.sampled = None;
            }
        }
    }

    fn models(&mut self, ui: &mut Ui) {
        let response = ui.add(
            egui::TextEdit::singleline(&mut self.query)
                .hint_text("Filter or enter a logical .mdl path")
                .desired_width(f32::INFINITY),
        );
        if response.changed() {
            self.library.refilter(&self.query);
        }
        if response.lost_focus()
            && ui.input(|i| i.key_pressed(egui::Key::Enter))
            && self.library.filter.ends_with(".mdl")
        {
            self.named_model(&self.query.clone());
        }
        ui.horizontal_wrapped(|ui| {
            let old = self.library.category.clone();
            let categories = [
                ("", "All packs"),
                ("04", "Character"),
                ("01", "BG common"),
                ("02", "Background"),
                ("08", "VFX"),
                ("03", "Cutscene"),
            ];
            egui::ComboBox::from_id_salt("category")
                .selected_text(categories.iter().find(|c| c.0 == old).unwrap().1)
                .show_ui(ui, |ui| {
                    for (prefix, label) in categories {
                        ui.selectable_value(&mut self.library.category, prefix.into(), label);
                    }
                });
            if old != self.library.category {
                self.library.refilter(&self.query);
            }
            ui.weak(format!("{} models", self.library.matches.len()));
        });
        let mut choice = None;
        egui::ScrollArea::vertical()
            .id_salt("model list")
            .show_rows(ui, 22., self.library.matches.len(), |ui, rows| {
                for row in rows {
                    let asset = &self.library.models[self.library.matches[row]];
                    let active = self
                        .model
                        .as_ref()
                        .is_some_and(|m| m.asset.entry == asset.entry);
                    let short = asset.label.rsplit('/').next().unwrap_or(&asset.label);
                    if ui
                        .add(egui::Button::selectable(active, short).truncate())
                        .on_hover_text(format!(
                            "{}\n{} @ {:#x}",
                            asset.label, asset.entry.dat, asset.entry.offset
                        ))
                        .clicked()
                    {
                        choice = Some(asset.clone());
                    }
                }
            });
        if let Some(asset) = choice {
            self.choose_model(asset, None);
        }
    }

    fn motion(&mut self, ui: &mut Ui) {
        let Some(model) = &self.model else {
            ui.weak("Select a model first.");
            return;
        };
        let active = self.package.as_ref().map(|p| &p.asset.entry);
        let mut choose = None;
        let mut choose_record = None;
        let mut bind = false;
        egui::ScrollArea::vertical()
            .id_salt("motion resources")
            .show(ui, |ui| {
                ui.collapsing("Resource paths", |ui| {
                    ui.label("Base skeleton · SKLB");
                    ui.text_edit_singleline(&mut self.sklb);
                    bind = ui.button("Bind skeleton").clicked();
                    ui.label("Animation package · PAP");
                    ui.text_edit_singleline(&mut self.pap);
                    if ui.button("Open package").clicked()
                        && let Some(game) = &self.game
                    {
                        match game.named(&self.pap) {
                            Ok(a) => choose = Some(a),
                            Err(e) => self.error = Some(format!("{e:#}")),
                        }
                    }
                });
                ui.separator();
                if let Some(p) = &self.package {
                    ui.label(&p.asset.label);
                    ui.strong(format!("{} records", p.records.len()));
                    egui::ComboBox::from_id_salt("pap record")
                        .selected_text(&p.records[self.record].name)
                        .width(ui.available_width().min(260.))
                        .show_ui(ui, |ui| {
                            if p.records.len() > 8 {
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.record_search)
                                        .hint_text("Find record"),
                                );
                            }
                            let query = self.record_search.to_ascii_lowercase();
                            for (i, rec) in p.records.iter().enumerate() {
                                if !rec.name.to_ascii_lowercase().contains(&query) {
                                    continue;
                                }
                                if ui
                                    .selectable_label(
                                        i == self.record,
                                        format!("{i} · {}", rec.name),
                                    )
                                    .clicked()
                                {
                                    choose_record = Some(i);
                                }
                            }
                        });
                    let r = &p.records[self.record];
                    ui.weak(format!(
                        "{} transform tracks · {}",
                        r.tracks.len(),
                        if r.additive { "additive" } else { "normal" }
                    ));
                    if !r.events.is_empty() {
                        ui.collapsing(format!("{} timeline events", r.events.len()), |ui| {
                            egui::ScrollArea::vertical()
                                .id_salt("event index")
                                .max_height(170.)
                                .show_rows(ui, 20., r.events.len(), |ui, rows| {
                                    for i in rows {
                                        let e = &r.events[i];
                                        let label = format!(
                                            "A{} T{}  @{}  {} {}",
                                            e.actor, e.track, e.tick, e.tag, e.name
                                        );
                                        if ui
                                            .add(
                                                egui::Button::selectable(
                                                    self.transport.event == Some(i),
                                                    label,
                                                )
                                                .truncate(),
                                            )
                                            .on_hover_text(&e.detail)
                                            .clicked()
                                        {
                                            self.transport.select_event(i, e);
                                        }
                                    }
                                });
                        });
                    }
                    if let Some(i) = self.transport.event
                        && let Some(e) = r.events.get(i)
                    {
                        ui.group(|ui| {
                            ui.strong("Selected event");
                            ui.label(&e.name);
                            ui.label(&e.detail);
                        });
                    }
                    ui.separator();
                }
                ui.strong("Related packages");
                ui.add(
                    egui::TextEdit::singleline(&mut self.motion_search)
                        .hint_text("Filter packages / first record"),
                );
                let scanned = model
                    .rig
                    .and_then(|r| self.library.packages.get(&r))
                    .map_or(&[][..], Vec::as_slice);
                self.related
                    .update(&self.motion_search, &model.residents, scanned);
                let list = &self.related.matches;
                ui.weak(format!("{} matches for this skeleton", list.len()));
                // Virtualize this list independently: player rigs can own thousands of PAPs.
                egui::ScrollArea::vertical()
                    .id_salt("related list")
                    .max_height(ui.available_height().max(150.))
                    .show_rows(ui, 20., list.len(), |ui, rows| {
                        for i in rows {
                            let at = list[i];
                            let a = model
                                .residents
                                .get(at)
                                .unwrap_or_else(|| &scanned[at - model.residents.len()]);
                            if ui
                                .add(
                                    egui::Button::selectable(
                                        active == Some(&a.entry),
                                        a.label.rsplit('/').next().unwrap_or(&a.label),
                                    )
                                    .truncate(),
                                )
                                .on_hover_text(&a.label)
                                .clicked()
                            {
                                choose = Some(a.clone());
                            }
                        }
                    });
            });
        if bind {
            let path = self.sklb.trim();
            self.choose_model(
                model.asset.clone(),
                (!path.is_empty()).then(|| path.to_owned()),
            );
        } else if let Some(asset) = choose {
            self.choose_package(asset);
        } else if let Some(i) = choose_record {
            self.choose_record(i);
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.poll();
        self.transport.advance(ui.ctx());
        egui::Panel::top("installation").show_inside(ui, |ui| {
            ui.horizontal(|ui| {
                ui.strong("IceXIV");
                ui.separator();
                ui.label("Game directory");
                let r = ui.add(
                    egui::TextEdit::singleline(&mut self.directory)
                        .hint_text("Installation, game, or sqpack")
                        .desired_width(330.),
                );
                if ui.button("Open").clicked()
                    || r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
                {
                    self.open(PathBuf::from(&self.directory));
                }
                if ui.button("Browse…").clicked()
                    && let Some(path) = rfd::FileDialog::new().pick_folder()
                {
                    self.open(path);
                }
                if let Some(p) = &self.pending {
                    ui.spinner();
                    ui.add(egui::Label::new(format!("Loading {}", p.label)).truncate());
                }
            });
            if let Some(e) = &self.error
                && ui
                    .horizontal_wrapped(|ui| {
                        ui.colored_label(Color32::LIGHT_RED, e);
                        ui.small_button("Dismiss").clicked()
                    })
                    .inner
            {
                self.error = None;
            }
        });
        egui::Panel::bottom("status").show_inside(ui, |ui| {
            ui.horizontal(|ui| {
                if self.scanning.is_some() {
                    ui.spinner();
                }
                ui.weak(&self.progress);
                ui.separator();
                ui.weak(format!("{} models", self.library.models.len()));
                if !self.warnings.is_empty() {
                    ui.menu_button(format!("{} diagnostics", self.warnings.len()), |ui| {
                        for w in &self.warnings {
                            ui.label(w);
                        }
                    });
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let info = self.state.adapter.get_info();
                    ui.weak(format!("{:?} · {}", info.backend, info.name));
                });
            });
        });
        egui::Panel::left("library")
            .default_size(283.)
            .size_range(210.0..=530.)
            .resizable(true)
            .show_inside(ui, |ui| {
                ui.take_available_width();
                ui.heading("Asset library");
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.show_motion, false, "Models");
                    ui.selectable_value(&mut self.show_motion, true, "Motion");
                });
                ui.separator();
                if self.show_motion {
                    self.motion(ui);
                } else {
                    self.models(ui);
                }
            });
        egui::Panel::bottom("timeline")
            .default_size(195.)
            .min_size(145.)
            .resizable(true)
            .show_inside(ui, |ui| {
                ui.take_available_height();
                self.transport.show(
                    ui,
                    self.package
                        .as_ref()
                        .and_then(|p| p.records.get(self.record)),
                );
            });
        if let (Some(pose), Some(view)) = (&mut self.pose, &mut self.view)
            && self.sampled != Some(self.transport.time)
        {
            match pose.sample(self.transport.time) {
                Ok(()) => {
                    view.skin(Some(pose));
                    self.sampled = Some(self.transport.time);
                }
                Err(e) => {
                    self.error = Some(e.to_string());
                    self.pose = None;
                    view.skin(None);
                }
            }
        }
        let mut reload = None;
        egui::Panel::right("inspector")
            .default_size(305.)
            .size_range(200.0..=600.)
            .resizable(true)
            .show_inside(ui, |ui| {
                ui.take_available_width();
                if let (Some(model), Some(view)) = (&self.model, &mut self.view) {
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::DragValue::new(&mut self.variant)
                                .range(0..=9999)
                                .prefix("Material variant "),
                        );
                        if ui.button("Apply").clicked() {
                            reload = Some(model.asset.clone());
                        }
                    });
                    self.inspector.show(ui, view, model, self.pose.as_deref());
                } else {
                    ui.heading("Inspector");
                    ui.weak("Frame, geometry, textures and skeleton.");
                }
            });
        if let Some(asset) = reload {
            self.choose_model(asset, (!self.sklb.is_empty()).then(|| self.sklb.clone()));
        }
        egui::CentralPanel::default().show_inside(ui, |ui| {
            if let (Some(model), Some(view)) = (&self.model, &mut self.view) {
                view.options.uv_scroll_time = self.transport.time as f32;
                if self.inspector.tab == Tab::Textures {
                    self.inspector.texture_view(ui, model);
                } else {
                    view.show(ui, model, self.pose.as_deref(), self.inspector.bone);
                }
            } else {
                ui.centered_and_justified(|ui| {
                    ui.label(if self.game.is_some() {
                        "Select a model in the asset library."
                    } else {
                        "Open a game directory to inspect its models."
                    });
                });
            }
        });
    }
}
