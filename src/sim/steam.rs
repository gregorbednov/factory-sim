use std::collections::BTreeMap;

use crate::project::{PartKind, Project, media::SteamDevice};

use super::media::Connections;

#[derive(Default)]
pub(super) struct Steam {
    inventory_kg: BTreeMap<String, f64>,
}

pub(super) struct Exchanger<'a> {
    pub id: &'a str,
    pub supply: Option<(&'a str, &'a str)>,
    pub discharge: Option<(&'a str, &'a str)>,
    pub backpressure_high: bool,
    pub temperature_c: f64,
    latent_j_kg: f64,
    liquid_density_kg_l: f64,
    capacity_kg: f64,
    inventory_kg: f64,
    supply_limit_kg_s: f64,
    drain_limit_kg_s: f64,
}

impl Exchanger<'_> {
    pub fn heat_w(&self, ua: f64, water_capacity_w_k: f64, inlet_c: f64, dt: f64) -> f64 {
        if water_capacity_w_k <= 0.0 {
            return 0.0;
        }
        let dry_fraction = 1.0 - self.inventory_kg / self.capacity_kg;
        let effectiveness = -(-ua * dry_fraction / water_capacity_w_k).exp_m1();
        let thermal_limit =
            effectiveness * water_capacity_w_k * (self.temperature_c - inlet_c).max(0.0);
        let water_limit = water_capacity_w_k * (95.0 - inlet_c).max(0.0);
        let storage_limit = if dt > 0.0 {
            (self.capacity_kg - self.inventory_kg) / dt + self.drain_limit_kg_s
        } else {
            f64::INFINITY
        };
        thermal_limit
            .min(water_limit)
            .min(self.latent_j_kg * self.supply_limit_kg_s.min(storage_limit))
    }

    pub fn condensate_l_s(&self, kg_s: f64) -> f64 {
        kg_s / self.liquid_density_kg_l
    }
}

impl Steam {
    pub fn exchangers<'a>(
        &self,
        project: &'a Project,
        opening: impl Fn(&str) -> f64,
        drain_enabled: impl Fn(&str) -> bool,
    ) -> BTreeMap<&'a str, Exchanger<'a>> {
        if !project.parts.iter().any(|part| {
            matches!(
                part.kind,
                PartKind::WaterHeatExchanger { steam: Some(_), .. }
            )
        }) {
            return BTreeMap::new();
        }
        let graph = Connections::new(project);
        let incoming: BTreeMap<_, _> = project
            .pipes
            .iter()
            .map(|p| ((p.to.as_str(), p.to_port), p))
            .collect();
        project
            .parts
            .iter()
            .filter_map(|part| {
                let PartKind::WaterHeatExchanger {
                    steam: Some(config),
                    ..
                } = part.kind
                else {
                    return None;
                };
                let id = part.id.as_str();
                let pressure = f64::from(config.pressure_kpa_abs);
                let [temperature_c, latent_j_kg, liquid_density_kg_l] = saturation(pressure);
                let capacity_kg = f64::from(config.condensate_capacity_kg);
                let mut exchanger = Exchanger {
                    id,
                    supply: None,
                    discharge: None,
                    backpressure_high: true,
                    temperature_c,
                    latent_j_kg,
                    liquid_density_kg_l,
                    capacity_kg,
                    inventory_kg: self.inventory_kg.get(id).copied().unwrap_or_default(),
                    supply_limit_kg_s: 0.0,
                    drain_limit_kg_s: 0.0,
                };
                if let Some(valve_pipe) = incoming.get(&(id, 1))
                    && let valve = graph.parts[valve_pipe.from.as_str()]
                    && let PartKind::Steam {
                        device: SteamDevice::Valve { max_flow_kg_s },
                        ..
                    } = valve.kind
                    && let Some(source_pipe) = incoming.get(&(valve.id.as_str(), 0))
                    && let source = graph.parts[source_pipe.from.as_str()]
                    && let PartKind::Steam {
                        device:
                            SteamDevice::Source {
                                pressure_kpa_abs,
                                max_flow_kg_s: source_limit,
                            },
                        ..
                    } = source.kind
                {
                    let resistance = graph.resistance(source_pipe) + graph.resistance(valve_pipe);
                    exchanger.supply = Some((&source.id, &valve.id));
                    exchanger.supply_limit_kg_s = capacity(
                        f64::from(pressure_kpa_abs) - pressure,
                        max_flow_kg_s,
                        resistance,
                    ) * (opening(&valve.id) / 100.0);
                    exchanger.supply_limit_kg_s =
                        exchanger.supply_limit_kg_s.min(f64::from(source_limit));
                }
                if let Some((trap, inlet)) = graph.next(part, 1)
                    && let PartKind::Steam {
                        device: SteamDevice::Trap { max_flow_kg_s },
                        ..
                    } = trap.kind
                    && let Some((receiver, outlet)) = graph.next(trap, 0)
                    && let PartKind::Steam {
                        device: SteamDevice::Receiver { pressure_kpa_abs },
                        ..
                    } = receiver.kind
                {
                    let dp = pressure - f64::from(pressure_kpa_abs);
                    exchanger.discharge = Some((&trap.id, &receiver.id));
                    exchanger.backpressure_high = dp <= 0.0;
                    if drain_enabled(&trap.id) {
                        exchanger.drain_limit_kg_s = capacity(
                            dp,
                            max_flow_kg_s,
                            graph.resistance(inlet) + graph.resistance(outlet),
                        );
                    }
                }
                Some((id, exchanger))
            })
            .collect()
    }

    pub fn finish(&mut self, exchanger: &Exchanger<'_>, heat_w: f64, dt: f64) -> (f64, f64, f64) {
        let steam_kg_s = heat_w / exchanger.latent_j_kg;
        let available = exchanger.inventory_kg + steam_kg_s * dt;
        let drain_kg_s = if dt > 0.0 {
            exchanger.drain_limit_kg_s.min(available / dt)
        } else if available > 0.0 {
            exchanger.drain_limit_kg_s
        } else {
            exchanger.drain_limit_kg_s.min(steam_kg_s)
        };
        let stored = (available - drain_kg_s * dt).clamp(0.0, exchanger.capacity_kg);
        if dt > 0.0 {
            self.inventory_kg.insert(exchanger.id.to_owned(), stored);
        }
        (
            steam_kg_s,
            drain_kg_s,
            100.0 * stored / exchanger.capacity_kg,
        )
    }
}

