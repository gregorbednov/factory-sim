mod admission_ui;
mod command_icons;
mod documents;
mod editor_ui;
mod fault_ui;
mod geometry;
mod home;
use crate::i18n;
mod inspector;
mod library;
mod model_workspace;
mod robot_editor;
mod measurement_ui;
mod network_ui;
mod optimization_ui;
mod plc_ui;
mod process_ui;
mod production_ui;
mod recent_projects;
mod render;
mod route_editor_ui;
mod snap;
mod technology_ui;
mod update;
mod viewport;

use std::{
    env, fs,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, TryRecvError},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow};
use chrono::Datelike;
use clap::ValueEnum;
use editor_ui::{ACCENT, MUTE, PanelVisibility, SidePanel, TEXT, WARN, theme};
use eframe::{
    egui::{self, Color32, RichText, Ui},
    egui_wgpu::{WgpuSetup, WgpuSetupCreateNew},
};
use i18n::Language;
use inspector::parameter;
use library::placement_height;
use serde::{Deserialize, Serialize};

use crate::{
    examples,
    history::History,
    product::{self, Product, UpAxis},
    project::{Direction, InstructorView, Part, PartKind, Pipe, Project, Tag},
    runtime::{Action, Session},
    sim::{HZ, PLAYBACK_SPEEDS, Quality, Snapshot},
};

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, ValueEnum, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Backend {
    #[cfg(target_os = "macos")]
    #[default]
    Metal,
    #[cfg_attr(not(target_os = "macos"), default)]
    Vulkan,
    #[cfg(not(target_os = "macos"))]
    #[value(name = "opengl")]
    OpenGl,
}

impl Backend {
    fn label(self) -> &'static str {
        match self {
            #[cfg(target_os = "macos")]
            Self::Metal => "Metal",
            Self::Vulkan => "Vulkan",
            #[cfg(not(target_os = "macos"))]
            Self::OpenGl => "OpenGL",
        }
    }

    fn flags(self) -> wgpu::Backends {
        match self {
            #[cfg(target_os = "macos")]
            Self::Metal => wgpu::Backends::METAL,
            Self::Vulkan => wgpu::Backends::VULKAN,
            #[cfg(not(target_os = "macos"))]
            Self::OpenGl => wgpu::Backends::GL,
        }
    }
}

#[derive(Clone, Default, Deserialize, Serialize)]
struct Settings {
    backend: Backend,
    #[serde(default)]
    language: Language,
    #[serde(default)]
    graphics_quality: render::GraphicsQuality,
    #[serde(default)]
    replication_workers: Option<std::num::NonZeroUsize>,
}

fn studio_fonts() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    // Hack includes the arrows used by route labels; use it after the normal UI faces.
    fonts
        .families
        .entry(egui::FontFamily::Proportional)
        .or_default()
        .push("Hack".into());
    fonts
}

#[test]
fn route_labels_have_direction_glyphs() {
    let mut fonts = egui::epaint::text::Fonts::new(Default::default(), studio_fonts());
    assert!(
        fonts
            .with_pixels_per_point(1.0)
            .has_glyphs(&egui::FontId::proportional(14.0), "Источник → Сборка · ×5")
    );
}

fn settings_path() -> Option<PathBuf> {
    let dir = if cfg!(target_os = "windows") {
        env::var_os("APPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        env::var_os("HOME").map(|home| PathBuf::from(home).join("Library/Application Support"))
    } else {
        env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
    };
    dir.map(|dir| dir.join("factory-sim").join("studio.json"))
}

pub fn open(
    path: Option<PathBuf>,
    backend: Option<Backend>,
    fps_limit: Option<u32>,
    run: bool,
    dwsim_worker: Option<PathBuf>,
) -> Result<()> {
    let path_for_settings = settings_path();
    let settings = path_for_settings
        .as_ref()
        .filter(|path| path.exists())
        .map(|path| -> Result<Settings> { Ok(serde_json::from_slice(&fs::read(path)?)?) })
        .transpose()?
        .unwrap_or_default();
    let backend = backend.unwrap_or(settings.backend);
    let (initial, import) = if let Some(path) = path {
        let data = fs::read(&path)?;
        let mut file = crate::factory::Reader::new(&data)?;
        if file.kind() == crate::factory::Kind::Project {
            let project = if dwsim_worker.is_some() {
                Project::load_for_dwsim(&path)?
            } else {
                Project::from_document(file.content()?)?
            };
            (Some((project, Some(path))), None)
        } else {
            let project = Project::empty(settings.language.text("Untitled line"));
            (Some((project, None)), Some(path))
        }
    } else if run {
        (Some((Project::demo(), None)), None)
    } else {
        (None, None)
    };
    let mut setup = WgpuSetupCreateNew::without_display_handle();
    setup.instance_descriptor.backends = backend.flags();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1320.0, 820.0])
            .with_min_inner_size([880.0, 560.0]),
        renderer: eframe::Renderer::Wgpu,
        wgpu_options: eframe::egui_wgpu::WgpuConfiguration {
            wgpu_setup: WgpuSetup::CreateNew(setup),
            ..Default::default()
        },
        ..Default::default()
    };
    eframe::run_native(
        "Factory Sim",
        options,
        Box::new(move |cc| {
            cc.egui_ctx.set_fonts(studio_fonts());
            theme(&cc.egui_ctx);
            let gpu = cc
                .wgpu_render_state
                .as_ref()
                .map(|state| {
                    render::install(state);
                    let adapter = state.adapter.get_info();
                    log::info!("Studio graphics: {:?} · {}", adapter.backend, adapter.name);
                    adapter.name
                })
                .unwrap_or_else(|| "GPU".to_owned());
            let config = documents::Config {
                backend,
                settings,
                path_for_settings,
                gpu,
                fps_limit,
                dwsim_worker,
            };
            let mut window = documents::Window::new(config, initial, run, &cc.egui_ctx)?;
            if let Some(path) = import {
                window.open_project(path)?;
            }
            Ok(Box::new(window))
        }),
    )
    .map_err(|e| anyhow!("starting {} editor: {e}", backend.label()))
}

fn file_dialog(frame: &eframe::Frame, title: &str, current: Option<&Path>) -> rfd::FileDialog {
    let dialog = rfd::FileDialog::new().set_parent(frame).set_title(title);
    if let Some(directory) = current
        .and_then(Path::parent)
        .and_then(|dir| dir.canonicalize().ok())
    {
        dialog.set_directory(directory)
    } else {
        dialog
    }
}

enum Dialog {
    Library(library::Library),
    Import(ImportProduct),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
enum StandRibbon {
    #[default]
    Simulation,
    Experiment,
    Library,
    Plc,
    View,
}

struct ImportProduct {
    path: PathBuf,
    units: Option<Units>,
    up: Option<UpAxis>,
    mass: f32,
    pending: Option<Receiver<Result<Product>>>,
    error: Option<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum Units {
    Millimeters,
    Centimeters,
    Meters,
    Inches,
}

impl Units {
    fn label(self, language: Language) -> &'static str {
        language.text(match self {
            Self::Millimeters => "Millimeters",
            Self::Centimeters => "Centimeters",
            Self::Meters => "Meters",
            Self::Inches => "Inches",
        })
    }

    fn scale(self) -> f64 {
        match self {
            Self::Millimeters => 0.001,
            Self::Centimeters => 0.01,
            Self::Meters => 1.0,
            Self::Inches => 0.0254,
        }
    }
}

impl ImportProduct {
    fn new(path: PathBuf) -> Self {
        Self {
            path,
            units: None,
            up: None,
            mass: 2.0,
            pending: None,
            error: None,
        }
    }

