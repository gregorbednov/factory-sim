use super::*;
use crate::project::{
    Tag, ValueType,
    diagram::{
        AutomationFunction, AutomationLoop, BindingIssue, Measurement, MeasurementPoint, SpdsView,
        binding_issues,
    },
};

#[derive(Default)]
pub(super) struct Controls {
    pub open: bool,
    check: bool,
    editing: Option<Draft>,
    design: super::design_ui::Controls,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Function {
    #[default]
    Level,
    Temperature,
    Alarm,
}

impl Function {
    fn label(self) -> &'static str {
        match self {
            Self::Level => "Level control",
            Self::Temperature => "Water temperature control",
            Self::Alarm => "High level alarm",
        }
    }

    fn quantity(self) -> Quantity {
        match self {
            Self::Temperature => Quantity::Temperature,
            _ => Quantity::Level,
        }
    }
}

struct Draft {
    original: Option<u32>,
    number: u32,
    function: Function,
    measurement: String,
    point: MeasurementPoint,
    target: String,
    limit: f32,
    threshold: f32,
}

impl Draft {
    fn new(number: u32) -> Self {
        Self {
            original: None,
            number,
            function: Function::Level,
            measurement: String::new(),
            point: MeasurementPoint::Vessel,
            target: String::new(),
            limit: 100.0,
            threshold: 80.0,
        }
    }

    fn from_loop(circuit: &AutomationLoop) -> Self {
        let (function, threshold) = match circuit.function {
            AutomationFunction::TemperatureControl { .. } => (Function::Temperature, 80.0),
            AutomationFunction::LevelControl { .. } => (Function::Level, 80.0),
            AutomationFunction::HighLevelAlarm { threshold_pct, .. } => {
                (Function::Alarm, threshold_pct)
            }
        };
        Self {
            original: Some(circuit.stable_id()),
            number: circuit.number,
            function,
            measurement: circuit.measurement.tag.clone(),
            point: circuit.measurement.point,
            target: circuit.target_tag().to_owned(),
            limit: circuit.measurement.working_max,
            threshold,
        }
    }

    fn circuit(&self) -> AutomationLoop {
        let target = self.target.clone();
        let function = match self.function {
            Function::Level => AutomationFunction::LevelControl {
                command_tag: target,
            },
            Function::Temperature => AutomationFunction::TemperatureControl {
                command_tag: target,
            },
            Function::Alarm => AutomationFunction::HighLevelAlarm {
                alarm_tag: target,
                threshold_pct: self.threshold,
            },
        };
        AutomationLoop {
            id: self.original,
            number: self.number,
            measurement: Measurement {
                tag: self.measurement.clone(),
                point: self.point,
                working_max: self.limit,
            },
            function,
        }
    }
}

impl Controls {
    pub(super) fn focus_designation(&mut self, project: &Project, item: LayoutItem) {
        self.open = true;
        self.design.focus(project, item);
    }

