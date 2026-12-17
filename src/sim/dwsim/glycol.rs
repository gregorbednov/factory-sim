use std::{collections::BTreeMap, path::Path};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use crate::project::{
    Part, PartKind, Pipe, Project, Value,
    media::{CoolantRecipe, CoolantSolute, GlycolDevice, Medium},
};

use crate::sim::tag_id;

use super::{HZ, Readings, Simulation, Worker, find_apparatus, pipe_resistance};

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct Configuration {
    #[serde(skip_serializing_if = "Option::is_none")]
    step_seconds: Option<f64>,
    water_source_temperature_c: f64,
    water_available_head_m: f64,
    water_resistance: f64,
    #[serde(rename = "WaterLimitLS")]
    water_limit_l_s: f64,
    #[serde(rename = "HeaterMaxKW")]
    heater_max_kw: f64,
    #[serde(rename = "ExchangerConductanceWK")]
    exchanger_conductance_w_k: f64,
    buffer_volume_l: f64,
    initial_buffer_temperature_c: f64,
    pump_shutoff_head_m: f64,
    #[serde(rename = "PumpFreeFlowLS")]
    pump_free_flow_l_s: f64,
    glycol_pipe_resistance: f64,
    glycol_exchanger_resistance: f64,
    cooler_ambient_temperature_c: f64,
    #[serde(rename = "CoolerConductanceWK")]
    cooler_conductance_w_k: f64,
    #[serde(rename = "CoolerMaxKW")]
    cooler_max_kw: f64,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "PascalCase")]
struct Commands {
    heater_percent: f64,
    pump_enabled: bool,
    cooler_enabled: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct State {
    time_seconds: f64,
    step_seconds: Option<f64>,
    #[serde(rename = "WaterFlowLS")]
    water_flow_l_s: f64,
    #[serde(rename = "GlycolFlowLS")]
    glycol_flow_l_s: f64,
    heated_water_temperature_c: f64,
    water_outlet_temperature_c: f64,
    buffer_temperature_c: f64,
    glycol_exchanger_outlet_temperature_c: f64,
    glycol_return_temperature_c: f64,
    #[serde(rename = "WaterHeaterKW")]
    water_heater_kw: f64,
    #[serde(rename = "ExchangerHeatKW")]
    exchanger_heat_kw: f64,
    #[serde(rename = "CoolerHeatKW")]
    cooler_heat_kw: f64,
}

struct Apparatus {
    source: String,
    heater: String,
    exchanger: String,
    drain: String,
    buffer: String,
    pump: String,
    cooler: String,
}

pub(super) struct Loop {
    apparatus: Apparatus,
    source_temperature_c: f64,
    commands: Commands,
    worker: Worker,
}

impl Loop {
    pub(super) fn try_start(assembly: &Path, project: &Project, step_seconds: Option<f64>) -> Result<Option<Self>> {
        let Ok((mut config, apparatus)) = configuration(project) else {
            return Ok(None);
        };
        let mut worker = Worker::start(assembly, "--serve-glycol-loop")?;
        config.step_seconds = step_seconds;
        worker.send(&config)?;
        Ok(Some(Self {
            apparatus,
            source_temperature_c: config.water_source_temperature_c,
            commands: Commands::default(),
            worker,
        }))
    }

