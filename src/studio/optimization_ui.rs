use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    time::Duration,
};

use super::Language;
use crate::des::{
    self,
    optimization::{Candidate, Config, Experiment, Objective},
};
use anyhow::{Result, ensure};
use eframe::egui::{self, Ui};

struct Job {
    cancel: Arc<AtomicBool>,
    done: Arc<AtomicU64>,
    total: Arc<AtomicU64>,
    result: mpsc::Receiver<Result<Experiment>>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
pub(super) struct Panel {
    config: Config,
    job: Option<Job>,
    source: String,
    submitted: Option<(Config,(String,String))>,
    result: Option<Experiment>,
    message: String,
    catalog_source: String,
    outlets: Vec<(String, String, String, String)>,
    selected_outlet: (String, String),
    deadline_scope: Option<des::planning::WorkScope>,
}

fn number<T: egui::emath::Numeric>(
    ui: &mut Ui,
    label: &str,
    value: &mut T,
    limits: std::ops::RangeInclusive<T>,
) {
    ui.horizontal_wrapped(|ui| {
        ui.label(label);
        ui.add(egui::DragValue::new(value).range(limits));
    });
}

fn grid(ui: &mut Ui, id: &str, rows: impl FnOnce(&mut Ui)) {
    egui::Grid::new(id).num_columns(2).spacing([12.0, 8.0]).show(ui, rows);
}

fn select_outlet(
    ui: &mut Ui,
    lang: Language,
    route: &str,
    outlets_catalog: &[(String, String, String, String)],
    selected_outlet: &mut (String, String),
) -> bool {
    let outlets: Vec<_> = outlets_catalog.iter().filter(|v| v.0 == route).collect();
    let selected = outlets
        .iter()
        .find(|o| o.1 == selected_outlet.0 && o.2 == selected_outlet.1)
        .copied()
        .or_else(|| outlets.first().copied());
    if let Some(o) = selected {
        *selected_outlet = (o.1.clone(), o.2.clone());
        ui.label(lang.text("Route output"));
        egui::ComboBox::from_id_salt("optimization-output")
            .selected_text(&o.3)
            .show_ui(ui, |ui| {
                for out in outlets {
                    ui.selectable_value(selected_outlet, (out.1.clone(), out.2.clone()), &out.3);
                }
            });
        ui.end_row();
        true
    } else {
        false
    }
}

fn portfolio_orders(
    ui: &mut Ui,
    lang: Language,
    cfg: &mut Config,
    routes: &[(String, String, u64)],
    outlets_catalog: &[(String, String, String, String)],
    outlet: Option<&(String, String)>,
    epoch: chrono::NaiveDateTime,
) -> Option<des::portfolio::Order> {
    let mut draft = None;
    if let Some(selected_outlet) = outlet {
        draft = Some(des::portfolio::Order {
            route: cfg.route.clone(),
            sink: selected_outlet.0.clone(),
            product: selected_outlet.1.clone(),
            quantity: cfg.target,
            deadline_work: cfg.horizon_work.clone(),
            deadline_ms: cfg.horizon_ms,
        });
    }
    if ui
        .add_enabled(draft.is_some(), egui::Button::new(lang.text("Add order")))
        .clicked()
    {
        cfg.orders.push(draft.as_ref().unwrap().clone());
    }
    let mut remove = None;
    for (i, o) in cfg.orders.iter_mut().enumerate() {
        ui.push_id(i, |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui.small_button("×").clicked() {
                    remove = Some(i);
                }
                let outlet = outlets_catalog
                    .iter()
                    .find(|v| v.0 == o.route && v.1 == o.sink && v.2 == o.product);
                let route = routes
                    .iter()
                    .find(|r| r.0 == o.route)
                    .map_or(&o.route, |r| &r.1);
                ui.label(format!("{route} · {}", outlet.map_or(&o.product, |v| &v.3)));
                ui.add(egui::DragValue::new(&mut o.quantity).range(1..=u32::MAX));
                let scope = des::planning::WorkScope::order(o);
                super::technology_ui::work_field(
                    ui,
                    &mut o.deadline_ms,
                    epoch,
                    1,
                    &mut o.deadline_work,
                    scope,
                );
            })
        });
    }
    if let Some(i) = remove {
        cfg.orders.remove(i);
    }

    number(
        ui,
        lang.text("Search budget (policies)"),
        &mut cfg.search_budget,
        1..=10000,
    );
    draft
}

