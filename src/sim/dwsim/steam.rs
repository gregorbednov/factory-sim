use std::{collections::BTreeMap, path::Path};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use crate::{
    project::{
        Part, PartKind, Project, Value,
        media::{Medium, SteamDevice},
    },
    sim::tag_id,
};

use super::{HZ, Readings, Simulation, Worker, find_apparatus, pipe_resistance};

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct Configuration {
    #[serde(skip_serializing_if = "Option::is_none")]
    step_seconds: Option<f64>,
    water_temperature_c: f64,
    water_static_head_m: f64,
    water_resistance: f64,
    #[serde(rename = "WaterLimitLS")]
    water_limit_l_s: f64,
    pump_shutoff_head_m: f64,
    #[serde(rename = "PumpRatedLS")]
    pump_rated_l_s: f64,
    #[serde(flatten)]
    shell: ShellConfiguration,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "PascalCase")]
pub(super) struct ShellConfiguration {
    #[serde(rename = "ConductanceWK")]
    conductance_w_k: f64,
    #[serde(rename = "ShellPressureKPa")]
    shell_pressure_kpa: f64,
    condensate_capacity_kg: f64,
    #[serde(rename = "SourcePressureKPa")]
    source_pressure_kpa: f64,
    source_limit_kg_s: f64,
    valve_rated_kg_s: f64,
    steam_line_resistance: f64,
    trap_rated_kg_s: f64,
    #[serde(rename = "ReceiverPressureKPa")]
    receiver_pressure_kpa: f64,
    condensate_line_resistance: f64,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "PascalCase")]