    fn show(&mut self, ui: &mut Ui, paused: bool, language: Language) -> Option<Product> {
        if let Some(pending) = &self.pending
            && paused
        {
            match pending.try_recv() {
                Ok(Ok(product)) => return Some(product),
                Ok(Err(error)) => {
                    self.pending = None;
                    self.error = Some(format!("{error:#}"));
                }
                Err(TryRecvError::Disconnected) => {
                    self.pending = None;
                    self.error = Some("The model importer stopped unexpectedly".into());
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        ui.add_enabled_ui(self.pending.is_none(), |ui| {
            if let Some(path) = ui.input(|input| {
                input
                    .raw
                    .dropped_files
                    .first()
                    .map(|file| file.path().to_path_buf())
            }) {
                self.path = path;
                self.error = None;
            }
            ui.label(
                self.path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .as_ref(),
            )
            .on_hover_text(self.path.display().to_string());
            let extension = self
                .path
                .extension()
                .and_then(|ext| ext.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            let obj = extension == "obj";
            let default_units = if obj {
                Units::Meters
            } else {
                Units::Millimeters
            };
            let default_up = if obj { UpAxis::Y } else { UpAxis::Z };
            let mut units = self.units.unwrap_or(default_units);
            let mut up = self.up.unwrap_or(default_up);
            ui.horizontal(|ui| {
                ui.label(language.text("File units"));
                egui::ComboBox::from_id_salt("import-units")
                    .selected_text(units.label(language))
                    .show_ui(ui, |ui| {
                        for option in [
                            Units::Millimeters,
                            Units::Centimeters,
                            Units::Meters,
                            Units::Inches,
                        ] {
                            if ui
                                .selectable_value(&mut units, option, option.label(language))
                                .clicked()
                            {
                                self.units = Some(option);
                            }
                        }
                    });
                ui.label(language.text("Up axis"));
                if ui.selectable_value(&mut up, UpAxis::Y, "Y").clicked() {
                    self.up = Some(UpAxis::Y);
                }
                if ui.selectable_value(&mut up, UpAxis::Z, "Z").clicked() {
                    self.up = Some(UpAxis::Z);
                }
            });
            parameter(
                ui,
                language.text("Mass (kg)"),
                &mut self.mass,
                0.001..=1000.0,
                0.05,
            );
            if ui
                .add_enabled(paused, egui::Button::new(language.text("Import and place")))
                .clicked()
            {
                let (send, receive) = mpsc::channel();
                let context = ui.ctx().clone();
                let mass = self.mass;
                let path = self.path.clone();
                let job = std::thread::Builder::new()
                    .name("product-import".into())
                    .spawn(move || {
                        let _ = send.send(product::import(&path, units.scale(), up, mass));
                        context.request_repaint();
                    });
                self.error = job.as_ref().err().map(ToString::to_string);
                if job.is_ok() {
                    self.pending = Some(receive);
                }
            }
        });
        if self.pending.is_some() && paused {
            ui.spinner();
        }
        if !paused {
            ui.label(language.text("Pause the simulation to add the product."));
        }
        if let Some(error) = &self.error {
            ui.colored_label(WARN, language.error(error));
        }
        None
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Workspace {
    Physical,
    Production,
    ProcessDiagram,
}

impl Workspace {
    fn label(self) -> &'static str {
        match self {
            Self::Physical => "Simulation testbed",
            Self::Production => "Planning and technology",
            Self::ProcessDiagram => "Automation diagram",
        }
    }

    fn purpose(self) -> &'static str {
        match self {
            Self::Physical => "Place equipment and run the scene",
            Self::Production => "Routes, operations and DES runs",
            Self::ProcessDiagram => "Equipment connections and control loops",
        }
    }
}

fn ribbon_tab(ui: &mut Ui, label: &str, selected: bool, enabled: bool) -> bool {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let color = if selected {
        ACCENT
    } else if enabled {
        TEXT
    } else {
        MUTE.gamma_multiply(0.6)
    };
    let text = ui.painter().layout_no_wrap(label.into(), font, color);
    let (_, response) = ui.allocate_exact_size(
        egui::vec2(text.size().x + 20.0, 27.0),
        if enabled {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        },
    );
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, enabled, selected, label));
    let rect = response.rect;
    if response.hovered() && enabled || response.has_focus() {
        ui.painter()
            .rect_filled(rect, 3, ui.visuals().widgets.hovered.bg_fill);
    }
    if selected || response.has_focus() {
        ui.painter().hline(
            rect.x_range(),
            rect.bottom() - 1.5,
            egui::Stroke::new(2.0, ACCENT),
        );
    }
    let origin = rect.center() - text.size() / 2.0;
    ui.painter().galley(origin, text.clone(), color);
    if selected {
        ui.painter()
            .galley(origin + egui::vec2(0.45, 0.0), text, color);
    }
    response.clicked()
}

fn ribbon_rule(ui: &Ui, rect: egui::Rect) {
    ui.painter().hline(
        rect.left()..=ui.clip_rect().right(),
        rect.bottom(),
        ui.visuals().widgets.noninteractive.bg_stroke,
    );
}

fn ribbon_group(ui: &mut Ui, label: &str, controls: impl FnOnce(&mut Ui)) {
    ui.vertical(|ui| {
        ui.horizontal(|ui| {
            ui.set_min_height(32.0);
            controls(ui);
        });
        ui.label(egui::RichText::new(label).small().color(MUTE));
    });
    ui.separator();
}

fn ribbon_hint(ui: &mut Ui, text: &str) {
    let width = ui.available_width().clamp(240.0, 520.0);
    ui.allocate_ui(egui::vec2(width, 32.0), |ui| {
        ui.set_width(width);
        ui.add(egui::Label::new(egui::RichText::new(text).color(MUTE)).wrap());
    });
}

fn draw_card_text(ui: &Ui, rect: egui::Rect, inset: f32, title: &str, description: &str) {
    let painter = ui.painter().with_clip_rect(rect.shrink(3.0));
    let pos = rect.min + egui::vec2(inset, 8.0);
    let width = rect.width() - inset - 6.0;
    let title = painter.layout(title.into(), egui::FontId::proportional(13.5), TEXT, width);
    let next = pos + egui::vec2(0.0, title.size().y + 4.0);
    painter.galley(pos, title, TEXT);
    painter.galley(
        next,
        painter.layout(
            description.into(),
            egui::FontId::proportional(11.5),
            MUTE,
            width,
        ),
        MUTE,
    );
}

const WORKSPACE_TRIGGER_WIDTH: f32 = 256.0;
const WORKSPACE_TRIGGER_HEIGHT: f32 = 36.0;
const WORKSPACE_RIBBON_HEIGHT: f32 = 81.0;

fn workspace_card(
    ui: &mut Ui,
    workspace: Workspace,
    language: Language,
    selected: bool,
    trigger: bool,
) -> egui::Response {
    use command_icons::Icon;
    let title = language.text(workspace.label());
    let description = language.text(workspace.purpose());
    let (rect, response) = ui.allocate_exact_size(
        if trigger {
            egui::vec2(WORKSPACE_TRIGGER_WIDTH, WORKSPACE_TRIGGER_HEIGHT)
        } else {
            egui::vec2(310.0, 52.0)
        },
        egui::Sense::click(),
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{title}. {description}"))
    });
    let style = ui.style().interact_selectable(&response, selected);
    ui.painter().rect(
        rect,
        5.0,
        style.weak_bg_fill,
        style.bg_stroke,
        egui::StrokeKind::Inside,
    );
    let icon = match workspace {
        Workspace::Physical => Icon::Testbed,
        Workspace::Production => Icon::Model,
        Workspace::ProcessDiagram => Icon::Automation,
    };
    let image = egui::Rect::from_center_size(
        rect.left_center() + egui::vec2(22.0, 0.0),
        egui::vec2(22.0, 22.0),
    );
    command_icons::paint(
        ui.painter(),
        image,
        icon,
        if selected || trigger { ACCENT } else { MUTE },
    );
    if !trigger {
        draw_card_text(ui, rect, 42.0, title, description);
    } else {
        ui.painter().text(
            rect.left_center() + egui::vec2(41.0, 0.0),
            egui::Align2::LEFT_CENTER,
            title,
            egui::FontId::proportional(13.5),
            TEXT,
        );
        let center = rect.right_center() - egui::vec2(14.0, 0.0);
        ui.painter().add(egui::Shape::line(
            vec![
                center + egui::vec2(-4.0, -2.0),
                center + egui::vec2(0.0, 2.0),
                center + egui::vec2(4.0, -2.0),
            ],
            egui::Stroke::new(1.5, TEXT),
        ));
    }
    response
}

#[derive(Clone)]
enum EditSnapshot {
    Scene(Project),
    Robot(String, Option<crate::project::stand_robot::StandRobot>),
    Model(String),
}

#[derive(Serialize)]
enum EquipmentCopy {
    Stand(crate::project::PartCopy),
    Planning(crate::des::technology::Change),
}

struct Studio {
    clipboard: Option<EquipmentCopy>,
    project: Project,
    session: Session,
    dwsim_worker: Option<PathBuf>,
    backend: Backend,
    settings: Settings,
    path: Option<PathBuf>,
    gpu: String,
    selection: Option<String>,
    testbed_selection: editor_ui::TestbedSelection,
    camera: viewport::Camera,
    layers: viewport::Layers,
    process: process_ui::View,
    object_drag: Option<viewport::ObjectDrag>,
    dirty: bool,
    unsaved: bool,
    notice: Option<(String, bool)>,
    dialog: Option<Dialog>,
    serial: u64,
    show_tags: bool,
    show_fault_settings: bool,
    tag_rename: Option<inspector::TagRename>,
    fps_limit: Option<u32>,
    rates: Rates,
    workspace: Workspace,
    stand_ribbon: StandRibbon,
    diagram_view: bool,
    panels: [PanelVisibility; 2],
    plc: Option<plc_ui::Editor>,
    playback_speed: f64,
    speed_input: String,
    model: model_workspace::ModelWorkspace,
    robot: Option<robot_editor::RobotEditor>,
    open_robot_template: Option<PathBuf>,
    teaching: viewport::teach::Teach,
    history: History<EditSnapshot>,
    deferred_project: Option<Vec<u8>>,
    history_base: Project,
    scene_changed: bool,
}

#[derive(Default)]
struct Rates {
    start: Option<(Instant, u64)>,
    frames: u32,
    measured: Option<(f64, f64)>,
}

impl Rates {
    fn sample(&mut self, snapshot: &Snapshot, now: Instant) {
        if !snapshot.running {
            *self = Self::default();
            return;
        }
        let (start, tick) = *self.start.get_or_insert((now, snapshot.tick));
        if snapshot.tick < tick {
            *self = Self::default();
            return;
        }
        self.frames += 1;
        let elapsed = now.duration_since(start).as_secs_f64();
        if elapsed >= 1.0 {
            let fps = f64::from(self.frames.saturating_sub(1)) / elapsed;
            let hz = (snapshot.tick - tick) as f64 / elapsed;
            self.measured = Some((fps, hz));
            log::debug!("viewport {:.1} FPS; simulation {:.1} Hz", fps, hz);
            self.start = Some((now, snapshot.tick));
            self.frames = 1;
        }
    }
}

impl Studio {
    fn set_error(&mut self, result: Result<()>) {
        if let Err(e) = result {
            self.notice = Some((e.to_string(), true));
        }
    }

    fn edit(&mut self) {
        self.dirty = true;
        self.note_scene_change();
    }

    fn note_scene_change(&mut self) {
        self.unsaved = true;
        self.scene_changed = true;
    }

