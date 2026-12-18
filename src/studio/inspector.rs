use eframe::egui::{self, RichText, Ui};

use super::{i18n::Language, production_ui};
use crate::{
    production::Equipment,
    project::{
        Part, PartKind, Pipe, Project, Tag, Value,
        media::{AirDevice, CoolantRecipe, CoolantSolute, GlycolDevice, Medium, SteamDevice, SteamExchanger},
    },
};

fn coolant_controls(ui: &mut Ui, language: Language, device: &mut GlycolDevice) -> bool {
    let (volume_l, initial_temperature_c, current) = match *device {
        GlycolDevice::Buffer { volume_l, initial_temperature_c } => (volume_l, initial_temperature_c, None),
        GlycolDevice::SolutionBuffer { volume_l, initial_temperature_c, coolant } => {
            (volume_l, initial_temperature_c, Some(coolant))
        }
        _ => return false,
    };
    let default = "Default coolant (30% propylene glycol by mass)";
    let previous = current.map(|recipe| recipe.solute);
    let mut selected = previous;
    ui.label(language.text("Coolant composition"));
    egui::ComboBox::from_id_salt("coolant composition")
        .selected_text(language.text(previous.map_or(default, CoolantSolute::label)))
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut selected, None, language.text(default));
            for solute in [
                CoolantSolute::PropyleneGlycol,
                CoolantSolute::EthyleneGlycol,
                CoolantSolute::SodiumChloride,
                CoolantSolute::Glycerol,
                CoolantSolute::CalciumChloride,
            ] {
                ui.selectable_value(&mut selected, Some(solute), language.text(solute.label()));
            }
        });
    let mut changed = selected != previous;
    if changed {
        *device = match selected {
            None => GlycolDevice::Buffer { volume_l, initial_temperature_c },
            Some(solute) => GlycolDevice::SolutionBuffer {
                volume_l,
                initial_temperature_c: initial_temperature_c.clamp(1.0, solute.max_temperature_c()),
                coolant: CoolantRecipe {
                    solute,
                    mass_percent: current.map_or(30, |recipe| recipe.mass_percent)
                        .min(solute.max_mass_percent()),
                },
            },
        };
    }
    if let GlycolDevice::SolutionBuffer { coolant, .. } = device {
        ui.horizontal_wrapped(|ui| {
            ui.label(language.text("Coolant concentration (% by mass)"));
            changed |= ui.add(egui::DragValue::new(&mut coolant.mass_percent)
                .range(1..=coolant.solute.max_mass_percent())).changed();
        });
    }
    changed
}