// Nominal capacity at 100 kPa differential without line losses. The simplified
// characteristic is capped at the rated capacity and has no reverse flow.
fn capacity(dp_kpa: f64, rated_kg_s: f32, resistance: f64) -> f64 {
    f64::from(rated_kg_s)
        * (dp_kpa.max(0.0) / (100.0 * (1.0 + resistance)))
            .sqrt()
            .min(1.0)
}

fn saturation(pressure_kpa_abs: f64) -> [f64; 3] {
    // NISTIR 5078, table 2. Temperature (°C), latent heat (J/kg), liquid density (kg/L).
    const TABLE: [(f64, [f64; 3]); 5] = [
        (150.0, [111.35, 2_226_000.0, 0.950]),
        (200.0, [120.21, 2_202_000.0, 0.943]),
        (300.0, [133.52, 2_163_400.0, 0.932]),
        (400.0, [143.61, 2_133_000.0, 0.923]),
        (500.0, [151.83, 2_108_000.0, 0.915]),
    ];
    debug_assert!((TABLE[0].0..=TABLE[TABLE.len() - 1].0).contains(&pressure_kpa_abs));
    let [(low, a), (high, b)] = TABLE
        .windows(2)
        .find(|rows| pressure_kpa_abs <= rows[1].0)
        .unwrap()
    else {
        unreachable!()
    };
    let fraction = (pressure_kpa_abs - low) / (high - low);
    std::array::from_fn(|i| a[i] + fraction * (b[i] - a[i]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::{Pipe, Value};
    use crate::sim::{HZ, Simulation, flag, number};

    fn example() -> Project {
        serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/steam-water-heating.json"))).unwrap()
    }

    #[test]
    fn heat_falls_when_condensate_is_blocked_and_recovers_when_it_drains() {
        let mut sim = Simulation::new(example()).unwrap();
        let read = |sim: &Simulation, id, role| f64::from(number(&sim.tags, id, role));
        let heat = |sim: &Simulation| read(sim, "exchanger", "heat_w");
        let outlet = |sim: &Simulation| read(sim, "exchanger", "water_out_temperature_c");
        let level = |sim: &Simulation| read(sim, "exchanger", "condensate_level_pct");
        let steam = |sim: &Simulation| read(sim, "exchanger", "steam_flow_kg_s");
        let drain = |sim: &Simulation| read(sim, "trap", "flow_kg_s");
        sim.step();
        let normal = (heat(&sim), outlet(&sim));
        assert!((58.0..62.0).contains(&normal.1), "{normal:?}");
        assert!(level(&sim) < 0.001);
        assert!((steam(&sim) - drain(&sim)).abs() < 1e-7);
        assert!((heat(&sim) - steam(&sim) * saturation(300.0)[1]).abs() < 0.01);
        let water_heat = 4180.0 * read(&sim, "exchanger", "flow_l_s") * (outlet(&sim) - 20.0);
        assert!((normal.0 - water_heat).abs() < 0.02);

        sim.command("trap.enabled", Value::Bool(false)).unwrap();
        let mut net_kg = 0.0;
        for _ in 0..90 * HZ {
            sim.step();
            assert_eq!(drain(&sim), 0.0);
            net_kg += steam(&sim) / f64::from(HZ);
        }
        assert!(level(&sim) > 98.0);
        assert!(flag(&sim.tags, "exchanger", "condensate_high"));
        let blocked = (heat(&sim), outlet(&sim), level(&sim));
        assert!(blocked.0 < normal.0 * 0.03);
        assert!((net_kg - 0.003 * blocked.2).abs() < 1e-6);

        sim.command("trap.enabled", Value::Bool(true)).unwrap();
        sim.step();
        assert!(drain(&sim) > steam(&sim));
        net_kg += (steam(&sim) - drain(&sim)) / f64::from(HZ);
        for _ in 0..15 * HZ {
            sim.step();
            net_kg += (steam(&sim) - drain(&sim)) / f64::from(HZ);
        }
        let recovered = (heat(&sim), outlet(&sim), level(&sim));
        println!("nominal {normal:?}, blocked {blocked:?}, recovered {recovered:?}");
        assert!((recovered.1 - normal.1).abs() < 0.01);
        assert!(recovered.2 < 0.001);
        assert!(!flag(&sim.tags, "exchanger", "condensate_high"));
        assert!(net_kg.abs() < 1e-6, "{net_kg} kg unaccounted for");
    }

    #[test]
    fn a_controller_can_hold_outlet_temperature_after_water_flow_changes() {
        let mut sim = Simulation::new(example()).unwrap();
        sim.step();
        let initial_flow = number(&sim.tags, "exchanger", "flow_l_s");
        sim.command("pump.target_l_s", Value::Float(0.16)).unwrap();
        let mut opening = 55.0;
        for _ in 0..60 {
            for _ in 0..HZ / 10 {
                sim.step();
            }
            let temperature = number(&sim.tags, "exchanger", "water_out_temperature_c");
            opening = (opening + 0.20 * (60.0 - temperature)).clamp(0.0, 100.0);
            sim.command("steam_valve.opening_pct", Value::Float(opening))
                .unwrap();
        }
        let flow = number(&sim.tags, "exchanger", "flow_l_s");
        let temperature = number(&sim.tags, "exchanger", "water_out_temperature_c");
        assert!(
            flow > 0.0 && flow < initial_flow * 0.9,
            "{flow} vs {initial_flow}"
        );
        assert!(
            (temperature - 60.0).abs() < 0.5,
            "{temperature} at {opening}%"
        );
    }

    #[test]
    fn steam_and_condensate_ports_require_compatible_connections() {
        let mut scene = example();
        scene
            .pipes
            .retain(|pipe| pipe.from != "steam_valve" && pipe.from != "pump");
        scene.pipes.push(Pipe::new("steam_valve", "exchanger"));
        assert!(
            scene
                .validate()
                .unwrap_err()
                .to_string()
                .contains("incompatible pipe ports")
        );
    }

    #[test]
    fn backpressure_blocks_outflow_and_a_closed_steam_valve_stops_heating() {
        let mut scene = example();
        let receiver = scene.parts.iter_mut().find(|p| p.id == "receiver").unwrap();
        let PartKind::Steam {
            device: SteamDevice::Receiver { pressure_kpa_abs },
            ..
        } = &mut receiver.kind
        else {
            unreachable!();
        };
        *pressure_kpa_abs = 350.0;
        let mut sim = Simulation::new(scene).unwrap();
        sim.step();
        assert!(flag(&sim.tags, "trap", "backpressure_high"));
        assert_eq!(number(&sim.tags, "trap", "flow_kg_s"), 0.0);
        assert!(number(&sim.tags, "exchanger", "condensate_level_pct") > 0.0);
        sim.command("steam_valve.opening_pct", Value::Float(0.0))
            .unwrap();
        sim.step();
        assert_eq!(number(&sim.tags, "exchanger", "heat_w"), 0.0);
        assert_eq!(
            number(&sim.tags, "exchanger", "water_out_temperature_c"),
            20.0
        );
    }
}