    fn record_scene_history(&mut self) {
        if self.scene_changed {
            self.scene_changed = false;
            let after = self.project.clone();
            let before = std::mem::replace(&mut self.history_base, after.clone());
            self.history
                .record(EditSnapshot::Scene(before), EditSnapshot::Scene(after));
        }
    }

    fn step_history(&mut self, redo: bool) {
        match self.history.step(redo) {
            Some(EditSnapshot::Scene(mut project)) => {
                // The embedded model is saved independently from scene edits.
                project
                    .production_model
                    .clone_from(&self.project.production_model);
                project.instructor_view = self.project.instructor_view;
                project.library_allowlist.clone_from(&self.project.library_allowlist);
                self.history_base = project.clone();
                self.teaching = Default::default();
                self.project = project;
                self.scene_changed = false;
                self.plc = None;
                self.dirty = true;
                self.unsaved = true;
                self.object_drag = None;
                self.process.cancel_drag();
                if self.selection.as_ref().is_some_and(|id| {
                    !self.project.robots.contains_key(id)
                        && !self.project.parts.iter().any(|part| &part.id == id)
                }) {
                    self.selection = None;
                }
            }
            Some(EditSnapshot::Robot(id, robot)) => {
                self.teaching = Default::default();
                let result = self.apply_robot_edit(id, robot);
                self.set_error(result);
            }
            Some(EditSnapshot::Model(scenario)) => self.model.restore_draft(scenario),
            None => {}
        }
    }