fn describe(candidate: Candidate, lang: Language) -> String {
    format!(
        "{} · {} · {} {}",
        lang.text(if candidate.mode == des::OutputMode::Fixed {
            "Advance batch"
        } else {
            "Replace losses"
        }),
        lang.text(candidate.dispatch.label()),
        lang.text("Cycle limit"),
        candidate.cycles
    )
}

impl Panel {
    pub fn from_preset(config: Config) -> Self {
        Self {
            config,
            ..Default::default()
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        lang: Language,
        frame: &eframe::Frame,
        input: &str,
        routes: &[(String, String, u64)],
        epoch:chrono::NaiveDateTime,
    ) -> Option<String> {
        let mut apply = None;
        if let Some(job) = &self.job {
            match job.result.try_recv() {
                Ok(result) => {
                    if job.cancel.load(Ordering::Relaxed) {
                        self.message = lang.text("Cancelled").into();
                    } else {
                        match result {
                            Ok(report) => self.result = Some(report),
                            Err(e) => self.message = e.to_string(),
                        }
                    }
                    self.job = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.job = None;
                    self.message = lang.text("Experiment interrupted").into();
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ui.ctx().request_repaint_after(Duration::from_millis(120));
                }
            }
        }
        if self.catalog_source != input {
            self.catalog_source = input.to_owned();
            self.outlets.clear();
            self.deadline_scope = None;
            if let Ok(model)=des::Editor::parse(input) {
                for order in &mut self.config.orders {
                    if let Some(w) = &order.deadline_work {
                        match w
                            .resolve_for(&model.scenario, &des::planning::WorkScope::order(order))
                        {
                            Ok(ms) => order.deadline_ms = ms,
                            Err(e) => {
                                self.message = e.to_string();
                                order.deadline_ms = 0;
                            }
                        }
                    }
                }
            }
            if let Ok(s) = serde_json::from_str::<des::Scenario>(input)
                && let Some(g) = s.technology
                && let Some(sys) = g.system
            {
                for route in &sys.routes {
                    for ((sink, p), _) in des::portfolio::outputs(route) {
                        let name = g
                            .nodes
                            .iter()
                            .find(|n| n.id == sink)
                            .map_or(sink.as_str(), |n| n.name.as_str());
                        let label =
                            format!("{} · {}", name, s.material_types.get(&p).unwrap_or(&p));
                        self.outlets.push((route.id.clone(), sink, p, label));
                    }
                }
            }
        }
        let cfg = &mut self.config;
        if !routes.iter().any(|r| r.0 == cfg.route)
            && let Some(first) = routes.first()
        {
            cfg.route = first.0.clone();
        }
        ui.add_enabled_ui(self.job.is_none(), |ui| {
            ui.strong(lang.text("Goal"));
            let goals = [
                (Objective::Portfolio, "Joint reserve and scheduling"),
                (Objective::MinimumReserve, "Find minimum reserve"),
                (Objective::Material, "Minimum blanks at required reliability"),
                (Objective::Reliability, "Maximum chance of meeting the plan"),
            ];
            ui.horizontal_wrapped(|ui| {
                for (objective, label) in goals {
                    ui.radio_value(&mut cfg.objective, objective, lang.text(label));
                }
            });
            ui.add_space(8.0);
            let joint = cfg.objective == Objective::Portfolio;
            let mut has_outlet = false;
            let automatic = joint || cfg.objective == Objective::MinimumReserve;
            super::admission_ui::planning_fields(ui, |ui, i| {
                if i == 0 {
                    ui.strong(lang.text("Plan"));
                    ui.add_space(6.0);
                    grid(ui, "optimization-plan", |ui| {
                        ui.label(lang.text("Planned route"));
                        egui::ComboBox::from_id_salt("optimization-route")
                            .selected_text(
                                routes
                                    .iter()
                                    .find(|r| r.0 == cfg.route)
                                    .map_or("", |r| &r.1),
                            )
                            .show_ui(ui, |ui| {
                                for (id, name, _) in routes {
                                    ui.selectable_value(&mut cfg.route, id.clone(), name);
                                }
                            });
                        ui.end_row();
                        has_outlet = joint && select_outlet(
                            ui, lang, &cfg.route, &self.outlets, &mut self.selected_outlet,
                        );
                        let scope = if has_outlet {
                            des::planning::WorkScope::Output {
                                route: cfg.route.clone(),
                                sink: self.selected_outlet.0.clone(),
                                product: self.selected_outlet.1.clone(),
                            }
                        } else {
                            des::planning::WorkScope::route(&cfg.route)
                        };
                        if self.deadline_scope.as_ref() != Some(&scope) {
                            self.deadline_scope = Some(scope.clone());
                            if let Some(w) = &cfg.horizon_work {
                                match des::Editor::parse(input)
                                    .and_then(|m| w.resolve_for(&m.scenario, &scope))
                                {
                                    Ok(ms) => cfg.horizon_ms = ms,
                                    Err(e) => {
                                        self.message = e.to_string();
                                        cfg.horizon_ms = 0;
                                    }
                                }
                            }
                        }
                        ui.label(lang.text("Good output target"));
                        ui.add(egui::DragValue::new(&mut cfg.target).range(1..=u32::MAX));
                        ui.end_row();
                        ui.label(lang.text("Deadline"));
                        super::technology_ui::work_field(
                            ui, &mut cfg.horizon_ms, epoch, 1, &mut cfg.horizon_work, scope,
                        );
                        ui.end_row();
                    });
                } else {
                    ui.strong(lang.text("Search"));
                    ui.add_space(6.0);
                    grid(ui, "optimization-search", |ui| {
                        if !automatic {
                            ui.label(lang.text("Cycle limit"))
                                .on_hover_text(lang.text("One cycle requests a full set of blanks for the route."));
                            ui.add(egui::DragValue::new(&mut cfg.max_cycles).range(1..=10_000));
                            ui.end_row();
                        }
                        ui.label(lang.text("Required probability, %"));
                        ui.add(egui::DragValue::new(&mut cfg.reliability_pct).range(0.0..=100.0));
                        ui.end_row();
                        ui.label(lang.text("Trials per candidate"));
                        ui.add(egui::DragValue::new(&mut cfg.training).range(1..=des::MAX_TRIALS));
                        ui.end_row();
                        ui.label(lang.text("Independent verification trials"));
                        ui.add(egui::DragValue::new(&mut cfg.validation).range(1..=des::MAX_TRIALS));
                        ui.end_row();
                    });
                    if !automatic { ui.checkbox(&mut cfg.exhaustive, lang.text("Test every batch size")); }
                }
            });
            let draft = if joint {
                portfolio_orders(
                    ui, lang, cfg, routes, &self.outlets,
                    has_outlet.then_some(&self.selected_outlet), epoch,
                )
            } else {
                None
            };
            let units = routes.iter().find(|r| r.0 == cfg.route).map_or(0, |r| r.2);
            let min = (units > 0).then(|| u64::from(cfg.target).div_ceil(units) as u32);
            let valid = min.is_some_and(|n| automatic || n <= cfg.max_cycles);
            if joint {ui.small(lang.text("Use one order directly, or add rows for a portfolio."));} else if automatic && valid {
                ui.small(lang.text("Increase the batch one cycle at a time until reliability is independently confirmed."));
            } else if let Some(minimum) = min.filter(|_| valid) {
                ui.small(format!(
                    "{} {}",
                    lang.text("Up to this many trials:"),
                    cfg.max_runs(minimum)
                ));
                if !cfg.exhaustive {
                    ui.small(lang.text("Quick search refines the most promising batch sizes."));
                }
            } else {
                ui.small(lang.text("Check route output and cycle limit."));
            }
            if ui
                .add_enabled(
                    valid,
                    egui::Button::new(lang.text(if joint {"Find schedule"} else if automatic {"Find reserve"} else {"Compare production plans"})),
                )
                .clicked()
            {
                let cancel = Arc::new(AtomicBool::new(false));
                let done = Arc::new(AtomicU64::new(0));
                let total = Arc::new(AtomicU64::new(0));
                let (tx, rx) = mpsc::channel();
                let (stop, count, limit) = (cancel.clone(), done.clone(), total.clone());
                let model = input.to_owned();
                let mut settings = cfg.clone();
                if joint && settings.orders.is_empty() {settings.orders.extend(draft);}
                let ctx = ui.ctx().clone();
                std::thread::spawn(move || {
                    let result = serde_json::from_str(&model)
                        .map_err(anyhow::Error::from)
                        .and_then(|model| {
                            des::optimization::run(&model, settings, |n, t| {
                                ensure!(!stop.load(Ordering::Relaxed), "Cancelled");
                                count.store(n, Ordering::Relaxed);
                                limit.store(t, Ordering::Relaxed);
                                Ok(())
                            })
                        });
                    let _ = tx.send(result);
                    ctx.request_repaint();
                });
                self.source = input.to_owned();
                self.submitted=Some((cfg.clone(),self.selected_outlet.clone()));
                self.result = None;
                self.message.clear();
                self.job = Some(Job {
                    cancel,
                    done,
                    total,
                    result: rx,
                });
                ui.ctx().request_repaint();
            }
        });
        if let Some(job) = &self.job {
            ui.horizontal_wrapped(|ui| {
                ui.spinner();
                let done = job.done.load(Ordering::Relaxed);
                let total = job.total.load(Ordering::Relaxed);
                if total > 0 {
                    ui.label(format!("{done} / {total}"));
                } else {
                    ui.label(format!("{} {done}", lang.text("Completed trials")));
                }
                if ui.button(lang.text("Cancel")).clicked() {
                    job.cancel.store(true, Ordering::Relaxed);
                }
            });
        }
        if let Some(r) = &self.result {
            let s = &r.validation;
            let n = f64::from(s.trials);
            let route_name = r
                .replay
                .technology
                .as_ref()
                .and_then(|g| g.system.as_ref())
                .and_then(|s| s.routes.iter().find(|route| route.id == r.config.route))
                .map_or(&r.config.route, |route| &route.name);
            if let (Some(a), Some(plan)) = (&r.portfolio, &r.replay.portfolio) {
                let graph = r.replay.technology.as_ref().unwrap();
                let sys = graph.system.as_ref().unwrap();
                let node = |id: &str| {
                    graph
                        .nodes
                        .iter()
                        .find(|n| n.id == id)
                        .map(|n| n.name.clone())
                        .unwrap_or_else(|| id.to_owned())
                };
                let route = |id: &str| {
                    sys.routes
                        .iter()
                        .find(|r| r.id == id)
                        .map(|r| r.name.clone())
                        .unwrap_or_else(|| id.to_owned())
                };
                ui.heading(format!(
                    "{} +{} · {}",
                    lang.text("Extra kits"),
                    a.upper_kits,
                    lang.text("Portfolio")
                ));
                if let Some(p) = a.exact_pct {
                    ui.label(format!(
                        "{} · {} {:.4}%",
                        lang.text("Proven minimum"),
                        lang.text("Exact probability"),
                        p
                    ));
                } else {
                    ui.label(format!(
                        "{} {} · {} {} · {} {}",
                        lang.text("Reserve lower bound"),
                        a.lower_kits,
                        lang.text("Gap"),
                        a.upper_kits - a.lower_kits,
                        lang.text("Compared variants"),
                        a.candidates
                    ));
                }
                ui.label(format!(
                    "{} {}/{} ({:.2}%) · {} {:.2}% · {} {:.1}%",
                    lang.text(if a.exact_pct.is_some() {
                        "DES verification series"
                    } else {
                        "All orders on time"
                    }),
                    s.hits,
                    s.trials,
                    100. * f64::from(s.hits) / n,
                    lang.text("Lower 95% bound"),
                    s.lower_pct,
                    lang.text("Threshold"),
                    r.config.reliability_pct
                ));
                if a.exact_pct.is_some() {
                    for (id, quantity) in &plan.policy.quotas {
                        ui.label(format!(
                            "{} · {} {}",
                            node(id),
                            quantity,
                            lang.text("Blanks")
                        ));
                    }
                } else {
                    ui.label(format!(
                        "{} · {}",
                        lang.text(plan.policy.dispatch.label()),
                        lang.text(if plan.policy.urgency {
                            "Prioritize deadlines"
                        } else {
                            "Release order"
                        })
                    ));
                    for (op, weights) in &plan.policy.shares {
                        let sum = weights.values().map(|&v| u64::from(v)).sum::<u64>() as f64;
                        let name = sys.operation(op).map_or(op.as_str(), |o| &o.recipe.name);
                        for (id, weight) in weights {
                            ui.small(format!(
                                "{} · {} · {} {:.1}%",
                                name,
                                node(id),
                                lang.text("Target load share"),
                                100. * f64::from(*weight) / sum
                            ));
                        }
                    }
                }
                for (id, k) in &plan.kits {
                    ui.label(format!(
                        "{} · {} {} · {} +{}",
                        route(id),
                        k,
                        lang.text("Kits"),
                        lang.text("Extra kits"),
                        k - a.nominal[id]
                    ));
                }
                for (o, v) in plan.orders.iter().zip(&a.orders) {
                    ui.label(format!(
                        "{} · {} · {} · {} / {} · {} {:.2} ({}–{})",
                        route(&o.route),
                        node(&o.sink),
                        o.product,
                        o.quantity,
                        super::admission_ui::stamp(epoch,o.deadline_ms),
                        lang.text("Accepted on time"),
                        v.mean,
                        v.min,
                        v.max
                    ));
                }
                ui.collapsing(lang.text("Material and machine use"), |ui| {
                    for (p, (total, extra)) in &a.materials {
                        ui.label(format!(
                            "{} · {} {} · {} +{}",
                            r.replay.material_types.get(p).unwrap_or(p),
                            lang.text("Blanks to prepare"),
                            total,
                            lang.text("Extra blanks"),
                            extra
                        ));
                    }
                    for (id, v) in &a.machines {
                        ui.label(format!(
                            "{} · {} {:.2} ({}–{})",
                            node(id),
                            lang.text("Mean starts"),
                            v.mean,
                            v.min,
                            v.max
                        ));
                    }
                });
            } else {
                if let Some(plan) = &r.reserve_plan {
                    ui.heading(format!(
                        "{} {} · {} +{}",
                        lang.text("Blanks to prepare"),
                        plan.required_blanks,
                        lang.text("Extra blanks"),
                        plan.reserve_blanks
                    ));
                    ui.small(lang.text("Smallest batch confirmed among the tested variants. The lower bound accounts for repeated checks."));
                }
                ui.strong(format!("{} · {}", route_name, describe(r.winner, lang)));
                ui.label(format!(
                    "{} {} · {} {} {}",
                    lang.text("Good output target"),
                    r.config.target,
                    lang.text("Deadline"),
                    r.config.horizon_ms,
                    lang.text("ms")
                ));
                if r.config.objective == Objective::Material
                    && r.tested[0].stats.lower_pct < r.config.reliability_pct
                {
                    ui.small(lang.text("No training variant reached the required bound. The most reliable variant was checked."));
                }
                ui.label(format!(
                    "{} {}/{} ({:.1}%) · {} {:.2}% · {} {:.1}%",
                    lang.text("Independent verification"),
                    s.hits,
                    s.trials,
                    100. * f64::from(s.hits) / n,
                    lang.text("Lower 95% bound"),
                    s.lower_pct,
                    lang.text("Threshold"),
                    r.config.reliability_pct
                ));
                ui.label(lang.text(if r.confirmed {
                    "Required reliability confirmed"
                } else {
                    "Required reliability unconfirmed"
                }));
                ui.label(format!(
                    "{} {:.2} · {} {:.2} · {} {:.2} · {} {:.2}",
                    lang.text("Mean blanks"),
                    s.mean_blanks,
                    lang.text("Good"),
                    s.mean_good,
                    lang.text("Scrap"),
                    s.mean_scrap,
                    lang.text("Cycles"),
                    s.mean_cycles
                ));
                if let Some(t) = s.p90_target_ms {
                    ui.label(format!(
                        "{} {} {}",
                        lang.text("P90 time to target in successful trials"),
                        t,
                        lang.text("ms")
                    ));
                }
                ui.collapsing(lang.text("Material and machine use"),|ui| {
                if let Some(plan)= &r.reserve_plan {
                    for (id,m) in &plan.by_product {
                        let name = r.replay.material_types.get(id).unwrap_or(id);
                        ui.label(format!("{} · {} {} · {} +{}",name,lang.text("Blanks to prepare"),m.required,lang.text("Extra blanks"),m.reserve));
                    }
                }
                for (product,b) in &s.blanks_by_product { ui.label(format!("{product} · {:.2} {}",*b as f64/n,lang.text("Mean blanks"))); }
                if let Some(graph) = &r.replay.technology {
                    for (id,stock) in &s.final_stock_by_source {
                        let name = graph.nodes.iter().find(|n| n.id == *id).map_or(id,|n|&n.name);
                        ui.label(format!("{} · {} {:.2}",name,lang.text("Mean final source stock"),*stock as f64/n));
                    }
                    ui.small(lang.text("Machine totals include all routes. Utilization is measured over the whole deadline."));
                    for node in &graph.nodes {
                        let Some(m) = s.machines.get(&node.id) else {continue};
                        let busy = 100.*m.processing_ms as f64/n/r.config.horizon_ms as f64;
                        ui.label(format!("{} · {} {:.1}% · {} {:.2} · {} {:.2} · {} {:.2}",
                            node.name,lang.text("Utilization"),busy,lang.text("Completed operations"),m.completions as f64/n,
                            lang.text("Scrap"),m.scrap as f64/n,lang.text("Failures"),m.failures as f64/n));
                        ui.small(format!("{} {:.1}% · {} {:.0} {} · {} {:.0} {}",
                            lang.text("Time without processing"),100.-busy,lang.text("Repair"),m.repair_ms as f64/n,lang.text("ms"),
                            lang.text("Planned maintenance"),m.maintenance_ms as f64/n,lang.text("ms")));
                        for (op, count) in &m.operations {
                            let name = graph.system.as_ref().and_then(|s|s.operation(op)).map_or(op,|o|&o.recipe.name);
                            ui.small(format!("{name} · {} {:.2}",lang.text("Mean starts"),*count as f64/n));
                        }
                    }
                }
            });
                ui.collapsing(
                    format!("{} ({})", lang.text("Compared variants"), r.tested.len()),
                    |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("candidate-results")
                            .max_height(240.)
                            .show_rows(
                                ui,
                                ui.text_style_height(&egui::TextStyle::Body),
                                r.tested.len(),
                                |ui, rows| {
                                    for i in rows {
                                        let e = &r.tested[i];
                                        ui.label(format!(
                                            "{} · {}/{} · {} {:.1}% · {} {:.2}",
                                            describe(e.candidate, lang),
                                            e.stats.hits,
                                            e.stats.trials,
                                            lang.text("Lower bound"),
                                            e.stats.lower_pct,
                                            lang.text("Mean blanks"),
                                            e.stats.mean_blanks
                                        ));
                                    }
                                },
                            );
                    },
                );
            }
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        input == self.source && self.submitted.as_ref().is_some_and(|(c,o)|c==cfg && o==&self.selected_outlet),
                        egui::Button::new(lang.text("Apply to DES calculation")),
                    )
                    .on_disabled_hover_text(lang.text("Model changed since comparison"))
                    .clicked()
                {
                    match serde_json::to_string_pretty(&r.replay) {
                        Ok(json) => {
                            apply = Some(json);
                            self.message = lang.text("Verification settings applied").into();
                        }
                        Err(e) => self.message = e.to_string(),
                    }
                }
                if ui.button(lang.text("Save comparison")).clicked()
                    && let Some(file) =
                        super::file_dialog(frame, lang.text("Save comparison"), None)
                            .set_file_name("optimization.json")
                            .save_file()
                {
                    match serde_json::to_vec_pretty(r)
                        .map_err(anyhow::Error::from)
                        .and_then(|data| Ok(std::fs::write(&file, data)?))
                    {
                        Ok(()) => self.message = file.display().to_string(),
                        Err(e) => self.message = e.to_string(),
                    }
                }
            });
        }
        if !self.message.is_empty() {
            ui.label(&self.message);
        }
        apply
    }
}