    pub(super) fn capture_commands(&mut self, sim: &Simulation) -> Result<()> {
        let Value::Float(heater_percent) =
            sim.signal(&tag_id(&self.apparatus.heater, "power_pct"))?
        else {
            anyhow::bail!("DWSIM glycol circuit requires a numeric heater command");
        };
        self.commands = Commands {
            heater_percent: f64::from(heater_percent),
            pump_enabled: sim.signal(&tag_id(&self.apparatus.pump, "enabled"))?
                == Value::Bool(true),
            cooler_enabled: sim.signal(&tag_id(&self.apparatus.cooler, "enabled"))?
                == Value::Bool(true),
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
            (&parts.source, self.source_temperature_c),
            (&parts.heater, state.heated_water_temperature_c),
            (&parts.exchanger, state.water_outlet_temperature_c),
            (&parts.drain, state.water_outlet_temperature_c),
        ] {
            readings.set(id, "flow_l_s", Value::Float(state.water_flow_l_s as f32));
            readings.set(id, "liquid_temp_c", Value::Float(temperature as f32));
        }
        for id in [&parts.buffer, &parts.pump, &parts.cooler] {
            readings.set(id, "flow_l_s", Value::Float(state.glycol_flow_l_s as f32));
        }
        for (id, role, value) in [
            (&parts.heater, "power_w", state.water_heater_kw * 1000.0),
            (&parts.exchanger, "heat_w", state.exchanger_heat_kw * 1000.0),
            (
                &parts.exchanger,
                "outlet_2_temperature_c",
                state.glycol_exchanger_outlet_temperature_c,
            ),
            (
                &parts.buffer,
                "supply_temperature_c",
                state.buffer_temperature_c,
            ),
            (
                &parts.buffer,
                "return_temperature_c",
                state.glycol_return_temperature_c,
            ),
            (
                &parts.cooler,
                "heat_removed_w",
                state.cooler_heat_kw * 1000.0,
            ),
        ] {
            readings.set(id, role, Value::Float(value as f32));
        }
        #[cfg(feature = "studio")]
        if tick > 0 {
            let dt = readings.step_seconds;
            for (part, port, rate) in [
                (&parts.source, 0, state.water_flow_l_s),
                (&parts.heater, 0, state.water_flow_l_s),
                (&parts.exchanger, 0, state.water_flow_l_s),
                (&parts.buffer, 0, state.glycol_flow_l_s),
                (&parts.pump, 0, state.glycol_flow_l_s),
                (&parts.exchanger, 1, state.glycol_flow_l_s),
                (&parts.cooler, 0, state.glycol_flow_l_s),
            ] {
                readings
                    .water_volume_l
                    .push(((part.clone(), port), rate * dt));
            }
        }
        Ok(())
    }
}

pub(super) fn supports_legacy(project: &Project) -> bool {
    configuration(project).is_ok_and(|(config, _)| {
        [
            config.water_source_temperature_c,
            config.initial_buffer_temperature_c,
            config.cooler_ambient_temperature_c,
        ]
        .into_iter()
        .all(|temperature| (1.0..=95.0).contains(&temperature))
            && config.water_available_head_m.is_finite()
            && [
                config.water_resistance,
                config.pump_shutoff_head_m,
                config.pump_free_flow_l_s,
                config.buffer_volume_l,
            ].into_iter().all(|value| value.is_finite() && value > 0.0)
            && [
                config.water_limit_l_s,
                config.heater_max_kw,
                config.exchanger_conductance_w_k,
                config.glycol_pipe_resistance,
                config.glycol_exchanger_resistance,
                config.cooler_conductance_w_k,
                config.cooler_max_kw,
            ].into_iter().all(|value| value.is_finite() && value >= 0.0)
    })
}

fn configuration(project: &Project) -> Result<(Configuration, Apparatus)> {
    ensure!(
        project.parts.len() == 7 && project.pipes.len() == 7,
        "DWSIM glycol cooling requires the water source, heater, exchanger and drain, with a buffer, pump and cooler ring"
    );

    let [source, heater, exchanger, drain, buffer, pump, cooler] = [
        find_apparatus(project, |kind| matches!(kind, PartKind::WaterSource { .. }))?,
        find_apparatus(project, |kind| matches!(kind, PartKind::WaterHeater { .. }))?,
        find_apparatus(project, |kind| {
            matches!(
                kind,
                PartKind::WaterHeatExchanger {
                    secondary_medium: Medium::PropyleneGlycol30,
                    steam: None,
                    ..
                }
            )
        })?,
        find_apparatus(project, |kind| matches!(kind, PartKind::WaterDrain { .. }))?,
        find_apparatus(project, |kind| {
            matches!(
                kind,
                PartKind::Glycol {
                    device: GlycolDevice::Buffer { .. },
                    ..
                }
            )
        })?,
        find_apparatus(project, |kind| {
            matches!(
                kind,
                PartKind::Glycol {
                    device: GlycolDevice::Pump { .. },
                    ..
                }
            )
        })?,
        find_apparatus(project, |kind| {
            matches!(
                kind,
                PartKind::Glycol {
                    device: GlycolDevice::Cooler { .. },
                    ..
                }
            )
        })?,
    ];

    let (
        PartKind::WaterSource {
            temperature_c,
            max_flow_l_s: source_cap,
            size: source_size,
            dirt_mg_l,
        },
        PartKind::WaterHeater {
            max_power_w: heater_w,
            ..
        },
        PartKind::WaterHeatExchanger {
            conductance_w_k,
            resistance: exchanger_resistance,
            ..
        },
        PartKind::WaterDrain {
            max_flow_l_s: drain_cap,
            size: drain_size,
        },
        PartKind::Glycol {
            device:
                GlycolDevice::Buffer {
                    volume_l,
                    initial_temperature_c,
                },
            ..
        },
        PartKind::Glycol {
            device:
                GlycolDevice::Pump {
                    max_flow_l_s,
                    shutoff_head_m,
                },
            ..
        },
        PartKind::Glycol {
            device:
                GlycolDevice::Cooler {
                    ambient_temperature_c,
                    conductance_w_k: cooler_ua,
                    max_power_w: cooler_w,
                },
            ..
        },
    ) = (
        &source.kind,
        &heater.kind,
        &exchanger.kind,
        &drain.kind,
        &buffer.kind,
        &pump.kind,
        &cooler.kind,
    )
    else {
        unreachable!("all apparatus kinds were matched")
    };
    ensure!(
        *dirt_mg_l == 0.0,
        "DWSIM glycol cooling requires clean water"
    );

    let water_resistance = f64::from(*exchanger_resistance)
        + pipe_resistance(project, source, 0, heater, 0)?
        + pipe_resistance(project, heater, 0, exchanger, 0)?
        + pipe_resistance(project, exchanger, 0, drain, 0)?;
    let glycol_pipe_resistance = ring(project, exchanger)?.config.pipe_resistance;
    let source_head = f64::from(source.position[1]) + 0.35 * f64::from(source_size[1]);
    let drain_head = f64::from(drain.position[1]) - 0.5 * f64::from(drain_size[1]);

    Ok((
        Configuration {
            step_seconds: None,
            water_source_temperature_c: f64::from(*temperature_c),
            water_available_head_m: source_head - drain_head,
            water_resistance,
            water_limit_l_s: f64::from(source_cap.min(*drain_cap)),
            heater_max_kw: f64::from(*heater_w) / 1000.0,
            exchanger_conductance_w_k: f64::from(*conductance_w_k),
            buffer_volume_l: f64::from(*volume_l),
            initial_buffer_temperature_c: f64::from(*initial_temperature_c),
            pump_shutoff_head_m: f64::from(*shutoff_head_m),
            pump_free_flow_l_s: f64::from(*max_flow_l_s),
            glycol_pipe_resistance,
            glycol_exchanger_resistance: f64::from(*exchanger_resistance),
            cooler_ambient_temperature_c: f64::from(*ambient_temperature_c),
            cooler_conductance_w_k: f64::from(*cooler_ua),
            cooler_max_kw: f64::from(*cooler_w) / 1000.0,
        },
        Apparatus {
            source: source.id.clone(),
            heater: heater.id.clone(),
            exchanger: exchanger.id.clone(),
            drain: drain.id.clone(),
            buffer: buffer.id.clone(),
            pump: pump.id.clone(),
            cooler: cooler.id.clone(),
        },
    ))
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "PascalCase")]
pub(super) struct RingConfiguration {
    volume_l: f64,
    initial_temperature_c: f64,
    pump_head_m: f64,
    #[serde(rename = "PumpFreeFlowLS")]
    pump_free_flow_l_s: f64,
    pipe_resistance: f64,
    exchanger_resistance: f64,
    ambient_temperature_c: f64,
    #[serde(rename = "CoolerConductanceWK")]
    cooler_conductance_w_k: f64,
    #[serde(rename = "CoolerMaxKW")]
    cooler_max_kw: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    coolant: Option<WireCoolantRecipe>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "PascalCase")]