    fn water_solver_controls(&mut self, ui: &mut Ui, frame: &eframe::Frame, running: bool) {
        let language = self.settings.language;
        ribbon_group(ui, language.text("Water solver"), |ui| {
            ui.add_enabled_ui(!running, |ui| {
                let available = self.dwsim_worker.as_deref().map_or_else(
                    || crate::sim::dwsim::installed_worker().is_some(),
                    Path::is_file,
                );
                let label = language.text("Select DWSIM worker…");
                let use_installed = !self.uses_dwsim() && available
                    && ui.button(language.text("Use DWSIM")).clicked();
                let button = if self.uses_dwsim() { language.text("Module…") } else { label };
                let picked = if ui.button(button).on_hover_text(label).clicked() {
                    file_dialog(frame, label, self.dwsim_worker.as_deref())
                        .add_filter("DWSIM worker", &["dll"])
                        .pick_file()
                } else {
                    None
                };
                if use_installed || picked.is_some() {
                    if picked.is_some() {
                        self.dwsim_worker = picked;
                    }
                    if !self.project.has_dwsim_water_model() {
                        use crate::project::water_model::{WaterModel, supported_regions};
                        self.project.water_model = Some(
                            supported_regions(&self.project.parts, &self.project.pipes)
                                .map_or(WaterModel::Dwsim, |(_, model)| model)
                        );
                    }
                    self.edit();
                }
                if self.uses_dwsim() {
                    let mixed = self.project.water_model == Some(crate::project::water_model::WaterModel::Mixed);
                    if !available {
                        ui.colored_label(WARN, language.text("DWSIM module not found"))
                            .on_hover_text(language.text("Install DWSIM or select the worker DLL."));
                    } else if mixed {
                        ui.label("DWSIM + FactorySim").on_hover_text(language.text(
                            "DWSIM calculates supported circuits. Other circuits use the FactorySim solver.",
                        ));
                    } else {
                        let badge = ui.label("DWSIM");
                        if let Some(path) = &self.dwsim_worker {
                            badge.on_hover_text(path.display().to_string());
                        }
                    }
                    use crate::project::water_model::{DEFAULT_STEP_MS, SHORT_STEP_MS, WaterModel};
                    let mut step = self.project.dwsim_step_ms.unwrap_or(DEFAULT_STEP_MS);
                    let previous = step;
                    let short = language.text("Step 250 ms");
                    let normal = language.text("Step 500 ms");
                    egui::ComboBox::from_id_salt("dwsim-step")
                        .selected_text(if step == SHORT_STEP_MS { short } else { normal })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut step, DEFAULT_STEP_MS, normal);
                            ui.selectable_value(&mut step, SHORT_STEP_MS, short);
                        })
                        .response
                        .on_hover_text(language.text("The shorter step updates DWSIM readings more frequently."));
                    if step != previous {
                        if !self.project.has_dwsim_water_model() {
                            self.project.water_model = Some(WaterModel::Dwsim);
                        }
                        self.project.dwsim_step_ms = (step != DEFAULT_STEP_MS).then_some(step);
                        self.edit();
                    }
                    if ui.add_enabled(
                        !self.project.has_configured_coolant(),
                        egui::Button::new(language.text("Built-in solver")).small(),
                    ).clicked() {
                        self.dwsim_worker = None;
                        self.project.water_model = Some(crate::project::water_model::WaterModel::FactorySim);
                        self.project.dwsim_step_ms = None;
                        self.edit();
                    }
                }
            });
        });
    }

    fn uses_dwsim(&self) -> bool {
        self.project.has_configured_coolant() || self.project.has_dwsim_water_model()
    }

    fn build_session(project: Project, worker: Option<&Path>) -> Result<Session> {
        let mut simulation = crate::sim::Simulation::new(project)?;
        simulation.select_dwsim(worker.map(Path::to_owned));
        Session::from_simulation(simulation, false)
    }

    fn apply_edits(&mut self) -> Result<()> {
        if self.dirty {
            let session = Self::build_session(self.project.clone(), self.dwsim_worker.as_deref())?;
            session
                .runtime
                .handle
                .execute(Action::PlaybackSpeed(self.playback_speed))?;
            self.session = session;
            self.dirty = false;
        }
        Ok(())
    }

    fn set_stand_robot(
        &mut self,
        id: String,
        robot: Option<crate::project::stand_robot::StandRobot>,
    ) {
        self.record_scene_history();
        let before = EditSnapshot::Robot(id.clone(), self.project.robots.get(&id).cloned());
        let after = EditSnapshot::Robot(id.clone(), robot.clone());
        match self.apply_robot_edit(id, robot) {
            Ok(()) => self.history.record(before, after),
            Err(e) => self.set_error(Err(e)),
        }
    }

    fn apply_robot_edit(
        &mut self,
        id: String,
        robot: Option<crate::project::stand_robot::StandRobot>,
    ) -> Result<()> {
        if !self.dirty {
            self.session
                .runtime
                .handle
                .execute(Action::SetRobot(id.clone(), robot.clone()))?;
        }
        if let Some(r) = robot {
            self.history_base.robots.insert(id.clone(), r.clone());
            self.project.robots.insert(id.clone(), r);
            self.selection = Some(id);
            self.show_tags = false;
            self.panels().inspector = true;
        } else {
            self.history_base.robots.remove(&id);
            self.project.robots.remove(&id);
            self.selection = None;
            self.teaching = Default::default();
        }
        self.unsaved = true;
        Ok(())
    }
    fn update_pipes(&mut self, pipes: Vec<Pipe>) {
        if self.uses_dwsim() && !self.dirty {
            let result = (|| {
                anyhow::ensure!(!self.session.runtime.handle.snapshot().running, "pause the simulation before changing pipes");
                let mut project = self.project.clone();
                project.replace_pipes(pipes);
                project.validate()?;
                self.project = project;
                self.dirty = true;
                self.note_scene_change();
                Ok(())
            })();
            self.set_error(result);
        } else if self.dirty {
            self.project.replace_pipes(pipes);
        } else {
            let result = self
                .session
                .runtime
                .handle
                .execute(Action::SetPipes(pipes.clone()));
            if result.is_ok() {
                self.project.replace_pipes(pipes);
                self.note_scene_change();
            }
            self.set_error(result);
        }
    }

    fn action(&mut self, action: Action) {
        let result = self
            .apply_edits()
            .and_then(|()| self.session.runtime.handle.execute(action));
        self.set_error(result);
    }

    fn add_part(
        &mut self,
        kind: PartKind,
        product: Option<&str>,
        custom_name: Option<String>,
        at: Option<snap::Placement>,
    ) {
        let id = loop {
            self.serial += 1;
            let id = format!("part-{}", self.serial);
            if !self.project.part_id_reserved(&id) {
                break id;
            }
        };
        let spec = product.and_then(|id| self.project.product(id));
        let name = custom_name.unwrap_or_else(|| {
            spec.map_or_else(
                || self.settings.language.text(kind.label()),
                |spec| {
                    if product.is_some_and(|id| self.project.products.contains_key(id)) {
                        spec.name
                    } else {
                        self.settings.language.text(spec.name)
                    }
                },
            )
            .to_owned()
        });
        let default_position = [
            (self.serial % 5) as f32 - 2.0,
            placement_height(&kind, spec),
            -2.2,
        ];
        let (position, yaw) =
            at.map_or((default_position, 0.0), |at| (at.position.to_array(), at.yaw));
        self.project.parts.push(Part {
            id: id.clone(),
            name,
            position,
            product: product.map(str::to_owned),
            accumulator_capacity: None,
            yaw,
            kind,
        });
        self.selection = Some(id);
        self.show_tags = false;
        self.edit();
    }

    fn place_library_entry(&mut self, entry: library::Entry, at: Option<snap::Placement>) {
        let Some(package) = &entry.package else {
            self.add_part(entry.kind, entry.product.as_deref(), Some(entry.name), at);
            return;
        };
        let id = loop {
            self.serial += 1;
            let id = format!("part-{}", self.serial);
            if !self.project.part_id_reserved(&id) { break id; }
        };
        let default_position = [(self.serial % 5) as f32 - 2.0, entry.height(&self.project), -2.2];
        let (position, yaw) = at.map_or((default_position, 0.0), |at| (at.position.to_array(), at.yaw));
        match package.place(&mut self.project, id.clone(), position, yaw) {
            Ok(()) => {
                if let Some(editor) = &mut self.plc {
                    editor.equipment_added(&self.project, &id);
                }
                self.project.parts.last_mut().unwrap().name = entry.name;
                self.selection = Some(id);
                self.show_tags = false;
                self.edit();
            }
            Err(error) => self.set_error(Err(error)),
        }
    }

    fn add_product(&mut self, id: &str) {
        if let Some(spec) = self.project.product(id) {
            self.add_part(
                PartKind::Crate {
                    size: spec.size,
                    mass: spec.mass,
                },
                Some(id),
                None,
                None,
            );
        }
    }

    fn remove_part(&mut self, id: &str) -> bool {
        if self.session.runtime.handle.snapshot().running {
            return false;
        }
        let Some(mut disabled) = self.project.remove_part_with_report(id) else {
            return false;
        };
        if let Some(editor) = &mut self.plc {
            disabled.extend(editor.equipment_removed(id));
        }
        self.report_disabled_controllers(disabled);
        if self.selection.as_deref() == Some(id) {
            self.selection = None;
        }
        self.edit();
        true
    }

    fn report_disabled_controllers(&mut self, mut disabled: Vec<String>) {
        if disabled.is_empty() {
            return;
        }
        disabled.sort();
        disabled.dedup();
        let label = self.settings.language.text("Controllers disabled after binding removal");
        self.notice = Some((format!("{label} · {}", disabled.join(", ")), false));
    }

    fn workspace_tools(&mut self, ui: &mut Ui, snapshot: &Snapshot, frame: &eframe::Frame) {
        let language = self.settings.language;
        match self.workspace {
            Workspace::Physical => {
                ui.vertical(|ui| {
                    let previous = self.stand_ribbon;
                    let tabs = ui.horizontal(|ui| {
                        for (tab, label) in [
                            (StandRibbon::Simulation, "Simulation"),
                            (StandRibbon::Library, "Library"),
                            (StandRibbon::Experiment, "Experiment"),
                            (StandRibbon::Plc, "PLC"),
                            (StandRibbon::View, "View"),
                        ] {
                            if ribbon_tab(
                                ui,
                                language.text(label),
                                self.stand_ribbon == tab,
                                tab != StandRibbon::Library || !snapshot.running,
                            ) {
                                self.stand_ribbon = tab;
                                if tab==StandRibbon::Experiment { self.model.open_stand(None); }
                                if tab == StandRibbon::Library {
                                    self.open_library();
                                }
                            }
                        }
                    });
                    ribbon_rule(ui, tabs.response.rect);
                    if previous == StandRibbon::Library
                        && self.stand_ribbon != StandRibbon::Library
                        && matches!(self.dialog, Some(Dialog::Library(_)))
                    {
                        self.dialog = None;
                    }
                    ui.horizontal_top(|ui| self.stand_tools(ui, snapshot, frame));
                });
            }
            Workspace::Production => {
                ui.vertical(|ui| {
                    self.model.ribbon(ui, language);
                    ui.horizontal_top(|ui| {
                        if self.model.equipment_graph_visible() {
                            self.edit_tools(ui, snapshot.running);
                        }
                        self.model.ribbon_tools(
                            ui,
                            language,
                            &self.project,
                            !snapshot.running,
                            frame,
                        );
                    });
                });
            }
            Workspace::ProcessDiagram => {
                ui.vertical(|ui| {
                    let tabs = ui.horizontal(|ui| {
                        for (view, label) in [(false, "Diagram tools"), (true, "View")] {
                            if ribbon_tab(ui, language.text(label), self.diagram_view == view, true)
                            {
                                self.diagram_view = view;
                            }
                        }
                    });
                    ribbon_rule(ui, tabs.response.rect);
                    ui.horizontal_top(|ui| self.diagram_tools(ui));
                });
            }
        }
    }

    fn diagram_tools(&mut self, ui: &mut Ui) {
        use command_icons::Icon;
        use process_ui::{Tool, View};
        let language = self.settings.language;
        if self.diagram_view {
            ribbon_group(ui, language.text("View"), |ui| {
                let enabled = View::has_nodes(&self.project);
                if command_icons::icon_button(
                    ui,
                    Icon::ZoomOut,
                    language.text("Zoom out"),
                    language.text("Zoom out"),
                    enabled,
                    false,
                )
                .clicked()
                {
                    self.process.command(Tool::ZoomOut);
                }
                if command_icons::icon_button(
                    ui,
                    Icon::Fit,
                    language.text("Fit diagram"),
                    language.text("Fit diagram"),
                    enabled,
                    false,
                )
                .clicked()
                {
                    self.process.command(Tool::Fit);
                }
                if command_icons::icon_button(
                    ui,
                    Icon::ZoomIn,
                    language.text("Zoom in"),
                    language.text("Zoom in"),
                    enabled,
                    false,
                )
                .clicked()
                {
                    self.process.command(Tool::ZoomIn);
                }
                if command_icons::icon_button(
                    ui,
                    Icon::Grid,
                    language.text("Grid"),
                    language.text("Grid"),
                    true,
                    self.process.active(Tool::Grid),
                )
                .clicked()
                {
                    self.process.command(Tool::Grid);
                }
            });

            self.panel_tools(ui);
        } else {
            ribbon_group(ui, language.text("Diagram sheets"), |ui| {
                if ui
                    .selectable_label(
                        self.process.active(Tool::Sheets),
                        language.text("Diagram variants"),
                    )
                    .clicked()
                {
                    self.process.command(Tool::Sheets);
                }
            });
            let selected = View::has_selected_node(&self.project, self.selection.as_deref());
            ribbon_group(ui, language.text("Selected node"), |ui| {
                for (label, tool) in [
                    ("Diagram properties", Tool::Properties),
                    ("Water connections", Tool::Connections),
                ] {
                    if ui
                        .add_enabled(
                            selected,
                            egui::Button::selectable(
                                selected && self.process.active(tool),
                                language.text(label),
                            ),
                        )
                        .clicked()
                    {
                        self.process.command(tool);
                    }
                }
            });
        }
    }

    fn stand_tools(&mut self, ui: &mut Ui, snapshot: &Snapshot, frame: &eframe::Frame) {
        let language = self.settings.language;
        match self.stand_ribbon {
            StandRibbon::Simulation => {
                ribbon_group(ui, language.text("Simulation controls"), |ui| {
                    let (label, action, icon) = if snapshot.running {
                        ("Pause", Action::Pause, PlaybackIcon::Pause)
                    } else {
                        ("Run", Action::Run, PlaybackIcon::Play)
                    };
                    for (label, icon, action, enabled) in [
                        (label, icon, action, true),
                        (
                            "Step",
                            PlaybackIcon::Step,
                            Action::Step(1),
                            !snapshot.running,
                        ),
                        ("Reset", PlaybackIcon::Reset, Action::Reset, true),
                    ] {
                        if playback_button(ui, language.text(label), icon, enabled).clicked() {
                            self.action(action);
                        }
                    }
                    let hint = language.text("Playback speed range");
                    let input = ui
                        .add(
                            egui::TextEdit::singleline(&mut self.speed_input)
                                .desired_width(47.0)
                                .hint_text("1"),
                        )
                        .on_hover_text(hint);
                    let mut speed = (input.lost_focus()
                        || (input.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))))
                    .then(|| self.speed_input.trim().replace(',', ".").parse::<f64>());
                    ui.label("×");
                    egui::ComboBox::from_id_salt("simulation-speed")
                        .width(13.0)
                        .selected_text("")
                        .show_ui(ui, |ui| {
                            for preset in PLAYBACK_SPEEDS {
                                if ui
                                    .selectable_label(
                                        self.playback_speed == preset,
                                        format!("{preset}×"),
                                    )
                                    .clicked()
                                {
                                    speed = Some(Ok(preset));
                                }
                            }
                        })
                        .response
                        .on_hover_text(hint);
                    if let Some(speed) = speed {
                        match speed
                            .ok()
                            .filter(|s| crate::sim::PLAYBACK_SPEED_RANGE.contains(s))
                        {
                            Some(speed) if speed != self.playback_speed => {
                                let result = self
                                    .session
                                    .runtime
                                    .handle
                                    .execute(Action::PlaybackSpeed(speed));
                                if result.is_ok() {
                                    self.playback_speed = speed;
                                }
                                self.set_error(result);
                            }
                            None => self.set_error(Err(anyhow!(hint.to_owned()))),
                            _ => {}
                        }
                        self.speed_input = self.playback_speed.to_string();
                    }
                });
                self.edit_tools(ui, snapshot.running);
                if self.uses_dwsim() || self.project.parts.iter().any(|part| {
                    crate::project::water_model::is_liquid_apparatus(&part.kind)
                }) {
                    self.water_solver_controls(ui, frame, snapshot.running);
                }

            }
            StandRibbon::Experiment => {
                ribbon_group(ui, language.text("Results"), |ui| {
                    if ui
                        .button(language.text("Open in planning"))
                        .on_hover_text(language.text(
                            "Review the recorded measurements and transfer them to the plan",
                        ))
                        .clicked()
                    {
                        self.model.review_measurements();
                    }
                });
                ribbon_hint(
                    ui,
                    language.text("Choose what to record and press Run testbed experiment. To edit the scene, return to the Simulation tab."),
                );
            }
            StandRibbon::View => {
                self.panel_tools(ui);
                ribbon_group(ui, language.text("View"), |ui| {
                    ui.checkbox(&mut self.layers.layout, language.text("Layout conflicts"));
                    ui.checkbox(&mut self.layers.routes, language.text("Staff routes"));
                    ui.checkbox(&mut self.layers.zones, language.text("Guard perimeter"))
                        .on_hover_text(language.text("Advisory only. Not a safety assessment."));
                });
            }
            StandRibbon::Library => {
                ribbon_group(ui, language.text("Element categories"), |ui| {
                    let active = match self.dialog.as_ref() {
                        Some(Dialog::Library(library)) => Some(library.category()),
                        _ => None,
                    };
                    for category in std::iter::once(None).chain(library::Category::ALL.map(Some)) {
                        let label = category.map_or("All elements", library::Category::label);
                        if ui
                            .add_enabled(
                                !snapshot.running,
                                egui::Button::selectable(
                                    active == Some(category),
                                    language.text(label),
                                ),
                            )
                            .clicked()
                        {
                            self.open_library();
                            if let Some(Dialog::Library(library)) = &mut self.dialog {
                                library.set_category(category);
                            }
                        }
                    }
                });
                ribbon_group(ui, language.text("Import"), |ui| {
                    let label = language.text("Import 3D model…");
                    if command_icons::button(
                        ui,
                        command_icons::Icon::Import,
                        label,
                        label,
                        !snapshot.running,
                    )
                    .clicked()
                        && let Some(path) = file_dialog(frame, label, self.path.as_deref())
                            .add_filter(
                                language.text("STEP (.step, .stp), OBJ or STL"),
                                &["step", "stp", "obj", "stl"],
                            )
                            .pick_file()
                    {
                        self.dialog = Some(Dialog::Import(ImportProduct::new(path)));
                    }
                    if ui
                        .add_enabled(
                            !snapshot.running,
                            egui::Button::new(language.text("Import equipment…")),
                        )
                        .clicked()
                        && let Some(path) = file_dialog(
                            frame,
                            language.text("Import equipment…"),
                            self.path.as_deref(),
                        )
                        .add_filter("Factory Sim", &["factory"])
                        .pick_file()
                    {
                        self.notice = self
                            .import_equipment(&path)
                            .err()
                            .map(|error| (format!("{error:#}"), true));
                    }
                });
            }
            StandRibbon::Plc => {
                let editor = self
                    .plc
                    .get_or_insert_with(|| plc_ui::Editor::new(&self.project));
                ribbon_group(ui, language.text("PLC connections"), |ui| {
                    for section in plc_ui::Section::ALL {
                        ui.selectable_value(
                            &mut editor.section,
                            section,
                            language.text(section.label()),
                        );
                    }
                });
                let mut apply = false;
                let mut discard = false;
                ribbon_group(ui, language.text("Setup"), |ui| {
                    apply = ui
                        .add_enabled(
                            !snapshot.running,
                            egui::Button::new(language.text("Apply profiles")),
                        )
                        .on_hover_text(language.text("Applying profiles restarts the simulation."))
                        .clicked();
                    discard = ui.button(language.text("Discard changes")).clicked();
                });
                if apply {
                    let result = (|| {
                        let mut simulation = editor.prepare(&self.project)?;
                        simulation.select_dwsim(self.dwsim_worker.clone());
                        let project = simulation.project.clone();
                        let session = Session::from_simulation(simulation, false)?;
                        session
                            .runtime
                            .handle
                            .execute(Action::PlaybackSpeed(self.playback_speed))?;
                        Ok::<_, anyhow::Error>((project, session))
                    })();
                    match result {
                        Ok((project, session)) => {
                            self.project = project;
                            self.session = session;
                            self.dirty = false;
                            editor.error = None;
                            if !matches!(editor.section, plc_ui::Section::Embedded | plc_ui::Section::ProjectSignals) {
                                editor.section = plc_ui::Section::Status;
                            }
                            self.note_scene_change();
                        }
                        Err(error) => editor.error = Some(format!("{error:#}")),
                    }
                } else if discard {
                    self.plc = Some(plc_ui::Editor::new(&self.project));
                }
            }
        }
    }

    fn set_instructor_view(&mut self, view: InstructorView) {
        if view != self.project.instructor_view {
            self.project.instructor_view = view;
            self.history_base.instructor_view = view;
            self.unsaved = true;
        }
    }

    fn show_full_view(&mut self) {
        self.panels = [PanelVisibility::on_open(InstructorView::SHOW_ALL); 2];
        self.show_fault_settings = true;
        self.show_tags = true;
    }

    fn panels(&mut self) -> &mut PanelVisibility {
        &mut self.panels[usize::from(self.workspace == Workspace::ProcessDiagram)]
    }

    fn panel_tools(&mut self, ui: &mut Ui) {
        let language = self.settings.language;
        let panels = self.panels();
        ribbon_group(ui, language.text("Panels"), |ui| {
            for panel in [SidePanel::Scene, SidePanel::Inspector] {
                let visible = panels.get(panel);
                if ui
                    .selectable_label(visible, language.text(panel.label()))
                    .clicked()
                {
                    panels.set(panel, !visible);
                }
            }
        });
    }

    fn can_remove_selection(&self, running: bool) -> bool {
        self.workspace == Workspace::Physical
            && self.stand_ribbon != StandRibbon::Plc
            && !running
            && self.selection.is_some()
            && self
                .dialog
                .as_ref()
                .is_none_or(|dialog| matches!(dialog, Dialog::Library(_)))
    }

    fn remove_selection(&mut self, running: bool) {
        if self.can_remove_selection(running)
            && let Some(id) = self.selection.clone()
        {
            self.object_drag = None;
            if self.project.robots.contains_key(&id) {
                self.set_stand_robot(id, None);
            } else {
                self.remove_part(&id);
            }
        }
    }

    fn clipboard_enabled(&mut self, running: bool) -> (bool, bool) {
        match self.workspace {
            Workspace::Physical if !running && self.stand_ribbon != StandRibbon::Plc => (
                self.selection.is_some(),
                matches!(self.clipboard, Some(EquipmentCopy::Stand(_))),
            ),
            Workspace::Production if self.model.equipment_graph_visible() => (
                self.model.has_selected_equipment(),
                matches!(self.clipboard, Some(EquipmentCopy::Planning(_))),
            ),
            _ => (false, false),
        }
    }

    fn copy_equipment(&mut self, ctx: &egui::Context, cut: bool) {
        let copy = match self.workspace {
            Workspace::Physical => self
                .selection
                .as_deref()
                .and_then(|id| self.project.copy_part(id))
                .map(EquipmentCopy::Stand),
            Workspace::Production => self.model.copy_equipment().map(EquipmentCopy::Planning),
            _ => None,
        };
        if let Some(copy) = copy {
            if cut {
                match self.workspace {
                    Workspace::Physical => {
                        let Some(id) = self.selection.clone() else {
                            return;
                        };
                        if !self.remove_part(&id) {
                            return;
                        }
                        self.object_drag = None;
                    }
                    Workspace::Production => {
                        if let Err(error) = self.model.remove_selected_equipment() {
                            self.set_error(Err(error));
                            return;
                        }
                    }
                    _ => return,
                }
            }
            if let Ok(text) = serde_json::to_string(&copy) {
                ctx.copy_text(text);
            }
            self.clipboard = Some(copy);
        }
    }

    fn paste_equipment(&mut self) {
        let result = match (&self.clipboard, self.workspace) {
            (Some(EquipmentCopy::Stand(copy)), Workspace::Physical) => {
                self.project.with_pasted_part(copy).map(|(project, id)| {
                    if let Some(editor) = &mut self.plc {
                        editor.equipment_added(&project, &id);
                    }
                    self.project = project;
                    self.selection = Some(id);
                    self.show_tags = false;
                    self.object_drag = None;
                    self.edit();
                })
            }
            (Some(EquipmentCopy::Planning(copy)), Workspace::Production) => {
                self.model.paste_equipment(copy)
            }
            _ => return,
        };
        self.set_error(result);
    }

    fn clipboard_buttons(&mut self, ui: &mut Ui, running: bool) {
        use command_icons::{Icon, button};
        let lang = self.settings.language;
        let (copy, paste) = self.clipboard_enabled(running);
        let label = lang.text("Cut");
        if button(ui, Icon::Cut, label, &format!("{label} · Ctrl+X"), copy).clicked() {
            self.copy_equipment(ui.ctx(), true);
        }
        let label = lang.text("Copy");
        if button(ui, Icon::Copy, label, &format!("{label} · Ctrl+C"), copy).clicked() {
            self.copy_equipment(ui.ctx(), false);
        }
        let label = lang.text("Paste");
        if button(ui, Icon::Paste, label, &format!("{label} · Ctrl+V"), paste).clicked() {
            self.paste_equipment();
        }
    }

    fn clipboard_shortcuts(&mut self, ui: &Ui, running: bool) {
        if ui.ctx().text_edit_focused()
            || ui.ctx().any_popup_open()
            || self
                .dialog
                .as_ref()
                .is_some_and(|d| !matches!(d, Dialog::Library(_)))
        {
            return;
        }
        let (copy, paste) = self.clipboard_enabled(running);
        let requested = ui.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Cut if copy => Some(egui::Key::X),
                egui::Event::Copy if copy => Some(egui::Key::C),
                egui::Event::Paste(text)
                    if paste
                        && self
                            .clipboard
                            .as_ref()
                            .and_then(|c| serde_json::to_string(c).ok())
                            .as_ref()
                            == Some(text) =>
                {
                    Some(egui::Key::V)
                }
                egui::Event::Key {
                    key,
                    pressed: true,
                    repeat: false,
                    modifiers,
                    ..
                } if modifiers.command_only() => match key {
                    egui::Key::C | egui::Key::X if copy => Some(*key),
                    egui::Key::V if paste => Some(*key),
                    _ => None,
                },
                _ => None,
            })
        });
        match requested {
            Some(egui::Key::X) => self.copy_equipment(ui.ctx(), true),
            Some(egui::Key::C) => self.copy_equipment(ui.ctx(), false),
            Some(egui::Key::V) => self.paste_equipment(),
            _ => {}
        }
    }

    fn edit_tools(&mut self, ui: &mut Ui, running: bool) {
        use command_icons::{Icon, button};
        let language = self.settings.language;
        ribbon_group(ui, language.text("Edit"), |ui| {
            self.clipboard_buttons(ui, running);
            let label = language.text("Remove object");
            if button(
                ui,
                Icon::Delete,
                label,
                &if self.workspace == Workspace::Production {
                    label.to_owned()
                } else {
                    format!("{label} · Delete")
                },
                if self.workspace == Workspace::Production {
                    self.model.can_remove_graph_selection()
                } else {
                    self.can_remove_selection(running)
                },
            )
            .clicked()
            {
                if self.workspace == Workspace::Production {
                    let result = self.model.remove_selected_equipment();
                    self.set_error(result);
                } else {
                    self.remove_selection(running);
                }
            }
        });
    }

    fn open_library(&mut self) {
        if !matches!(self.dialog, Some(Dialog::Library(_))) {
            self.dialog = Some(Dialog::Library(library::Library::new(
                &self.project,
                self.settings.language,
            )));
        }
    }

    fn project_path_text(&self, fallback: &str) -> String {
        self.path
            .as_ref()
            .map_or_else(|| fallback.to_owned(), |path| path.display().to_string())
    }

    fn has_project_changes(&self) -> bool {
        self.unsaved || self.model.has_unsaved_draft()
    }

    fn save_project_command(&mut self, save_as: bool, frame: &eframe::Frame) -> bool {
        let path = if !save_as && let Some(path) = &self.path {
            path.clone()
        } else {
            let current = self.path.as_deref().unwrap_or(Path::new("line.factory"));
            let dialog = file_dialog(
                frame,
                self.settings.language.text("Save project as"),
                Some(current),
            )
            .add_filter("Factory Sim", &["factory"])
            .set_file_name(current.file_name().unwrap_or_default().to_string_lossy());
            let Some(path) = dialog.save_file() else {
                return false;
            };
            path.with_extension("factory")
        };
        match self.save_project(&path) {
            Ok(()) => true,
            Err(error) => {
                self.notice = Some((format!("{}: {error:#}", path.display()), true));
                false
            }
        }
    }

    fn save_project(&mut self, path: &Path) -> Result<()> {
        if let Some(robot)=&mut self.robot {robot.save(path)?;self.path=Some(path.to_owned());self.unsaved=false;return Ok(());}
        self.hydrate_project()?;
        let include_model =
            self.workspace == Workspace::Production || self.model.has_unsaved_draft();
        let mut document = self.project.clone();
        if self.path.as_deref() == Some(path) && path.exists() {
            document.preserve_design_data_from(path)?;
        }
        if include_model {
            document.production_model = Some(self.model.project_model()?);
        }
        document.save(path)?;
        self.project.design_data = document.design_data;
        self.project.production_model = document.production_model;
        if include_model {
            self.model.mark_draft_saved();
        }
        self.path = Some(path.to_owned());
        self.unsaved = false;
        self.notice = Some((self.settings.language.text("Project saved").into(), false));
        Ok(())
    }

    fn switch_workspace(&mut self, next: Workspace) {
        if next == self.workspace {
            return;
        }
        if matches!(self.dialog, Some(Dialog::Library(_))) {
            self.dialog = None;
        }
        self.object_drag = None;
        if next == Workspace::ProcessDiagram {
            self.testbed_selection
                .enter_diagram(&self.project, &mut self.selection);
        } else if self.workspace == Workspace::ProcessDiagram {
            self.testbed_selection
                .leave_diagram(&self.project, &mut self.selection);
        }
        self.workspace = next;
    }

    fn left(&mut self, ui: &mut Ui, running: bool) {
        let language = self.settings.language;
        if editor_ui::equipment_heading(ui, language) {
            self.panels().scene = false;
        }
        match editor_ui::scene_list(
            ui,
            language,
            &self.project,
            self.selection.as_deref(),
            running,
            self.workspace == Workspace::ProcessDiagram,
        ) {
            Some(editor_ui::SceneAction::Select(id)) => {
                editor_ui::select_object(&mut self.selection, &mut self.show_tags, Some(id));
            }
            Some(editor_ui::SceneAction::Remove(id)) => {
                if self.project.robots.contains_key(&id) {
                    self.set_stand_robot(id, None);
                } else {
                    self.remove_part(&id);
                }
            }
            None => {}
        }
    }

    fn right(&mut self, ui: &mut Ui, snapshot: &Snapshot) {
        let language = self.settings.language;
        if editor_ui::inspector_heading(ui, language, &mut self.show_tags, true) {
            self.panels().inspector = false;
        }
        ui.checkbox(
            &mut self.show_fault_settings,
            language.text("Show fault settings"),
        );
        let properties = egui::ScrollArea::vertical().id_salt((self.show_tags, &self.selection));
        properties.show(ui, |ui| {
            if self.show_tags {
                if self.workspace == Workspace::ProcessDiagram
                    && !process_ui::View::has_nodes(&self.project)
                {
                    ui.label(language.text("No tags available"));
                    return;
                }
                if self.dirty {
                    for tag in self.project.tags().values() {
                        if self.workspace != Workspace::ProcessDiagram
                            || process_ui::displays_tag(&self.project, &tag.id)
                        {
                            self.tag_row(ui, tag, snapshot);
                        }
                    }
                } else {
                    for state in snapshot.tags.values() {
                        if self.workspace != Workspace::ProcessDiagram
                            || process_ui::displays_tag(&self.project, &state.tag.id)
                        {
                            self.tag_row(ui, &state.tag, snapshot);
                        }
                    }
                }
                return;
            }
            let Some(id) = self.selection.clone() else {
                ui.label(
                    RichText::new(
                        language.text(
                            "Select a scene object to edit its properties and watch its tags.",
                        ),
                    )
                    .color(MUTE),
                );
                return;
            };
            if let Some(robot) = self.project.robots.get(&id) {
                if let Some(r) = self.teaching.panel(ui, language, &id, robot, snapshot) {
                    self.set_stand_robot(id, Some(r));
                }
                return;
            }
            let Some(index) = self.project.parts.iter().position(|part| part.id == id) else {
                return;
            };
            if let Some(part) = ui
                .push_id(&id, |ui| {
                    inspector::properties(ui, language, &self.project, index, !snapshot.running)
                })
                .inner
            {
                match self.project.replace_part(index, part) {
                    Ok((removed, mut disabled)) => {
                        if !removed.is_empty() && let Some(editor) = &mut self.plc {
                            disabled.extend(editor.remove_bindings(|tag| removed.contains(tag)));
                        }
                        self.report_disabled_controllers(disabled);
                        self.edit();
                    }
                    Err(error) => self.set_error(Err(error)),
                }
            }
            ui.separator();
            if self.workspace == Workspace::Physical
                && let Some(pipes) =
                    inspector::pipes(ui, language, &self.project, &id, !snapshot.running)
            {
                self.update_pipes(pipes);
            }
            let prefix = format!("{id}.");
            for (tag_id, tag) in self.project.tags().range(prefix.clone()..) {
                if !tag_id.starts_with(&prefix) {
                    break;
                }
                self.tag_row(ui, tag, snapshot);
            }
        });
    }

    fn tag_row(&mut self, ui: &mut Ui, tag: &Tag, snapshot: &Snapshot) {
        let language = self.settings.language;
        let state = snapshot.tags.get(&tag.id);
        let live = state.map_or(tag.default, |state| state.value);
        let mut value = live;
        let mut enabled = tag.direction == Direction::Actuator;
        if self.dirty {
            enabled = false;
        }
        ui.push_id(&tag.id, |ui| {
            ui.horizontal(|ui| {
                match inspector::named_tag(ui, language, &self.project, tag, false) {
                    Some(inspector::TagNameAction::Rename(rename)) => {
                        self.tag_rename = Some(rename)
                    }
                    Some(inspector::TagNameAction::RestoreDefault(id)) => {
                        self.update_tag_name(&id, None)
                    }
                    None => {}
                }
                if state.is_some_and(|state| state.quality == Quality::Stale) {
                    ui.label(RichText::new(language.text("Stale")).color(WARN));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_enabled_ui(enabled, |ui| inspector::tag_input(ui, tag, &mut value));
                });
            });
            if value != live {
                let result = self
                    .session
                    .runtime
                    .handle
                    .execute(Action::Write(vec![(tag.id.clone(), value)]));
                self.set_error(result);
            }
            if self.show_fault_settings
                && let Some(fault) = fault_ui::editor(
                    ui,
                    language,
                    tag,
                    self.project.signal_faults.get(&tag.id).copied(),
                )
            {
                let result = if self.dirty {
                    Ok(())
                } else {
                    self.session
                        .runtime
                        .handle
                        .execute(Action::SetSignalFault(tag.id.clone(), fault))
                };
                if result.is_ok() {
                    if let Some(fault) = fault {
                        self.project.signal_faults.insert(tag.id.clone(), fault);
                    } else {
                        self.project.signal_faults.remove(&tag.id);
                    }
                    self.note_scene_change();
                }
                self.set_error(result);
            }
        });
    }

    fn update_tag_name(&mut self, id: &str, name: Option<String>) {
        let result = (|| {
            if !self.dirty {
                self.session
                    .runtime
                    .handle
                    .execute(Action::SetTagName(id.to_owned(), name.clone()))?;
            }
            if self.project.set_tag_name(id, name.as_deref())? {
                self.note_scene_change();
            }
            Ok(())
        })();
        self.set_error(result);
    }

    fn bottom(&mut self, ui: &mut Ui, snapshot: &Snapshot) {
        let language = self.settings.language;
        ui.horizontal(|ui| {
            let (label, color) = if snapshot.running {
                (language.text("Running"), ACCENT)
            } else {
                (language.text("Paused"), WARN)
            };
            let (indicator, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
            ui.painter().circle_filled(indicator.center(), 3.0, color);
            ui.label(RichText::new(label).color(color));
            ui.separator();
            ui.label(
                RichText::new(format!(
                    "{:.2} {}     {HZ} {}     {}: {}",
                    snapshot.elapsed_seconds,
                    language.text("s"),
                    language.text("Hz"),
                    language.text("Parcels"),
                    snapshot.parcels.len()
                ))
                .color(MUTE),
            );
            if self
                .project
                .parts
                .iter()
                .any(|part| matches!(part.kind, PartKind::Staff { .. } | PartKind::Machine { .. }))
                && let Some(time) = snapshot.calendar_time
            {
                ui.label(format!(
                    "{} {}",
                    language.weekday(time.weekday()),
                    time.format("%Y-%m-%d %H:%M:%S")
                ));
            }
            if let Some((fps, hz)) = self.rates.measured {
                ui.label(
                    RichText::new(format!(
                        "{fps:.0} FPS · {hz:.0} {}",
                        language.text("sim Hz")
                    ))
                    .color(MUTE),
                );
            }
            if self.dirty && ui.button(language.text("Apply changes")).clicked() {
                let res = self.apply_edits();
                self.set_error(res);
            }
            if let Some((message, is_error)) = &self.notice {
                let text = if *is_error {
                    language.error(message)
                } else {
                    language.text(message).to_owned()
                };
                ui.label(RichText::new(text).color(if *is_error { WARN } else { ACCENT }));
                if ui.small_button("×").clicked() {
                    self.notice = None;
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(self.backend.label()).color(MUTE))
                    .on_hover_text(&self.gpu);
            });
        });
    }

    fn import_equipment(&mut self, path: &Path) -> Result<()> {
        let bytes = fs::read(path).with_context(|| format!("read {}", path.display()))?;
        let package = crate::project::equipment_package::EquipmentPackage::from_factory(&bytes)
            .with_context(|| format!("parse {}", path.display()))?;
        let (project, id) = package.place_in_scene(&self.project)?;
        if let Some(editor) = &mut self.plc {
            editor.equipment_added(&project, &id);
        }
        self.project = project;
        self.selection = Some(id);
        self.show_tags = false;
        self.object_drag = None;
        self.dialog = None;
        self.edit();
        Ok(())
    }

    fn dialogs(&mut self, ctx: &egui::Context, snapshot: &Snapshot) {
        let language = self.settings.language;
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        let mut open = true;
        let mut done = false;
        match &mut dialog {
            Dialog::Library(catalog) => {
                if snapshot.running {
                    done = true;
                } else {
                    let choice = egui::Window::new(language.text("Element library"))
                        .open(&mut open)
                        .default_pos(ctx.content_rect().min + egui::vec2(28.0, 123.0))
                        .default_width(610.0)
                        .show(ctx, |ui| catalog.ui(ui, &self.project, snapshot, language))
                        .and_then(|response| response.inner.flatten());
                    match choice {
                        Some(library::Choice::Equipment(entry)) => {
                            self.place_library_entry(entry, None)
                        }
                        Some(library::Choice::PlaceRobot(Ok(arm))) => {
                            self.teaching.begin_place(arm);
                            done = true;
                        }
                        Some(library::Choice::PlaceRobot(Err(error))) => {
                            self.notice = Some((error, true))
                        }
                        Some(library::Choice::OpenModel(path)) => {
                            self.open_robot_template = Some(path);
                            done = true;
                        }
                        None => {}
                    }
                }
            }
            Dialog::Import(import) => {
                let product = egui::Window::new(language.text("Import 3D product"))
                    .open(&mut open)
                    .resizable(false)
                    .default_width(440.0)
                    .show(ctx, |ui| import.show(ui, !snapshot.running, language))
                    .and_then(|response| response.inner)
                    .flatten();
                if let Some(product) = product {
                    let id = (1..)
                        .map(|number| format!("product-{number}"))
                        .find(|id| !self.project.products.contains_key(id))
                        .unwrap();
                    self.project.products.insert(id.clone(), product);
                    self.add_product(&id);
                    done = true;
                }
            }
        }
        if open && !done {
            self.dialog = Some(dialog);
        }
    }
}

