use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver, TryRecvError},
};

use anyhow::Result;

use eframe::egui::{self, Ui};

use crate::des::technology::{
    network::Target,
    route_migration::{
        RouteMigrationPreview, apply_route_migration_file, preview_route_migration_file,
    },
};

use super::Language;

enum Outcome {
    Preview(PathBuf, Result<RouteMigrationPreview>),
    Save(PathBuf, Result<()>),
}

#[derive(Default)]
pub(super) struct Panel {
    running: Option<Receiver<Outcome>>,
    pending: Option<(PathBuf, RouteMigrationPreview)>,
    saved: Option<PathBuf>,
    error: Option<String>,
}

impl Panel {
    fn start(&mut self, ui: &Ui, run: impl FnOnce() -> Outcome + Send + 'static) {
        let (send, receive) = mpsc::channel();
        let context = ui.ctx().clone();
        self.running = Some(receive);
        std::thread::spawn(move || {
            let _ = send.send(run());
            context.request_repaint();
        });
    }

    fn poll(&mut self, lang: Language) {
        let Some(running) = &self.running else {
            return;
        };
        match running.try_recv() {
            Ok(Outcome::Preview(path, Ok(preview))) => self.pending = Some((path, preview)),
            Ok(Outcome::Save(path, Ok(()))) => self.saved = Some(path),
            Ok(Outcome::Preview(_, Err(error)) | Outcome::Save(_, Err(error))) => {
                self.error = Some(format!("{error:#}"))
            }
            Err(TryRecvError::Disconnected) => {
                self.error = Some(lang.text("The migration task stopped unexpectedly.").into())
            }
            Err(TryRecvError::Empty) => return,
        }
        self.running = None;
    }

    pub(super) fn show(&mut self, ui: &mut Ui, lang: Language, frame: &eframe::Frame) {
        self.poll(lang);
        ui.label(
            lang.text("Migration reads a saved project and does not change the current draft."),
        );
        if ui
            .add_enabled(
                self.running.is_none(),
                egui::Button::new(lang.text("Preview migration from file…")),
            )
            .clicked()
            && let Some(path) = rfd::FileDialog::new()
                .set_parent(frame)
                .add_filter("Factory Sim", &["factory"])
                .pick_file()
        {
            self.saved = None;
            self.error = None;
            self.start(ui, move || {
                let preview = preview_route_migration_file(&path);
                Outcome::Preview(path, preview)
            });
        }
        if self.running.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(lang.text("Processing route migration…"));
            });
        }
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        if let Some(path) = &self.saved {
            ui.label(lang.text("Migrated project saved. Open the new file to edit its routes."));
            ui.label(path.display().to_string());
        }
        let Some((source, preview)) = &self.pending else {
            return;
        };
        let mut close = false;
        let mut destination = None;
        let modal =
            egui::Modal::new(egui::Id::unique("preview-route-migration")).show(ui.ctx(), |ui| {
                ui.set_max_width((ui.ctx().content_rect().width() - 32.0).clamp(100.0, 680.0));
                ui.heading(lang.text("Route migration preview"));
                ui.label(source.display().to_string());
                egui::ScrollArea::vertical()
                    .max_height((ui.ctx().content_rect().height() * 0.55).min(420.0))
                    .show(ui, |ui| preview_details(ui, lang, preview));
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(
                            preview.can_apply(),
                            egui::Button::new(lang.text("Save migrated copy…")),
                        )
                        .clicked()
                    {
                        destination = rfd::FileDialog::new()
                            .set_parent(frame)
                            .add_filter("Factory Sim", &["factory"])
                            .set_file_name("migrated-routes.factory")
                            .save_file();
                    }
                    close = ui.button(lang.text("Cancel")).clicked();
                });
            });
        if let Some(destination) = destination {
            let source = source.clone();
            let digest = preview.source_sha256.clone();
            self.start(ui, move || {
                let result = apply_route_migration_file(&source, &destination, &digest);
                Outcome::Save(destination, result)
            });
            close = true;
        }
        if close || modal.should_close() {
            self.pending = None;
        }
    }
}

