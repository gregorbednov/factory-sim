use std::{path::Path, time::Instant};

use anyhow::Result;
use serde::Serialize;

use crate::{
    experiment,
    project::Project,
    sim::{HZ, Simulation, Snapshot},
};

#[derive(Serialize)]
struct Window {
    ticks: u64,
    elapsed_ns: u128,
    peak_parcels: usize,
    ticks_at_parcel_limit: u64,
}

#[derive(Serialize)]
struct Report {
    hz: u32,
    parts: usize,
    load_ns: u128,
    setup_ns: u128,
    parcel_limit: usize,
    windows: Vec<Window>,
    final_state: Snapshot,
}

pub fn run(path: &Path, ticks: u64, window: u64, script: Option<&Path>) -> Result<()> {
    let started = Instant::now();
    let project = Project::load(path)?;
    let load_ns = started.elapsed().as_nanos();
    let script = script
        .map(|path| crate::factory::read(path,crate::factory::Kind::Commands))
        .transpose()?;
    let commands = experiment::parse_commands(script.as_deref(), ticks)?;
    let mut events = commands.iter().peekable();
    let parts = project.parts.len();
    let started = Instant::now();
    let mut sim = Simulation::new(project)?;
    let setup_ns = started.elapsed().as_nanos();
    let (_, parcel_limit) = sim.parcel_load();
    let ticks = sim.steps_available(ticks);
    let mut windows = Vec::new();
    while sim.tick < ticks {
        let count = window.min(ticks - sim.tick);
        let mut peak_parcels = 0;
        let mut ticks_at_parcel_limit = 0;
        let started = Instant::now();
        for _ in 0..count {
            let (parcels, _) = sim.parcel_load();
            peak_parcels = peak_parcels.max(parcels);
            ticks_at_parcel_limit += u64::from(parcels >= parcel_limit);
            experiment::step(&mut sim, &mut events)?;
        }
        windows.push(Window {
            ticks: count,
            elapsed_ns: started.elapsed().as_nanos(),
            peak_parcels,
            ticks_at_parcel_limit,
        });
    }
    if let Some(last) = windows.last_mut() {
        last.peak_parcels = last.peak_parcels.max(sim.parcel_load().0);
    }
    let report = Report {
        hz: HZ,
        parts,
        load_ns,
        setup_ns,
        parcel_limit,
        windows,
        final_state: sim.snapshot(),
    };
    serde_json::to_writer(std::io::stdout().lock(), &report)?;
    println!();
    Ok(())
}

pub fn plc(path: &Path, ticks: u64) -> Result<()> {
    let project = Project::load(path)?;
    anyhow::ensure!(
        project.controllers.iter().any(|c| c.active),
        "no active controller"
    );
    let mut controllers = crate::softplc::Controllers::create(
        &project.controllers,
        &crate::softplc::Registry::builtin()?,
    )?;
    let mut sim = Simulation::new(project)?;
    controllers.bind(&sim)?;
    let started = Instant::now();
    for tick in 1..=ticks {
        sim.tick = tick;
        controllers.exchange(&mut sim)?;
    }
    println!(
        "{}",
        serde_json::json!({"ticks":ticks,"hz":HZ,"elapsed_ns":started.elapsed().as_nanos()})
    );
    Ok(())
}