pub(super) fn properties(
    ui: &mut Ui,
    language: Language,
    project: &Project,
    index: usize,
    editable: bool,
) -> Option<Part> {
    let mut part = project.parts.get(index)?.clone();
    let products = &project.products;
    let production = &project.production;
    let doors: Vec<_> = project
        .parts
        .iter()
        .filter(|part| {
            matches!(
                part.kind,
                PartKind::Equipment {
                    equipment: Equipment::SafetyDoor,
                    ..
                }
            )
        })
        .map(|part| (part.id.clone(), part.name.clone()))
        .collect();
    let robots: Vec<_> = project
        .parts
        .iter()
        .filter(|part| matches!(part.kind, PartKind::Robot { .. }))
        .map(|part| (part.id.clone(), part.name.clone()))
        .collect();
    let feed_belts: Vec<_> = project
        .parts
        .iter()
        .filter(|belt| belt.feed_station(part.position).is_some())
        .map(|part| (part.id.clone(), part.name.clone()))
        .collect();
    let unload_robot = project.parts.iter().any(|station| {
        matches!(&station.kind, PartKind::Machine { machine } if machine.unload_robot.as_deref() == Some(part.id.as_str()))
    });
    let manufactured = |id: &str| {
        project
            .parts
            .iter()
            .any(|part| matches!(&part.kind, PartKind::Machine { machine } if machine.output == id))
    };
    let mut changed = false;
    ui.label(
        RichText::new(language.text(part.kind.label()))
            .size(18.0)
            .strong(),
    );
    ui.label(
        RichText::new(&part.id)
            .monospace()
            .color(ui.visuals().weak_text_color()),
    );
    if let Some(defaults) = project.water_defaults.get(&part.id) {
        ui.label(language.text("Defaults applied during DWSIM migration"));
        for field in defaults {
            ui.label(language.text(field.label()));
        }
    }
    ui.add_enabled_ui(editable, |ui| {
        changed |= ui.text_edit_singleline(&mut part.name).changed();
        ui.label(
            RichText::new(language.text("Position (m)")).color(ui.visuals().weak_text_color()),
        );
        changed |= dimensions(ui, &mut part.position, -1000.0..=1000.0);
        changed |= parameter(
            ui,
            language.text("Yaw (°)"),
            &mut part.yaw,
            -360.0..=360.0,
            1.0,
        );
        if matches!(
            part.kind,
            PartKind::Emitter { emission: None, .. } | PartKind::Crate { .. }
        ) {
            let emitter = matches!(part.kind, PartKind::Emitter { .. });
            changed |= production_ui::filtered_product_picker(
                ui,
                language,
                "Product",
                &mut part.product,
                products,
                Some("Manual box"),
                |id| !emitter || !manufactured(id),
            );
        }
        if part.supports_accumulation() {
            let mut accumulator = part.accumulator_capacity.is_some();
            if ui
                .checkbox(&mut accumulator, language.text("Use as accumulator"))
                .changed()
            {
                part.accumulator_capacity = accumulator.then_some(1);
                changed = true;
            }
            if let Some(capacity) = &mut part.accumulator_capacity {
                ui.horizontal_wrapped(|ui| {
                    ui.label(language.text("Accumulator capacity"))
                        .on_hover_text(language.text("Capacity configured for this section"));
                    changed |= ui
                        .add(egui::DragValue::new(capacity).range(1..=u32::MAX))
                        .changed();
                });
            }
        }
        match &mut part.kind {
            PartKind::Conveyor { size, speed, surface } => {
                ui.label(
                    RichText::new(language.text("Length / height / width"))
                        .color(ui.visuals().weak_text_color()),
                );
                changed |= dimensions(ui, size, 0.02..=1000.0);
                changed |= parameter(
                    ui,
                    language.text("Max speed (m/s)"),
                    speed,
                    0.02..=1000.0,
                    0.05,
                );
                changed |= parameter(ui, language.text("Belt acceleration (m/s²)"),
                    &mut surface.acceleration_m_s2, 0.001..=1000.0, 0.05);
                changed |= parameter(ui, language.text("Surface friction coefficient"),
                    &mut surface.friction, 0.0..=f32::MAX, 0.01);
            }
            PartKind::Pusher { stroke, speed } => {
                changed |= parameter(ui, language.text("Stroke (m)"), stroke, 0.02..=1000.0, 0.02);
                changed |= parameter(ui, language.text("Speed (m/s)"), speed, 0.02..=1000.0, 0.05);
            }
            PartKind::Sensor { range } => {
                changed |= parameter(ui, language.text("Range (m)"), range, 0.02..=1000.0, 0.02);
            }
            PartKind::Emitter {
                interval,
                size,
                mass,
                emission,
                random_spawn_belt,
            } => {
                changed |= parameter(
                    ui,
                    language.text("Interval (s)"),
                    interval,
                    0.02..=1000.0,
                    0.05,
                );
                changed |= production_ui::emission(ui, language, emission, products, |id| {
                    !manufactured(id)
                });
                let emits_manufactured = emission.as_ref().map_or_else(
                    || part.product.as_deref().is_some_and(manufactured),
                    |recipe| recipe.products().any(manufactured),
                );
                if emits_manufactured {
                    ui.colored_label(
                        ui.visuals().error_fg_color,
                        language
                            .text("Choose a product without a production recipe for the emitter."),
                    );
                }
                let before = random_spawn_belt.clone();
                let belt_name = feed_belts
                    .iter()
                    .find_map(|(id, name)| (Some(id) == before.as_ref()).then_some(name.as_str()))
                    .unwrap_or_else(|| {
                        language.text(if before.is_some() {
                            "Conveyor outside the feed area"
                        } else {
                            "Fixed position"
                        })
                    });
                if before.is_some() && !feed_belts.iter().any(|(id, _)| Some(id) == before.as_ref())
                {
                    ui.label(
                        language.text("Place the emitter above its conveyor to resume feeding."),
                    );
                }
                egui::ComboBox::from_label(language.text("Random spawn on conveyor"))
                    .selected_text(belt_name)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            random_spawn_belt,
                            None,
                            language.text("Fixed position"),
                        );
                        for (id, name) in &feed_belts {
                            ui.selectable_value(random_spawn_belt, Some(id.clone()), name);
                        }
                    });
                changed |= before != *random_spawn_belt;
                if emission.is_none() && part.product.is_none() {
                    changed |= parameter(ui, language.text("Mass (kg)"), mass, 0.02..=1000.0, 0.05);
                    changed |= dimensions(ui, size, 0.02..=1000.0);
                }
            }
            PartKind::Crate { size, mass } => {
                if part.product.is_none() {
                    changed |= parameter(ui, language.text("Mass (kg)"), mass, 0.02..=1000.0, 0.05);
                    changed |= dimensions(ui, size, 0.02..=1000.0);
                }
            }
            PartKind::Equipment {
                equipment,
                size,
                scale_capacity,
            } => {
                if *equipment == Equipment::GuardTunnel {
                    let bottom = part.position[1] - size[1] * 0.5;
                    for (axis, label) in [(0, "Width (m)"), (1, "Height (m)"), (2, "Length (m)")] {
                        if parameter(ui, language.text(label), &mut size[axis], 0.02..=1000., 0.01) {
                            changed = true;
                            if axis == 1 {
                                part.position[1] = bottom + size[1] * 0.5;
                            }
                        }
                    }
                    let [(_, side), _, (_, roof)] = crate::production::tunnel_boxes(*size);
                    ui.label(format!("{}   {:.3} × {:.3} {}", language.text("Clear opening"),
                        size[0] - 2. * side[0], size[1] - roof[1], language.text("m")));
                } else if *equipment == Equipment::ReinforcedTable {
                    for (axis, label) in [(1, "Height (m)"), (2, "Width (m)"), (0, "Length (m)")] {
                        changed |= parameter(ui, language.text(label), &mut size[axis], 0.02..=1000.0, 0.01);
                    }
                } else {
                    changed |= dimensions(ui, size, 0.02..=1000.0);
                }
                let installation = match equipment {
                    Equipment::GuardTunnel => Some("X spans the tunnel, Y is its outer height, Z follows the conveyor."),
                    Equipment::LightArray => Some("Staff detection only monitors the opening. It does not stop the robot."),
                    Equipment::RfidReader => Some("Aim the antenna along local +X at the path of tagged loads."),
                    Equipment::VisionSensor => Some("Aim local +X at the inspection zone with a clear line of sight."),
                    Equipment::Encoder => Some("Place the encoder beside a belt or driven roller conveyor."),
                    Equipment::Elevator => Some("Align conveyors with the platform at the required elevations."),
                    Equipment::Palletizer => Some("Feed boxes on the negative local X side and place a pallet on the positive side."),
                    Equipment::StackerCrane => Some("Place a load on the exchange deck beside the carriage rail. Rack slots are numbered from the lower left."),
                    _ => None,
                };
                if let Some(installation) = installation {
                    ui.label(language.text(installation));
                }
                if *equipment == Equipment::Scale {
                    ui.horizontal(|ui| {
                        changed |= ui
                            .selectable_value(scale_capacity, 20, language.text("20 kg"))
                            .changed();
                        changed |= ui
                            .selectable_value(scale_capacity, 100, language.text("100 kg"))
                            .changed();
                    });
                }
            }
            PartKind::Machine { machine } => {
                changed |= production_ui::machine(ui, language, machine, products, &doors, &robots)
            }
            PartKind::Robot { robot } => {
                if unload_robot {
                    ui.label(language.text("This robot unloads machines automatically."));
                }
                changed |= production_ui::robot(ui, language, robot, unload_robot)
            }
            PartKind::Staff { staff } => {
                changed |= production_ui::staff(ui, language, staff, production)
            }
            PartKind::FlowGuide {
                length,
                height,
                inlet,
                outlet,
            } => {
                for (label, value) in [
                    ("Length (m)", length),
                    ("Height (m)", height),
                    ("Inlet width (m)", &mut *inlet),
                ] {
                    changed |= parameter(ui, language.text(label), value, 0.02..=1000.0, 0.01);
                }
                if *outlet > *inlet {
                    *outlet = *inlet;
                    changed = true;
                }
                changed |= parameter(
                    ui,
                    language.text("Outlet width (m)"),
                    outlet,
                    0.02..=*inlet,
                    0.01,
                );
            }
            PartKind::HeatedTank(tank) => {
                changed |= dimensions(ui, &mut tank.size, 0.02..=1000.0);
                for (label, value) in [
                    (
                        "Initial water temperature (°C)",
                        &mut tank.initial_temperature_c,
                    ),
                    ("Ambient temperature (°C)", &mut tank.ambient_temperature_c),
                ] {
                    changed |= parameter(ui, language.text(label), value, 0.0..=99.9, 0.1);
                }
                for (label, value, min, speed) in [
                    ("Working volume (L)", &mut tank.volume_l, 0.01, 0.1),
                    ("Heat loss (W/K)", &mut tank.heat_loss_w_per_k, 0.0, 0.1),
                    (
                        "Maximum heater power (W)",
                        &mut tank.heater_max_w,
                        0.01,
                        1.0,
                    ),
                ] {
                    changed |= parameter(ui, language.text(label), value, min..=f32::MAX, speed);
                }
                if tank.networked {
                    let mut initial = tank.starting_volume_l().clamp(0.0, tank.volume_l);
                    if parameter(
                        ui,
                        language.text("Initial water volume (L)"),
                        &mut initial,
                        0.0..=tank.volume_l,
                        0.1,
                    ) || tank
                        .initial_volume_l
                        .is_some_and(|volume| volume > tank.volume_l)
                    {
                        tank.initial_volume_l = Some(initial);
                        changed = true;
                    }
                } else {
                    changed |= parameter(
                        ui,
                        language.text("Feed temperature (°C)"),
                        &mut tank.feed_temperature_c,
                        0.0..=99.9,
                        0.1,
                    );
                    changed |= parameter(
                        ui,
                        language.text("Maximum feed (L/s)"),
                        &mut tank.feed_max_l_s,
                        0.0..=f32::MAX,
                        0.001,
                    );
                }
            }
            PartKind::WaterSource {
                size,
                temperature_c,
                max_flow_l_s,
                dirt_mg_l,
            } => {
                changed |= dimensions(ui, size, 0.02..=1000.0);
                changed |= parameter(
                    ui,
                    language.text("Water temperature (°C)"),
                    temperature_c,
                    0.0..=99.9,
                    0.1,
                );
                changed |= parameter(
                    ui,
                    language.text("Water dirt (mg/L)"),
                    dirt_mg_l,
                    0.0..=f32::MAX,
                    1.0,
                );
                changed |= parameter(
                    ui,
                    language.text("Maximum flow (L/s)"),
                    max_flow_l_s,
                    0.0..=f32::MAX,
                    0.001,
                );
            }
            PartKind::WaterPump {
                size,
                max_flow_l_s,
                shutoff_head_m,
                dirt_limit_mg,
            } => {
                changed |= dimensions(ui, size, 0.02..=1000.0);
                changed |= parameter(
                    ui,
                    language.text("Rated flow at zero head (L/s)"),
                    max_flow_l_s,
                    0.0..=f32::MAX,
                    0.001,
                );
                changed |= parameter(
                    ui,
                    language.text("Shutoff head (m)"),
                    shutoff_head_m,
                    f32::MIN_POSITIVE..=f32::MAX,
                    0.05,
                );
                changed |= parameter(
                    ui,
                    language.text("Pump dirt limit (mg)"),
                    dirt_limit_mg,
                    0.01..=f32::MAX,
                    1.0,
                );
            }
            PartKind::WaterValve {
                size,
                max_flow_l_s,
                open_resistance,
            } => {
                changed |= dimensions(ui, size, 0.02..=1000.0);
                changed |= parameter(
                    ui,
                    language.text("Maximum flow (L/s)"),
                    max_flow_l_s,
                    0.0..=f32::MAX,
                    0.001,
                );
                changed |= parameter(
                    ui,
                    language.text("Fully open valve resistance"),
                    open_resistance,
                    0.0..=f32::MAX,
                    0.1,
                );
            }
            PartKind::WaterDrain { size, max_flow_l_s } => {
                changed |= dimensions(ui, size, 0.02..=1000.0);
                changed |= parameter(
                    ui,
                    language.text("Maximum flow (L/s)"),
                    max_flow_l_s,
                    0.0..=f32::MAX,
                    0.001,
                );
            }
            PartKind::WaterJunction { size, .. } | PartKind::WaterInstrument { size, .. } => {
                changed |= dimensions(ui, size, 0.02..=1000.0);
            }
            PartKind::WaterFilter {
                size,
                clean_resistance,
                dirty_resistance,
                capacity_mg,
                efficiency_pct,
            } => {
                changed |= dimensions(ui, size, 0.02..=1000.0);
                changed |= parameter(
                    ui,
                    language.text("Clean filter resistance"),
                    clean_resistance,
                    0.0..=*dirty_resistance,
                    0.1,
                );
                changed |= parameter(
                    ui,
                    language.text("Loaded filter resistance"),
                    dirty_resistance,
                    *clean_resistance..=f32::MAX,
                    0.1,
                );
                changed |= parameter(
                    ui,
                    language.text("Filter capacity (mg)"),
                    capacity_mg,
                    0.01..=f32::MAX,
                    1.0,
                );
                changed |= parameter(
                    ui,
                    language.text("Filter efficiency (%)"),
                    efficiency_pct,
                    0.0..=100.0,
                    0.1,
                );
            }
            PartKind::WaterHeater { size, max_power_w } => {
                changed |= dimensions(ui, size, 0.02..=1000.0);
                changed |= parameter(
                    ui,
                    language.text("Maximum heater power (W)"),
                    max_power_w,
                    0.01..=f32::MAX,
                    1.0,
                );
            }
            PartKind::WaterHeatExchanger {
                size,
                conductance_w_k,
                resistance,
                secondary_medium,
                steam,
            } => {
                changed |= dimensions(ui, size, 0.02..=1000.0);
                changed |= parameter(
                    ui,
                    language.text("Thermal conductance (W/K)"),
                    conductance_w_k,
                    0.01..=f32::MAX,
                    1.0,
                );
                changed |= parameter(
                    ui,
                    language.text("Circuit resistance"),
                    resistance,
                    0.0..=f32::MAX,
                    0.1,
                );
                let connected = project.pipes.iter().any(|pipe| {
                    (pipe.from == part.id && pipe.from_port == 1)
                        || (pipe.to == part.id && pipe.to_port == 1)
                });
                ui.add_enabled_ui(!connected, |ui| {
                    let before = *secondary_medium;
                    egui::ComboBox::new("secondary-medium", language.text("Secondary medium"))
                        .selected_text(language.text(match before {
                            Medium::Steam => "Steam to condensate",
                            Medium::PropyleneGlycol30 => "Coolant circuit",
                            _ => "Water",
                        }))
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                secondary_medium,
                                Medium::Water,
                                language.text("Water"),
                            );
                            ui.selectable_value(
                                secondary_medium,
                                Medium::PropyleneGlycol30,
                                language.text("Coolant circuit"),
                            );
                            ui.selectable_value(
                                secondary_medium,
                                Medium::Steam,
                                language.text("Steam to condensate"),
                            );
                        });
                    if before != *secondary_medium {
                        *steam = (*secondary_medium == Medium::Steam).then(SteamExchanger::default);
                        changed = true;
                    }
                });
                if let Some(steam) = steam {
                    changed |= parameter(
                        ui,
                        language.text("Condensation pressure (kPa abs)"),
                        &mut steam.pressure_kpa_abs,
                        SteamExchanger::PRESSURE_RANGE,
                        1.0,
                    );
                    changed |= parameter(
                        ui,
                        language.text("Condensate capacity (kg)"),
                        &mut steam.condensate_capacity_kg,
                        0.001..=f32::MAX,
                        0.01,
                    );
                }
            }
            PartKind::Steam { size, device } => {
                changed |= dimensions(ui, size, 0.02..=1000.0);
                if let SteamDevice::Source {
                    pressure_kpa_abs, ..
                }
                | SteamDevice::Receiver { pressure_kpa_abs } = device
                {
                    changed |= parameter(
                        ui,
                        language.text("Boundary pressure (kPa abs)"),
                        pressure_kpa_abs,
                        crate::project::media::ATMOSPHERE_KPA..=1000.0,
                        1.0,
                    );
                }
                if let SteamDevice::Source { max_flow_kg_s, .. }
                | SteamDevice::Valve { max_flow_kg_s }
                | SteamDevice::Trap { max_flow_kg_s } = device
                {
                    changed |= parameter(
                        ui,
                        language.text("Rated mass flow (kg/s)"),
                        max_flow_kg_s,
                        0.00001..=f32::MAX,
                        0.001,
                    );
                }
            }
            PartKind::Glycol { size, device } => {
                changed |= dimensions(ui, size, 0.02..=1000.0);
                changed |= coolant_controls(ui, language, device);
                let fields: &mut [(&str, &mut f32, f32, f32, f32)] = match device {
                    GlycolDevice::Buffer {
                        volume_l,
                        initial_temperature_c,
                    } => &mut [
                        ("Buffer volume (L)", volume_l, 0.001, 100000.0, 0.1),
                        (
                            "Initial temperature (°C)",
                            initial_temperature_c,
                            -10.0,
                            95.0,
                            0.1,
                        ),
                    ],
                    GlycolDevice::SolutionBuffer { volume_l, initial_temperature_c, coolant } => &mut [
                        ("Buffer volume (L)", volume_l, 0.001, 100000.0, 0.1),
                        ("Initial temperature (°C)", initial_temperature_c, 1.0,
                         coolant.solute.max_temperature_c(), 0.1),
                    ],
                    GlycolDevice::Junction { .. } => &mut [],
                    GlycolDevice::BranchValve { resistance } => &mut [
                        ("Fully open resistance", resistance, 0.0001, 1e8, 0.1),
                    ],
                    GlycolDevice::Pump {
                        shutoff_head_m,
                        max_flow_l_s,
                    } => &mut [
                        ("Shutoff head (m)", shutoff_head_m, 0.01, 1000.0, 0.1),
                        ("Maximum flow (L/s)", max_flow_l_s, 0.0001, 1000.0, 0.01),
                    ],
                    GlycolDevice::Cooler {
                        ambient_temperature_c,
                        conductance_w_k,
                        max_power_w,
                    } => &mut [
                        (
                            "Ambient temperature (°C)",
                            ambient_temperature_c,
                            -10.0,
                            95.0,
                            0.1,
                        ),
                        ("Thermal conductance (W/K)", conductance_w_k, 0.01, 1e8, 1.0),
                        ("Cooling capacity (W)", max_power_w, 0.01, 1e8, 1.0),
                    ],
                };
                for (name, value, min, max, speed) in fields {
                    changed |= parameter(ui, language.text(name), value, *min..=*max, *speed);
                }
            }
            PartKind::Air { size, device } => {
                changed |= dimensions(ui, size, 0.02..=1000.0);
                let fields: &mut [(&str, &mut f32, f32, f32, f32)] = match device {
                    AirDevice::Source {
                        max_pressure_kpa_abs,
                        max_flow_g_s,
                    } => &mut [
                        (
                            "Maximum absolute pressure (kPa)",
                            max_pressure_kpa_abs,
                            crate::project::media::ATMOSPHERE_KPA,
                            10000.0,
                            1.0,
                        ),
                        ("Maximum mass flow (g/s)", max_flow_g_s, 0.001, 1e5, 0.1),
                    ],
                    AirDevice::Receiver {
                        volume_l,
                        initial_pressure_kpa_abs,
                    } => &mut [
                        ("Receiver volume (L)", volume_l, 0.001, 1e5, 0.1),
                        (
                            "Initial absolute pressure (kPa)",
                            initial_pressure_kpa_abs,
                            0.001,
                            10000.0,
                            1.0,
                        ),
                    ],
                    AirDevice::Valve {
                        supply_area_mm2,
                        exhaust_area_mm2,
                    } => &mut [
                        ("Supply orifice (mm²)", supply_area_mm2, 0.0, 10000.0, 0.05),
                        (
                            "Exhaust orifice (mm²)",
                            exhaust_area_mm2,
                            0.0,
                            10000.0,
                            0.05,
                        ),
                    ],
                    AirDevice::Cylinder {
                        stroke,
                        bore_m,
                        dead_volume_l,
                        spring_preload_n,
                        spring_n_m,
                        damping_n_s_m,
                    } => &mut [
                        ("Stroke (m)", stroke, 0.001, 10.0, 0.01),
                        ("Bore (m)", bore_m, 0.001, 2.0, 0.001),
                        ("Dead volume (L)", dead_volume_l, 0.001, 100.0, 0.001),
                        ("Spring preload (N)", spring_preload_n, 0.0, 1e5, 1.0),
                        ("Spring stiffness (N/m)", spring_n_m, 0.0, 1e5, 1.0),
                        ("Damping (N·s/m)", damping_n_s_m, 0.0, 1e5, 1.0),
                    ],
                    AirDevice::Exhaust => &mut [],
                };
                for (name, value, min, max, speed) in fields {
                    changed |= parameter(ui, language.text(name), value, *min..=*max, *speed);
                }
            }
            PartKind::WaterFiller {
                size,
                max_flow_l_s,
                dose_l,
            } => {
                changed |= dimensions(ui, size, 0.02..=1000.0);
                changed |= parameter(
                    ui,
                    language.text("Maximum flow (L/s)"),
                    max_flow_l_s,
                    0.0001..=f32::MAX,
                    0.001,
                );
                changed |= parameter(
                    ui,
                    language.text("Target dose (L)"),
                    dose_l,
                    0.0001..=f32::MAX,
                    0.01,
                );
            }
            PartKind::Remover { size } | PartKind::Barrier { size } => {
                changed |= dimensions(ui, size, 0.02..=1000.0)
            }
        }
    });
    (editable && changed).then_some(part)
}

