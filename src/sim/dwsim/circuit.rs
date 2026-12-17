use std::path::Path;

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use crate::project::{Part, PartKind, Project, Value, water_distance, water_pipe_points};
use crate::sim::{HZ, Simulation, tag_id};

use super::{Readings, Worker};

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct TankConfiguration {
    volume_m3: f64,
    initial_volume_m3: f64,
    height_m: f64,
    initial_temperature_c: f64,
    ambient_temperature_c: f64,
    #[serde(rename = "HeaterKW")]
    heater_kw: f64,
    #[serde(rename = "HeatLossKWPerK")]
    heat_loss_kw_per_k: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    step_seconds: Option<f64>,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct Configuration {
    tank: TankConfiguration,
    source_temperature_c: f64,
    pump_rated_rpm: f64,
    pump_shutoff_head_m: f64,
    pump_free_flow_m3_per_second: f64,
    inlet_kv: f64,
    outlet_kv: f64,
    inlet_pipe_resistance: f64,
    outlet_pipe_resistance: f64,
    inlet_limit_litres_per_second: f64,
    outlet_limit_litres_per_second: f64,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "PascalCase")]
struct Commands {
    #[serde(rename = "HeaterKW")]
    heater_kw: f64,
    mixer_on: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    hydraulics: Option<HydraulicCommands>,
    #[serde(skip_serializing_if = "Option::is_none")]
    inlet_litres_per_second: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    outlet_litres_per_second: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    inlet_temperature_c: Option<f64>,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "PascalCase")]
struct HydraulicCommands {
    pump_speed_percent: f64,
    inlet_opening_percent: f64,
    outlet_opening_percent: f64,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(super) struct Reading {
    inlet_litres_per_second: f64,
    outlet_litres_per_second: f64,
}

enum Layout {
    Piped {
        parts: [String; 6],
        source_temperature_c: f64,
        pump_free_flow_l_s: f64,
    },
    InternalFeed {
        tank: String,
        temperature_c: f64,
        controlled_drain: bool,
    },
}

impl Layout {
    fn tank(&self) -> &str {
        match self {
            Self::Piped { parts, .. } => &parts[3],
            Self::InternalFeed { tank, .. } => tank,
        }
    }
}

pub(crate) struct Circuit {
    tank: TankConfiguration,
    layout: Layout,
    worker: Worker,
    commands: Commands,
}

impl Circuit {
    pub(super) fn specializes(project: &Project) -> bool {
        matches!(project.parts.as_slice(), [part]
            if matches!(&part.kind, PartKind::HeatedTank(tank) if !tank.networked))
            || configuration(project).is_ok()
    }

    pub(crate) fn start(assembly: &Path, project: &Project, step_seconds: Option<f64>) -> Result<Self> {
        let (tank, layout, worker) = if let [part] = project.parts.as_slice()
            && let PartKind::HeatedTank(config) = &part.kind
            && !config.networked
            && project.pipes.is_empty()
        {
            ensure!(
                config.initial_dirt_mg_l == 0.0,
                "the DWSIM tank requires clean water"
            );
            let mut tank = TankConfiguration::from(config);
            tank.step_seconds = step_seconds;
            let mut worker = Worker::start(assembly, "--serve-configured")?;
            worker.send(&tank)?;
            let layout = Layout::InternalFeed {
                tank: part.id.clone(),
                temperature_c: f64::from(config.feed_temperature_c),
                controlled_drain: config.drain_max_l_s.is_some(),
            };
            (tank, layout, worker)
        } else {
            let (mut configuration, parts) = configuration(project)?;
            configuration.tank.step_seconds = step_seconds;
            let mut worker = Worker::start(assembly, "--serve-circuit")?;
            worker.send(&configuration)?;
            let layout = Layout::Piped {
                source_temperature_c: configuration.source_temperature_c,
                pump_free_flow_l_s: configuration.pump_free_flow_m3_per_second * 1000.0,
                parts,
            };
            (configuration.tank, layout, worker)
        };
        Ok(Self {
            tank,
            layout,
            worker,
            commands: Commands::default(),
        })
    }

