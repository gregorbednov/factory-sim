use crate::des::planning::{Draws, Field::{Period, Quantity, Delay, Chance}};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BinaryHeap, VecDeque},
};

use anyhow::{Result, ensure};
use rand::SeedableRng;
use rand_chacha::ChaCha8Rng;

use super::{Supply, Technology, roll_scrap};
use crate::des::engine::{Event, SourceSupply, Summary};

struct Source {
    config: Supply,
    stock: u64,
    rng: ChaCha8Rng,
    waiting: VecDeque<Request>,
}

struct Request {
    batch: usize,
    link: usize,
    remaining: u64,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum EventKind {
    Due,
    Arrival(u32),
}

#[derive(Default)]
pub(super) struct Supplies {
    draws: Draws,
    sources: BTreeMap<String, Source>,
    calendar: BinaryHeap<Reverse<(u64, String, EventKind)>>,
}

pub(super) struct Allocation {
    pub batch: usize,
    pub link: usize,
    pub quantity: u64,
    pub complete: bool,
}

impl Supplies {
    pub fn new(graph: &Technology, seed: u64) -> Self {
        let mut result = Self {
            draws: Draws::new(
                &graph.random_inputs,
                seed,
                &[Period, Quantity, Delay, Chance],
            ),
            ..Self::default()
        };
        for node in &graph.nodes {
            let Some(config) = node.supply else { continue };
            let key = node.id.bytes().fold(seed ^ 0xb251683a278d5291, |v, b| {
                (v ^ u64::from(b)).wrapping_mul(0x100000001b3)
            });
            result.sources.insert(
                node.id.clone(),
                Source {
                    config,
                    stock: 0,
                    rng: ChaCha8Rng::seed_from_u64(key),
                    waiting: VecDeque::new(),
                },
            );
            result
                .calendar
                .push(Reverse((0, node.id.clone(), EventKind::Due)));
        }
        result
    }

    pub fn next_time(&self) -> Option<u64> {
        self.calendar.peek().map(|e| e.0.0)
    }
    pub fn waiting(&self) -> bool {
        self.sources.values().any(|s| !s.waiting.is_empty())
    }

    pub fn cancel(&mut self, source: &str, batch: usize, link: usize) {
        if let Some(s) = self.sources.get_mut(source) {
            s.waiting.retain(|r| r.batch != batch || r.link != link);
        }
    }

    pub fn request(&mut self, id: &str, batch: usize, link: usize, quantity: u64) -> bool {
        if let Some(source) = self.sources.get_mut(id) {
            source.waiting.push_back(Request {
                batch,
                link,
                remaining: quantity,
            });
            true
        } else {
            false
        }
    }

    pub fn advance(
        &mut self,
        now: u64,
        summary: &mut Summary,
        events: &mut Vec<Event>,
    ) -> Result<()> {
        while self.next_time() == Some(now) {
            let Reverse((_, id, kind)) = self.calendar.pop().unwrap();
            let source = self.sources.get_mut(&id).unwrap();
            let cfg = source.config;
            let stats = summary.supplies.entry(id.clone()).or_default();
            let quantity = match kind {
                EventKind::Due => self.draws.time(Quantity, &id, "", cfg.quantity.into()) as u32,
                EventKind::Arrival(quantity) => quantity,
            };
            let delayed = kind == EventKind::Due
                && roll_scrap(
                    &mut source.rng,
                    self.draws
                        .probability(Chance, &id, "", cfg.delay_probability),
                );
            if kind == EventKind::Due {
                self.calendar.push(Reverse((
                    now.saturating_add(self.draws.time(Period, &id, "", cfg.period_ms)),
                    id.clone(),
                    EventKind::Due,
                )));
            }
            if delayed {
                // Positive geometric delay in milliseconds, with the specified conditional mean.
                let delay = self.draws.sample(Delay, &id, "", "").map_or_else(
                    || crate::des::planning::geometric(&mut source.rng, cfg.mean_delay_ms),
                    |v| v as u64,
                );
                self.calendar.push(Reverse((
                    now.saturating_add(delay),
                    id.clone(),
                    EventKind::Arrival(quantity),
                )));
                stats.delayed += 1;
            } else {
                stats.deliveries += 1;
                stats.received += u64::from(quantity);
                source.stock += u64::from(quantity);
            }
            ensure!(
                events.len() < 200_000,
                "technological route run exceeds the event limit"
            );
            events.push(Event {
                id: events.len() + 1,
                at_ms: now,
                kind: if delayed {
                    "supply_delayed"
                } else {
                    "supply_arrived"
                },
                order: None,
                product: String::new(),
                stage: None,
                node: Some(id),
                operation: None,
                quantity: Some(u64::from(quantity)),
            });
        }
        Ok(())
    }

    pub fn allocate(&mut self) -> Vec<Allocation> {
        let mut allocations = Vec::new();
        for source in self.sources.values_mut() {
            while let Some(r) = source.waiting.front_mut() {
                if source.stock == 0 {
                    break;
                }
                let quantity = r.remaining.min(source.stock);
                source.stock -= quantity;
                r.remaining -= quantity;
                allocations.push(Allocation {
                    batch: r.batch,
                    link: r.link,
                    quantity,
                    complete: r.remaining == 0,
                });
                if r.remaining == 0 {
                    source.waiting.pop_front();
                }
            }
        }
        allocations
    }

    pub fn summarize(self, stats: &mut BTreeMap<String, SourceSupply>) {
        for (id, source) in self.sources {
            stats.entry(id).or_default().stock = source.stock;
        }
    }
}