pub(super) fn pipes(
    ui: &mut Ui,
    language: Language,
    project: &Project,
    id: &str,
    editable: bool,
) -> Option<Vec<Pipe>> {
    let mut change = None;
    let kind = &project.parts.iter().find(|part| part.id == id)?.kind;
    for outlet in [false, true] {
        let count = kind.water_port_count(outlet);
        for port in 0..count {
            let label = match (kind.port_medium(outlet, port), outlet, port) {
                (Some(Medium::Air), true, 0) if count > 1 => "Working port (A)",
                (Some(Medium::Air), true, 1) => "Exhaust port (R)",
                (Some(Medium::Air), false, _)
                    if matches!(
                        kind,
                        PartKind::Air {
                            device: AirDevice::Valve { .. },
                            ..
                        }
                    ) =>
                {
                    "Supply port (P)"
                }
                (Some(Medium::Air), true, _) => "Air outlet",
                (Some(Medium::Air), false, _) => "Air inlet",
                (Some(Medium::PropyleneGlycol30), true, _) => "Glycol outlet",
                (Some(Medium::PropyleneGlycol30), false, _) => "Glycol inlet",
                (Some(Medium::Steam), true, _) => "Steam outlet",
                (Some(Medium::Steam), false, _) => "Steam inlet",
                (Some(Medium::Condensate), true, _) => "Condensate outlet",
                (Some(Medium::Condensate), false, _) => "Condensate inlet",
                (_, true, _) => "Water outlet",
                (_, false, _) => "Water inlet",
            };
            if count > 1 && matches!(label, "Water outlet" | "Water inlet") {
                ui.label(format!("{} {}", language.text(label), port + 1));
            } else {
                ui.label(language.text(label));
            }
            change = pipe_port(ui, language, project, id, editable, outlet, port).or(change);
        }
    }
    change
}

