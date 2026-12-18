use std::collections::HashMap;
#[cfg(not(target_arch = "wasm32"))]
use crate::project::{equipment_repository::Physical, stand_robot::Arm};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::{Arc, OnceLock};

use anyhow::{Context, Result, ensure};
use serde::Serialize;

use eframe::egui::{self, Color32, Pos2, Rect, StrokeKind, TextureHandle, Ui, Vec2};

use super::{i18n::Language, viewport};
use crate::{
    des::technology::{Kind, Technology},
    product::{BOXES, ProductSpec},
    production::Equipment,
    project::{Part, PartKind, Project, equipment_package::EquipmentPackage, media::AirDevice},
    sim::Snapshot,
};

pub(super) fn model_passport(
    ui: &mut Ui,
    language: Language,
    p: &crate::project::robot_evidence::ModelPassport,
) {
    ui.collapsing(language.text("Model passport"), |ui| {
        ui.label(format!("{} · {} · {}", language.text(&p.category), p.detail,
            format_args!("{} {}", language.text("Last reviewed"), p.reviewed)));
        ui.label(language.text(&p.limitation));
        if let Some(result) = &p.unloaded_round_trip_convergence {
            ui.strong(language.text("Unloaded reference cycle"));
            let us = language.text("µs");
            let ms = language.text("ms");
            ui.label(format!("{} ({} → {} {us}): {:.2} → {:.2} {ms}",
                language.text("Cycle duration by integration step"), result.coarse_step_us, result.fine_step_us,
                result.coarse_cycle_us as f64 / 1000., result.fine_cycle_us as f64 / 1000.));
            let status = if result.cycle_pass { "Within cycle tolerance" } else { "Outside cycle tolerance" };
            if result.coarse_cycle_us > 0 {
                let change = result.coarse_cycle_us.abs_diff(result.fine_cycle_us) as f64 / result.coarse_cycle_us as f64;
                ui.label(format!("{}: {:.2}% ({} {:.2}%)", language.text(status), 100. * change,
                    language.text("limit"), 100. * result.cycle_limit_fraction));
            }
            if let Some(flange) = &result.common_clock_flange {
                ui.label(format!("{}: {:.2} {}, {:.2}°",
                    language.text("Peak flange differences at equal times"),
                    1000. * flange.peak_translation_m, language.text("mm"), flange.peak_rotation_rad.to_degrees()));
            }
        }
        ui.hyperlink_to(language.text("Parameter source"), &p.source);
        for (label, url) in &p.validation_sources {
            ui.hyperlink_to(language.text(label), url);
        }
        ui.label(format!("{} · {}", language.text("Controller"), language.text(&p.controller)));
        for (scenario, status) in &p.scenarios {
            let label = format!("{} · {}", language.text(scenario), language.text(status));
            if p.catalog_scenarios.contains(scenario) {
                ui.label(format!("{} · {label}", language.text("Main catalog")));
            } else {
                ui.label(label);
            }
            if scenario == "Unloaded joint motion"
                && let Some(scope) = &p.dynamics_scope
            {
                ui.small(language.text(scope));
            }
        }
        ui.collapsing(language.text("Subsystem validation"), |ui| {
            for (subsystem, level) in &p.validation {
                ui.label(format!("{} · {}", language.text(subsystem), level));
            }
        });
    });
}