struct WireCoolantRecipe {
    solute: CoolantSolute,
    mass_percent: u8,
}

impl From<CoolantRecipe> for WireCoolantRecipe {
    fn from(recipe: CoolantRecipe) -> Self {
        Self {
            solute: recipe.solute,
            mass_percent: recipe.mass_percent,
        }
    }
}

pub(super) struct Ring {
    pub(super) config: RingConfiguration,
    pub(super) buffer: String,
    pub(super) pump: String,
    pub(super) cooler: String,
    pub(super) exchangers: Vec<String>,
    pub(super) parallel: Option<ParallelBranches>,
}

pub(super) struct ParallelBranches {
    pub(super) splitter: String,
    pub(super) mixer: String,
    pub(super) arms: [Arm; 2],
}

pub(super) struct Arm {
    pub(super) stages: Vec<String>,
    pub(super) return_port: u8,
    pub(super) valves: Vec<BranchValve>,
    pub(super) pipe_resistance: f64,
    pub(super) exchanger_resistance: f64,
}

pub(super) struct BranchValve {
    pub(super) id: String,
    pub(super) resistance: f64,
}

pub(super) fn rings(project: &Project) -> Result<BTreeMap<String, Ring>> {
    let mut linked = BTreeMap::new();
    for exchanger in &project.parts {
        if !matches!(
            exchanger.kind,
            PartKind::WaterHeatExchanger {
                secondary_medium: Medium::PropyleneGlycol30,
                ..
            }
        ) {
            continue;
        }
        let fed_by_pump = project.pipes.iter().any(|pipe| {
            pipe.to == exchanger.id
                && pipe.to_port == 1
                && project.parts.iter().any(|part| {
                    part.id == pipe.from
                        && matches!(
                            part.kind,
                            PartKind::Glycol {
                                device: GlycolDevice::Pump { .. },
                                ..
                            }
                        )
                })
        });
        if fed_by_pump {
            let model = ring(project, exchanger)
                .with_context(|| format!("trace the DWSIM glycol ring at {}", exchanger.id))?;
            linked.insert(exchanger.id.clone(), model);
        }
    }
    for splitter in &project.parts {
        if matches!(
            splitter.kind,
            PartKind::Glycol {
                device: GlycolDevice::Junction { mixing: false },
                ..
            }
        ) {
            let model = parallel_ring(project, splitter)
                .with_context(|| format!("trace the DWSIM coolant branches at {}", splitter.id))?;
            linked.insert(model.exchangers[0].clone(), model);
        }
    }
    for part in &project.parts {
        let covered = match part.kind {
            PartKind::Glycol { .. } => linked.values().any(|ring| {
                [&ring.buffer, &ring.pump, &ring.cooler].contains(&&part.id)
                    || ring.parallel.as_ref().is_some_and(|headers| {
                        part.id == headers.splitter
                            || part.id == headers.mixer
                            || headers
                                .arms
                                .iter()
                                .any(|arm| arm.valves.iter().any(|valve| valve.id == part.id))
                    })
            }),
            PartKind::WaterHeatExchanger {
                secondary_medium: Medium::PropyleneGlycol30,
                ..
            } => linked
                .values()
                .any(|ring| ring.exchangers.contains(&part.id)),
            _ => true,
        };
        ensure!(covered, "unconnected DWSIM glycol apparatus {}", part.id);
    }
    Ok(linked)
}

