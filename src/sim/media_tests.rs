use super::*;
use crate::project::Pipe;

fn glycol() -> Project {
    serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/glycol-cooling.json"))).unwrap()
}

fn air() -> Project {
    serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/pneumatic-pusher.json"))).unwrap()
}

fn read(sim: &Simulation, id: &str, role: &str) -> f64 {
    f64::from(number(&sim.tags, id, role))
}

#[test]
fn glycol_cools_water_and_balances_buffer_energy() {
    let mut sim = Simulation::new(glycol()).unwrap();
    let initial = read(&sim, "buffer", "supply_temperature_c");
    let mut energy = 0.0;
    for _ in 0..2 * HZ {
        sim.step();
        energy += (read(&sim, "exchanger", "heat_w") - read(&sim, "cooler", "heat_removed_w"))
            / f64::from(HZ);
    }
    let flow = read(&sim, "circulator", "flow_l_s");
    assert!(flow > 0.0 && flow < 0.35, "glycol flow {flow}");
    assert_eq!(flow, read(&sim, "exchanger", "outlet_2_l_s"));
    let water_in = read(&sim, "heater", "liquid_temp_c");
    let water_out = read(&sim, "exchanger", "liquid_temp_c");
    let water_capacity_rate = 4180.0 * read(&sim, "exchanger", "flow_l_s");
    assert!(water_out < water_in);
    assert!(
        (water_capacity_rate * (water_in - water_out) - read(&sim, "exchanger", "heat_w")).abs()
            < 0.02
    );
    let stored = (read(&sim, "buffer", "supply_temperature_c") - initial)
        * 3.0
        * media::GLYCOL_HEAT_CAPACITY;
    assert!(
        (stored - energy).abs() < 0.03,
        "stored {stored}, net transfer {energy}"
    );
    let before = read(&sim, "buffer", "supply_temperature_c");
    sim.command("cooler.enabled", Value::Bool(false)).unwrap();
    for _ in 0..HZ {
        sim.step();
    }
    assert_eq!(read(&sim, "cooler", "heat_removed_w"), 0.0);
    assert!(read(&sim, "buffer", "supply_temperature_c") > before);
    sim.command("circulator.enabled", Value::Bool(false))
        .unwrap();
    sim.step();
    assert_eq!(read(&sim, "circulator", "flow_l_s"), 0.0);
    assert_eq!(read(&sim, "exchanger", "heat_w"), 0.0);
}

#[test]
fn glycol_flow_decreases_with_cold_fluid_and_greater_pipe_resistance() {
    let measure = |project| {
        let mut sim = Simulation::new(project).unwrap();
        sim.step();
        read(&sim, "circulator", "flow_l_s")
    };
    let nominal = measure(glycol());

    let mut cold = glycol();
    let buffer = cold
        .parts
        .iter_mut()
        .find(|part| part.id == "buffer")
        .unwrap();
    let PartKind::Glycol {
        device: GlycolDevice::Buffer {
            initial_temperature_c,
            ..
        },
        ..
    } = &mut buffer.kind
    else {
        panic!("expected a glycol buffer");
    };
    *initial_temperature_c = 0.0;
    assert!(measure(cold) < nominal);

    let mut restrictive = glycol();
    let return_pipe = restrictive
        .pipes
        .iter_mut()
        .find(|pipe| pipe.from == "cooler")
        .unwrap();
    return_pipe.resistance_per_m *= 10.0;
    assert!(measure(restrictive) < nominal);
}

#[test]
fn glycol_requires_a_complete_compatible_ring() {
    let mut project = glycol();
    project.pipes.retain(|pipe| pipe.from != "cooler");
    let mut sim = Simulation::new(project).unwrap();
    sim.step();
    assert_eq!(read(&sim, "circulator", "flow_l_s"), 0.0);
    assert_eq!(read(&sim, "exchanger", "heat_w"), 0.0);
    assert!(read(&sim, "exchanger", "flow_l_s") > 0.0);
    let mut project = glycol();
    project
        .pipes
        .retain(|pipe| pipe.from != "water" && pipe.from != "cooler");
    project.pipes.push(Pipe::new("water", "buffer"));
    assert!(project.validate().is_err());
}

#[test]
fn pneumatic_pusher_moves_a_parcel_and_returns_on_exhaust() {
    let mut sim = Simulation::new(air()).unwrap();
    let start = sim
        .snapshot()
        .parcels
        .iter()
        .find(|part| part.id == "parcel")
        .unwrap()
        .position[2];
    for _ in 0..10 * HZ {
        sim.step();
    }
    let extended = read(&sim, "cylinder", "position");
    let end = sim
        .snapshot()
        .parcels
        .iter()
        .find(|part| part.id == "parcel")
        .unwrap()
        .position[2];
    assert!(
        flag(&sim.tags, "cylinder", "front"),
        "extended {extended}, pressure {}",
        read(&sim, "cylinder", "pressure_kpa_abs")
    );
    assert!(end > start + 0.25, "parcel moved from {start} to {end}");
    sim.command("valve.extend", Value::Bool(false)).unwrap();
    sim.step();
    assert!(read(&sim, "valve", "mass_flow_g_s") < 0.0);
    assert_eq!(
        -read(&sim, "valve", "mass_flow_g_s"),
        read(&sim, "valve", "exhaust_flow_g_s")
    );
    for _ in 0..8 * HZ {
        sim.step();
    }
    assert!(flag(&sim.tags, "cylinder", "back"));
    assert!(
        (read(&sim, "cylinder", "pressure_kpa_abs") - media::ATMOSPHERE_PA / 1000.0).abs() < 0.5
    );
}

#[test]
fn pneumatic_pusher_stalls_against_a_fixed_obstacle() {
    let mut project = air();
    let parcel = project
        .parts
        .iter_mut()
        .find(|part| part.id == "parcel")
        .unwrap();
    parcel.kind = PartKind::Barrier {
        size: [0.6, 0.32, 0.22],
    };
    parcel.position[2] = 0.34;
    let mut sim = Simulation::new(project).unwrap();
    for _ in 0..10 * HZ {
        sim.step();
    }
    assert!(!flag(&sim.tags, "cylinder", "front"));
    assert!((0.12..0.25).contains(&read(&sim, "cylinder", "position")));
    assert!(read(&sim, "cylinder", "pressure_kpa_abs") > 300.0);
}

#[test]
fn pneumatic_valve_keeps_work_and_exhaust_ports_distinct() {
    let mut project = air();
    for pipe in project.pipes.iter_mut().filter(|pipe| pipe.from == "valve") {
        pipe.from_port = 1 - pipe.from_port;
    }
    assert!(project.validate().is_err());
}