    pub(super) fn capture_commands(&mut self, sim: &Simulation) -> Result<()> {
        let tank = self.layout.tank();
        let mut commands = Commands {
            heater_kw: self.tank.heater_kw * (number(sim, tank, "heater_pct")? / 100.0),
            mixer_on: sim.signal(&tag_id(tank, "mixer_on"))? == Value::Bool(true),
            ..Commands::default()
        };
        match &self.layout {
            Layout::Piped {
                parts,
                pump_free_flow_l_s,
                ..
            } => {
                let [_, pump, fill, _, outlet, _] = parts;
                commands.hydraulics = Some(HydraulicCommands {
                    pump_speed_percent: (100.0 * number(sim, pump, "target_l_s")?
                        / pump_free_flow_l_s)
                        .clamp(0.0, 100.0),
                    inlet_opening_percent: number(sim, fill, "opening_pct")?,
                    outlet_opening_percent: number(sim, outlet, "opening_pct")?,
                });
            }
            Layout::InternalFeed {
                temperature_c,
                controlled_drain,
                ..
            } => {
                let feed = number(sim, tank, "feed_l_s")?;
                let drain = if *controlled_drain {
                    number(sim, tank, "drain_l_s")?
                } else {
                    feed
                };
                commands.inlet_litres_per_second = Some(feed);
                commands.outlet_litres_per_second = Some(drain);
                commands.inlet_temperature_c = Some(*temperature_c);
            }
        }
        self.commands = commands;
        Ok(())
    }

    pub(super) fn send(&mut self) -> Result<()> {
        self.worker.send(&self.commands)
    }

