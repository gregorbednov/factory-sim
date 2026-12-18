use crate::des::{self, measurement_review as measurements};
use eframe::egui::{self, Ui};

#[derive(Default)]
pub(super) struct Measurements {
    source: Option<des::ObservationFile>,
    snapshot: String,
    review: Option<measurements::Review>,
    rows: Vec<(Option<usize>, bool)>,
    new_variant: bool,
    name: String,
    pub message: String,
}

impl Measurements {
    pub fn load(&mut self, json: &str) -> anyhow::Result<()> {
        self.set_source(des::ObservationFile::parse(json)?);
        Ok(())
    }
    pub fn set_source(&mut self, source: des::ObservationFile) {
        self.source = Some(source);
        self.snapshot.clear();
        self.message.clear();
    }
    pub fn open_file(&mut self, path: &std::path::Path) {
        let result = crate::factory::read(path, crate::factory::Kind::Observations)
            .and_then(|json| self.load(&json));
        if let Err(error) = result {
            self.message = error.to_string();
        }
    }
    pub fn has_results(&self) -> bool {
        self.source.is_some()
    }
    fn sync(&mut self, draft: &str) {
        if self.snapshot == draft {
            return;
        }
        self.review = self.source.as_ref().and_then(|source| {
            des::Editor::parse(draft)
                .ok()
                .map(|e| measurements::review(&e.scenario, source))
        });
        self.rows = self
            .review
            .as_ref()
            .map(|r| r.machines.iter().map(|m| (m.suggested, m.setup)).collect())
            .unwrap_or_default();
        self.snapshot = draft.into();
    }
    pub fn stand_summary(&mut self, ui: &mut Ui, draft: &str, language: super::Language) {
        self.sync(draft);
        let Some(r) = &self.review else {
            return;
        };
        ui.strong(format!("{} · прогонов {}", r.scene, r.runs));
        if r.failed_runs > 0 {
            ui.label(format!("{} · {}", language.text("Unsuccessful replications"), r.failed_runs));
        }
        for m in &r.machines {
            ui.label(format!(
                "{} · завершено {} (брак {}) · не завершено {}",
                m.name, m.completed, m.scrap, m.unfinished
            ));
            if let Some(mean_ms) = m.mean_ms {
                let norm = m.suggested.map(|i| &r.targets[i]).map_or_else(
                    || "операция выбирается при переносе".into(),
                    |t| {
                        format!(
                            "норматив · {}{}",
                            t.current,
                            t.norm_ms
                                .filter(|n| *n > 0.)
                                .map(|n| format!(
                                    " · отклонение {:+.1}%",
                                    100. * (mean_ms / n - 1.)
                                ))
                                .unwrap_or_default()
                        )
                    },
                );
                ui.label(format!("Среднее {:.2} мс · {norm}", mean_ms));
            }
        }
    }
    pub fn show(&mut self, ui: &mut Ui, draft: &mut String, language: super::Language) -> bool {
        if !self.message.is_empty() {
            ui.label(&self.message);
        }
        self.sync(draft);
        let Some(source) = &self.source else {
            ui.label(
                egui::RichText::new(language.text(
                    "Open a .factory observation file or record operation durations on the testbed.",
                ))
                .color(super::editor_ui::MUTE),
            );
            return false;
        };
        let Some(review) = &self.review else {
            ui.label("Чтобы выбрать операцию, откройте корректную модель планирования.");
            return false;
        };
        ui.label(format!("{} · прогонов {}", review.scene, review.runs));
        if let Some(evidence) = &source.robot_evidence {
            ui.label(format!("{} · {}", language.text("Hardware cycle time"),
                language.text(if evidence.hardware_cycle_time == "unverified" { "Unverified" } else { &evidence.hardware_cycle_time })));
            ui.collapsing(language.text("Robot experiment"), |ui| {
                if let Some(id) = &evidence.equipment_id {
                    ui.label(format!("{} {}", id, evidence.equipment_version.as_deref().unwrap_or("")));
                }
                ui.label(format!("{} · {} · {} µs", evidence.backend, language.text(&evidence.drive_mode), evidence.integration_step_ns as f64 / 1000.));
                ui.label(format!("{} · {} {}", language.text("Controller"), evidence.controller, evidence.controller_version));
                if let Some(passport) = &evidence.model_passport {
                    ui.small(language.text(&passport.category));
                    super::library::model_passport(ui, language, passport);
                } else {
                    ui.label(language.text("Validation unknown"));
                }
            });
        }
        if review.failed_runs > 0 {
            ui.label(format!("{} · {}", language.text("Unsuccessful replications"), review.failed_runs));
        }
        if review.conditions.observed_runs > 0 {
            ui.collapsing("Состояние физической ячейки", |ui| {
                let stats = &review.conditions;
                ui.label(format!("Прогонов с наблюдениями {} · с регистрацией контактов {}", stats.observed_runs, stats.runs_with_contacts_enabled));
                for item in &stats.causes {
                    use des::conditions::Cause;
                    let label = match &item.cause {
                        Cause::InjectedFault { device } => format!("Заданный отказ · {device}"),
                        Cause::CapacityExceeded { signal } => format!("Переполнение · {signal}"),
                        Cause::Contact { first, second } => format!("Контакт · {first} ↔ {second}"),
                    };
                    ui.label(format!("{label} · прогонов {} · эпизодов {} · наблюдалось {:.1} мс · открыто к концу {}",
                        item.runs_affected, item.episodes, item.observed_ms, item.open_at_end));
                }
            });
        }
        if review.targets.is_empty() {
            ui.label("Назначьте операцию станку в технологической системе. Замеры сохраняются в этой вкладке.");
        }
        if review.machines.is_empty() {
            ui.label("Нет замеров обработки. Проверьте подачу деталей и горизонт эксперимента.");
        }
        let mut choices = Vec::new();
        for (m, (index, sample)) in review.machines.iter().zip(&mut self.rows) {
            ui.push_id((&m.physical, m.setup), |ui| {
                ui.separator();
                ui.strong(&m.name);
                ui.label(format!(
                    "Завершено {} (брак {}) · не завершено {}",
                    m.completed, m.scrap, m.unfinished
                ));
                let (Some(mean_ms), Some(min_ms), Some(max_ms)) = (m.mean_ms, m.min_ms, m.max_ms) else {
                    ui.label("Для переноса нужен завершённый замер.");
                    return;
                };
                ui.label(format!(
                    "Среднее {:.2} мс · диапазон {:.2} – {:.2} мс",
                    mean_ms, min_ms, max_ms
                ));
                ui.label(language.text("Machine and operation in the plan"));
                egui::ComboBox::from_id_salt("measurement-operation")
                    .width(ui.available_width().min(640.))
                    .truncate()
                    .selected_text(index.map_or(language.text("Skip machine"), |i| {
                        review.targets[i].label.as_str()
                    }))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(index, None, language.text("Skip machine"));
                        for (i, t) in review.targets.iter().enumerate() {
                            if t.operation.is_empty() == m.setup {
                                ui.selectable_value(index, Some(i), &t.label);
                            }
                        }
                    });
                if let Some(i) = index {
                    let t = &review.targets[*i];
                    ui.horizontal_wrapped(|ui| {
                        ui.selectable_value(sample, false, "Среднее");
                        ui.selectable_value(sample, true, "Эмпирическое распределение");
                    });
                    let delta = t
                        .norm_ms
                        .filter(|v| *v > 0.)
                        .map(|n| {
                            format!(
                                " · отклонение среднего {:+.1}%",
                                100. * (mean_ms / n - 1.)
                            )
                        })
                        .unwrap_or_default();
                    ui.label(format!("Норматив в плане · {}{delta}", t.current));
                    if t.formula {
                        ui.label("Замеры подставятся в действующую формулу длительности.");
                    }
                    choices.push(measurements::Choice {
                        physical: m.physical.clone(),
                        node: t.node.clone(),
                        operation: t.operation.clone(),
                        mode: if *sample {
                            des::SampleMode::Sample
                        } else {
                            des::SampleMode::Mean
                        },
                    });
                }
            });
        }
        if choices.is_empty() {
            return false;
        }
        let Ok(editor) = des::Editor::parse(draft) else {
            return false;
        };
        let model = editor.scenario;
        let can_copy = model
            .technology
            .as_ref()
            .is_some_and(|g| g.system.is_some());
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.label("Куда перенести");
            ui.selectable_value(
                &mut self.new_variant,
                false,
                format!("Обновить норматив · {}", des::admission::line_name(&model)),
            );
            if can_copy {
                ui.selectable_value(&mut self.new_variant, true, "Новый вариант линии");
            }
        });
        if self.new_variant && can_copy {
            ui.label("Название варианта");
            ui.text_edit_singleline(&mut self.name);
        }
        let mut destinations = std::collections::BTreeSet::new();
        let unique = choices
            .iter()
            .all(|c| destinations.insert((&c.node, &c.operation)));
        if !unique {
            ui.label("Одна операция выбрана для нескольких станков. Уточните привязку.");
        }
        let new_line = (can_copy && self.new_variant).then_some(self.name.trim());
        if ui
            .add_enabled(
                unique && new_line.is_none_or(|n| !n.is_empty()),
                egui::Button::new(format!(
                    "{} ({})",
                    if new_line.is_some() {
                        "Создать вариант с замерами"
                    } else {
                        "Принять нормативы"
                    },
                    choices.len()
                )),
            )
            .clicked()
        {
            match measurements::apply(&model, source, &choices, new_line)
                .and_then(|s| Ok(serde_json::to_string_pretty(&s)?))
            {
                Ok(json) => {
                    *draft = json;
                    self.message = format!("Перенесено нормативов · {}", choices.len());
                    return true;
                }
                Err(e) => self.message = e.to_string(),
            }
        }
        false
    }
}