impl Studio {
    fn hydrate_project(&mut self) -> Result<()> {
        let Some(bytes) = &self.deferred_project else {
            return Ok(());
        };
        let mut reader = crate::factory::Reader::new(bytes)?;
        let mut project = Project::from_document(reader.content()?)?;
        project.instructor_view = self.project.instructor_view;
        project.library_allowlist.clone_from(&self.project.library_allowlist);
        project.validate()?;
        let session = Self::build_session(project.clone(), self.dwsim_worker.as_deref())?;
        self.history_base = project.clone();
        self.project = project;
        self.session = session;
        self.deferred_project = None;
        Ok(())
    }
    fn ui(&mut self, ui: &mut Ui, shortcuts_enabled: bool, frame: &eframe::Frame) {
        if let Some(robot)=&mut self.robot {
            let changed=egui::CentralPanel::default().show(ui,|ui|robot.ui(ui,self.settings.language)).inner;
            self.unsaved |= changed;
            if let Some((message,_))=&self.notice {ui.label(message);}
            return;
        }
        let shortcuts_enabled = shortcuts_enabled && self.tag_rename.is_none();
        let language = self.settings.language;
        let snapshot = self.session.runtime.handle.snapshot();
        if !ui.input(|input| input.pointer.any_down()) {
            self.record_scene_history();
        }
        let model_before_ribbon = (self.workspace == Workspace::Production)
            .then(|| self.model.scenario_text().to_owned());
        if shortcuts_enabled {
            self.clipboard_shortcuts(ui, snapshot.running);
        }
        egui::Panel::top("workspace-selector")
            .exact_size(90.0)
            .show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    ui.set_min_height(WORKSPACE_RIBBON_HEIGHT);
                    let response = ui
                        .allocate_ui_with_layout(
                            egui::vec2(WORKSPACE_TRIGGER_WIDTH, WORKSPACE_RIBBON_HEIGHT),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                ui.add_space(
                                    (WORKSPACE_RIBBON_HEIGHT - WORKSPACE_TRIGGER_HEIGHT) / 2.0,
                                );
                                workspace_card(ui, self.workspace, language, false, true)
                            },
                        )
                        .inner;
                    egui::Popup::menu(&response).show(|ui| {
                        for workspace in [
                            Workspace::Physical,
                            Workspace::Production,
                            Workspace::ProcessDiagram,
                        ] {
                            if workspace_card(
                                ui,
                                workspace,
                                language,
                                self.workspace == workspace,
                                false,
                            )
                            .clicked()
                            {
                                self.switch_workspace(workspace);
                                ui.close();
                            }
                        }
                    });
                    ui.separator();
                    ui.scope(|ui| {
                        ui.style_mut().always_scroll_the_only_direction = true;
                        egui::ScrollArea::horizontal()
                            .id_salt(("workspace-tools", self.workspace.label(), self.stand_ribbon))
                            .max_height(WORKSPACE_RIBBON_HEIGHT)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                ui.horizontal_top(|ui| {
                                    self.workspace_tools(ui, &snapshot, frame);
                                });
                            });
                    });
                });
            });
        if self.workspace != Workspace::ProcessDiagram {
            self.process.cancel_drag();
        }
        let on_stand = self.workspace==Workspace::Physical && self.stand_ribbon==StandRibbon::Experiment;
        if self.deferred_project.is_some() && (self.workspace!=Workspace::Production || !self.model.calculation_only()) && let Err(e)=self.hydrate_project(){
            self.workspace=Workspace::Production;self.model.open_calculation();self.notice=Some((format!("{e:#}"),true));return;
        }
        if self.workspace == Workspace::Production || on_stand {
            let paused = !snapshot.running;
            let before =
                model_before_ribbon.unwrap_or_else(|| self.model.scenario_text().to_owned());
            let change = egui::CentralPanel::default()
                .show(ui, |ui| {
                    self.model.ui(
                        ui,
                        language,
                        &mut self.project,
                        paused,
                        frame,
                        on_stand,
                        self.settings.replication_workers,
                    )
                })
                .inner;
            if self.model.stand_requested {
                self.model.stand_requested=false;
                self.workspace=Workspace::Physical;
                self.stand_ribbon=StandRibbon::Experiment;
            } else if on_stand && self.model.left_stand() {
                self.workspace=Workspace::Production;
                self.stand_ribbon=StandRibbon::Simulation;
            }
            match change {
                route_editor_ui::SceneChange::None => {}
                route_editor_ui::SceneChange::Document => self.note_scene_change(),
                route_editor_ui::SceneChange::Physical => {
                    self.edit();
                    self.record_scene_history();
                    ui.ctx().request_repaint();
                }
            }
            if before != self.model.scenario_text() {
                self.history.record(
                    EditSnapshot::Model(before),
                    EditSnapshot::Model(self.model.scenario_text().into()),
                );
            }
            self.dialogs(ui.ctx(), &snapshot);
            if let Some((message, error)) = &self.notice {
                let mut dismiss = false;
                egui::Area::new(egui::Id::unique("production-project-feedback"))
                    .anchor(egui::Align2::RIGHT_BOTTOM, [-10.0, -10.0])
                    .show(ui.ctx(), |ui| {
                        egui::Frame::popup(ui.style()).show(ui, |ui| {
                            ui.horizontal(|ui| {
                                if *error {
                                    ui.colored_label(WARN, language.error(message));
                                } else {
                                    ui.colored_label(TEXT, message);
                                }
                                dismiss = ui.button("×").clicked();
                            });
                        });
                    });
                if dismiss {
                    self.notice = None;
                }
            }
            return;
        }
        if self.workspace == Workspace::Physical && self.stand_ribbon == StandRibbon::Plc {
            egui::Panel::bottom("status")
                .exact_size(31.0)
                .show(ui, |ui| self.bottom(ui, &snapshot));
            egui::CentralPanel::default().show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    let editor = self
                        .plc
                        .get_or_insert_with(|| plc_ui::Editor::new(&self.project));
                    editor.show(
                        ui,
                        &self.project,
                        &snapshot,
                        &mut self.session,
                        self.dirty,
                        self.settings.language,
                    );
                });
            });
            self.dialogs(ui.ctx(), &snapshot);
            ui.ctx().request_repaint_after(Duration::from_millis(150));
            return;
        }
        let frame_start = Instant::now();
        self.rates.sample(&snapshot, frame_start);
        egui::Panel::bottom("status")
            .exact_size(31.0)
            .show(ui, |ui| self.bottom(ui, &snapshot));
        let panels = *self.panels();
        if panels.scene {
            egui::Panel::left("scene")
                .default_size(205.0)
                .min_size(168.0)
                .show(ui, |ui| self.left(ui, snapshot.running));
        }
        if panels.inspector {
            egui::Panel::right("inspector")
                .default_size(285.0)
                .min_size(224.0)
                .show(ui, |ui| self.right(ui, &snapshot));
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                if self.workspace == Workspace::ProcessDiagram {
                    self.object_drag = None;
                    let mut edit = self.process.show(
                        ui,
                        &self.project,
                        (!self.dirty).then_some(snapshot.as_ref()),
                        self.selection.as_deref(),
                        !snapshot.running && self.dialog.is_none(),
                        self.settings.language,
                    );
                    if edit.apply_diagram(&mut self.project) {
                        self.note_scene_change();
                    }
                    if let Some(selection) = edit.selection {
                        editor_ui::select_object(
                            &mut self.selection,
                            &mut self.show_tags,
                            selection,
                        );
                    }
                    if let Some(pipes) = edit.pipes {
                        self.update_pipes(pipes);
                    }
                    return;
                }
                let interaction = viewport::draw(
                    ui,
                    self.settings.language,
                    &mut self.camera,
                    self.settings.graphics_quality,
                    self.layers,
                    &self.project,
                    &snapshot,
                    self.selection.as_deref(),
                    self.dirty,
                    !snapshot.running
                        && (self.dialog.is_none()
                            || matches!(self.dialog, Some(Dialog::Library(_)))),
                    &mut self.object_drag,
                    &mut self.teaching,
                );
                if let Some((id, robot)) = self.teaching.change.take() {
                    self.set_stand_robot(id, Some(robot));
                }
                if let Some((entry, at)) = interaction.library_drop {
                    self.place_library_entry(entry, Some(at));
                }
                if let Some(selection) = interaction.selection {
                    editor_ui::select_object(&mut self.selection, &mut self.show_tags, selection);
                }
                if let Some((id, movement)) = interaction.movement
                    && let Some(index) = self.project.parts.iter().position(|part| {
                        part.id == id
                            && (part.position != movement.position.to_array()
                                || part.yaw != movement.yaw)
                    })
                {
                    self.project
                        .move_part(index, movement.position.to_array(), movement.yaw);
                    self.edit();
                }
            });
        self.dialogs(ui.ctx(), &snapshot);
        if let Some((id, name)) =
            inspector::rename_tag_dialog(ui.ctx(), language, &mut self.tag_rename)
        {
            self.update_tag_name(&id, Some(name));
        }
        let ctx = ui.ctx();
        if shortcuts_enabled
            && self.can_remove_selection(snapshot.running)
            && !ctx.text_edit_focused()
            && !ctx.any_popup_open()
            && ctx.input_mut(|input| {
                input.modifiers.is_none()
                    && input.consume_key(egui::Modifiers::NONE, egui::Key::Delete)
            })
        {
            self.remove_selection(snapshot.running);
            ctx.request_repaint();
        }
        if snapshot.running {
            if let Some(fps) = self.fps_limit {
                let frame = Duration::from_secs_f64(1.0 / f64::from(fps));
                ui.ctx()
                    .request_repaint_after(frame.saturating_sub(frame_start.elapsed()));
            } else {
                ui.ctx().request_repaint();
            }
        } else {
            ui.ctx().request_repaint_after(Duration::from_millis(150));
        }
    }
}