fn pipe_port(
    ui: &mut Ui,
    language: Language,
    project: &Project,
    id: &str,
    editable: bool,
    outlet: bool,
    port: u8,
) -> Option<Vec<Pipe>> {
    let link = project.pipes.iter().enumerate().find(|(_, pipe)| {
        if outlet {
            pipe.from == id && pipe.from_port == port
        } else {
            pipe.to == id && pipe.to_port == port
        }
    });
    let mut connected = None;
    let mut removed = None;
    let mut updated = None;
    if let Some((index, pipe)) = link {
        let other_id = if outlet { &pipe.to } else { &pipe.from };
        let other = project
            .parts
            .iter()
            .find(|part| &part.id == other_id)
            .unwrap();
        let other_port = if outlet { pipe.to_port } else { pipe.from_port };
        ui.label(format!(
            "{} ({}) · {}",
            other.name,
            other.id,
            other_port + 1
        ));
        let mut resistance = pipe.resistance_per_m;
        ui.add_enabled_ui(editable, |ui| {
            if parameter(
                ui,
                language.text("Pipe resistance per metre"),
                &mut resistance,
                f32::MIN_POSITIVE..=f32::MAX,
                0.1,
            ) {
                updated = Some((index, resistance));
            }
        });
        if ui
            .add_enabled(
                editable,
                egui::Button::new(language.text("Disconnect pipe")),
            )
            .clicked()
        {
            removed = Some(index);
        }
    } else {
        ui.add_enabled_ui(editable, |ui| {
            egui::ComboBox::from_id_salt((id, outlet, port))
                .selected_text(language.text("Connect pipe…"))
                .show_ui(ui, |ui| {
                    let mut available = false;
                    for other in &project.parts {
                        for other_port in 0..other.kind.water_port_count(!outlet) {
                            let mut pipe = if outlet {
                                Pipe::new(id, other.id.as_str())
                            } else {
                                Pipe::new(other.id.as_str(), id)
                            };
                            (pipe.from_port, pipe.to_port) = if outlet {
                                (port, other_port)
                            } else {
                                (other_port, port)
                            };
                            if project.can_connect_pipe(&pipe) {
                                available = true;
                                if ui
                                    .selectable_label(
                                        false,
                                        format!(
                                            "{} ({}) · {}",
                                            other.name,
                                            other.id,
                                            other_port + 1
                                        ),
                                    )
                                    .clicked()
                                {
                                    connected = Some(pipe);
                                }
                            }
                        }
                    }
                    if !available {
                        ui.label(language.text("No compatible free port"));
                    }
                });
        });
    }
    if connected.is_some() || removed.is_some() || updated.is_some() {
        let mut pipes = project.pipes.clone();
        if let Some(pipe) = connected {
            pipes.push(pipe);
        }
        if let Some((index, resistance)) = updated {
            pipes[index].resistance_per_m = resistance;
        }
        if let Some(index) = removed {
            pipes.remove(index);
        }
        ui.separator();
        return Some(pipes);
    }
    ui.separator();
    None
}