    pub(super) fn show_structural_designation(&mut self, ui: &mut Ui, project: &Project, language: Language, edit: &mut Edit) {
        if self.design.has_draft() {
            self.design.show(ui, project, language, edit);
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        project: &Project,
        language: Language,
        edit: &mut Edit,
    ) -> Option<SpdsView> {
        let mut view = None;
        ui.horizontal_wrapped(|ui| {
            ui.toggle_value(&mut self.open, language.text("Automation loops"));
            ui.toggle_value(&mut self.check, language.text("Check PLC bindings"));
            if self.open {
                for choice in [SpdsView::Simplified, SpdsView::Expanded] {
                    if ui.button(super::spds::label(choice, language)).clicked() {
                        view = Some(choice);
                    }
                }
            }
        });
        if !self.open && !self.check && project.automation_loops.is_empty() {
            return view;
        }
        let tags = project.tags();
        let errors = diagnostics(project, &tags);
        if !errors.is_empty() && !self.check {
            ui.colored_label(
                WARN,
                format!("{}: {}", language.text("Broken PLC bindings"), errors.len()),
            );
        }
        if self.check {
            if project.automation_loops.is_empty() {
                ui.label(language.text("No automation loops"));
            } else if errors.is_empty() {
                ui.label(language.text("PLC bindings are valid"));
            } else {
                egui::ScrollArea::vertical()
                    .id_salt("loop-diagnostics")
                    .max_height(90.0)
                    .show(ui, |ui| {
                        for (circuit, issue) in errors {
                            ui.horizontal_wrapped(|ui| {
                                let number = circuit.number;
                                if ui
                                    .small_button(format!("{} {number}", language.text("Loop")))
                                    .clicked()
                                {
                                    self.editing = Some(Draft::from_loop(circuit));
                                    self.open = true;
                                }
                                let message = match issue {
                                    BindingIssue::MissingTag { tag } => {
                                        format!("{} · {tag}", language.text("Binding lost"))
                                    }
                                    BindingIssue::InvalidBinding { detail } => {
                                        format!(
                                            "{} · {detail}",
                                            language.text("Invalid PLC binding")
                                        )
                                    }
                                };
                                ui.colored_label(WARN, message);
                            });
                        }
                    });
            }
        }
        if !self.open {
            return view;
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button(language.text("New loop")).clicked() {
                let number = (1..=u32::MAX)
                    .find(|n| {
                        project.automation_loops.iter().all(|c| c.number != *n)
                            && project
                                .automation_design
                                .circuits
                                .values()
                                .all(|c| c.number != *n)
                    })
                    .unwrap_or(1);
                self.editing = Some(Draft::new(number));
            }
            for circuit in &project.automation_loops {
                if ui
                    .selectable_label(
                        self.editing.as_ref().and_then(|draft| draft.original)
                            == Some(circuit.stable_id()),
                        format!("{} {}", language.text("Loop"), circuit.number),
                    )
                    .clicked()
                {
                    self.editing = Some(Draft::from_loop(circuit));
                }
            }
        });
        if let Some(draft) = self.editing.as_mut() {
            edit_form(ui, language, draft, project, &tags, edit);
            if edit.automation_loops.is_some() || ui.small_button(language.text("Cancel")).clicked()
            {
                self.editing = None;
            }
        }
        self.design.show(ui, project, language, edit);
        view
    }
}

fn diagnostics<'a>(
    project: &'a Project,
    tags: &BTreeMap<String, Tag>,
) -> Vec<(&'a AutomationLoop, BindingIssue)> {
    project
        .automation_loops
        .iter()
        .flat_map(|circuit| {
            binding_issues(project, tags, circuit)
                .into_iter()
                .map(move |issue| (circuit, issue))
        })
        .collect()
}

