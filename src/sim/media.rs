use std::collections::BTreeMap;

use super::fluid::{Flow, PortFlows};
use crate::project::{
    Part, PartKind, Pipe, Project,
    media::{ATMOSPHERE_KPA, AirDevice, GlycolDevice, Medium},
    water_distance, water_pipe_points,
};

// ASHRAE Fundamentals, chapter 31, tables 10 and 11, at 20 °C.
const GLYCOL_DENSITY_KG_L: f64 = 1.0321;
pub(super) const GLYCOL_HEAT_CAPACITY: f64 = GLYCOL_DENSITY_KG_L * 3960.0;
const AIR_RT: f64 = 287.05 * 293.15;
pub(super) const ATMOSPHERE_PA: f64 = ATMOSPHERE_KPA as f64 * 1000.0;
const AIR_GAMMA: f64 = 1.4;

#[derive(Default)]
pub(super) struct Media {
    glycol_temperature: BTreeMap<String, f64>,
    air_mass: BTreeMap<String, f64>,
}

pub(super) struct Connections<'a> {
    pub(super) parts: BTreeMap<&'a str, &'a Part>,
    outgoing: BTreeMap<(&'a str, u8), &'a Pipe>,
    incoming: BTreeMap<&'a str, &'a Pipe>,
}

impl<'a> Connections<'a> {
    pub(super) fn new(project: &'a Project) -> Self {
        let parts: BTreeMap<_, _> = project
            .parts
            .iter()
            .map(|part| (part.id.as_str(), part))
            .collect();
        let incoming = project
            .pipes
            .iter()
            .filter(|pipe| parts[pipe.to.as_str()].kind.port_medium(false, 0) == Some(Medium::Air))
            .map(|pipe| (pipe.to.as_str(), pipe))
            .collect();
        Self {
            parts,
            incoming,
            outgoing: project
                .pipes
                .iter()
                .map(|pipe| ((pipe.from.as_str(), pipe.from_port), pipe))
                .collect(),
        }
    }

    pub(super) fn next(&self, part: &Part, port: u8) -> Option<(&'a Part, &'a Pipe)> {
        let pipe = *self.outgoing.get(&(part.id.as_str(), port))?;
        Some((self.parts[pipe.to.as_str()], pipe))
    }

    pub(super) fn resistance(&self, pipe: &Pipe) -> f64 {
        let points = water_pipe_points(
            self.parts[pipe.from.as_str()],
            pipe.from_port,
            self.parts[pipe.to.as_str()],
            pipe.to_port,
        )
        .unwrap();
        let length: f64 = points
            .windows(2)
            .map(|pair| water_distance(pair[0], pair[1]))
            .sum();
        f64::from(pipe.resistance_per_m) * length.max(0.001)
    }

    fn air_area(&self, area_mm2: f32, pipes: &[&Pipe]) -> f64 {
        // Empirical conductance reduction for the hoses in series with an orifice.
        let load: f64 = pipes.iter().map(|pipe| self.resistance(pipe)).sum();
        f64::from(area_mm2) * 1e-6 / (1.0 + load).sqrt()
    }
}

pub(super) struct GlycolRing<'a> {
    pub buffer: &'a Part,
    pub pump: &'a Part,
    pub exchanger: &'a Part,
    pub cooler: &'a Part,
    pub supply: Flow,
}

impl Media {
    pub fn new(project: &Project) -> Self {
        let mut media = Self::default();
        for part in &project.parts {
            match part.kind {
                PartKind::Glycol {
                    device:
                        GlycolDevice::Buffer { initial_temperature_c, .. }
                        | GlycolDevice::SolutionBuffer { initial_temperature_c, .. },
                    ..
                } => {
                    media
                        .glycol_temperature
                        .insert(part.id.clone(), f64::from(initial_temperature_c));
                }
                PartKind::Air {
                    device:
                        AirDevice::Receiver {
                            volume_l,
                            initial_pressure_kpa_abs,
                        },
                    ..
                } => {
                    media.air_mass.insert(
                        part.id.clone(),
                        f64::from(initial_pressure_kpa_abs) * 1000.0 * litres(volume_l) / AIR_RT,
                    );
                }
                PartKind::Air {
                    device: AirDevice::Cylinder { dead_volume_l, .. },
                    ..
                } => {
                    media.air_mass.insert(
                        part.id.clone(),
                        ATMOSPHERE_PA * litres(dead_volume_l) / AIR_RT,
                    );
                }
                _ => {}
            }
        }
        media
    }

