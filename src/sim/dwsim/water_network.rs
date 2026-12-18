use std::{collections::BTreeMap, path::Path};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use crate::{
    project::{Part, PartKind, Project, Value, WaterMeasurement, media::Medium},
    sim::{
        filling::Batch,
        fluid::{Flow, HydraulicReadings, Network, PortFlows, Storage},
        tag_id,
    },
};

use super::{HZ, Readings, Simulation, Worker, glycol, steam};

#[derive(Default, Serialize)]
#[serde(rename_all = "PascalCase")]
struct Device {
    kind: &'static str,
    temperature_c: f64,
    dirt_mg_l: f64,
    #[serde(rename = "PowerKW")]
    power_kw: f64,
    #[serde(rename = "ConductanceWK")]
    conductance_w_k: f64,
    capacity_mg: f64,
    efficiency_percent: f64,
    volume_l: f64,
    initial_volume_l: f64,
    ambient_temperature_c: f64,
    #[serde(rename = "HeatLossWK")]
    heat_loss_w_k: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    glycol: Option<glycol::RingConfiguration>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    glycol_following: Vec<usize>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    glycol_branches: Vec<CoolantArm>,
    #[serde(skip_serializing_if = "Option::is_none")]
    steam: Option<steam::ShellConfiguration>,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct CoolantArm {
    stages: Vec<usize>,
    pipe_resistance: f64,
    exchanger_resistance: f64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    valve_resistance: Vec<f64>,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct Pipe {
    from: usize,
    from_port: u8,
    to: usize,
    to_port: u8,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct Configuration {
    apparatus: Vec<Device>,
    pipes: Vec<Pipe>,
    #[serde(skip_serializing_if = "Option::is_none")]
    step_seconds: Option<f64>,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct Command {
    heater_percent: f64,
    load_mg: f64,
    failures: i32,
    mixer_on: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    glycol_pump_enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    glycol_cooler_enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    glycol_valve_openings: Option<Vec<Vec<f64>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    steam_valve_opening_percent: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    steam_trap_enabled: Option<bool>,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct Request {
    #[serde(rename = "FlowsLS")]
    flows_l_s: Vec<f64>,
    devices: Vec<Command>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct FlowReading {
    #[serde(rename = "FlowLS")]
    flow_l_s: f64,
    temperature_c: f64,
    dirt_mg_l: f64,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct DeviceState {
    inlet: FlowReading,
    outlet: FlowReading,
    second_outlet: FlowReading,
    #[serde(rename = "PowerKW")]
    power_kw: f64,
    load_mg: f64,
    failures: i32,
    tank: Option<TankState>,
    glycol: Option<GlycolState>,
    steam: Option<steam::ShellState>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct GlycolState {
    #[serde(rename = "FlowLS")]
    flow_l_s: f64,
    #[serde(rename = "CommonFlowLS")]
    common_flow_l_s: Option<f64>,
    buffer_temperature_c: f64,
    exchanger_outlet_temperature_c: f64,
    return_temperature_c: f64,
    #[serde(rename = "CoolerHeatKW")]
    cooler_heat_kw: f64,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct TankState {
    volume_l: f64,
    temperature_c: f64,
    dirt_mg_l: f64,
    #[serde(rename = "HeaterKW")]
    heater_kw: f64,
    heater_blocked: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct State {
    time_seconds: f64,
    step_seconds: Option<f64>,
    devices: Vec<DeviceState>,
}

pub(super) struct Circuit {
    parts: Vec<Part>,
    pipe_keys: Vec<(String, u8)>,
    network: Network,
    worker: Worker,
    tanks: BTreeMap<String, Storage>,
    glycol_rings: BTreeMap<String, glycol::Ring>,
    steam_shells: BTreeMap<String, steam::Shell>,
    pending: Option<(HydraulicReadings, BTreeMap<String, Batch>)>,
}

impl Circuit {
    pub(super) fn start(assembly: &Path, region: &Project, step_seconds: Option<f64>) -> Result<Self> {
        let glycol_rings = glycol::rings(region)?;
        let steam_shells = steam::shells(region)?;
        let mut water = region.clone();
        water
            .parts
            .retain(|part| !matches!(part.kind, PartKind::Glycol { .. } | PartKind::Steam { .. }));
        let indexes: BTreeMap<_, _> = water
            .parts
            .iter()
            .enumerate()
            .map(|(index, part)| (part.id.as_str(), index))
            .collect();
        water.pipes.retain(|pipe| {
            indexes.contains_key(pipe.from.as_str()) && indexes.contains_key(pipe.to.as_str())
        });
        let configuration = Configuration {
            step_seconds,
            apparatus: water
                .parts
                .iter()
                .map(|part| {
                    let ring = glycol_rings.get(&part.id);
                    let mut modeled = device(
                        part,
                        ring.map(|ring| ring.config.clone()),
                        steam_shells.get(&part.id).map(|shell| shell.config.clone()),
                    )?;
                    if let Some(ring) = ring {
                        if let Some(parallel) = &ring.parallel {
                            modeled.glycol_branches = parallel
                                .arms
                                .iter()
                                .map(|arm| CoolantArm {
                                    stages: arm
                                        .stages
                                        .iter()
                                        .map(|id| indexes[id.as_str()])
                                        .collect(),
                                    pipe_resistance: arm.pipe_resistance,
                                    exchanger_resistance: arm.exchanger_resistance,
                                    valve_resistance: arm
                                        .valves
                                        .iter()
                                        .map(|valve| valve.resistance)
                                        .collect(),
                                })
                                .collect();
                        } else {
                            modeled.glycol_following = ring
                                .exchangers
                                .iter()
                                .skip(1)
                                .map(|id| indexes[id.as_str()])
                                .collect();
                        }
                    }
                    Ok(modeled)
                })
                .collect::<Result<_>>()?,
            pipes: water
                .pipes
                .iter()
                .map(|pipe| Pipe {
                    from: indexes[pipe.from.as_str()],
                    from_port: pipe.from_port,
                    to: indexes[pipe.to.as_str()],
                    to_port: pipe.to_port,
                })
                .collect(),
        };
        let mut worker = Worker::start(assembly, "--serve-water-network")?;
        worker.send(&configuration)?;
        Ok(Self {
            parts: water.parts.clone(),
            pipe_keys: water
                .pipes
                .iter()
                .map(|pipe| (pipe.from.clone(), pipe.from_port))
                .collect(),
            network: Network::new(&water),
            glycol_rings,
            steam_shells,
            tanks: BTreeMap::new(),
            worker,
            pending: None,
        })
    }

    pub(super) fn observe_service_controls(&mut self, simulation: &Simulation) {
        self.network
            .observe_service_controls(&|part, role| actuator(simulation, part, role));
    }

    pub(super) fn send(&mut self, simulation: &Simulation, dt: f64) -> Result<()> {
        let mut batches = simulation.filler_batches(dt);
        batches.retain(|id, _| self.parts.iter().any(|part| part.id == *id));

        let command = |part: &str, role: &str| actuator(simulation, part, role);
        // Evaluate the bottle gate before solving the demand, then commit the dose
        // at the same boundary while the bottle geometry is unchanged.
        let hydraulic =
            self.network
                .external_water_hydraulics(dt, &command, &|id| self.tanks[id], &|id| {
                    batches.get(id).map_or(0.0, |batch| batch.limit_l_s)
                });
        let mut request = Request {
            flows_l_s: self
                .pipe_keys
                .iter()
                .map(|port| hydraulic.rates.get(port).copied().unwrap_or(0.0))
                .collect(),
            devices: Vec::with_capacity(self.parts.len()),
        };
        for part in &self.parts {
            let (load_mg, failures) = self.network.service_values(&part.id);
            let glycol = self.glycol_rings.get(&part.id);
            let steam = self.steam_shells.get(&part.id);
            request.devices.push(Command {
                heater_percent: command(
                    &part.id,
                    if matches!(part.kind, PartKind::HeatedTank(_)) {
                        "heater_pct"
                    } else {
                        "power_pct"
                    },
                ),
                load_mg,
                failures,
                mixer_on: command(&part.id, "mixer_on") > 0.0,
                glycol_pump_enabled: glycol.map(|ring| command(&ring.pump, "enabled") > 0.0),
                glycol_cooler_enabled: glycol.map(|ring| command(&ring.cooler, "enabled") > 0.0),
                glycol_valve_openings: glycol
                    .and_then(|ring| ring.parallel.as_ref())
                    .filter(|parallel| parallel.arms.iter().any(|arm| !arm.valves.is_empty()))
                    .map(|parallel| {
                        parallel
                            .arms
                            .iter()
                            .map(|arm| {
                                arm.valves
                                    .iter()
                                    .map(|valve| command(&valve.id, "opening_pct"))
                                    .collect()
                            })
                            .collect()
                    }),
                steam_valve_opening_percent: steam
                    .map(|shell| command(&shell.valve, "opening_pct")),
                steam_trap_enabled: steam.map(|shell| command(&shell.trap, "enabled") > 0.0),
            });
        }
        self.worker.send(&request)?;
        self.pending = Some((hydraulic, batches));
        Ok(())
    }

    pub(super) fn receive(&mut self, readings: &mut Readings, tick: u64) -> Result<()> {
        let state: State = self.worker.receive()?;
        readings.confirm_step(tick, state.step_seconds)?;
        ensure!(
            state.time_seconds == tick as f64 / f64::from(HZ),
            "DWSIM and FactorySim clocks diverged"
        );
        ensure!(
            state.devices.len() == self.parts.len(),
            "DWSIM returned the wrong number of water network readings"
        );
        let pending = self.pending.take();
        if let Some((_, batches)) = &pending {
            ensure!(
                batches
                    .keys()
                    .all(|id| !readings.filler_batches.contains_key(id)),
                "a filler belongs to more than one DWSIM circuit"
            );
        }

        for ring in self.glycol_rings.values() {
            if let Some(parallel) = &ring.parallel {
                let rate = |arm: &glycol::Arm| -> Result<f64> {
                    let index = self
                        .parts
                        .iter()
                        .position(|part| part.id == arm.stages[0])
                        .context("the coolant branch has no modeled exchanger")?;
                    state.devices[index]
                        .glycol
                        .as_ref()
                        .map(|state| state.flow_l_s)
                        .context("DWSIM omitted the coolant branch state")
                };
                let first = rate(&parallel.arms[0])?;
                let second = rate(&parallel.arms[1])?;
                let (inlet_1, inlet_2) = if parallel.arms[0].return_port == 0 {
                    (first, second)
                } else {
                    (second, first)
                };
                set(readings, &parallel.splitter, "branch_1_l_s", first);
                set(readings, &parallel.splitter, "branch_2_l_s", second);
                set(readings, &parallel.mixer, "branch_1_l_s", inlet_1);
                set(readings, &parallel.mixer, "branch_2_l_s", inlet_2);
                for id in [&parallel.splitter, &parallel.mixer] {
                    set(readings, id, "flow_l_s", first + second);
                }
                for (arm, flow) in parallel.arms.iter().zip([first, second]) {
                    for valve in &arm.valves {
                        set(readings, &valve.id, "flow_l_s", flow);
                        #[cfg(feature = "studio")]
                        if tick > 0 && flow > 0.0 {
                            let step = readings.step_seconds;
                            readings
                                .water_volume_l
                                .push(((valve.id.clone(), 0), flow * step));
                        }
                    }
                }
                #[cfg(feature = "studio")]
                if tick > 0 {
                    let step = readings.step_seconds;
                    for (id, port, flow) in [
                        (&parallel.splitter, 0, first),
                        (&parallel.splitter, 1, second),
                        (&parallel.mixer, 0, first + second),
                    ] {
                        if flow > 0.0 {
                            readings
                                .water_volume_l
                                .push(((id.clone(), port), flow * step));
                        }
                    }
                }
            }
        }

        for (part, output) in self.parts.iter().zip(state.devices) {
            let (pressure, drop) = pending
                .as_ref()
                .and_then(|(hydraulic, _)| hydraulic.pressures.get(&part.id).copied())
                .unwrap_or_default();
            self.network
                .apply_external_service(&part.id, output.load_mg, output.failures);
            let id = &part.id;
            let outlets = part.kind.water_port_count(true);
            let main = if outlets == 0 {
                &output.inlet
            } else {
                &output.outlet
            };
            let flow = if matches!(part.kind, PartKind::WaterJunction { .. }) {
                output.outlet.flow_l_s + output.second_outlet.flow_l_s
            } else {
                main.flow_l_s
            };
            set(readings, id, "flow_l_s", flow);
            set(readings, id, "liquid_temp_c", main.temperature_c);
            set(readings, id, "dirt_mg_l", main.dirt_mg_l);
            if outlets == 2 {
                set(readings, id, "outlet_1_l_s", output.outlet.flow_l_s);
                set(readings, id, "outlet_2_l_s", output.second_outlet.flow_l_s);
            }
            match part.kind {
                PartKind::HeatedTank(ref config) => {
                    let tank = output
                        .tank
                        .context("DWSIM omitted the stored water state")?;
                    let capacity_l = f64::from(config.volume_l);
                    ensure!(
                        (0.0..=capacity_l).contains(&tank.volume_l),
                        "invalid inventory in DWSIM tank {id}"
                    );
                    self.tanks.insert(
                        id.clone(),
                        Storage {
                            volume_l: tank.volume_l,
                            capacity_l,
                            temperature_c: tank.temperature_c,
                            dirt_mg_l: tank.dirt_mg_l,
                        },
                    );
                    set(readings, id, "temperature_c", tank.temperature_c);
                    set(
                        readings,
                        id,
                        "level_pct",
                        100.0 * tank.volume_l / capacity_l,
                    );
                    set(readings, id, "heater_actual_w", tank.heater_kw * 1000.0);
                    readings.set(id, "heater_blocked", Value::Bool(tank.heater_blocked));
                    set(readings, id, "inflow_l_s", output.inlet.flow_l_s);
                    set(readings, id, "outflow_l_s", output.outlet.flow_l_s);
                }
                PartKind::WaterPump { dirt_limit_mg, .. } => {
                    let wear = output.load_mg / f64::from(dirt_limit_mg);
                    set(readings, id, "wear_pct", wear * 100.0);
                    readings.set(id, "failed", Value::Bool(wear >= 1.0));
                    readings.set(id, "failures", Value::Int(output.failures));
                }
                PartKind::WaterFilter { capacity_mg, .. } => {
                    set(
                        readings,
                        id,
                        "loading_pct",
                        100.0 * output.load_mg / f64::from(capacity_mg),
                    );
                    set(readings, id, "pressure_drop_kpa", drop);
                    set(readings, id, "inlet_dirt_mg_l", output.inlet.dirt_mg_l);
                }
                PartKind::WaterInstrument {
                    measurement: WaterMeasurement::Temperature,
                    ..
                } => set(readings, id, "temperature_c", output.inlet.temperature_c),
                PartKind::WaterInstrument {
                    measurement: WaterMeasurement::Pressure,
                    ..
                } => set(readings, id, "pressure_kpa", pressure),
                PartKind::WaterHeater { .. } => {
                    set(readings, id, "power_w", output.power_kw * 1000.0)
                }
                PartKind::WaterHeatExchanger { .. } => {
                    if let Some(shell) = self.steam_shells.get(id) {
                        let steam = output
                            .steam
                            .context("DWSIM omitted the steam shell state")?;
                        shell.publish(id, readings, &steam, tick);
                    } else {
                        set(readings, id, "heat_w", output.power_kw * 1000.0);
                    }
                    if let Some(glycol) = output.glycol {
                        if let Some(ring) = self.glycol_rings.get(id) {
                            let common_flow = glycol.common_flow_l_s.unwrap_or(glycol.flow_l_s);
                            for part in [&ring.buffer, &ring.pump, &ring.cooler] {
                                set(readings, part, "flow_l_s", common_flow);
                            }
                            set(
                                readings,
                                &ring.buffer,
                                "supply_temperature_c",
                                glycol.buffer_temperature_c,
                            );
                            set(
                                readings,
                                &ring.buffer,
                                "return_temperature_c",
                                glycol.return_temperature_c,
                            );
                            set(
                                readings,
                                &ring.cooler,
                                "heat_removed_w",
                                glycol.cooler_heat_kw * 1000.0,
                            );
                            #[cfg(feature = "studio")]
                            if tick > 0 && common_flow > 0.0 {
                                let step = readings.step_seconds;
                                for part in [&ring.buffer, &ring.pump, &ring.cooler] {
                                    readings
                                        .water_volume_l
                                        .push(((part.clone(), 0), common_flow * step));
                                }
                            }
                        }
                        set(
                            readings,
                            id,
                            "outlet_2_temperature_c",
                            glycol.exchanger_outlet_temperature_c,
                        );
                        #[cfg(feature = "studio")]
                        if tick > 0 && glycol.flow_l_s > 0.0 {
                            let step = readings.step_seconds;
                            readings
                                .water_volume_l
                                .push(((id.clone(), 1), glycol.flow_l_s * step));
                        }
                    } else if !self.steam_shells.contains_key(id) {
                        set(
                            readings,
                            id,
                            "outlet_2_temperature_c",
                            output.second_outlet.temperature_c,
                        );
                    }
                    set(
                        readings,
                        id,
                        "outlet_2_dirt_mg_l",
                        output.second_outlet.dirt_mg_l,
                    );
                }
                PartKind::WaterFiller { .. } if pending.is_some() => {
                    readings.filler_flows.insert(
                        id.clone(),
                        PortFlows {
                            inlet: Flow {
                                rate_l_s: output.inlet.flow_l_s,
                                temperature_c: output.inlet.temperature_c,
                                dirt_mg_l: output.inlet.dirt_mg_l,
                            },
                            ..PortFlows::default()
                        },
                    );
                }
                _ => {}
            }
            #[cfg(feature = "studio")]
            if tick > 0 {
                let dt = readings.step_seconds;
                for (port, flow) in [
                    (0, output.outlet.flow_l_s),
                    (1, output.second_outlet.flow_l_s),
                ] {
                    if flow > 0.0 {
                        readings
                            .water_volume_l
                            .push(((id.clone(), port), flow * dt));
                    }
                }
            }
        }
        if let Some((_, batches)) = pending {
            readings.filler_batches.extend(batches);
        }
        Ok(())
    }
}

fn actuator(simulation: &Simulation, part: &str, role: &str) -> f64 {
    simulation
        .tags
        .get(&tag_id(part, role))
        .map_or(0.0, |tag| match tag.actuator_signal() {
            Value::Float(value) => f64::from(value),
            Value::Bool(value) => f64::from(u8::from(value)),
            Value::Int(value) => f64::from(value),
            Value::Extended(_) => unreachable!("physical water port"),
        })
}

fn set(readings: &mut Readings, id: &str, role: &str, value: f64) {
    readings.set(id, role, Value::Float(value as f32));
}

pub(super) fn supports_legacy(project: &Project) -> bool {
    if project.pipes.is_empty()
        || project.parts.iter().any(|part| {
            matches!(part.kind, PartKind::WaterHeatExchanger { secondary_medium, .. }
                if secondary_medium != Medium::Water)
                || device(part, None, None).is_err()
        })
    {
        return false;
    }

    let indexes: BTreeMap<_, _> = project.parts.iter().enumerate()
        .map(|(index, part)| (part.id.as_str(), index))
        .collect();
    let mut dependents = vec![Vec::new(); project.parts.len()];
    let mut pending = vec![0; project.parts.len()];
    for pipe in &project.pipes {
        let (Some(&from), Some(&to)) = (
            indexes.get(pipe.from.as_str()),
            indexes.get(pipe.to.as_str()),
        ) else {
            return false;
        };
        let origin = &project.parts[from].kind;
        let destination = &project.parts[to].kind;
        if origin.port_medium(true, pipe.from_port) != Some(Medium::Water)
            || destination.port_medium(false, pipe.to_port) != Some(Medium::Water)
        {
            return false;
        }
        // The worker publishes tank contents before calculating current-interval inlet flows.
        if !matches!(destination, PartKind::HeatedTank(_)) {
            dependents[from].push(to);
            pending[to] += 1;
        }
    }
    let mut ready: Vec<_> = pending.iter().enumerate()
        .filter_map(|(index, &count)| (count == 0).then_some(index))
        .collect();
    let mut visited = 0;
    while let Some(index) = ready.pop() {
        visited += 1;
        for &destination in &dependents[index] {
            pending[destination] -= 1;
            if pending[destination] == 0 {
                ready.push(destination);
            }
        }
    }
    visited == project.parts.len()
}

fn device(
    part: &Part,
    glycol: Option<glycol::RingConfiguration>,
    steam: Option<steam::ShellConfiguration>,
) -> Result<Device> {
    let mut settings = Device {
        glycol,
        steam,
        ..Device::default()
    };
    settings.kind = match part.kind {
        PartKind::WaterSource {
            temperature_c,
            dirt_mg_l,
            ..
        } => {
            ensure!(
                (1.0..=95.0).contains(&temperature_c),
                "DWSIM water source temperature is outside 1–95 °C"
            );
            settings.temperature_c = f64::from(temperature_c);
            settings.dirt_mg_l = f64::from(dirt_mg_l);
            "source"
        }
        PartKind::HeatedTank(ref config) if config.networked => {
            ensure!(
                (1.0..=95.0).contains(&config.initial_temperature_c)
                    && (1.0..=95.0).contains(&config.ambient_temperature_c),
                "DWSIM water storage temperatures must be within 1–95 °C"
            );
            settings.temperature_c = f64::from(config.initial_temperature_c);
            settings.dirt_mg_l = f64::from(config.initial_dirt_mg_l);
            settings.volume_l = f64::from(config.volume_l);
            settings.initial_volume_l = f64::from(config.starting_volume_l());
            settings.ambient_temperature_c = f64::from(config.ambient_temperature_c);
            settings.heat_loss_w_k = f64::from(config.heat_loss_w_per_k);
            settings.power_kw = f64::from(config.heater_max_w) / 1000.0;
            "tank"
        }
        PartKind::WaterDrain { .. } | PartKind::WaterFiller { .. } => "sink",
        PartKind::WaterPump { dirt_limit_mg, .. } => {
            settings.capacity_mg = f64::from(dirt_limit_mg);
            "pump"
        }
        PartKind::WaterFilter {
            capacity_mg,
            efficiency_pct,
            ..
        } => {
            settings.capacity_mg = f64::from(capacity_mg);
            settings.efficiency_percent = f64::from(efficiency_pct);
            "filter"
        }
        PartKind::WaterHeater { max_power_w, .. } => {
            settings.power_kw = f64::from(max_power_w) / 1000.0;
            "heat"
        }
        PartKind::WaterHeatExchanger {
            conductance_w_k,
            secondary_medium: Medium::Water | Medium::PropyleneGlycol30 | Medium::Steam,
            ..
        } => {
            settings.conductance_w_k = f64::from(conductance_w_k);
            "exchanger"
        }
        PartKind::WaterValve { .. } | PartKind::WaterInstrument { .. } => "pass",
        PartKind::WaterJunction { mixing, .. } => {
            if mixing {
                "mix"
            } else {
                "split"
            }
        }
        _ => {
            return Err(anyhow::anyhow!(
                "unsupported DWSIM water network apparatus {}",
                part.id
            ));
        }
    };
    Ok(settings)
}