    pub(super) fn receive(&self, readings: &mut Readings, tick: u64) -> Result<()> {
        let response = self.worker.response(tick as f64 / f64::from(HZ))?;
        readings.confirm_step(tick, response.step_seconds)?;
        let tank = self.layout.tank();
        let level_pct = 100.0 * response.sample.level_m / self.tank.height_m;
        let reads = [
            (
                "temperature_c",
                Value::Float(response.sample.temperature_c as f32),
            ),
            ("level_pct", Value::Float(level_pct as f32)),
            (
                "heater_actual_w",
                Value::Float((response.sample.heater_kw * 1000.0) as f32),
            ),
            ("heater_blocked", Value::Bool(response.heater_blocked)),
        ];
        for (role, value) in reads {
            readings.set(tank, role, value);
        }
        if let Layout::Piped {
            parts,
            source_temperature_c,
            ..
        } = &self.layout
        {
            let flow = response
                .hydraulics
                .context("DWSIM circuit did not return hydraulic readings")?;
            readings.set(
                tank,
                "inflow_l_s",
                Value::Float(flow.inlet_litres_per_second as f32),
            );
            readings.set(
                tank,
                "outflow_l_s",
                Value::Float(flow.outlet_litres_per_second as f32),
            );
            for (index, part) in parts.iter().enumerate() {
                let rate = if index < 3 {
                    flow.inlet_litres_per_second
                } else {
                    flow.outlet_litres_per_second
                };
                let temperature = if index < 3 {
                    *source_temperature_c
                } else {
                    response.sample.temperature_c
                };
                readings.set(part, "flow_l_s", Value::Float(rate as f32));
                readings.set(part, "liquid_temp_c", Value::Float(temperature as f32));
            }
        }
        Ok(())
    }
}

impl From<&crate::project::HeatedTank> for TankConfiguration {
    fn from(tank: &crate::project::HeatedTank) -> Self {
        Self {
            volume_m3: f64::from(tank.volume_l) / 1000.0,
            initial_volume_m3: f64::from(tank.starting_volume_l()) / 1000.0,
            height_m: f64::from(tank.size[1]),
            initial_temperature_c: f64::from(tank.initial_temperature_c),
            ambient_temperature_c: f64::from(tank.ambient_temperature_c),
            heater_kw: f64::from(tank.heater_max_w) / 1000.0,
            heat_loss_kw_per_k: f64::from(tank.heat_loss_w_per_k) / 1000.0,
            step_seconds: None,
        }
    }
}

fn number(sim: &Simulation, part: &str, role: &str) -> Result<f64> {
    let id = tag_id(part, role);
    let Value::Float(value) = sim.signal(&id)? else {
        anyhow::bail!("expected a numeric command at {id}");
    };
    Ok(f64::from(value))
}

fn configuration(project: &Project) -> Result<(Configuration, [String; 6])> {
    // At present this worker owns the complete water topology of a six-apparatus project.
    ensure!(
        project.parts.len() == 6 && project.pipes.len() == 5,
        "DWSIM expects a single source, pump, inlet valve, heated tank, outlet valve and drain"
    );

    let source = project
        .parts
        .iter()
        .find(|p| matches!(p.kind, PartKind::WaterSource { .. }))
        .context("DWSIM water circuit requires a source")?;
    let mut stages = [source; 6];
    let mut resistance = [0.0; 5];
    for index in 0..5 {
        let from = stages[index];
        let mut outputs = project.pipes.iter().filter(|pipe| pipe.from == from.id);
        let pipe = outputs
            .next()
            .with_context(|| format!("missing connection from {}", from.id))?;
        ensure!(
            outputs.next().is_none() && pipe.from_port == 0 && pipe.to_port == 0,
            "unsupported branch or port at {}",
            from.id
        );
        let next = project
            .parts
            .iter()
            .find(|part| part.id == pipe.to)
            .with_context(|| format!("missing apparatus {}", pipe.to))?;
        ensure!(
            !stages[..=index].iter().any(|part| part.id == next.id),
            "DWSIM water circuit contains a cycle at {}",
            next.id
        );
        stages[index + 1] = next;
        resistance[index] = pipe_resistance(from, next, f64::from(pipe.resistance_per_m))?;
    }

    let [source, pump, fill, tank, outlet, drain] = stages;
    let (
        PartKind::WaterSource {
            temperature_c,
            max_flow_l_s: source_limit,
            dirt_mg_l,
            ..
        },
        PartKind::WaterPump {
            shutoff_head_m,
            max_flow_l_s: pump_rate,
            ..
        },
        PartKind::WaterValve {
            open_resistance: fill_resistance,
            max_flow_l_s: fill_limit,
            ..
        },
        PartKind::HeatedTank(tank_config),
        PartKind::WaterValve {
            open_resistance: outlet_resistance,
            max_flow_l_s: outlet_limit,
            ..
        },
        PartKind::WaterDrain {
            max_flow_l_s: drain_limit,
            ..
        },
    ) = (
        &source.kind,
        &pump.kind,
        &fill.kind,
        &tank.kind,
        &outlet.kind,
        &drain.kind,
    )
    else {
        anyhow::bail!(
            "the water circuit must connect the source, pump, inlet valve, tank, outlet valve and drain in that order"
        );
    };
    ensure!(
        tank_config.networked,
        "DWSIM requires the tank's pipe ports"
    );
    ensure!(
        *dirt_mg_l == 0.0 && tank_config.initial_dirt_mg_l == 0.0,
        "the DWSIM circuit requires clean water"
    );
    ensure!(
        *pump_rate > 0.0
            && *shutoff_head_m > 0.0
            && *fill_resistance > 0.0
            && *outlet_resistance > 0.0,
        "DWSIM requires positive pump ratings and valve resistance"
    );

    let config = Configuration {
        tank: TankConfiguration::from(tank_config),
        source_temperature_c: f64::from(*temperature_c),
        // The legacy command controls the fraction of free flow. Only the speed ratio affects the curve.
        pump_rated_rpm: 1450.0,
        pump_shutoff_head_m: f64::from(*shutoff_head_m),
        pump_free_flow_m3_per_second: f64::from(*pump_rate) / 1000.0,
        inlet_kv: valve_kv(*fill_resistance),
        outlet_kv: valve_kv(*outlet_resistance),
        inlet_pipe_resistance: resistance[..3].iter().sum(),
        outlet_pipe_resistance: resistance[3..].iter().sum(),
        inlet_limit_litres_per_second: f64::from(source_limit.min(*fill_limit)),
        outlet_limit_litres_per_second: f64::from(outlet_limit.min(*drain_limit)),
    };
    Ok((config, stages.map(|part| part.id.clone())))
}

fn valve_kv(head_resistance: f32) -> f64 {
    // Legacy resistance is m head / (L/s)^2. Kv is m³/h at 1 bar for water.
    3.6 * (100_000.0 / (1000.0 * 9.81 * f64::from(head_resistance))).sqrt()
}

fn pipe_resistance(from: &Part, to: &Part, per_metre: f64) -> Result<f64> {
    let points = water_pipe_points(from, 0, to, 0).context("invalid water port geometry")?;
    let metres = points
        .windows(2)
        .map(|leg| water_distance(leg[0], leg[1]))
        .sum::<f64>();
    Ok(per_metre * metres.max(0.001))
}