fn ring(project: &Project, first: &Part) -> Result<Ring> {
    let (exchangers, cooler) = trace_chain(project, first)?;
    let (buffer, _) = next(project, cooler, 0)?;
    let (pump, _) = next(project, buffer, 0)?;
    ensure!(
        next(project, pump, 0)?.0.id == first.id,
        "the glycol path must return to its exchanger"
    );
    let mut pipe_load = pipe_resistance(project, buffer, 0, pump, 0)?
        + pipe_resistance(project, pump, 0, first, 1)?;
    for pair in exchangers.windows(2) {
        pipe_load += pipe_resistance(project, pair[0], 1, pair[1], 1)?;
    }
    pipe_load += pipe_resistance(project, exchangers[exchangers.len() - 1], 1, cooler, 0)?;
    pipe_load += pipe_resistance(project, cooler, 0, buffer, 0)?;
    let config = ring_configuration(
        buffer,
        pump,
        cooler,
        pipe_load,
        exchanger_resistance(&exchangers),
    )?;
    Ok(Ring {
        config,
        buffer: buffer.id.clone(),
        pump: pump.id.clone(),
        cooler: cooler.id.clone(),
        exchangers: exchangers.iter().map(|part| part.id.clone()).collect(),
        parallel: None,
    })
}

fn next<'a>(project: &'a Project, part: &Part, port: u8) -> Result<(&'a Part, &'a Pipe)> {
    let pipe = project
        .pipes
        .iter()
        .find(|pipe| pipe.from == part.id && pipe.from_port == port)
        .with_context(|| format!("missing glycol outlet connection at {}", part.id))?;
    let following = project
        .parts
        .iter()
        .find(|part| part.id == pipe.to)
        .context("missing glycol outlet destination")?;
    Ok((following, pipe))
}