pub(super) enum TagNameAction {
    Rename(TagRename),
    RestoreDefault(String),
}

pub(super) struct TagRename {
    id: String,
    name: String,
    focus: bool,
}

pub(super) fn named_tag(
    ui: &mut Ui,
    language: Language,
    project: &Project,
    tag: &Tag,
    include_part: bool,
) -> Option<TagNameAction> {
    let custom = project.tag_names.get(&tag.id);
    let parts = tag.name.rsplit_once(" · ");
    let label = custom.map_or_else(
        || language.text(parts.map_or(tag.name.as_str(), |(_, role)| role)),
        String::as_str,
    );
    let text = match parts {
        Some((part, _)) if include_part && custom.is_none() => format!("{part} · {label}"),
        _ => label.to_owned(),
    };
    let response = ui.add(egui::Label::new(text).sense(egui::Sense::click()));
    let mut action = None;
    response.context_menu(|ui| {
        if ui.button(language.text("Rename tag…")).clicked() {
            action = Some(TagNameAction::Rename(TagRename {
                id: tag.id.clone(),
                name: label.to_owned(),
                focus: true,
            }));
            ui.close();
        }
        if custom.is_some()
            && ui
                .button(language.text("Restore default tag name"))
                .clicked()
        {
            action = Some(TagNameAction::RestoreDefault(tag.id.clone()));
            ui.close();
        }
    });
    response.on_hover_ui(|ui| {
        ui.set_max_width(320.0);
        ui.monospace(&tag.id);
        let (first, second) = match language {
            Language::Russian => (tag.description.ru, tag.description.en),
            Language::English => (tag.description.en, tag.description.ru),
        };
        ui.label(first);
        ui.label(second);
    });
    action
}