pub(super) fn placement_height(kind: &PartKind, spec: Option<ProductSpec<'_>>) -> f32 {
    spec.map_or_else(
        || match *kind {
            PartKind::Equipment {
                equipment: Equipment::Fence | Equipment::GuardTunnel | Equipment::SafetyDoor | Equipment::StackLight,
                size,
                ..
            } => size[1] * 0.5,
            PartKind::Equipment {
                equipment:
                    Equipment::ReinforcedTable
                    | Equipment::Elevator
                    | Equipment::Palletizer
                    | Equipment::StackerCrane,
                ..
            }
            | PartKind::Staff { .. }
            | PartKind::Robot { .. } => 0.0,
            PartKind::WaterFiller { size, .. } => size[1] + 0.25,
            PartKind::Air {
                device: AirDevice::Cylinder { .. },
                ..
            } => 0.6,
            _ if kind.water_size().is_some() => kind.water_size().unwrap()[1] * 0.5,
            PartKind::Emitter { size, .. } => 0.71 + size[1] * 0.5 + 0.02,
            PartKind::FlowGuide { height, .. } => 0.71 + height * 0.5,
            _ => 0.6,
        },
        |spec| 0.02 + spec.size[1] * 0.5,
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Category {
    Transport,
    Sensors,
    Flow,
    Guards,
    Stations,
    Water,
    Glycol,
    Pneumatics,
    Products,
    Steam,
}

impl Category {
    pub const ALL: [Self; 10] = [
        Self::Transport,
        Self::Sensors,
        Self::Flow,
        Self::Guards,
        Self::Stations,
        Self::Water,
        Self::Products,
        Self::Glycol,
        Self::Pneumatics,
        Self::Steam,
    ];

    #[cfg(feature = "studio")]
    pub fn label(self) -> &'static str {
        match self {
            Self::Transport => "Transport",
            Self::Sensors => "Sensors",
            Self::Flow => "Infeed and outfeed",
            Self::Guards => "Guards",
            Self::Stations => "Stations and staff",
            Self::Water => "Water circuit",
            Self::Glycol => "Glycol circuit",
            Self::Pneumatics => "Pneumatics",
            Self::Steam => "Steam and condensate",
            Self::Products => "Products",
        }
    }

    fn for_part(kind: &PartKind) -> Self {
        match kind {
            PartKind::Steam { .. } | PartKind::WaterHeatExchanger { steam: Some(_), .. } => {
                Self::Steam
            }
            PartKind::Conveyor { .. } => Self::Transport,
            PartKind::Equipment { equipment, .. } => match equipment {
                Equipment::Roller
                | Equipment::FreeRoller
                | Equipment::Chute
                | Equipment::Scale
                | Equipment::Turntable
                | Equipment::ChainTransfer => Self::Transport,
                Equipment::Capacitive
                | Equipment::LightArray
                | Equipment::RfidReader
                | Equipment::VisionSensor
                | Equipment::Encoder => Self::Sensors,
                Equipment::StopBlade => Self::Flow,
                Equipment::Fence | Equipment::GuardTunnel | Equipment::SafetyDoor => Self::Guards,
                Equipment::StackLight
                | Equipment::ReinforcedTable
                | Equipment::Elevator
                | Equipment::Palletizer
                | Equipment::StackerCrane => Self::Stations,
            },
            PartKind::Pusher { .. }
            | PartKind::Emitter { .. }
            | PartKind::Remover { .. }
            | PartKind::FlowGuide { .. } => Self::Flow,
            PartKind::Sensor { .. } => Self::Sensors,
            PartKind::Barrier { .. } => Self::Guards,
            PartKind::Machine { .. } | PartKind::Robot { .. } | PartKind::Staff { .. } => {
                Self::Stations
            }
            PartKind::HeatedTank(_)
            | PartKind::WaterSource { .. }
            | PartKind::WaterPump { .. }
            | PartKind::WaterValve { .. }
            | PartKind::WaterDrain { .. }
            | PartKind::WaterJunction { .. }
            | PartKind::WaterInstrument { .. }
            | PartKind::WaterFilter { .. }
            | PartKind::WaterHeater { .. }
            | PartKind::WaterHeatExchanger { .. }
            | PartKind::WaterFiller { .. } => Self::Water,
            PartKind::Glycol { .. } => Self::Glycol,
            PartKind::Air { .. } => Self::Pneumatics,
            PartKind::Crate { .. } => Self::Products,
        }
    }
}

#[derive(Clone)]
pub(super) struct Entry {
    pub name: String,
    pub kind: PartKind,
    pub product: Option<String>,
    category: Category,
    pub package: Option<std::sync::Arc<EquipmentPackage>>,
    pub builtin: bool,
}

impl Entry {
    fn equipment(
        language: Language,
        package: std::sync::Arc<EquipmentPackage>,
        builtin: bool,
    ) -> Self {
        let name = if builtin {
            language.text(&package.name).to_owned()
        } else {
            package.name.clone()
        };
        Self {
            name,
            kind: package.behavior.clone(),
            product: package.product.clone(),
            category: Category::for_part(&package.behavior),
            package: Some(package),
            builtin,
        }
    }

    pub fn product(id: String, name: String, size: [f32; 3], mass: f32) -> Self {
        Self {
            name,
            kind: PartKind::Crate { size, mass },
            product: Some(id),
            category: Category::Products,
            package: None,
            builtin: false,
        }
    }

    pub fn height(&self, project: &Project) -> f32 {
        placement_height(
            &self.kind,
            self.product.as_deref().and_then(|id| project.product(id)),
        )
    }

    pub fn preview_part(&self, project: &Project) -> Part {
        Part {
            id: String::new(),
            name: self.name.clone(),
            position: [0.0, self.height(project), 0.0],
            yaw: 0.0,
            product: self.product.clone(),
            accumulator_capacity: None,
            kind: self.kind.clone(),
        }
    }

    fn preview(&self, project: &Project, snapshot: &Snapshot) -> egui::ColorImage {
        viewport::part_thumbnail(project, &self.preview_part(project), snapshot)
    }
}

fn built_in_entries(language: Language) -> Vec<Entry> {
    crate::project::equipment_package::builtins()
        .iter()
        .map(|package| Entry::equipment(language, package.clone(), true))
        .collect()
}

#[cfg(test)]
pub(super) fn presets() -> impl Iterator<Item = PartKind> {
    crate::project::equipment_package::builtins()
        .iter()
        .map(|package| package.behavior.clone())
}

#[derive(Serialize)]
pub(super) struct StandPreset {
    pub id: &'static str,
    pub name: String,
    pub kind: Kind,
}

fn stand_equipment(language: Language) -> impl Iterator<Item = (StandPreset, Entry)> {
    built_in_entries(language).into_iter().filter_map(|entry| {
        let (id, kind) = match entry.package.as_ref()?.name.as_str() {
            "Emitter" => ("emitter", Kind::Source),
            "Machining center" => ("machining_center", Kind::Machine),
            "Manual assembly table" => ("manual_assembly", Kind::Assembly),
            "Automatic assembly table" => ("automatic_assembly", Kind::Assembly),
            "Conveyor" => ("belt", Kind::Buffer),
            "Belt conveyor 1 m" => ("belt_1_m", Kind::Buffer),
            "Belt conveyor 4 m" => ("belt_4_m", Kind::Buffer),
            "Belt conveyor 6 m" => ("belt_6_m", Kind::Buffer),
            "Narrow belt conveyor" => ("narrow_belt", Kind::Buffer),
            "Roller conveyor" => ("roller", Kind::Buffer),
            "Roller conveyor 4 m" => ("roller_4_m", Kind::Buffer),
            "Roller conveyor 6 m" => ("roller_6_m", Kind::Buffer),
            _ => return None,
        };
        Some((
            StandPreset {
                id,
                name: entry.name.clone(),
                kind,
            },
            entry,
        ))
    })
}

pub(super) fn stand_presets(language: Language) -> Vec<StandPreset> {
    stand_equipment(language)
        .map(|(preset, _)| preset)
        .collect()
}

pub(super) fn materialize_technology(project: &mut Project, graph: &Technology) -> Result<usize> {
    let catalog: Vec<_> = stand_equipment(Language::English).collect();
    let mut added = Vec::new();
    let mut sources = Vec::new();
    // Every new object gets its own strip beyond the footprint of the current scene.
    let mut edge = project
        .parts
        .iter()
        .map(|part| part.position[2] - crate::des::placement_radius(&part.kind))
        .fold(0.0_f32, f32::min);
    for node in &graph.nodes {
        let Some(key) = node.stand_preset.as_deref() else {
            continue;
        };
        let (preset, entry) = catalog
            .iter()
            .find(|(preset, _)| preset.id == key)
            .with_context(|| format!("{}: unknown testbed library preset {key}", node.name))?;
        ensure!(
            preset.kind == node.kind,
            "{}: incompatible testbed library preset",
            node.name
        );
        if node.stand_id() != Some(node.id.as_str()) {
            continue;
        }
        if let Some(part) = project.parts.iter().find(|part| part.id == node.id) {
            let compatible = match (&part.kind, &entry.kind) {
                (PartKind::Emitter { .. }, PartKind::Emitter { .. })
                | (PartKind::Conveyor { .. }, PartKind::Conveyor { .. }) => true,
                (
                    PartKind::Machine { machine: actual },
                    PartKind::Machine { machine: expected },
                ) => {
                    actual.assembly.as_ref().map(|a| a.mode)
                        == expected.assembly.as_ref().map(|a| a.mode)
                }
                (
                    PartKind::Equipment {
                        equipment: actual, ..
                    },
                    PartKind::Equipment {
                        equipment: expected,
                        ..
                    },
                ) => actual == expected,
                _ => false,
            };
            ensure!(
                compatible
                    && (part.name == node.name
                        || node.equipment.as_deref() == Some(part.id.as_str())),
                "{}: stand object ID {} is already in use",
                node.name,
                node.id
            );
            continue;
        }
        ensure!(
            !added.iter().any(|part: &Part| part.id == node.id),
            "duplicate node ID {}",
            node.id
        );
        let radius = crate::des::placement_radius(&entry.kind);
        let z = edge - radius - 2.0;
        ensure!(
            z >= -1000.0,
            "no free equipment position within the scene bounds"
        );
        edge = z - radius;
        sources.push((node.id.clone(), entry.package.as_ref().unwrap().clone()));
        added.push(Part {
            id: node.id.clone(),
            name: node.name.clone(),
            position: [0.0, entry.height(project), z],
            yaw: 0.0,
            product: None,
            accumulator_capacity: if node.kind == Kind::Buffer
                && node.capacity_mode == crate::des::technology::CapacityMode::Slots
            {
                node.slots.filter(|&slots| slots > 0)
            } else {
                None
            },
            kind: entry.kind.clone(),
        });
    }
    let count = added.len();
    if count > 0 {
        let mut candidate = project.clone();
        candidate.version = crate::project::SCHEMA_VERSION;
        candidate.parts.extend(added);
        for (id, source) in sources {
            source.lock(&mut candidate, &id)?;
        }
        candidate.validate()?;
        *project = candidate;
    }
    Ok(count)
}

pub(super) enum Choice {
    Equipment(Entry),
    #[cfg(not(target_arch = "wasm32"))]
    PlaceRobot(Result<Arc<Arm>, String>),
    #[cfg(not(target_arch = "wasm32"))]
    OpenModel(std::path::PathBuf),
}

enum Card {
    Equipment(Entry),
    #[cfg(not(target_arch = "wasm32"))]
    Model(ModelCard),
}

#[cfg(not(target_arch = "wasm32"))]
struct ModelCard {
    model: Physical,
    arm: OnceLock<Result<Arc<Arm>, String>>,
}

#[cfg(not(target_arch = "wasm32"))]
impl ModelCard {
    fn arm(&self) -> Result<&Arc<Arm>, &str> {
        self.arm
            .get_or_init(|| {
                super::robot_editor::geometry::Geometry::stand_arm(&self.model.path)
                    .map_err(|e| format!("{e:#}"))
            })
            .as_ref()
            .map_err(String::as_str)
    }
    fn classification(&self) -> &str {
        self.model.passport.as_ref().map_or("Validation unknown", |p| p.category.as_str())
    }
    fn is_cell(&self) -> bool {
        self.model.kind == crate::factory::Kind::RobotCell
    }
}

impl Card {
    fn name(&self) -> &str {
        match self {
            Self::Equipment(e) => &e.name,
            #[cfg(not(target_arch = "wasm32"))]
            Self::Model(m) => &m.model.name,
        }
    }
    fn category(&self) -> Category {
        match self {
            Self::Equipment(e) => e.category,
            #[cfg(not(target_arch = "wasm32"))]
            Self::Model(_) => Category::Stations,
        }
    }
    fn matches(&self, filter: Option<Category>, query: &str) -> bool {
        if filter.is_some_and(|c| c != self.category()) {
            return false;
        }
        if self.name().to_lowercase().contains(query) {
            return true;
        }
        match self {
            Self::Equipment(e) => {
                e.product.as_deref().is_some_and(|id| id.contains(query))
                    || e.kind.label().to_lowercase().contains(query)
            }
            #[cfg(not(target_arch = "wasm32"))]
            Self::Model(m) => {
                m.model.id.to_lowercase().contains(query)
                    || ["robot", "робот", "манипулятор"]
                        .iter()
                        .any(|s| s.contains(query))
                    || (m.is_cell() && ["cell", "ячейка"].iter().any(|s| s.contains(query)))
            }
        }
    }
    fn preview(&self, p: &Project, s: &Snapshot) -> Result<egui::ColorImage, String> {
        match self {
            Self::Equipment(e) => Ok(e.preview(p, s)),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Model(m) => viewport::arm_thumbnail(m.arm()?).map_err(|e| format!("{e:#}")),
        }
    }
    fn show(
        &self,
        ui: &mut Ui,
        texture: Option<&Result<TextureHandle, String>>,
        rect: Rect,
        response: egui::Response,
        language: Language,
    ) -> Option<Choice> {
        if ui.is_rect_visible(rect) {
            let painter = ui.painter_at(rect);
            let style = ui.style().interact(&response);
            painter.rect(
                rect,
                3.0,
                style.weak_bg_fill,
                style.bg_stroke,
                StrokeKind::Inside,
            );
            let image = Rect::from_min_size(rect.min + Vec2::splat(5.), Vec2::new(132., 78.));
            match texture {
                Some(Ok(t)) => {
                    painter.image(
                        t.id(),
                        image,
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)),
                        Color32::WHITE,
                    );
                }
                _ => {
                    painter.text(
                        image.center(),
                        egui::Align2::CENTER_CENTER,
                        language.text("Preview unavailable"),
                        egui::TextStyle::Small.resolve(ui.style()),
                        ui.visuals().weak_text_color(),
                    );
                }
            };
            let galley = painter.layout(
                self.name().to_owned(),
                egui::TextStyle::Body.resolve(ui.style()),
                ui.visuals().text_color(),
                132.,
            );
            painter.galley(
                Pos2::new(rect.center().x - galley.size().x * 0.5, image.bottom() + 3.),
                galley,
                ui.visuals().text_color(),
            );
        }
        match self {
            Self::Equipment(entry) => {
                response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, self.name()));
                if response.drag_started() {
                    response.dnd_set_drag_payload(entry.clone());
                }
                let clicked = response.clicked();
                if let Some(package) = &entry.package {
                    let mut details =
                        format!("{} · {} {}", entry.name, package.id, package.revision());
                    if let Some(maker) = package
                        .manufacturer
                        .as_deref()
                        .or(entry.builtin.then_some("Factory-Sim"))
                    {
                        details.push('\n');
                        details.push_str(maker);
                    }
                    response.on_hover_text(details);
                } else {
                    response.on_hover_text(&entry.name);
                }
                clicked.then(|| Choice::Equipment(entry.clone()))
            }
            #[cfg(not(target_arch = "wasm32"))]
            Self::Model(m) => {
                let classification = format!("{} · {}", language.text(m.classification()), m.model.version);
                response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true,
                    format!("{} · {classification}", self.name())));
                if response.drag_started()
                    && let Ok(arm) = m.arm()
                {
                    response.dnd_set_drag_payload(arm.clone());
                }
                let mut place = response.clicked();
                ui.push_id((&m.model.id, &m.model.version), |ui| {
                    ui.small(classification);
                    if let Some(p) = &m.model.passport {
                        model_passport(ui, language, p);
                    }
                });
                let mut open = false;
                let title = language.text(if m.is_cell() {
                    "Open cell"
                } else {
                    "Open model"
                });
                if m.is_cell() {
                    place |= ui
                        .add_sized([142., 22.], egui::Button::new(language.text("Place robot")))
                        .clicked();
                    open = ui
                        .add_sized([142., 22.], egui::Button::new(title))
                        .clicked();
                } else {
                    response.context_menu(|ui| {
                        if ui.button(title).clicked() {
                            open = true;
                            ui.close();
                        }
                    });
                }
                let mut details = format!("{} · {} {}", m.model.name, m.model.id, m.model.version);
                if let Some(Err(error)) = texture {
                    details.push('\n');
                    details.push_str(error);
                }
                response.on_hover_text(details);
                if open {
                    Some(Choice::OpenModel(m.model.path.clone()))
                } else if place {
                    Some(Choice::PlaceRobot(m.arm().cloned().map_err(str::to_owned)))
                } else {
                    None
                }
            }
        }
    }
}