    pub fn buffer_temperature(&self, id: &str) -> f64 {
        self.glycol_temperature[id]
    }

    pub fn rings<'a>(
        &self,
        project: &'a Project,
        enabled: impl Fn(&str) -> bool,
    ) -> Vec<GlycolRing<'a>> {
        if self.glycol_temperature.is_empty() {
            return Vec::new();
        }
        let graph = Connections::new(project);
        self.glycol_temperature
            .iter()
            .filter_map(|(id, &temperature_c)| {
                let buffer = graph.parts[id.as_str()];
                let (pump, a) = graph.next(buffer, 0)?;
                let (exchanger, b) = graph.next(pump, 0)?;
                let (cooler, c) = graph.next(exchanger, 1)?;
                let (tail, d) = graph.next(cooler, 0)?;
                if tail.id != buffer.id {
                    return None;
                }
                let PartKind::Glycol {
                    device:
                        GlycolDevice::Pump {
                            shutoff_head_m,
                            max_flow_l_s,
                        },
                    ..
                } = pump.kind
                else {
                    unreachable!()
                };
                let PartKind::WaterHeatExchanger { resistance, .. } = exchanger.kind else {
                    unreachable!()
                };
                let line = [a, b, c, d]
                    .into_iter()
                    .map(|pipe| graph.resistance(pipe))
                    .sum::<f64>();
                let head = f64::from(shutoff_head_m);
                let pump_curve = head / f64::from(max_flow_l_s).powi(2);
                let loss = line * glycol_viscosity(temperature_c) / glycol_viscosity(20.0)
                    + f64::from(resistance);
                let rate_l_s = if enabled(&pump.id) {
                    (head / (pump_curve + loss)).sqrt()
                } else {
                    0.0
                };
                Some(GlycolRing {
                    buffer,
                    pump,
                    exchanger,
                    cooler,
                    supply: Flow {
                        temperature_c,
                        rate_l_s,
                        ..Flow::default()
                    },
                })
            })
            .collect()
    }

    pub fn finish_ring(
        &mut self,
        ring: &GlycolRing<'_>,
        exchanger: PortFlows,
        cooling: bool,
        dt: f64,
    ) -> (f64, f64) {
        let PartKind::Glycol {
            device: GlycolDevice::Buffer { volume_l, .. } | GlycolDevice::SolutionBuffer { volume_l, .. },
            ..
        } = ring.buffer.kind
        else {
            unreachable!()
        };
        let PartKind::Glycol {
            device:
                GlycolDevice::Cooler {
                    ambient_temperature_c,
                    conductance_w_k,
                    max_power_w,
                },
            ..
        } = ring.cooler.kind
        else {
            unreachable!()
        };
        let capacity_rate = ring.supply.rate_l_s * GLYCOL_HEAT_CAPACITY;
        if capacity_rate == 0.0 {
            return (ring.supply.temperature_c, 0.0);
        }
        let hot = ring.supply.temperature_c + exchanger.power_w / capacity_rate;
        let delta = (hot - f64::from(ambient_temperature_c)).max(0.0);
        let removed = if cooling {
            (capacity_rate * delta * -(-f64::from(conductance_w_k) / capacity_rate).exp_m1())
                .min(f64::from(max_power_w))
        } else {
            0.0
        };
        let returned = hot - removed / capacity_rate;
        *self.glycol_temperature.get_mut(&ring.buffer.id).unwrap() +=
            (exchanger.power_w - removed) * dt / (f64::from(volume_l) * GLYCOL_HEAT_CAPACITY);
        (returned, removed)
    }

    pub fn pressure(&self, id: &str, volume_m3: f64) -> f64 {
        self.air_mass[id] * AIR_RT / volume_m3
    }

    pub fn advance_air<'a>(
        &mut self,
        project: &'a Project,
        dt: f64,
        command: impl Fn(&str, &str) -> bool,
        position: impl Fn(&str, f32) -> f64,
    ) -> BTreeMap<&'a str, [f64; 2]> {
        let mut flows = BTreeMap::new();
        if self.air_mass.is_empty() || dt <= 0.0 {
            return flows;
        }
        let graph = Connections::new(project);
        for part in &project.parts {
            let PartKind::Air {
                device: AirDevice::Receiver { volume_l, .. },
                ..
            } = part.kind
            else {
                continue;
            };
            let volume = litres(volume_l);
            let receiver = part.id.as_str();
            if let Some(pipe) = graph.incoming.get(receiver) {
                let source = pipe.from.as_str();
                let PartKind::Air {
                    device:
                        AirDevice::Source {
                            max_pressure_kpa_abs,
                            max_flow_g_s,
                        },
                    ..
                } = graph.parts[source].kind
                else {
                    unreachable!()
                };
                if command(source, "enabled") {
                    let target = f64::from(max_pressure_kpa_abs) * 1000.0 * volume / AIR_RT;
                    let mass = self.air_mass.get_mut(receiver).unwrap();
                    let capacity =
                        f64::from(max_flow_g_s) * 0.001 / (1.0 + graph.resistance(pipe)).sqrt();
                    let added = (target - *mass).max(0.0).min(capacity * dt);
                    *mass += added;
                    flows.insert(source, [added * 1000.0 / dt, 0.0]);
                }
            }
        }
        // Process valves independently, so a chamber can vent even after the supply hose is removed.
        for valve in &project.parts {
            let PartKind::Air {
                device:
                    AirDevice::Valve {
                        supply_area_mm2,
                        exhaust_area_mm2,
                    },
                ..
            } = valve.kind
            else {
                continue;
            };
            let Some((cylinder, work_hose)) = graph.next(valve, 0) else {
                continue;
            };
            let PartKind::Air {
                device:
                    AirDevice::Cylinder {
                        stroke,
                        bore_m,
                        dead_volume_l,
                        ..
                    },
                ..
            } = cylinder.kind
            else {
                unreachable!()
            };
            let volume = chamber_volume(bore_m, dead_volume_l, position(&cylinder.id, stroke));
            let chamber = cylinder.id.as_str();
            let pressure = self.pressure(chamber, volume);
            if command(&valve.id, "extend") {
                let Some(hose) = graph.incoming.get(valve.id.as_str()) else {
                    continue;
                };
                let receiver = hose.from.as_str();
                let PartKind::Air {
                    device: AirDevice::Receiver { volume_l, .. },
                    ..
                } = graph.parts[receiver].kind
                else {
                    unreachable!()
                };
                let receiver_volume = litres(volume_l);
                let upstream = self.pressure(receiver, receiver_volume);
                let area = graph.air_area(supply_area_mm2, &[hose, work_hose]);
                let equalize =
                    (upstream - pressure) / (AIR_RT * (1.0 / receiver_volume + 1.0 / volume));
                let moved = limit_exchange(orifice(upstream, pressure, area) * dt, equalize);
                *self.air_mass.get_mut(receiver).unwrap() -= moved;
                *self.air_mass.get_mut(chamber).unwrap() += moved;
                let actual = moved * 1000.0 / dt;
                flows.insert(receiver, [actual, 0.0]);
                flows.insert(valve.id.as_str(), [actual, 0.0]);
                flows.insert(chamber, [actual, 0.0]);
            } else if let Some((exhaust, hose)) = graph.next(valve, 1) {
                let area = graph.air_area(exhaust_area_mm2, &[hose, work_hose]);
                let equalize = (pressure - ATMOSPHERE_PA) * volume / AIR_RT;
                let moved = limit_exchange(orifice(pressure, ATMOSPHERE_PA, area) * dt, equalize);
                *self.air_mass.get_mut(chamber).unwrap() -= moved;
                let actual = moved * 1000.0 / dt;
                flows.insert(valve.id.as_str(), [-actual, actual]);
                flows.insert(exhaust.id.as_str(), [actual, 0.0]);
                flows.insert(chamber, [-actual, 0.0]);
            }
        }
        flows
    }
}

