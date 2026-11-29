use std::collections::HashMap;

use anyhow::{Context, Result, ensure};
use serde::Serialize;

use eframe::egui::{self, Color32, Pos2, Rect, StrokeKind, TextureHandle, Ui, Vec2};

use super::{i18n::Language, viewport};
use crate::{
    des::technology::{Kind, Technology},
    product::{BOXES, ProductSpec},
    production::{AssemblyMode, Equipment, Machine, Robot, RobotStep, Staff, StaffRole},
    project::{
        HeatedTank, Part, PartKind, Project, default_drain_flow, default_open_valve_resistance,
        default_pump_head,
        media::{ATMOSPHERE_KPA, AirDevice, GlycolDevice, Medium, SteamDevice, SteamExchanger},
    },
    sim::Snapshot,
};

pub(super) fn presets() -> impl Iterator<Item = PartKind> {
    palette()
        .into_iter()
        .chain(equipment_palette())
        .chain(station_palette())
        .chain([
            PartKind::WaterSource {
                size: [0.5, 0.9, 0.5],
                temperature_c: 15.0,
                max_flow_l_s: 0.03,
                dirt_mg_l: 0.0,
            },
            PartKind::WaterPump {
                size: [0.42, 0.32, 0.32],
                max_flow_l_s: 0.03,
                shutoff_head_m: default_pump_head(),
                dirt_limit_mg: crate::project::default_pump_dirt_limit(),
            },
            PartKind::HeatedTank(HeatedTank::default()),
            PartKind::WaterValve {
                size: [0.3, 0.25, 0.23],
                max_flow_l_s: 0.25,
                open_resistance: default_open_valve_resistance(),
            },
            PartKind::WaterDrain {
                size: [0.42, 0.13, 0.42],
                max_flow_l_s: default_drain_flow(),
            },
            PartKind::WaterJunction {
                size: [0.3, 0.22, 0.33],
                mixing: false,
            },
            PartKind::WaterJunction {
                size: [0.3, 0.22, 0.33],
                mixing: true,
            },
            PartKind::WaterInstrument {
                size: [0.25, 0.25, 0.18],
                measurement: crate::project::WaterMeasurement::Flow,
            },
            PartKind::WaterInstrument {
                size: [0.25, 0.25, 0.18],
                measurement: crate::project::WaterMeasurement::Temperature,
            },
            PartKind::WaterInstrument {
                size: [0.25, 0.25, 0.18],
                measurement: crate::project::WaterMeasurement::Pressure,
            },
            PartKind::WaterFilter {
                size: [0.35, 0.40, 0.28],
                clean_resistance: 3.0,
                dirty_resistance: 32.0,
                capacity_mg: 4000.0,
                efficiency_pct: 98.0,
            },
            PartKind::WaterHeater {
                size: [0.42, 0.30, 0.34],
                max_power_w: 3000.0,
            },
            PartKind::WaterHeatExchanger {
                size: [0.50, 0.42, 0.48],
                conductance_w_k: 1000.0,
                resistance: 8.0,
                secondary_medium: Medium::Water,
                steam: None,
            },
            PartKind::Steam {
                size: [0.52, 0.75, 0.45],
                device: SteamDevice::Source {
                    pressure_kpa_abs: 600.0,
                    max_flow_kg_s: 0.040,
                },
            },
            PartKind::Steam {
                size: [0.32, 0.32, 0.24],
                device: SteamDevice::Valve {
                    max_flow_kg_s: 0.035,
                },
            },
            PartKind::Steam {
                size: [0.32, 0.25, 0.27],
                device: SteamDevice::Trap {
                    max_flow_kg_s: 0.060,
                },
            },
            PartKind::Steam {
                size: [0.55, 0.55, 0.46],
                device: SteamDevice::Receiver {
                    pressure_kpa_abs: 120.0,
                },
            },
            PartKind::WaterHeatExchanger {
                size: [0.50, 0.42, 0.48],
                conductance_w_k: 1000.0,
                resistance: 8.0,
                secondary_medium: Medium::Steam,
                steam: Some(SteamExchanger::default()),
            },
            PartKind::Glycol {
                size: [0.46, 0.68, 0.46],
                device: GlycolDevice::Buffer {
                    volume_l: 5.0,
                    initial_temperature_c: 15.0,
                },
            },
            PartKind::Glycol {
                size: [0.42, 0.32, 0.32],
                device: GlycolDevice::Pump {
                    shutoff_head_m: 3.0,
                    max_flow_l_s: 0.35,
                },
            },
            PartKind::Glycol {
                size: [0.56, 0.44, 0.40],
                device: GlycolDevice::Cooler {
                    ambient_temperature_c: 15.0,
                    conductance_w_k: 210.0,
                    max_power_w: 3000.0,
                },
            },
            PartKind::Air {
                size: [0.48, 0.42, 0.40],
                device: AirDevice::Source {
                    max_pressure_kpa_abs: 650.0,
                    max_flow_g_s: 6.0,
                },
            },
            PartKind::Air {
                size: [0.44, 0.70, 0.44],
                device: AirDevice::Receiver {
                    volume_l: 2.0,
                    initial_pressure_kpa_abs: ATMOSPHERE_KPA,
                },
            },
            PartKind::Air {
                size: [0.38, 0.28, 0.30],
                device: AirDevice::Valve {
                    supply_area_mm2: 1.4,
                    exhaust_area_mm2: 1.8,
                },
            },
            PartKind::Air {
                size: [0.24, 0.24, 0.24],
                device: AirDevice::Exhaust,
            },
            PartKind::Air {
                size: [0.64, 0.32, 0.44],
                device: AirDevice::Cylinder {
                    stroke: 0.45,
                    bore_m: 0.032,
                    dead_volume_l: 0.035,
                    spring_preload_n: 24.0,
                    spring_n_m: 150.0,
                    damping_n_s_m: 95.0,
                },
            },
            PartKind::WaterFiller {
                size: [0.35, 0.40, 0.40],
                max_flow_l_s: 0.15,
                dose_l: 0.45,
            },
        ])
}