pub(super) struct Library {
    cards: Vec<Card>,
    errors: Vec<String>,
    textures: HashMap<usize, Result<TextureHandle, String>>,
    filter: Option<Category>,
    query: String,
    #[cfg(not(target_arch = "wasm32"))]
    robot_category: Option<&'static str>,
}

impl Library {
    pub fn category(&self) -> Option<Category> {
        self.filter
    }

    pub fn set_category(&mut self, category: Option<Category>) {
        if self.filter != category {
            self.filter = category;
            self.query.clear();
            #[cfg(not(target_arch = "wasm32"))]
            { self.robot_category = None; }
        }
    }

    pub fn new(project: &Project, language: Language) -> Self {
        let mut entries = built_in_entries(language);
        #[cfg(not(target_arch = "wasm32"))]
        let repository = crate::project::equipment_repository::Repository::load();
        #[cfg(not(target_arch = "wasm32"))]
        let (external, mut errors) = (repository.packages, repository.errors);
        #[cfg(target_arch = "wasm32")]
        let (external, mut errors) = (Vec::new(), Vec::new());
        let mut seen = std::collections::BTreeMap::new();
        for entry in &entries {
            let p = entry.package.as_ref().unwrap();
            seen.insert((p.id.clone(), p.revision().to_owned()), p.digest().unwrap());
        }
        for package in project.equipment_library.values().cloned().chain(external) {
            let key = (package.id.clone(), package.revision().to_owned());
            let digest = package.digest().expect("serializable equipment");
            if let Some(previous) = seen.get(&key) {
                if previous != &digest {
                    errors.push(format!(
                        "{} {}: {}",
                        key.0,
                        key.1,
                        language.text("Conflicting equipment definitions")
                    ));
                }
                continue;
            }
            seen.insert(key, digest);
            entries.push(Entry::equipment(language, package, false));
        }
        if let Some(allowed) = &project.library_allowlist {
            entries.retain(|entry| {
                entry
                    .package
                    .as_ref()
                    .is_some_and(|p| allowed.contains(&p.id))
            });
        }
        entries.extend(
            BOXES
                .iter()
                .filter(|(id, _)| !project.products.contains_key(*id))
                .map(|(id, spec)| {
                    (
                        (*id).to_owned(),
                        language.text(spec.name).to_owned(),
                        spec.size,
                        spec.mass,
                    )
                })
                .chain(
                    project
                        .products
                        .iter()
                        .map(|(id, spec)| (id.clone(), spec.name.clone(), spec.size, spec.mass)),
                )
                .map(|(id, name, size, mass)| Entry::product(id, name, size, mass)),
        );
        let cards = entries.into_iter().map(Card::Equipment);
        #[cfg(not(target_arch = "wasm32"))]
        let cards = {
            let mut models: Vec<_> = repository.physical.into_iter()
                .filter(|model| project.library_allowlist.as_ref().is_none_or(|s| s.contains(&model.id)))
                .map(|model| ModelCard { model, arm: OnceLock::new() })
                .collect();
            models.sort_by_key(|model| match model.classification() {
                "Main catalog" => 0,
                "Experimental" => 1,
                "Kinematic only" => 2,
                "Archive" => 4,
                _ => 3,
            });
            cards.chain(models.into_iter().map(Card::Model))
        };
        Self {
            cards: cards.collect(),
            errors,
            textures: HashMap::new(),
            filter: None,
            query: String::new(),
            #[cfg(not(target_arch = "wasm32"))]
            robot_category: None,
        }
    }