fn trace_chain<'a>(project: &'a Project, first: &'a Part) -> Result<(Vec<&'a Part>, &'a Part)> {
    let is_exchanger = |part: &Part| {
        matches!(
            part.kind,
            PartKind::WaterHeatExchanger {
                secondary_medium: Medium::PropyleneGlycol30,
                ..
            }
        )
    };
    ensure!(
        is_exchanger(first),
        "a coolant branch needs a heat exchanger"
    );
    let mut exchangers = vec![first];
    loop {
        let current = exchangers[exchangers.len() - 1];
        let (following, _) = next(project, current, 1)?;
        if !is_exchanger(following) {
            return Ok((exchangers, following));
        }
        ensure!(
            !exchangers.iter().any(|part| part.id == following.id),
            "the glycol exchanger chain must reach its return connection"
        );
        exchangers.push(following);
    }
}

fn exchanger_resistance(exchangers: &[&Part]) -> f64 {
    exchangers
        .iter()
        .map(|part| match part.kind {
            PartKind::WaterHeatExchanger { resistance, .. } => f64::from(resistance),
            _ => unreachable!("all entries are heat exchangers"),
        })
        .sum()
}

fn trace_arm<'a>(project: &'a Project, start: &'a Part, port: u8) -> Result<(Arm, &'a Part)> {
    let mut current = start;
    let mut outlet = port;
    let mut stages = Vec::new();
    let mut valves = Vec::new();
    let mut pipe_load = 0.0;
    let mut exchanger_load = 0.0;
    let mut visited = std::collections::BTreeSet::new();
    loop {
        let (following, connection) = next(project, current, outlet)?;
        ensure!(
            visited.insert(following.id.as_str()),
            "a coolant branch must reach the mixer"
        );
        pipe_load += pipe_resistance(project, current, outlet, following, connection.to_port)?;
        match following.kind {
            PartKind::WaterHeatExchanger {
                secondary_medium: Medium::PropyleneGlycol30,
                resistance,
                ..
            } => {
                stages.push(following.id.clone());
                exchanger_load += f64::from(resistance);
                outlet = 1;
            }
            PartKind::Glycol {
                device: GlycolDevice::BranchValve { resistance },
                ..
            } => {
                valves.push(BranchValve {
                    id: following.id.clone(),
                    resistance: f64::from(resistance),
                });
                outlet = 0;
            }
            _ => {
                ensure!(
                    !stages.is_empty(),
                    "a coolant branch needs a heat exchanger"
                );
                ensure!(
                    pipe_load + exchanger_load > 0.0,
                    "a parallel coolant branch needs positive resistance"
                );
                return Ok((
                    Arm {
                        stages,
                        return_port: connection.to_port,
                        valves,
                        pipe_resistance: pipe_load,
                        exchanger_resistance: exchanger_load,
                    },
                    following,
                ));
            }
        }
        current = following;
    }
}