fn glycol_viscosity(temperature_c: f64) -> f64 {
    // ASHRAE Fundamentals, chapter 31, table 13, 30% by mass (mPa·s).
    const TABLE: [(f64, f64); 14] = [
        (-10.0, 11.1),
        (-5.0, 8.6),
        (0.0, 6.8),
        (5.0, 5.4),
        (10.0, 4.4),
        (15.0, 3.6),
        (20.0, 3.0),
        (30.0, 2.1),
        (40.0, 1.6),
        (50.0, 1.3),
        (60.0, 1.0),
        (70.0, 0.8),
        (80.0, 0.7),
        (95.0, 0.6),
    ];
    let t = temperature_c.clamp(TABLE[0].0, TABLE[TABLE.len() - 1].0);
    let pair = TABLE.windows(2).find(|pair| t <= pair[1].0).unwrap();
    let [(t0, a), (t1, b)] = [pair[0], pair[1]];
    a + (b - a) * (t - t0) / (t1 - t0)
}

pub(super) fn litres(volume: f32) -> f64 {
    f64::from(volume) * 0.001
}

pub(super) fn area(bore_m: f32) -> f64 {
    std::f64::consts::PI * (f64::from(bore_m) * 0.5).powi(2)
}

pub(super) fn chamber_volume(bore_m: f32, dead_volume_l: f32, travel: f64) -> f64 {
    litres(dead_volume_l) + area(bore_m) * travel
}