enum PlaybackIcon {
    Play,
    Pause,
    Step,
    Reset,
}

fn playback_button(ui: &mut Ui, label: &str, icon: PlaybackIcon, enabled: bool) -> egui::Response {
    let mut button = egui::Button::new("")
        .min_size(egui::vec2(34.0, 32.0))
        .corner_radius(3)
        .stroke(egui::Stroke::NONE);
    let primary = matches!(icon, PlaybackIcon::Play | PlaybackIcon::Pause);
    if primary {
        button = button
            .min_size(egui::vec2(81.0, 32.0))
            .fill(editor_ui::PRIMARY);
    }
    let response = ui.add_enabled(enabled, button);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    let color = ui.style().interact(&response).fg_stroke.color;
    let color = if primary {
        Color32::WHITE
    } else if enabled {
        color
    } else {
        color.gamma_multiply(0.5)
    };
    let stroke = egui::Stroke::new(1.8, color);
    let center = if primary {
        ui.painter().text(
            response.rect.left_center() + egui::vec2(30.0, 0.0),
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::proportional(13.0),
            color,
        );
        response.rect.left_center() + egui::vec2(16.0, 0.0)
    } else {
        response.rect.center()
    };
    let point = |x, y| center + egui::vec2(x, y);
    let painter = ui.painter();

    match icon {
        PlaybackIcon::Play | PlaybackIcon::Step => {
            let stepping = matches!(icon, PlaybackIcon::Step);
            let offset = if stepping { -2.0 } else { 0.0 };
            painter.add(egui::Shape::convex_polygon(
                vec![
                    point(-4.5 + offset, -6.0),
                    point(5.5 + offset, 0.0),
                    point(-4.5 + offset, 6.0),
                ],
                color,
                egui::Stroke::NONE,
            ));
            if stepping {
                painter.line_segment([point(6.0, -6.0), point(6.0, 6.0)], stroke);
            }
        }
        PlaybackIcon::Pause => {
            for x in [-5.0, 1.5] {
                painter.rect_filled(
                    egui::Rect::from_min_max(point(x, -6.0), point(x + 3.5, 6.0)),
                    0,
                    color,
                );
            }
        }
        PlaybackIcon::Reset => {
            let arc = (0..=18)
                .map(|step| {
                    let angle = (-173.0_f32 + step as f32 * 15.0).to_radians();
                    point(angle.cos() * 6.4, angle.sin() * 6.4)
                })
                .collect();
            painter.add(egui::Shape::line(arc, stroke));
            painter.add(egui::Shape::line(
                vec![point(-6.4, -5.3), point(-6.4, -0.8), point(-1.9, -0.8)],
                stroke,
            ));
        }
    }
    if response.has_focus() {
        painter.rect_stroke(
            response.rect.shrink(2.0),
            1.0,
            stroke,
            egui::StrokeKind::Inside,
        );
    }
    response.on_hover_text(label).on_disabled_hover_text(label)
}