fn parallel_ring(project: &Project, splitter: &Part) -> Result<Ring> {
    let (first, mixer) = trace_arm(project, splitter, 0)?;
    let (second, return_connection) = trace_arm(project, splitter, 1)?;
    ensure!(
        mixer.id == return_connection.id
            && matches!(
                mixer.kind,
                PartKind::Glycol {
                    device: GlycolDevice::Junction { mixing: true },
                    ..
                }
            ),
        "both coolant branches must reach the same mixer"
    );
    let (cooler, _) = next(project, mixer, 0)?;
    let (buffer, _) = next(project, cooler, 0)?;
    let (pump, _) = next(project, buffer, 0)?;
    ensure!(
        next(project, pump, 0)?.0.id == splitter.id,
        "the common coolant pump must feed the splitter"
    );
    let shared_load = pipe_resistance(project, buffer, 0, pump, 0)?
        + pipe_resistance(project, pump, 0, splitter, 0)?
        + pipe_resistance(project, mixer, 0, cooler, 0)?
        + pipe_resistance(project, cooler, 0, buffer, 0)?;
    let arms = [first, second];
    let config = ring_configuration(buffer, pump, cooler, shared_load, 0.0)?;
    Ok(Ring {
        config,
        buffer: buffer.id.clone(),
        pump: pump.id.clone(),
        cooler: cooler.id.clone(),
        exchangers: arms
            .iter()
            .flat_map(|arm| arm.stages.iter().cloned())
            .collect(),
        parallel: Some(ParallelBranches {
            splitter: splitter.id.clone(),
            mixer: mixer.id.clone(),
            arms,
        }),
    })
}

fn ring_configuration(
    buffer: &Part,
    pump: &Part,
    cooler: &Part,
    pipe_load: f64,
    exchanger_resistance: f64,
) -> Result<RingConfiguration> {
    let (
        PartKind::Glycol {
            device:
                GlycolDevice::Buffer {
                    volume_l,
                    initial_temperature_c,
                }
                | GlycolDevice::SolutionBuffer {
                    volume_l,
                    initial_temperature_c,
                    ..
                },
            ..
        },
        PartKind::Glycol {
            device:
                GlycolDevice::Pump {
                    shutoff_head_m,
                    max_flow_l_s,
                },
            ..
        },
        PartKind::Glycol {
            device:
                GlycolDevice::Cooler {
                    ambient_temperature_c,
                    conductance_w_k,
                    max_power_w,
                },
            ..
        },
    ) = (&buffer.kind, &pump.kind, &cooler.kind)
    else {
        anyhow::bail!("a glycol ring requires a buffer, pump and cooler");
    };
    let PartKind::Glycol { device, .. } = buffer.kind else {
        unreachable!("the coolant buffer type was matched")
    };
    let recipe = device.coolant();
    let upper_temperature = recipe.map_or(95.0, |recipe| recipe.solute.max_temperature_c());
    let temperature = |value| {
        ensure!(
            (1.0..=upper_temperature).contains(&value),
            "DWSIM coolant temperature must be within 1–{upper_temperature} °C"
        );
        Ok(f64::from(value))
    };
    Ok(RingConfiguration {
        volume_l: f64::from(*volume_l),
        initial_temperature_c: temperature(*initial_temperature_c)?,
        pump_head_m: f64::from(*shutoff_head_m),
        pump_free_flow_l_s: f64::from(*max_flow_l_s),
        pipe_resistance: pipe_load,
        exchanger_resistance,
        ambient_temperature_c: temperature(*ambient_temperature_c)?,
        cooler_conductance_w_k: f64::from(*conductance_w_k),
        cooler_max_kw: f64::from(*max_power_w) / 1000.0,
        coolant: recipe.map(Into::into),
    })
}