fn limit_exchange(requested: f64, equalize: f64) -> f64 {
    requested.clamp(equalize.min(0.0), equalize.max(0.0))
}

fn orifice(a: f64, b: f64, area: f64) -> f64 {
    if a < b {
        return -orifice(b, a, area);
    }
    if a == 0.0 {
        return 0.0;
    }
    let critical = (2.0 / (AIR_GAMMA + 1.0)).powf(AIR_GAMMA / (AIR_GAMMA - 1.0));
    let ratio = (b / a).max(critical);
    let term = ratio.powf(2.0 / AIR_GAMMA) - ratio.powf((AIR_GAMMA + 1.0) / AIR_GAMMA);
    area * a * (2.0 * AIR_GAMMA / (AIR_RT * (AIR_GAMMA - 1.0)) * term.max(0.0)).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choked_flow_is_independent_of_downstream_pressure() {
        let choked = orifice(650_000.0, 100_000.0, 1e-6);
        assert!(choked > 0.0);
        assert_eq!(choked, orifice(650_000.0, 200_000.0, 1e-6));
        assert_eq!(-choked, orifice(100_000.0, 650_000.0, 1e-6));
        assert!(orifice(650_000.0, 600_000.0, 1e-6) < choked);
    }

    #[test]
    fn air_transfer_conserves_mass_and_exhaust_accounts_for_mass_loss() {
        let project: Project =
            serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/pneumatic-pusher.json"))).unwrap();
        let mut media = Media::new(&project);
        let dt = 0.01;
        let total = |media: &Media| media.air_mass.values().sum::<f64>();
        let before = total(&media);
        for _ in 0..10 {
            media.advance_air(&project, dt, |_, role| role == "enabled", |_, _| 0.0);
        }
        assert!(total(&media) > before);
        let charged = total(&media);
        let flow = media.advance_air(&project, dt, |_, role| role == "extend", |_, _| 0.0);
        assert!(flow["receiver"][0] > 0.0);
        assert!((total(&media) - charged).abs() < 1e-12);
        let flow = media.advance_air(&project, dt, |_, _| false, |_, _| 0.0);
        assert!(flow["exhaust"][0] > 0.0);
        assert!((charged - total(&media) - flow["exhaust"][0] * dt / 1000.0).abs() < 1e-12);
    }
}