#[cfg(test)]
mod localization_tests {
    use super::*;

    #[test]
    fn settings_without_language_open_in_russian() {
        let settings: Settings = serde_json::from_str(r#"{"backend":"vulkan"}"#).unwrap();
        assert_eq!(settings.language, Language::Russian);
        assert!(settings.replication_workers.is_none());
        assert_eq!(settings.backend, Backend::Vulkan);
        assert_eq!(settings.graphics_quality, render::GraphicsQuality::Balanced);
        let english = Settings {
            language: Language::English,
            ..settings
        };
        let serialized = serde_json::to_string(&english).unwrap();
        assert_eq!(
            serde_json::from_str::<Settings>(&serialized)
                .unwrap()
                .language,
            Language::English
        );
    }

    #[test]
    fn equipment_and_generated_tags_have_russian_labels() {
        let kinds = library::presets();
        let mut project = Project::demo();
        project.parts.clear();
        project.tag_names.clear();
        project.signal_faults.clear();
        for (index, kind) in kinds.enumerate() {
            let label = kind.label();
            assert_ne!(Language::Russian.text(label), label);
            project.parts.push(Part {
                id: format!("equipment-{index}"),
                name: label.into(),
                position: [0.0; 3],
                yaw: 0.0,
                product: None,
                accumulator_capacity: None,
                kind,
            });
        }
        for tag in project.tags().into_values() {
            let label = tag
                .name
                .rsplit_once(" · ")
                .map_or(tag.name.as_str(), |(_, role)| role);
            assert_ne!(
                Language::Russian.text(label),
                label,
                "missing translation for {}",
                tag.id
            );
        }
        for (_, spec) in product::BOXES {
            assert_ne!(Language::Russian.text(spec.name), spec.name);
        }
    }
}