struct Commands {
    #[serde(rename = "PumpTargetLS")]
    pump_target_l_s: f64,
    valve_opening_percent: f64,
    trap_enabled: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct State {
    time_seconds: f64,
    step_seconds: Option<f64>,
    #[serde(rename = "WaterFlowLS")]
    water_flow_l_s: f64,
    #[serde(flatten)]
    shell: ShellState,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(super) struct ShellState {
    water_outlet_temperature_c: f64,
    #[serde(rename = "HeatKW")]
    heat_kw: f64,
    steam_kg_s: f64,
    condensate_kg_s: f64,
    condensate_level_percent: f64,
    #[serde(rename = "ShellPressureKPa")]
    shell_pressure_kpa: f64,
    backpressure_high: bool,
    saturation_temperature_c: f64,
}

struct Apparatus {
    water: String,
    pump: String,
    exchanger: String,
    drain: String,
    shell: Shell,
}

pub(super) struct Shell {
    pub(super) config: ShellConfiguration,
    source: String,
    pub(super) valve: String,
    pub(super) trap: String,
    receiver: String,
}

pub(super) struct Circuit {
    apparatus: Apparatus,
    source_temperature_c: f64,
    commands: Commands,
    worker: Worker,
}

impl Circuit {
    pub(super) fn try_start(assembly: &Path, project: &Project, step_seconds: Option<f64>) -> Result<Option<Self>> {
        let Ok((mut config, apparatus)) = configuration(project) else {
            return Ok(None);
        };
        let mut worker = Worker::start(assembly, "--serve-steam-heating")?;
        config.step_seconds = step_seconds;
        worker.send(&config)?;
        Ok(Some(Self {
            apparatus,
            source_temperature_c: config.water_temperature_c,
            commands: Commands::default(),
            worker,
        }))
    }

    pub(super) fn capture_commands(&mut self, sim: &Simulation) -> Result<()> {
        let parts = &self.apparatus;
        self.commands = Commands {
            pump_target_l_s: number(sim, &parts.pump, "target_l_s")?,
            valve_opening_percent: number(sim, &parts.shell.valve, "opening_pct")?,
            trap_enabled: sim.signal(&tag_id(&parts.shell.trap, "enabled"))? == Value::Bool(true),
        };
        Ok(())
    }

    pub(super) fn send(&mut self) -> Result<()> {
        self.worker.send(&self.commands)
    }

    pub(super) fn receive(&self, readings: &mut Readings, tick: u64) -> Result<()> {
        let state: State = self.worker.receive()?;
        readings.confirm_step(tick, state.step_seconds)?;
        ensure!(
            state.time_seconds == tick as f64 / f64::from(HZ),
            "DWSIM and FactorySim clocks diverged"
        );
        let parts = &self.apparatus;
        for (id, temperature) in [
            (&parts.water, self.source_temperature_c),
            (&parts.pump, self.source_temperature_c),
            (&parts.exchanger, state.shell.water_outlet_temperature_c),
            (&parts.drain, state.shell.water_outlet_temperature_c),
        ] {
            readings.set(id, "flow_l_s", Value::Float(state.water_flow_l_s as f32));
            readings.set(id, "liquid_temp_c", Value::Float(temperature as f32));
        }
        parts
            .shell
            .publish(&parts.exchanger, readings, &state.shell, tick);
        #[cfg(feature = "studio")]
        if tick > 0 {
            let dt = readings.step_seconds;
            for id in [&parts.water, &parts.pump, &parts.exchanger] {
                readings
                    .water_volume_l
                    .push(((id.clone(), 0), state.water_flow_l_s * dt));
            }
        }
        Ok(())
    }
}

fn number(sim: &Simulation, part: &str, role: &str) -> Result<f64> {
    let tag = tag_id(part, role);
    let Value::Float(value) = sim.signal(&tag)? else {
        anyhow::bail!("expected a numeric command at {tag}");
    };
    Ok(f64::from(value))
}

pub(super) fn supports_legacy(project: &Project) -> bool {
    configuration(project).is_ok_and(|(config, _)| {
        let shell = &config.shell;
        (1.0..=95.0).contains(&config.water_temperature_c)
            && (150.0..=500.0).contains(&shell.shell_pressure_kpa)
            && (101.325..=1000.0).contains(&shell.source_pressure_kpa)
            && (101.325..=1000.0).contains(&shell.receiver_pressure_kpa)
            && config.water_static_head_m.is_finite()
            && [
                config.pump_shutoff_head_m,
                config.pump_rated_l_s,
                shell.condensate_capacity_kg,
            ].into_iter().all(|value| value.is_finite() && value > 0.0)
            && [
                config.water_resistance,
                config.water_limit_l_s,
                shell.conductance_w_k,
                shell.source_limit_kg_s,
                shell.valve_rated_kg_s,
                shell.steam_line_resistance,
                shell.trap_rated_kg_s,
                shell.condensate_line_resistance,
            ].into_iter().all(|value| value.is_finite() && value >= 0.0)
    })
}

fn configuration(project: &Project) -> Result<(Configuration, Apparatus)> {
    ensure!(
        project.parts.len() == 8 && project.pipes.len() == 7,
        "DWSIM steam heating requires the water source, pump, exchanger and drain, with a steam source, valve, trap and receiver"
    );

    let water = find_apparatus(project, |kind| matches!(kind, PartKind::WaterSource { .. }))?;
    let pump = find_apparatus(project, |kind| matches!(kind, PartKind::WaterPump { .. }))?;
    let exchanger = find_apparatus(project, |kind| {
        matches!(kind, PartKind::WaterHeatExchanger { steam: Some(_), .. })
    })?;
    let drain = find_apparatus(project, |kind| matches!(kind, PartKind::WaterDrain { .. }))?;
    let (
        PartKind::WaterSource {
            temperature_c,
            max_flow_l_s: water_limit,
            size: source_size,
            dirt_mg_l,
        },
        PartKind::WaterPump {
            max_flow_l_s: pump_rated,
            shutoff_head_m,
            ..
        },
        PartKind::WaterHeatExchanger {
            resistance,
            steam: Some(_),
            ..
        },
        PartKind::WaterDrain {
            max_flow_l_s: drain_limit,
            size: drain_size,
        },
    ) = (&water.kind, &pump.kind, &exchanger.kind, &drain.kind)
    else {
        unreachable!("all apparatus kinds were matched")
    };
    ensure!(
        *dirt_mg_l == 0.0,
        "DWSIM steam heating requires clean water"
    );

    let water_resistance = f64::from(*resistance)
        + pipe_resistance(project, water, 0, pump, 0)?
        + pipe_resistance(project, pump, 0, exchanger, 0)?
        + pipe_resistance(project, exchanger, 0, drain, 0)?;
    let shell = shell(project, exchanger)?;
    let source_head = f64::from(water.position[1]) + 0.35 * f64::from(source_size[1]);
    let drain_head = f64::from(drain.position[1]) - 0.5 * f64::from(drain_size[1]);

    Ok((
        Configuration {
            step_seconds: None,
            water_temperature_c: f64::from(*temperature_c),
            water_static_head_m: source_head - drain_head,
            water_resistance,
            water_limit_l_s: f64::from(water_limit.min(*drain_limit)),
            pump_shutoff_head_m: f64::from(*shutoff_head_m),
            pump_rated_l_s: f64::from(*pump_rated),
            shell: shell.config.clone(),
        },
        Apparatus {
            water: water.id.clone(),
            pump: pump.id.clone(),
            exchanger: exchanger.id.clone(),
            drain: drain.id.clone(),
            shell,
        },
    ))
}

impl Shell {
    pub(super) fn publish(
        &self,
        exchanger: &str,
        readings: &mut Readings,
        state: &ShellState,
        _tick: u64,
    ) {
        for (id, rate) in [
            (&self.source, state.steam_kg_s),
            (&self.valve, state.steam_kg_s),
            (&self.trap, state.condensate_kg_s),
            (&self.receiver, state.condensate_kg_s),
        ] {
            readings.set(id, "flow_kg_s", Value::Float(rate as f32));
        }
        for (tag, value) in [
            ("heat_w", state.heat_kw * 1000.0),
            ("water_out_temperature_c", state.water_outlet_temperature_c),
            ("steam_pressure_kpa_abs", state.shell_pressure_kpa),
            ("steam_flow_kg_s", state.steam_kg_s),
            ("condensate_flow_kg_s", state.condensate_kg_s),
            ("condensate_level_pct", state.condensate_level_percent),
            ("outlet_2_temperature_c", state.saturation_temperature_c),
        ] {
            readings.set(exchanger, tag, Value::Float(value as f32));
        }
        readings.set(
            exchanger,
            "condensate_high",
            Value::Bool(state.condensate_level_percent >= 80.0),
        );
        readings.set(
            &self.trap,
            "backpressure_high",
            Value::Bool(state.backpressure_high),
        );
        #[cfg(feature = "studio")]
        if _tick > 0 {
            let dt = readings.step_seconds;
            for (id, rate) in [
                (&self.source, state.steam_kg_s),
                (&self.valve, state.steam_kg_s),
                (&self.trap, state.condensate_kg_s),
            ] {
                readings.steam_mass_kg.push((id.clone(), rate * dt));
            }
        }
    }
}

pub(super) fn shells(project: &Project) -> Result<BTreeMap<String, Shell>> {
    let mut linked = BTreeMap::new();
    for part in &project.parts {
        if matches!(
            part.kind,
            PartKind::WaterHeatExchanger {
                secondary_medium: Medium::Steam,
                ..
            }
        ) {
            let model = shell(project, part)
                .with_context(|| format!("trace the DWSIM steam connections at {}", part.id))?;
            linked.insert(part.id.clone(), model);
        }
    }
    for part in &project.parts {
        if matches!(part.kind, PartKind::Steam { .. }) {
            ensure!(
                linked.values().any(|shell| {
                    [&shell.source, &shell.valve, &shell.trap, &shell.receiver].contains(&&part.id)
                }),
                "unconnected DWSIM steam apparatus {}",
                part.id
            );
        }
    }
    Ok(linked)
}

fn shell(project: &Project, exchanger: &Part) -> Result<Shell> {
    let connected = |part: &Part, port, outlet| -> Result<&Part> {
        let other = project
            .pipes
            .iter()
            .find_map(|pipe| {
                if outlet && pipe.from == part.id && pipe.from_port == port {
                    Some(&pipe.to)
                } else if !outlet && pipe.to == part.id && pipe.to_port == port {
                    Some(&pipe.from)
                } else {
                    None
                }
            })
            .with_context(|| {
                format!(
                    "missing a steam circuit connection at {} port {port}",
                    part.id
                )
            })?;
        project
            .parts
            .iter()
            .find(|part| &part.id == other)
            .context("missing steam circuit apparatus")
    };
    let valve = connected(exchanger, 1, false)?;
    let source = connected(valve, 0, false)?;
    let trap = connected(exchanger, 1, true)?;
    let receiver = connected(trap, 0, true)?;
    let (
        PartKind::WaterHeatExchanger {
            conductance_w_k,
            steam: Some(shell),
            ..
        },
        PartKind::Steam {
            device:
                SteamDevice::Source {
                    pressure_kpa_abs: source_pressure,
                    max_flow_kg_s: source_limit,
                },
            ..
        },
        PartKind::Steam {
            device: SteamDevice::Valve {
                max_flow_kg_s: valve_rating,
            },
            ..
        },
        PartKind::Steam {
            device: SteamDevice::Trap {
                max_flow_kg_s: trap_rating,
            },
            ..
        },
        PartKind::Steam {
            device:
                SteamDevice::Receiver {
                    pressure_kpa_abs: receiver_pressure,
                },
            ..
        },
    ) = (
        &exchanger.kind,
        &source.kind,
        &valve.kind,
        &trap.kind,
        &receiver.kind,
    )
    else {
        anyhow::bail!("the steam exchanger requires a source, control valve, trap and receiver");
    };
    let config = ShellConfiguration {
        conductance_w_k: f64::from(*conductance_w_k),
        shell_pressure_kpa: f64::from(shell.pressure_kpa_abs),
        condensate_capacity_kg: f64::from(shell.condensate_capacity_kg),
        source_pressure_kpa: f64::from(*source_pressure),
        source_limit_kg_s: f64::from(*source_limit),
        valve_rated_kg_s: f64::from(*valve_rating),
        steam_line_resistance: pipe_resistance(project, source, 0, valve, 0)?
            + pipe_resistance(project, valve, 0, exchanger, 1)?,
        trap_rated_kg_s: f64::from(*trap_rating),
        receiver_pressure_kpa: f64::from(*receiver_pressure),
        condensate_line_resistance: pipe_resistance(project, exchanger, 1, trap, 0)?
            + pipe_resistance(project, trap, 0, receiver, 0)?,
    };
    Ok(Shell {
        config,
        source: source.id.clone(),
        valve: valve.id.clone(),
        trap: trap.id.clone(),
        receiver: receiver.id.clone(),
    })
}