fn preview_details(ui: &mut Ui, lang: Language, preview: &RouteMigrationPreview) {
    if let Some(id) = &preview.retained_route {
        ui.label(format!("{}: {id}", lang.text("Route to keep")));
    }
    if !preview.removed_routes.is_empty() {
        ui.label(format!(
            "{}: {}",
            lang.text("Routes proposed for removal"),
            preview.removed_routes.join(", ")
        ));
    }
    for blocker in &preview.blockers {
        let reason = blocker.route_id.as_ref().map_or_else(
            || blocker.reason.clone(),
            |id| format!("{id}: {}", blocker.reason),
        );
        ui.colored_label(ui.visuals().error_fg_color, reason);
    }
    for (index, legacy) in preview.routes.iter().enumerate() {
        let route = &legacy.route;
        egui::CollapsingHeader::new(format!("{} · {}", route.name, route.id))
            .id_salt(index)
            .show(ui, |ui| {
                ui.strong(lang.text("Customer orders"));
                for order in &legacy.orders {
                    let marker = if !order.in_route {
                        lang.text("Outside this route")
                    } else if order.implicit {
                        lang.text("Implicit order")
                    } else {
                        ""
                    };
                    ui.label(format!(
                        "{} ({}) · {}: {} · {}: {} {marker}",
                        order.consumer_name,
                        order.consumer_id,
                        lang.text("Quantity"),
                        order.order.count,
                        lang.text("Interval, ms"),
                        order.order.interval_ms
                    ));
                }
                ui.strong(lang.text("Route steps"));
                for step in &route.steps {
                    let (kind, id) = match &step.target {
                        Target::Source(id) => ("Source", id),
                        Target::Operation(id) => ("Operation", id),
                        Target::Sink(id) => ("Consumer", id),
                    };
                    ui.label(format!("{} · {}: {id}", step.id, lang.text(kind)));
                }
                ui.strong(lang.text("Route transfers"));
                for link in &route.links {
                    ui.label(format!(
                        "{} · {}:{} → {}:{} · {} ×{}",
                        link.id,
                        link.from.step,
                        u32::from(link.from.pair) + 1,
                        link.to.step,
                        u32::from(link.to.pair) + 1,
                        link.product,
                        link.quantity
                    ));
                }
                ui.strong(lang.text("Output per cycle"));
                for output in &legacy.outputs {
                    ui.label(format!(
                        "{} · {} ×{}",
                        output.consumer_id, output.product, output.units_per_cycle
                    ));
                }
                if !legacy.references.is_empty() {
                    ui.strong(lang.text("References to this route"));
                    for reference in &legacy.references {
                        ui.label(&reference.pointer);
                        if let Some(record) = &reference.record {
                            ui.monospace(record.to_string());
                        }
                    }
                }
            });
    }
}

#[derive(Default)]
pub(super) struct MaterialMapping {
    selected: std::collections::BTreeMap<String, String>,
    error: Option<String>,
}

impl MaterialMapping {
    pub(super) fn show(&mut self, ui: &mut Ui, lang: Language, scenario: &mut String) {
        use crate::des::{
            self,
            technology::{
                Change,
                network::{Edit, RouteViewEdit},
            },
        };

        let Ok(mut editor) = des::Editor::parse(scenario) else {
            return;
        };
        let Some(graph) = &editor.scenario.technology else {
            return;
        };
        let Some(system) = &graph.system else { return };
        let mappings = system.legacy_material_candidates(graph);
        ui.heading(lang.text("Match legacy route materials"));
        ui.label(lang.text("Choose a local material for each ambiguous legacy step. No changes are made until you apply the mapping."));
        let mut complete = true;
        egui::ScrollArea::vertical().id_salt("legacy-material-mappings").max_height(440.0).show(ui, |ui| {
            for mapping in &mappings {
                let Some(node) = graph.nodes.iter().find(|node| node.id == mapping.node) else {
                    complete = false;
                    continue;
                };
                let label = |id: &str| {
                    let Some(material) = node.materials.iter().find(|entry| entry.id == id) else {
                        return id.to_owned();
                    };
                    let product = material.product.as_deref().unwrap_or("—");
                    if material.name.trim().is_empty() {
                        format!("{product} ({id})")
                    } else {
                        format!("{} ({id}) · {product}", material.name)
                    }
                };
                ui.push_id(&mapping.step, |ui| {
                    ui.separator();
                    ui.strong(format!("{} · {} ({})", mapping.step, node.name, node.id));
                    if !mapping.products.is_empty() {
                        ui.label(format!("{}: {}", lang.text("Products on legacy transfers"), mapping.products.join(", ")));
                    }
                    match mapping.candidates.as_slice() {
                        [] => {
                            complete = false;
                            let message = if mapping.products.len() > 1 {
                                "This legacy step has several products and cannot map to a single local material."
                            } else {
                                "Add a compatible material to this node in the technology system, then return to Routes."
                            };
                            ui.colored_label(ui.visuals().error_fg_color, lang.text(message));
                        }
                        [only] => { ui.label(label(only)); }
                        candidates => {
                            let selected = self.selected.entry(mapping.step.clone()).or_default();
                            let current = if candidates.contains(selected) { label(selected) } else { lang.text("Choose local material").to_owned() };
                            egui::ComboBox::from_id_salt("mapping")
                                .selected_text(current)
                                .show_ui(ui, |ui| {
                                    for candidate in candidates {
                                        ui.selectable_value(selected, candidate.clone(), label(candidate));
                                    }
                                });
                            complete &= candidates.contains(selected);
                        }
                    }
                });
            }
        });
        if ui
            .add_enabled(
                complete,
                egui::Button::new(lang.text("Apply material mapping")),
            )
            .clicked()
        {
            let materials = self.selected.clone();
            match editor
                .apply(des::Edit::Technology {
                    edit: Change::Network {
                        edit: Edit::RouteView {
                            edit: RouteViewEdit::ResolveLegacy { materials },
                        },
                    },
                })
                .and_then(|_| editor.json())
            {
                Ok(updated) => {
                    *scenario = updated;
                    self.error = None;
                    ui.ctx().request_repaint();
                }
                Err(error) => self.error = Some(format!("{error:#}")),
            }
        }
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
    }
}