    pub fn ui(
        &mut self,
        ui: &mut Ui,
        project: &Project,
        snapshot: &Snapshot,
        language: Language,
    ) -> Option<Choice> {
        ui.add(
            egui::TextEdit::singleline(&mut self.query).hint_text(language.text("Search elements")),
        );
        #[cfg(not(target_arch = "wasm32"))]
        if self.filter.is_none_or(|f| f == Category::Stations) {
            egui::ComboBox::from_label(language.text("Robot catalog"))
                .selected_text(language.text(self.robot_category.unwrap_or("All elements")))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.robot_category, None, language.text("All elements"));
                    for category in ["Main catalog", "Experimental", "Kinematic only", "Archive", "Validation unknown"] {
                        ui.selectable_value(&mut self.robot_category, Some(category), language.text(category));
                    }
                });
        }
        ui.label(
            egui::RichText::new(language.text("Click to add or drag to the scene"))
                .color(ui.visuals().weak_text_color()),
        );
        for error in &self.errors {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        let query = self.query.trim().to_lowercase();
        let visible: Vec<_> = self
            .cards
            .iter()
            .enumerate()
            .filter(|(_, card)| {
                #[cfg(not(target_arch = "wasm32"))]
                if let Some(category) = self.robot_category {
                    let Card::Model(m) = card else { return false };
                    if m.classification() != category { return false; }
                }
                card.matches(self.filter, &query)
            })
            .map(|(index, _)| index)
            .collect();
        if visible.is_empty() {
            ui.label(language.text("No matching elements"));
            return None;
        }

        egui::ScrollArea::vertical()
            .id_salt(self.filter.map(|c| c as u8))
            .max_height((ui.ctx().content_rect().height() * 0.60).max(170.0))
            .show(ui, |ui| {
                let columns = ((ui.available_width() + 8.0) / 150.0).floor().max(1.0) as usize;
                let mut chosen = None;
                for row in visible.chunks(columns) {
                    ui.horizontal_top(|ui| {
                        for &index in row {
                            let card = &self.cards[index];
                            ui.allocate_ui_with_layout(
                                Vec2::new(142., 0.),
                                egui::Layout::top_down(egui::Align::Min),
                                |ui| {
                                    let (rect, response) = ui.allocate_exact_size(
                                        Vec2::new(142., 116.),
                                        egui::Sense::click_and_drag(),
                                    );
                                    let texture = ui.is_rect_visible(rect).then(|| {
                                        &*self.textures.entry(index).or_insert_with(|| {
                                            card.preview(project, snapshot).map(|image| {
                                                ui.ctx().load_texture(
                                                    format!("library-preview-{index}"),
                                                    image,
                                                    egui::TextureOptions::LINEAR,
                                                )
                                            })
                                        })
                                    });
                                    if let Some(action) =
                                        card.show(ui, texture, rect, response, language)
                                    {
                                        chosen = Some(action);
                                    }
                                },
                            );
                        }
                    });
                }
                chosen
            })
            .inner
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn materializes_only_selected_library_templates_without_links() -> anyhow::Result<()> {
        use crate::des::technology::{Change, Kind, Technology};

        let mut graph = Technology::default();
        graph.apply(Change::Start)?;
        for (kind, name, template) in [
            (Kind::Source, "Источник заготовок", Some("emitter")),
            (Kind::Machine, "Обработка валов", Some("machining_center")),
            (Kind::Assembly, "Ручная сборка", Some("manual_assembly")),
            (
                Kind::Assembly,
                "Автоматическая сборка",
                Some("automatic_assembly"),
            ),
            (Kind::Buffer, "Накопитель", Some("roller_6_m")),
            (Kind::Machine, "Виртуальный станок", None),
        ] {
            graph.apply(Change::Add {
                node_kind: kind,
                name: name.into(),
                equipment: None,
                position: [0.0, 0.0],
            })?;
            let node = graph.nodes.last_mut().unwrap();
            node.stand_preset = template.map(str::to_owned);
            if kind == Kind::Buffer {
                node.slots = Some(3);
            }
        }
        let mut project = super::Project::demo();
        let start = project.parts.len();
        let original_ports = serde_json::to_value(&project.materials)?;
        assert_eq!(super::materialize_technology(&mut project, &graph)?, 5);
        assert_eq!(super::materialize_technology(&mut project, &graph)?, 0);
        assert_eq!(project.parts.len(), start + 5);
        for (node, part) in graph.nodes.iter().zip(&project.parts[start..]) {
            assert_eq!(node.id, part.id);
            assert_eq!(node.name, part.name);
        }
        let last = project.parts.last().unwrap();
        assert!(
            matches!(last.kind, super::PartKind::Equipment { equipment: super::Equipment::Roller, size, .. } if size[0] == 6.0)
        );
        assert_eq!(last.accumulator_capacity, Some(3));
        for (index, part) in project.parts[start..].iter().enumerate() {
            assert!(
                project.parts[..start + index]
                    .iter()
                    .all(|other| other.position[2] - part.position[2]
                        > crate::des::placement_radius(&other.kind)
                            + crate::des::placement_radius(&part.kind))
            );
        }
        assert_eq!(serde_json::to_value(&project.materials)?, original_ports);

        let last_node = graph.nodes.last_mut().unwrap();
        last_node.stand_preset = Some("machining_center".into());
        let reserved = graph.nodes[4].id.clone();
        project
            .parts
            .iter_mut()
            .find(|part| part.id == reserved)
            .unwrap()
            .name = "Другой объект".into();
        let before = serde_json::to_value(&project)?;
        assert!(super::materialize_technology(&mut project, &graph).is_err());
        assert_eq!(serde_json::to_value(&project)?, before);

        let former = graph.nodes[5].id.clone();
        graph.apply(Change::Remove { id: former.clone() })?;
        let mut graph: Technology = serde_json::from_value(serde_json::to_value(&graph)?)?;
        graph.apply(Change::Add {
            node_kind: Kind::Machine,
            name: "Новый станок".into(),
            equipment: None,
            position: [0.0, 0.0],
        })?;
        assert_ne!(graph.nodes.last().unwrap().id, former);
        Ok(())
    }

    use super::*;
    use crate::sim::Simulation;

    #[test]
    fn passport_displays_reference_cycle_and_flange_differences() {
        let catalog: serde_json::Value = serde_json::from_str(include_str!(
            "../../equipment/industrial/catalog.json"
        )).unwrap();
        let entry = catalog.as_array().unwrap().iter().find(|e| e["id"] == "universal-robots-ur5e-cell").unwrap();
        let mut passport: crate::project::robot_evidence::ModelPassport =
            serde_json::from_value(entry["passport"].clone()).unwrap();
        let render = |passport: &_, language| {
            let ctx = egui::Context::default();
            ctx.memory_mut(|m| m.set_everything_is_visible(true));
            let mut output = ctx.run_ui(egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1200., 2400.))),
                ..Default::default()
            }, |ui| model_passport(ui, language, passport));
            output.textures_delta.clear();
            output.shapes.into_iter().filter_map(|item| match item.shape {
                egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                _ => None,
            }).collect::<Vec<_>>().join("\n")
        };
        let russian = render(&passport, Language::Russian);
        assert!(russian.contains("Превышен допуск по длительности: 4.94%"));
        assert!(russian.contains("10.67 мм, 1.38°"));
        let english = render(&passport, Language::English);
        assert!(english.contains("Outside cycle tolerance: 4.94%"));
        assert!(english.contains("10.67 mm, 1.38°"));
        passport.unloaded_round_trip_convergence.as_mut().unwrap().common_clock_flange = None;
        let historical = render(&passport, Language::English);
        assert!(historical.contains("Outside cycle tolerance"));
        assert!(!historical.contains("Peak flange differences"));
    }

    #[test]
    fn dropping_a_catalog_belt_on_the_stand_uses_the_snap_unless_ctrl_is_held() {
        use super::super::render::GraphicsQuality;
        use glam::{Quat, Vec3};

        let mut project = Project::empty("New line");
        let entries = built_in_entries(Language::English);
        let belt = entries
            .iter()
            .find(|entry| matches!(entry.kind, PartKind::Conveyor { .. }))
            .unwrap();
        let drop = |project: &Project, modifiers| {
            let ctx = egui::Context::default();
            let snapshot = Simulation::new(project.clone()).unwrap().snapshot();
            let pointer = Pos2::new(280.0, 240.0);
            let mut placement = None;
            for pressed in [true, false] {
                if !pressed {
                    egui::DragAndDrop::set_payload(&ctx, belt.clone());
                }
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 480.0))),
                        events: vec![
                            egui::Event::ModifiersChanged(modifiers),
                            egui::Event::PointerMoved(pointer),
                            egui::Event::PointerButton {
                                pos: pointer,
                                button: egui::PointerButton::Primary,
                                pressed,
                                modifiers,
                            },
                        ],
                        ..Default::default()
                    },
                    |ui| {
                        let result = viewport::draw(
                            ui,
                            Language::English,
                            &mut viewport::Camera::default(),
                            GraphicsQuality::Performance,
                            viewport::Layers::default(),
                            project,
                            &snapshot,
                            None,
                            true,
                            true,
                            &mut None,
                            #[cfg(not(target_arch = "wasm32"))]
                            &mut Default::default(),
                        );
                        if let Some((_, at)) = result.library_drop {
                            placement = Some(at);
                        }
                    },
                );
                output.textures_delta.clear();
            }
            placement.unwrap()
        };
        let raw = drop(&project, egui::Modifiers::NONE);
        let mut station = entries
            .iter()
            .find(|entry| matches!(entry.kind, PartKind::Machine { .. }))
            .unwrap()
            .preview_part(&project);
        station.id = "mill".into();
        station.yaw = 6.0;
        let axis = Quat::from_rotation_y(station.yaw.to_radians()) * Vec3::X;
        let expected = raw.position - Vec3::new(0.08, 0.11, 0.04);
        station.position = (expected + 2.085 * axis + 0.11 * Vec3::Y).to_array();
        project.parts.push(station);
        let snapped = drop(&project, egui::Modifiers::NONE);
        assert!(snapped.position.distance(expected) < 0.001);
        assert!((snapped.yaw - 6.0).abs() < 0.001);
        let free = drop(&project, egui::Modifiers::CTRL);
        assert!(free.position.distance(raw.position) < 0.001);
        assert_eq!(free.yaw, raw.yaw);
    }

    #[cfg(not(target_arch="wasm32"))]
    #[test]
    fn bundled_robot_and_cell_use_the_same_category_search_and_allowlist() {
        let mut project = Project::empty("Cards");
        project.library_allowlist = Some(
            ["abb-irb120-3-58", "universal-robots-ur5e-cell"]
                .map(String::from)
                .into(),
        );
        let catalog = Library::new(&project, Language::Russian);
        let found = |category, query| {
            catalog
                .cards
                .iter()
                .filter(|card| card.matches(category, query))
                .count()
        };
        assert_eq!(found(Some(Category::Stations), "робот"), 2);
        assert_eq!(found(None, "ячейка"), 1);
        assert_eq!(found(Some(Category::Stations), "ur5e"), 1);
        assert_eq!(found(Some(Category::Transport), "ur5e"), 0);
        assert_eq!(found(None, "yaskawa"), 0);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn fanuc_releases_show_their_own_catalog_status() {
        let mut project = Project::empty("FANUC releases");
        project.library_allowlist = Some(["fanuc-lrmate200id".to_owned()].into());
        let library = Library::new(&project, Language::Russian);
        let status = |version: &str| library.cards.iter().find_map(|card| match card {
            Card::Model(m) if m.model.id == "fanuc-lrmate200id" && m.model.version == version =>
                Some(m.classification()),
            _ => None,
        });
        let versions: Vec<_> = library.cards.iter().filter_map(|card| match card {
            Card::Model(m) if m.model.id == "fanuc-lrmate200id" => Some(m.model.version.as_str()),
            _ => None,
        }).collect();
        assert!(versions.iter().position(|&v| v == "2.0.0").unwrap()
            < versions.iter().position(|&v| v == "1.0.0").unwrap());
        assert_eq!(status("1.0.0"), Some("Archive"));
        assert_eq!(status("2.0.0"), Some("Main catalog"));
    }

    #[test]
    fn catalog_presets_have_renderable_models_and_valid_projects() -> anyhow::Result<()> {
        let mut project = Project::demo();
        let snapshot = Simulation::new(project.clone())?.snapshot();
        let catalog = Library::new(&project, Language::Russian);
        project.parts.clear();
        project.drivers.clear();
        project.initial_commands.clear();
        project.tag_names.clear();
        project.signal_faults.clear();
        for (index, card) in catalog.cards.iter().enumerate() {
            let image = card
                .preview(&project, &snapshot)
                .map_err(anyhow::Error::msg)?;
            let background = image.pixels[0];
            assert!(
                image
                    .pixels
                    .iter()
                    .filter(|&&pixel| pixel != background)
                    .count()
                    > 30,
                "Empty preview for {}",
                card.name()
            );
            let Card::Equipment(entry) = card else {
                continue;
            };
            project.parts.push(Part {
                id: format!("library-{index}"),
                name: entry.name.clone(),
                position: [index as f32 * 8.0, entry.height(&project), 0.0],
                yaw: 0.0,
                product: entry.product.clone(),
                accumulator_capacity: None,
                kind: entry.kind.clone(),
            });
        }
        project.validate()?;
        Ok(())
    }
}
