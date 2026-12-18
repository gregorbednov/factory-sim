mod circuit;
mod glycol;
mod steam;
mod water_network;

use std::{
    collections::{BTreeMap, BTreeSet},
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, ChildStdin, Command, Stdio},
    sync::{Arc, mpsc::{self, Receiver}},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use crate::project::{
    HeatedTank, Part, PartKind, Project, Value, water_distance,
    water_model::{SHORT_STEP_MS, WaterModel, liquid_regions, supported_tank_circuit},
    water_pipe_points,
};

use super::{HZ, Simulation, filling::Batch, fluid::PortFlows, tag_id, thermal::Output};

const ASSEMBLY: &str = "DWSIM.WaterTankReference.dll";

/// A worker path locates the optional runtime. It never selects a physical model.
/// Never search the project directory or the current working directory.
pub(crate) fn installed_worker() -> Option<std::path::PathBuf> {
    use std::{env, path::PathBuf};

    if let Some(path) = env::var_os("FACTORY_SIM_DWSIM_WORKER") {
        return Some(PathBuf::from(path)).filter(|path| path.is_file());
    }
    if let Ok(exe) = env::current_exe() {
        let adjacent = exe.with_file_name(ASSEMBLY);
        if adjacent.is_file() {
            return Some(adjacent);
        }
    }
    let absolute = |key: &str| {
        env::var_os(key)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    #[cfg(target_os = "linux")]
    let base = absolute("XDG_DATA_HOME")
        .or_else(|| absolute("HOME").map(|home| home.join(".local/share")))?;
    #[cfg(target_os = "windows")]
    let base = absolute("LOCALAPPDATA")?;
    #[cfg(target_os = "macos")]
    let base = absolute("HOME")?.join("Library/Application Support");
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    {
        let worker = base.join("factory-sim/modules/dwsim").join(ASSEMBLY);
        worker.is_file().then_some(worker)
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        let _ = absolute;
        None
    }
}

const TANK: &str = "tank";
const TICKS_PER_STEP: u64 = HZ as u64 / 2;
const STEPS: u64 = 120;
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Sample {
    time_seconds: f64,
    temperature_c: f64,
    level_m: f64,
    pressure_pa: f64,
    mass_kg: f64,
    #[serde(rename = "StoredEnthalpyKJ")]
    stored_enthalpy_kj: f64,
    inlet_kg_per_second: f64,
    outlet_kg_per_second: f64,
    #[serde(rename = "HeaterKW")]
    heater_kw: f64,
    #[serde(rename = "HeatLossKW")]
    heat_loss_kw: f64,
    #[serde(rename = "SuppliedHeatKJ")]
    supplied_heat_kj: f64,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Response {
    sample: Sample,
    step_seconds: Option<f64>,
    engine_seconds: f64,
    hydraulics: Option<circuit::Reading>,
    #[serde(default)]
    heater_blocked: bool,
}

pub(crate) struct Circuit {
    regions: Vec<ConnectedCircuit>,
    step_ticks: u64,
    pub(super) native_liquids: Option<Arc<NativeLiquids>>,
}

pub(super) struct NativeLiquids {
    pub(super) project: Project,
    pub(super) dwsim_parts: BTreeSet<String>,
}

struct ConnectedCircuit {
    label: String,
    model: CircuitKind,
}

enum CircuitKind {
    Water(circuit::Circuit),
    Glycol(glycol::Loop),
    Steam(steam::Circuit),
    Network(water_network::Circuit),
}

pub(crate) fn supports_legacy_network(project: &Project) -> bool {
    steam::supports_legacy(project)
        || glycol::supports_legacy(project)
        || (!circuit::Circuit::specializes(project) && water_network::supports_legacy(project))
}

impl Circuit {
    pub(crate) fn start(assembly: &Path, simulation: &mut Simulation) -> Result<Self> {
        let project = &simulation.project;
        let regions = liquid_regions(&project.parts, &project.pipes)?;
        let short_step = simulation.project.dwsim_step_ms == Some(SHORT_STEP_MS);
        let step_ticks = if short_step { TICKS_PER_STEP / 2 } else { TICKS_PER_STEP };
        let step_seconds = short_step.then_some(step_ticks as f64 / f64::from(HZ));
        let mut circuits = Vec::with_capacity(regions.len());
        let mut dwsim_parts = BTreeSet::new();
        let mut uses_native = false;
        for region in regions {
            let scene = region.project(&project.name, &project.parts, &project.pipes);
            if project.water_model == Some(WaterModel::Mixed)
                && !scene.has_configured_coolant()
                && !supports_legacy_network(&scene)
                && !supported_tank_circuit(
                    &scene.parts.iter().collect::<Vec<_>>(),
                    &scene.pipes.iter().collect::<Vec<_>>(),
                )
            {
                uses_native = true;
                continue;
            }
            dwsim_parts.extend(scene.parts.iter().map(|part| part.id.clone()));
            let label = scene.parts[0].id.clone();
            let model = CircuitKind::start(assembly, &scene, step_seconds)
                .with_context(|| format!("set up the DWSIM circuit containing {label}"))?;
            circuits.push(ConnectedCircuit { label, model });
        }
        let native_liquids = uses_native.then(|| {
            let mut native = Project::empty(&project.name);
            native.parts = project.parts.iter()
                .filter(|part| !dwsim_parts.contains(&part.id))
                .cloned().collect();
            native.pipes = project.pipes.iter()
                .filter(|pipe| !dwsim_parts.contains(&pipe.from) && !dwsim_parts.contains(&pipe.to))
                .cloned().collect();
            Arc::new(NativeLiquids { project: native, dwsim_parts })
        });
        let mut circuit = Self { regions: circuits, step_ticks, native_liquids };
        circuit.capture_readings(simulation, 0)?;
        if let Some(native) = &circuit.native_liquids {
            simulation.water = super::fluid::Network::new(&native.project);
        }
        Ok(circuit)
    }

    pub(crate) fn advance(&mut self, simulation: &mut Simulation) -> Result<()> {
        for circuit in &mut self.regions {
            circuit
                .model
                .capture_commands(simulation, self.step_ticks)
                .with_context(|| format!("read DWSIM commands for {}", circuit.label))?;
        }
        let boundary = simulation.tick + 1;
        if boundary.is_multiple_of(self.step_ticks) {
            let step_seconds = self.step_seconds();
            for circuit in &mut self.regions {
                circuit.model.send(simulation, step_seconds).with_context(|| {
                    format!("advance the DWSIM circuit containing {}", circuit.label)
                })?;
            }
            self.capture_readings(simulation, boundary)?;
        }
        Ok(())
    }

    fn step_seconds(&self) -> f64 {
        self.step_ticks as f64 / f64::from(HZ)
    }

    fn capture_readings(&mut self, simulation: &mut Simulation, tick: u64) -> Result<()> {
        let mut readings = Readings {
            step_seconds: self.step_seconds(),
            ..Readings::default()
        };
        for circuit in &mut self.regions {
            circuit
                .model
                .receive(&mut readings, tick)
                .with_context(|| format!("receive the DWSIM state for {}", circuit.label))?;
        }
        readings.apply(simulation)
    }
}

impl CircuitKind {
    fn start(assembly: &Path, region: &Project, step_seconds: Option<f64>) -> Result<Self> {
        if let Some(circuit) = steam::Circuit::try_start(assembly, region, step_seconds)? {
            Ok(Self::Steam(circuit))
        } else if let Some(circuit) = glycol::Loop::try_start(assembly, region, step_seconds)? {
            Ok(Self::Glycol(circuit))
        } else if circuit::Circuit::specializes(region) {
            Ok(Self::Water(circuit::Circuit::start(assembly, region, step_seconds)?))
        } else {
            Ok(Self::Network(water_network::Circuit::start(
                assembly, region, step_seconds,
            )?))
        }
    }

    fn capture_commands(&mut self, simulation: &Simulation, step_ticks: u64) -> Result<()> {
        match self {
            Self::Network(circuit) => {
                circuit.observe_service_controls(simulation);
                Ok(())
            }
            _ if !simulation.tick.is_multiple_of(step_ticks) => Ok(()),
            Self::Water(circuit) => circuit.capture_commands(simulation),
            Self::Glycol(circuit) => circuit.capture_commands(simulation),
            Self::Steam(circuit) => circuit.capture_commands(simulation),
        }
    }

    fn send(&mut self, simulation: &Simulation, step_seconds: f64) -> Result<()> {
        match self {
            Self::Water(circuit) => circuit.send(),
            Self::Glycol(circuit) => circuit.send(),
            Self::Steam(circuit) => circuit.send(),
            Self::Network(circuit) => circuit.send(simulation, step_seconds),
        }
    }

    fn receive(&mut self, readings: &mut Readings, tick: u64) -> Result<()> {
        match self {
            Self::Water(circuit) => circuit.receive(readings, tick),
            Self::Glycol(circuit) => circuit.receive(readings, tick),
            Self::Steam(circuit) => circuit.receive(readings, tick),
            Self::Network(circuit) => circuit.receive(readings, tick),
        }
    }
}

#[derive(Default)]
struct Readings {
    step_seconds: f64,
    signals: Vec<(String, Value)>,
    filler_batches: BTreeMap<String, Batch>,
    filler_flows: BTreeMap<String, PortFlows>,
    #[cfg(feature = "studio")]
    water_volume_l: Vec<((String, u8), f64)>,
    #[cfg(feature = "studio")]
    steam_mass_kg: Vec<(String, f64)>,
}

impl Readings {
    fn confirm_step(&self, tick: u64, worker_step: Option<f64>) -> Result<()> {
        if tick == 0 && self.step_seconds != TICKS_PER_STEP as f64 / f64::from(HZ) {
            ensure!(
                worker_step == Some(self.step_seconds),
                "the DWSIM worker did not accept the configured step. Install a worker that supports the 250 millisecond step."
            );
        }
        Ok(())
    }

    fn set(&mut self, part: &str, role: &str, value: Value) {
        self.signals.push((tag_id(part, role), value));
    }

    fn apply(self, simulation: &mut Simulation) -> Result<()> {
        for (id, _) in &self.signals {
            ensure!(
                simulation.tags.contains_key(id),
                "missing circuit signal {id}"
            );
        }
        for (id, value) in self.signals {
            simulation
                .tags
                .get_mut(&id)
                .expect("validated circuit signal")
                .value = value;
        }
        if !self.filler_batches.is_empty() {
            let mut sensors = Vec::new();
            simulation.apply_filling(
                self.filler_batches,
                &self.filler_flows,
                self.step_seconds,
                &mut sensors,
            );
            for (id, value) in sensors {
                simulation.tags.get_mut(&id).expect("filler sensor").value = value;
            }
        }
        #[cfg(feature = "studio")]
        {
            for (port, volume_l) in self.water_volume_l {
                *simulation.water_outlet_volume_l.entry(port).or_default() += volume_l;
            }
            for (part, mass_kg) in self.steam_mass_kg {
                *simulation.steam_outlet_mass_kg.entry(part).or_default() += mass_kg;
            }
        }
        Ok(())
    }
}

fn find_apparatus(project: &Project, accepts: impl Fn(&PartKind) -> bool) -> Result<&Part> {
    project
        .parts
        .iter()
        .find(|part| accepts(&part.kind))
        .context("unsupported apparatus layout for the DWSIM circuit")
}

fn pipe_resistance(
    project: &Project,
    from: &Part,
    from_port: u8,
    to: &Part,
    to_port: u8,
) -> Result<f64> {
    let pipe = project
        .pipes
        .iter()
        .find(|p| {
            p.from == from.id && p.from_port == from_port && p.to == to.id && p.to_port == to_port
        })
        .with_context(|| format!("missing DWSIM circuit pipe from {} to {}", from.id, to.id))?;
    let points = water_pipe_points(from, from_port, to, to_port)
        .context("invalid DWSIM circuit port geometry")?;
    let length: f64 = points
        .windows(2)
        .map(|pair| water_distance(pair[0], pair[1]))
        .sum();
    Ok(length.max(0.001) * f64::from(pipe.resistance_per_m))
}

struct Worker {
    child: Child,
    input: Option<ChildStdin>,
    replies: Receiver<std::io::Result<String>>,
}

impl Worker {
    fn start(assembly: &Path, mode: &str) -> Result<Self> {
        let mut child = Command::new("dotnet")
            .arg(assembly)
            .arg(mode)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .with_context(|| format!(
                "start DWSIM worker {}. Install the .NET runtime required by the module and check PATH",
                assembly.display()
            ))?;
        let input = child.stdin.take();
        let output = child.stdout.take().context("open DWSIM response stream")?;
        let (sender, replies) = mpsc::sync_channel(1);
        thread::spawn(move || {
            for line in BufReader::new(output).lines() {
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            child,
            input,
            replies,
        })
    }

    fn receive<T: serde::de::DeserializeOwned>(&self) -> Result<T> {
        let line = self
            .replies
            .recv_timeout(RESPONSE_TIMEOUT)
            .context("receive DWSIM state")??;
        serde_json::from_str(&line).context("decode DWSIM state")
    }

    fn response(&self, time_seconds: f64) -> Result<Response> {
        let response: Response = self.receive()?;
        ensure!(
            response.sample.time_seconds == time_seconds,
            "DWSIM and FactorySim clocks diverged"
        );
        Ok(response)
    }

    fn step(&mut self, time_seconds: f64, power_kw: f64) -> Result<Response> {
        self.send(&serde_json::json!({ "HeaterKW": power_kw }))?;
        self.response(time_seconds)
    }

    fn send(&mut self, command: &impl Serialize) -> Result<()> {
        let input = self.input.as_mut().context("DWSIM input is closed")?;
        serde_json::to_writer(&mut *input, command)?;
        input.write_all(b"\n")?;
        input.flush().context("send DWSIM command")
    }

    fn finish(mut self) -> Result<()> {
        // Closing stdin lets the idle integrator release the flowsheet.
        drop(self.input.take());
        let deadline = Instant::now() + RESPONSE_TIMEOUT;
        loop {
            if let Some(status) = self.child.try_wait()? {
                ensure!(status.success(), "DWSIM worker exited with {status}");
                return Ok(());
            }
            ensure!(Instant::now() < deadline, "DWSIM worker did not stop");
            thread::sleep(Duration::from_millis(5));
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub(crate) fn run(assembly: &Path, pause_at_second: Option<u64>) -> Result<()> {
    ensure!(
        pause_at_second.is_none_or(|second| second < STEPS / 2),
        "pause must occur before the 60-second run ends"
    );
    let mut sim = reference_scene()?;
    let mut worker = Worker::start(assembly, "--serve")?;
    let mut reading = worker.response(0.0)?;
    let mut rows = Vec::with_capacity(STEPS as usize);
    for step in 1..=STEPS {
        if pause_at_second.is_some_and(|second| second * 2 == step - 1) {
            let tick = sim.tick;
            let temperature = sim.signal("tank.temperature_c")?;
            thread::sleep(Duration::from_millis(150));
            ensure!(
                sim.tick == tick && sim.signal("tank.temperature_c")? == temperature,
                "the model advanced during the pause"
            );
        }
        let Value::Float(percent) = sim.signal("tank.heater_pct")? else {
            anyhow::bail!("expected a numeric heater command");
        };
        let enabled = sim.signal("tank.mixer_on")? == Value::Bool(true);
        let power_kw = if enabled {
            f64::from(percent) * 0.02
        } else {
            0.0
        };

        for _ in 1..TICKS_PER_STEP {
            sim.controlled_step_with_tank(Some((TANK, output(&reading))))?;
        }

        let end_seconds = (sim.tick + 1) as f64 / f64::from(HZ);
        let start = Instant::now();
        reading = worker.step(end_seconds, power_kw)?;
        let exchange_seconds = start.elapsed().as_secs_f64();
        sim.controlled_step_with_tank(Some((TANK, output(&reading))))?;
        rows.push(serde_json::json!({
            "tick": sim.tick,
            "sample": &reading.sample,
            "temperatureC": sim.signal("tank.temperature_c")?,
            "heaterW": sim.signal("tank.heater_actual_w")?,
            "levelPercent": sim.signal("tank.level_pct")?,
            "engineSeconds": reading.engine_seconds,
            "transportSeconds": (exchange_seconds - reading.engine_seconds).max(0.0),
        }));
    }
    worker.finish()?;
    serde_json::to_writer(std::io::stdout().lock(), &rows).context("write DWSIM trace")?;
    Ok(())
}

fn output(response: &Response) -> Output {
    let sample = &response.sample;
    Output {
        temperature_c: sample.temperature_c as f32,
        heater_w: (sample.heater_kw * 1_000.0) as f32,
        heater_blocked: response.heater_blocked,
        level_pct: (sample.level_m / 1.2 * 100.0) as f32,
    }
}

fn reference_scene() -> Result<Simulation> {
    let mut project = Project::empty("DWSIM water tank reference");
    project.parts.push(Part {
        id: TANK.into(),
        name: "Reference water tank".into(),
        position: [0.0, 0.6, 0.0],
        yaw: 0.0,
        product: None,
        accumulator_capacity: None,
        kind: PartKind::HeatedTank(HeatedTank {
            size: [0.6, 1.2, 0.6],
            volume_l: 40.0,
            initial_volume_l: Some(20.0),
            initial_temperature_c: 20.0,
            ambient_temperature_c: 20.0,
            heat_loss_w_per_k: 8.0,
            heater_max_w: 2_000.0,
            networked: true,
            feed_temperature_c: 20.0,
            feed_max_l_s: 0.0,
            drain_max_l_s: None,
            initial_dirt_mg_l: 0.0,
        }),
    });
    project
        .initial_commands
        .insert("tank.mixer_on".into(), Value::Bool(true));
    project
        .initial_commands
        .insert("tank.heater_pct".into(), Value::Float(100.0));
    Simulation::new(project)
}