fn edit_form(
    ui: &mut Ui,
    language: Language,
    draft: &mut Draft,
    project: &Project,
    tags: &BTreeMap<String, Tag>,
    edit: &mut Edit,
) {
    ui.horizontal_wrapped(|ui| {
        ui.label(language.text("Position number"));
        ui.add(egui::DragValue::new(&mut draft.number).range(1..=u32::MAX));
        let previous = draft.function;
        egui::ComboBox::from_id_salt("loop-function")
            .selected_text(language.text(draft.function.label()))
            .show_ui(ui, |ui| {
                for function in [Function::Level, Function::Temperature, Function::Alarm] {
                    ui.selectable_value(
                        &mut draft.function,
                        function,
                        language.text(function.label()),
                    );
                }
            });
        if previous != draft.function {
            draft.measurement.clear();
            draft.target.clear();
            draft.point = MeasurementPoint::Vessel;
            draft.limit = if draft.function == Function::Temperature {
                95.0
            } else {
                100.0
            };
        }
    });
    ui.horizontal_wrapped(|ui| {
        let previous = draft.measurement.clone();
        tag_picker(
            ui,
            language,
            "Measurement tag",
            &mut draft.measurement,
            tags.values().filter(|tag| {
                tag.direction == Direction::Sensor
                    && tag.value_type == ValueType::Float
                    && Quantity::for_tag(&tag.id) == Some(draft.function.quantity())
                    && displays_tag(project, &tag.id)
            }),
        );
        if previous != draft.measurement {
            draft.point = MeasurementPoint::Vessel;
            if draft.function == Function::Alarm {
                draft.target.clear();
            }
        }
        let owner = draft.measurement.split_once('.').map(|(part, _)| part);
        if let Some(part) = project.parts.iter().find(|p| Some(p.id.as_str()) == owner) {
            let name = |point| match point {
                MeasurementPoint::Vessel => language.text("Equipment body").into(),
                MeasurementPoint::Outlet { port } => {
                    format!("{} {}", language.text("Outlet port"), port + 1)
                }
            };
            egui::ComboBox::from_id_salt("measurement-point")
                .selected_text(name(draft.point))
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut draft.point,
                        MeasurementPoint::Vessel,
                        name(MeasurementPoint::Vessel),
                    );
                    for port in 0..part.kind.water_port_count(true) {
                        let point = MeasurementPoint::Outlet { port };
                        ui.selectable_value(&mut draft.point, point, name(point));
                    }
                });
        }
    });
    ui.horizontal_wrapped(|ui| {
        let label = if draft.function == Function::Alarm {
            "Alarm tag"
        } else {
            "Command tag"
        };
        tag_picker(
            ui,
            language,
            label,
            &mut draft.target,
            tags.values().filter(|tag| {
                if draft.function == Function::Alarm {
                    tag.direction == Direction::Sensor
                        && tag.value_type == ValueType::Bool
                        && tag
                            .id
                            .split_once('.')
                            .zip(draft.measurement.split_once('.'))
                            .is_some_and(|((a, _), (b, _))| a == b)
                } else {
                    tag.direction == Direction::Actuator
                        && tag.value_type == ValueType::Float
                        && displays_tag(project, &tag.id)
                }
            }),
        );
        ui.label(language.text("Working maximum"));
        ui.add(egui::DragValue::new(&mut draft.limit).speed(0.5));
        if draft.function == Function::Alarm {
            ui.label(language.text("High threshold (%)"));
            ui.add(egui::DragValue::new(&mut draft.threshold).speed(0.5));
        }
    });
    let mut circuit = draft.circuit();
    let unique = project
        .automation_loops
        .iter()
        .all(|c| c.number != circuit.number || Some(c.stable_id()) == draft.original)
        && project
            .automation_design
            .circuits
            .values()
            .all(|c| c.number != circuit.number);
    let error = circuit.validate(project, tags, false).err();
    ui.horizontal_wrapped(|ui| {
        if ui
            .add_enabled(
                unique && error.is_none(),
                egui::Button::new(language.text("Save loop")),
            )
            .clicked()
        {
            let mut loops = project.automation_loops.clone();
            loops.retain(|c| Some(c.stable_id()) != draft.original);
            if circuit.id.is_none() && loops.iter().any(|c| c.stable_id() == circuit.number) {
                circuit.id = (1..=u32::MAX).find(|id| loops.iter().all(|c| c.stable_id() != *id));
            }
            loops.push(circuit);
            loops.sort_by_key(|c| c.number);
            edit.automation_loops = Some(loops);
        }
        if let Some(id) = draft.original
            && ui.button(language.text("Delete loop")).clicked()
        {
            edit.automation_loops = Some(
                project
                    .automation_loops
                    .iter()
                    .filter(|c| c.stable_id() != id)
                    .cloned()
                    .collect(),
            );
        }
        if !unique {
            ui.colored_label(WARN, language.text("Loop position already exists"));
        } else if draft.measurement.is_empty() || draft.target.is_empty() {
            ui.label(language.text("Choose measurement and target"));
        } else if error.is_some() {
            ui.colored_label(WARN, language.text("Invalid PLC binding"));
        }
    });
}

fn tag_picker<'a>(
    ui: &mut Ui,
    language: Language,
    label: &str,
    selected: &mut String,
    choices: impl Iterator<Item = &'a Tag>,
) {
    ui.label(language.text(label));
    egui::ComboBox::from_id_salt(label)
        .selected_text(if selected.is_empty() {
            language.text("Choose tag")
        } else {
            selected.as_str()
        })
        .show_ui(ui, |ui| {
            for tag in choices {
                ui.selectable_value(selected, tag.id.clone(), &tag.id);
            }
        });
}