pub(super) fn placement_height(kind: &PartKind, spec: Option<ProductSpec<'_>>) -> f32 {
    spec.map_or_else(
        || match *kind {
            PartKind::Equipment {
                equipment: Equipment::Fence | Equipment::SafetyDoor | Equipment::StackLight,
                size,
                ..
            } => size[1] * 0.5,
            PartKind::Equipment {
                equipment: Equipment::Elevator | Equipment::Palletizer | Equipment::StackerCrane,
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
            PartKind::FlowGuide { height, .. } => 0.71 + height * 0.5,
            _ => 0.6,
        },
        |spec| 0.02 + spec.size[1] * 0.5,
    )
}

fn palette() -> [PartKind; 7] {
    [
        PartKind::Conveyor {
            size: [2.0, 0.22, 1.0],
            speed: 1.0,
        },
        PartKind::Pusher {
            stroke: 0.9,
            speed: 1.0,
        },
        PartKind::Sensor { range: 1.2 },
        PartKind::Emitter {
            interval: 2.0,
            emission: None,
            random_spawn_belt: None,
            size: [0.42, 0.38, 0.46],
            mass: 2.0,
        },
        PartKind::Remover {
            size: [0.3, 1.0, 1.2],
        },
        PartKind::Barrier {
            size: [2.0, 0.25, 0.07],
        },
        PartKind::Crate {
            size: [0.42, 0.38, 0.46],
            mass: 2.0,
        },
    ]
}

fn equipment_palette() -> impl Iterator<Item = PartKind> {
    Equipment::ALL
        .into_iter()
        .map(|equipment| PartKind::Equipment {
            size: equipment.size(),
            equipment,
            scale_capacity: 20,
        })
        .chain(std::iter::once(PartKind::FlowGuide {
            length: 2.0,
            height: 0.18,
            inlet: 0.95,
            outlet: 0.64,
        }))
}

fn station_palette() -> [PartKind; 7] {
    let mut two_axis = Robot {
        two_axis: true,
        speed: 2.0,
        ..Robot::default()
    };
    for step in &mut two_axis.program {
        if let RobotStep::Move { at } = step {
            at[0] *= 0.5;
            at[1] *= 0.65;
            at[2] = 0.0;
        }
    }
    [
        PartKind::Machine {
            machine: Machine::default(),
        },
        PartKind::Machine {
            machine: Machine::assembly_table(AssemblyMode::Manual),
        },
        PartKind::Machine {
            machine: Machine::assembly_table(AssemblyMode::Automatic),
        },
        PartKind::Robot {
            robot: Robot::default(),
        },
        PartKind::Robot { robot: two_axis },
        PartKind::Staff {
            staff: Staff {
                role: StaffRole::Operator,
                area: "shop".into(),
                calendar: None,
            },
        },
        PartKind::Staff {
            staff: Staff {
                role: StaffRole::Technician,
                area: "shop".into(),
                calendar: None,
            },
        },
    ]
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
                Equipment::Fence | Equipment::SafetyDoor => Self::Guards,
                Equipment::StackLight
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
    catalog_label: Option<&'static str>,
}

impl Entry {
    fn equipment(language: Language, kind: PartKind, label: &'static str) -> Self {
        let category = Category::for_part(&kind);
        Self {
            name: language.text(label).into(),
            kind,
            product: None,
            category,
            catalog_label: Some(label),
        }
    }

    pub fn product(id: String, name: String, size: [f32; 3], mass: f32) -> Self {
        Self {
            name,
            kind: PartKind::Crate { size, mass },
            product: Some(id),
            category: Category::Products,
            catalog_label: None,
        }
    }

    pub fn height(&self, project: &Project) -> f32 {
        placement_height(
            &self.kind,
            self.product.as_deref().and_then(|id| project.product(id)),
        )
    }

    fn preview(&self, project: &Project, snapshot: &Snapshot) -> egui::ColorImage {
        let part = Part {
            id: String::new(),
            name: self.name.clone(),
            position: [0.0, self.height(project), 0.0],
            yaw: 0.0,
            product: self.product.clone(),
            accumulator_capacity: None,
            kind: self.kind.clone(),
        };
        viewport::part_thumbnail(project, &part, snapshot)
    }
}

fn built_in_entries(language: Language) -> Vec<Entry> {
    let mut entries: Vec<_> = presets()
        .map(|kind| {
            let label = kind.label();
            Entry::equipment(language, kind, label)
        })
        .collect();
    let mut add = |name, kind| entries.push(Entry::equipment(language, kind, name));

    for (name, size) in [
        ("Belt conveyor 1 m", [1.0, 0.22, 1.0]),
        ("Belt conveyor 4 m", [4.0, 0.22, 1.0]),
        ("Belt conveyor 6 m", [6.0, 0.22, 1.0]),
        ("Narrow belt conveyor", [2.0, 0.22, 0.45]),
    ] {
        add(name, PartKind::Conveyor { size, speed: 1.0 });
    }
    for (name, equipment, size, scale_capacity) in [
        (
            "Roller conveyor 4 m",
            Equipment::Roller,
            [4.0, 0.22, 1.1],
            20,
        ),
        (
            "Roller conveyor 6 m",
            Equipment::Roller,
            [6.0, 0.22, 1.1],
            20,
        ),
        (
            "Conveyor scale 100 kg",
            Equipment::Scale,
            [1.3, 0.22, 1.25],
            100,
        ),
        ("Long fence panel", Equipment::Fence, [2.4, 1.8, 0.08], 20),
        (
            "Wide stop blade",
            Equipment::StopBlade,
            [0.08, 0.12, 1.1],
            20,
        ),
    ] {
        add(
            name,
            PartKind::Equipment {
                equipment,
                size,
                scale_capacity,
            },
        );
    }
    add(
        "Straight guide",
        PartKind::FlowGuide {
            length: 2.0,
            height: 0.18,
            inlet: 0.66,
            outlet: 0.66,
        },
    );

    entries
}

#[derive(Serialize)]
pub(super) struct StandPreset {
    pub id: &'static str,
    pub name: String,
    pub kind: Kind,
}

fn stand_equipment(language: Language) -> impl Iterator<Item = (StandPreset, Entry)> {
    built_in_entries(language).into_iter().filter_map(|entry| {
        let (id, kind) = match entry.catalog_label? {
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
        candidate.validate()?;
        *project = candidate;
    }
    Ok(count)
}

pub(super) struct Library {
    entries: Vec<Entry>,
    textures: HashMap<usize, TextureHandle>,
    filter: Option<Category>,
    query: String,
}

impl Library {
    pub fn category(&self) -> Option<Category> {
        self.filter
    }

    pub fn set_category(&mut self, category: Option<Category>) {
        if self.filter != category {
            self.filter = category;
            self.query.clear();
        }
    }

    pub fn new(project: &Project, language: Language) -> Self {
        let mut entries = built_in_entries(language);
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
        Self {
            entries,
            textures: HashMap::new(),
            filter: None,
            query: String::new(),
        }
    }

    pub fn ui(
        &mut self,
        ui: &mut Ui,
        project: &Project,
        snapshot: &Snapshot,
        language: Language,
    ) -> Option<Entry> {
        ui.add(
            egui::TextEdit::singleline(&mut self.query).hint_text(language.text("Search elements")),
        );
        ui.label(
            egui::RichText::new(language.text("Click to add or drag to the scene"))
                .color(ui.visuals().weak_text_color()),
        );
        let query = self.query.trim().to_lowercase();
        let visible: Vec<_> = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| {
                self.filter
                    .is_none_or(|category| entry.category == category)
                    && (entry.name.to_lowercase().contains(&query)
                        || entry
                            .product
                            .as_deref()
                            .is_some_and(|id| id.contains(&query))
                        || entry.kind.label().to_lowercase().contains(&query))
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
                    ui.horizontal(|ui| {
                        for &index in row {
                            let entry = &self.entries[index];
                            let (rect, response) = ui.allocate_exact_size(
                                Vec2::new(142.0, 116.0),
                                egui::Sense::click_and_drag(),
                            );
                            if !ui.is_rect_visible(rect) {
                                continue;
                            }
                            let painter = ui.painter_at(rect);
                            let style = ui.style().interact(&response);
                            painter.rect(
                                rect,
                                3.0,
                                style.weak_bg_fill,
                                style.bg_stroke,
                                StrokeKind::Inside,
                            );
                            let texture = self.textures.entry(index).or_insert_with(|| {
                                ui.ctx().load_texture(
                                    format!("library-preview-{index}"),
                                    entry.preview(project, snapshot),
                                    egui::TextureOptions::LINEAR,
                                )
                            });
                            let image = Rect::from_min_size(
                                rect.min + Vec2::splat(5.0),
                                Vec2::new(132.0, 78.0),
                            );
                            painter.image(
                                texture.id(),
                                image,
                                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                                Color32::WHITE,
                            );
                            let galley = painter.layout(
                                entry.name.clone(),
                                egui::TextStyle::Body.resolve(ui.style()),
                                ui.visuals().text_color(),
                                132.0,
                            );
                            painter.galley(
                                Pos2::new(
                                    rect.center().x - galley.size().x * 0.5,
                                    image.bottom() + 3.0,
                                ),
                                galley,
                                ui.visuals().text_color(),
                            );
                            response.widget_info(|| {
                                egui::WidgetInfo::labeled(egui::Role::Button, true, &entry.name)
                            });
                            if response.drag_started() {
                                response.dnd_set_drag_payload(entry.clone());
                            }
                            if response.clicked() {
                                chosen = Some(entry.clone());
                            }
                            response.on_hover_text(&entry.name);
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
    fn catalog_presets_have_renderable_models_and_valid_projects() -> anyhow::Result<()> {
        let mut project = Project::demo();
        let snapshot = Simulation::new(project.clone())?.snapshot();
        let catalog = Library::new(&project, Language::Russian);
        project.parts.clear();
        project.drivers.clear();
        project.initial_commands.clear();
        project.tag_names.clear();
        project.signal_faults.clear();
        for (index, entry) in catalog.entries.iter().enumerate() {
            let image = entry.preview(&project, &snapshot);
            let background = image.pixels[0];
            assert!(
                image
                    .pixels
                    .iter()
                    .filter(|&&pixel| pixel != background)
                    .count()
                    > 30,
                "Empty preview for {}",
                entry.name
            );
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