pub(super) fn rename_tag_dialog(
    ctx: &egui::Context,
    language: Language,
    pending: &mut Option<TagRename>,
) -> Option<(String, String)> {
    let draft = pending.as_mut()?;
    let response = egui::Modal::new(egui::Id::unique("rename-tag")).show(ctx, |ui| {
        ui.heading(language.text("Rename tag"));
        ui.monospace(&draft.id);
        ui.label(language.text("Tag display name"));
        let field = ui.add(egui::TextEdit::singleline(&mut draft.name).desired_width(260.0));
        if std::mem::take(&mut draft.focus) {
            field.request_focus();
        }
        let enter = field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
        let valid = !draft.name.trim().is_empty();
        ui.horizontal(|ui| {
            let save = ui
                .add_enabled(valid, egui::Button::new(language.text("Save tag name")))
                .clicked();
            let cancel = ui.button(language.text("Cancel")).clicked();
            (save || (valid && enter), cancel)
        })
        .inner
    });
    let (save, cancel) = response.inner;
    if save {
        let draft = pending.take().unwrap();
        return Some((draft.id, draft.name));
    }
    if cancel || response.should_close() {
        *pending = None;
    }
    None
}

pub(super) fn tag_input(ui: &mut Ui, tag: &Tag, value: &mut Value) {
    match value {
        Value::Bool(value) => {
            ui.checkbox(value, "");
        }
        Value::Float(value) => {
            let mut drag = egui::DragValue::new(value).speed(0.02).max_decimals(3);
            if tag.id.ends_with("flow_l_s") {
                drag = drag.min_decimals(4).max_decimals(6);
            }
            if let Some([lo, hi]) = tag.range {
                drag = drag.range(lo..=hi);
            }
            ui.add(drag);
        }
        Value::Int(value) => {
            ui.add(egui::DragValue::new(value));
        }
        Value::Extended(value) => {
            ui.label(value.to_string());
        }
    }
}

pub(super) fn dimensions(
    ui: &mut Ui,
    values: &mut [f32; 3],
    range: std::ops::RangeInclusive<f32>,
) -> bool {
    ui.horizontal(|ui| {
        let mut changed = false;
        for (name, value) in ["X", "Y", "Z"].into_iter().zip(values) {
            changed |= ui
                .add(
                    egui::DragValue::new(value)
                        .prefix(format!("{name} "))
                        .range(range.clone())
                        .speed(0.02),
                )
                .changed();
        }
        changed
    })
    .inner
}

pub(super) fn parameter(
    ui: &mut Ui,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    speed: f32,
) -> bool {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.add(egui::DragValue::new(value).range(range).speed(speed))
            .changed()
    })
    .inner
}
