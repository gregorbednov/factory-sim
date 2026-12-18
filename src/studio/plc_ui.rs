use eframe::egui::{self, Ui};
use factory_controller::ExtendedValue;
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};

use crate::{
    project::{
        Area, ControllerTag, Direction, Disconnect, Driver, ModbusBinding, OpcBinding, OpcSecurity,
        Project, Protocol, Tag, Value, ValueType,
    },
    runtime::{Handle, Session},
    sim::{HZ, Simulation, Snapshot},
    softplc::{Config, OnError, Task},
};

use super::{editor_ui::WARN, i18n::Language};

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum Section {
    #[default]
    Connection,
    Tags,
    Status,
    Embedded,
    ProjectSignals,
}

impl Section {
    pub const ALL: [Self; 5] = [
        Self::Connection,
        Self::Tags,
        Self::Status,
        Self::Embedded,
        Self::ProjectSignals,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Connection => "Connection",
            Self::Tags => "Tag mappings",
            Self::Status => "Connection status",
            Self::Embedded => "Embedded controllers",
            Self::ProjectSignals => "Project signals",
        }
    }
}

struct Profile {
    driver: Driver,
    endpoint: String,
}

pub(super) struct Editor {
    backends: Vec<(&'static str, &'static str)>,
    profiles: Vec<Profile>,
    pub controllers: Vec<crate::softplc::Config>,
    controller_tags: BTreeMap<String, ControllerTag>,
    new_tag_name: String,
    selected: usize,
    pub section: Section,
    pub error: Option<String>,
    validated: Option<Vec<Config>>,
    watched: Option<String>,
    watch_requested: Option<Instant>,
}

impl Editor {
    pub fn new(project: &Project) -> Self {
        Self {
            backends: crate::softplc::Registry::builtin()
                .expect("unique builtin backend IDs")
                .backends()
                .map(|b| (b.id(), b.starter_program()))
                .collect(),
            controllers: project.controllers.clone(),
            controller_tags: project.controller_tags.clone(),
            new_tag_name: String::new(),
            profiles: project
                .drivers
                .iter()
                .cloned()
                .map(|driver| {
                    let endpoint = match &driver.protocol {
                        Protocol::ModbusClient { address, .. }
                        | Protocol::ModbusServer { address, .. } => address.to_string(),
                        Protocol::OpcUaClient { endpoint, .. } => endpoint.clone(),
                    };
                    Profile { driver, endpoint }
                })
                .collect(),
            selected: 0,
            section: Section::default(),
            error: None,
            validated: None,
            watched: None,
            watch_requested: None,
        }
    }

    pub fn equipment_added(&mut self, project: &Project, id: &str) {
        let owner = format!("equipment/{id}/");
        self.controllers.extend(
            project
                .controllers
                .iter()
                .filter(|c| c.id.starts_with(&owner))
                .cloned(),
        );
    }

    pub fn equipment_removed(&mut self, id: &str) -> Vec<String> {
        crate::softplc::remove_equipment_controllers(&mut self.controllers, id);
        let prefix = format!("{id}.");
        self.remove_bindings(|tag| tag.starts_with(&prefix))
    }

    pub fn remove_bindings(&mut self, removed: impl Fn(&str) -> bool) -> Vec<String> {
        for profile in &mut self.profiles {
            profile.driver.remove_bindings(&removed);
        }
        crate::softplc::remove_bindings(&mut self.controllers, removed)
    }

    pub fn prepare(&self, applied: &Project) -> anyhow::Result<Simulation> {
        let mut project = applied.clone();
        project.drivers = self.drivers()?;
        project.controllers.clone_from(&self.controllers);
        let removed: BTreeSet<_> = applied
            .controller_tags
            .keys()
            .filter(|name| !self.controller_tags.contains_key(*name))
            .map(|name| format!("plc.{name}"))
            .collect();
        if !removed.is_empty() {
            project.remove_tag_configuration(|tag| removed.contains(tag));
        }
        project.controller_tags.clone_from(&self.controller_tags);
        for signal in project.controller_tags.values_mut() {
            signal.unit = signal
                .unit
                .take()
                .and_then(|unit| (!unit.trim().is_empty()).then(|| unit.trim().to_owned()));
        }
        let mut candidate = Simulation::new(project)?;
        candidate.prepare_controllers()?;
        Ok(candidate)
    }

    fn add_project_signal(&mut self) {
        let name = self.new_tag_name.trim();
        if ControllerTag::valid_name(name) && !self.controller_tags.contains_key(name) {
            self.controller_tags.insert(
                name.to_owned(),
                ControllerTag {
                    direction: Direction::Sensor,
                    default: Value::Bool(false),
                    unit: None,
                },
            );
            self.new_tag_name.clear();
        }
    }

    fn remove_project_signal(&mut self, name: &str) {
        if self.controller_tags.remove(name).is_some() {
            let tag = format!("plc.{name}");
            self.remove_bindings(|target| target == tag);
        }
    }

    fn project_signals(&mut self, ui: &mut Ui, language: Language) {
        let tr = |key| language.text(key);
        ui.horizontal_wrapped(|ui| {
            ui.monospace("plc.");
            ui.add(
                egui::TextEdit::singleline(&mut self.new_tag_name)
                    .hint_text(tr("Signal name"))
                    .desired_width(130.0),
            );
            let name = self.new_tag_name.trim();
            if ui
                .add_enabled(
                    ControllerTag::valid_name(name) && !self.controller_tags.contains_key(name),
                    egui::Button::new(tr("Add project signal")),
                )
                .clicked()
            {
                self.add_project_signal();
            }
        });
        let mut remove = None;
        for (name, signal) in &mut self.controller_tags {
            ui.push_id(name, |ui| {
                ui.group(|ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.monospace(format!("plc.{name}"));
                        let direction_label = |direction| match direction {
                            Direction::Sensor => tr("PLC input"),
                            Direction::Actuator => tr("PLC output"),
                        };
                        egui::ComboBox::from_id_salt("direction")
                            .selected_text(direction_label(signal.direction))
                            .show_ui(ui, |ui| {
                                for direction in [Direction::Sensor, Direction::Actuator] {
                                    ui.selectable_value(
                                        &mut signal.direction,
                                        direction,
                                        direction_label(direction),
                                    );
                                }
                            });
                        value_kind_picker(ui, &mut signal.default);
                        if ui
                            .button(tr("Remove"))
                            .on_hover_text(tr("Remove the signal and its bindings"))
                            .clicked()
                        {
                            remove = Some(name.clone());
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label(tr("Initial value"));
                        value_input(ui, &mut signal.default);
                        let mut unit = signal.unit.as_deref().unwrap_or_default().to_owned();
                        let response = ui.add(
                            egui::TextEdit::singleline(&mut unit)
                                .hint_text(tr("Unit (optional)"))
                                .desired_width(110.0),
                        );
                        if response.changed() {
                            signal.unit = (!unit.is_empty()).then_some(unit);
                        }
                        if response.lost_focus() {
                            signal.unit = signal.unit.take().and_then(|unit| {
                                (!unit.trim().is_empty()).then(|| unit.trim().to_owned())
                            });
                        }
                    });
                });
            });
        }
        if let Some(name) = remove {
            self.remove_project_signal(&name);
        }
        for port in self
            .controllers
            .iter_mut()
            .flat_map(|controller| &mut controller.bindings)
        {
            if let Some(signal) = port
                .tag
                .strip_prefix("plc.")
                .and_then(|name| self.controller_tags.get(name))
            {
                port.direction = signal.direction;
                port.value_type = signal.default.kind();
            }
        }
    }

    fn embedded(
        &mut self,
        ui: &mut Ui,
        project: &Project,
        snapshot: &Snapshot,
        runtime: &Handle,
        language: Language,
    ) {
        let tr = |key| language.text(key);
        let check = ui
            .horizontal_wrapped(|ui| {
                if ui.button(tr("Add embedded controller")).clicked() {
                    let id = (1..)
                        .map(|n| format!("embedded-{n}"))
                        .find(|id| self.controllers.iter().all(|c| &c.id != id))
                        .unwrap();
                    let &(backend, starter) = self
                        .backends
                        .iter()
                        .find(|(id, _)| *id == "nautilus")
                        .or_else(|| self.backends.iter().find(|(id, _)| *id == "mock"))
                        .expect("builtin mock backend");
                    self.controllers.push(crate::softplc::Config {
                        id,
                        backend: backend.into(),
                        period_ticks: 3,
                        program: starter.into(),
                        libraries: vec![],
                        tasks: vec![],
                        on_error: Default::default(),
                        initial: Default::default(),
                        bindings: vec![],
                        active: true,
                    });
                }
                ui.button(tr("Check controller configuration")).clicked()
            })
            .inner;
        if let Some(error) = &snapshot.controller_error {
            ui.colored_label(WARN, language.error(error));
        }
        let tags = project.tags_with_controller_tags(&self.controller_tags);
        let mut remove = None;
        let mut inspect = None;
        for (index, c) in self.controllers.iter_mut().enumerate() {
            let applied = project.controllers.iter().any(|active| active == c);
            let scan = applied
                .then(|| snapshot.controller_scans.get(&c.id))
                .flatten();
            ui.push_id(index, |ui| {
                ui.group(|ui| {
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut c.active, tr("Enabled"));
                        ui.text_edit_singleline(&mut c.id);
                        if ui.button(tr("Remove controller")).clicked() {
                            remove = Some(index)
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label(tr("Backend"));
                        let previous = c.backend.clone();
                        egui::ComboBox::from_id_salt("backend")
                            .selected_text(&c.backend)
                            .show_ui(ui, |ui| {
                                for &(id, _) in &self.backends {
                                    ui.selectable_value(&mut c.backend, id.into(), id);
                                }
                            });
                        if c.backend != previous
                            && let Some((_, old)) =
                                self.backends.iter().find(|(id, _)| *id == previous)
                            && c.program == *old
                            && let Some((_, starter)) =
                                self.backends.iter().find(|(id, _)| *id == c.backend)
                        {
                            c.program = (*starter).into();
                        }
                        ui.label(tr("Period, ticks"));
                        ui.add(egui::DragValue::new(&mut c.period_ticks).range(1..=u32::MAX));
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label(tr("Simulation clock"));
                        ui.monospace(format!(
                            "{:.3} ms",
                            f64::from(c.period_ticks) * 1000.0 / f64::from(HZ)
                        ));
                        ui.label(tr("On controller error"));
                        let label = |policy| match policy {
                            OnError::Stop => tr("Stop simulation"),
                            OnError::HoldAndDisable => tr("Hold outputs and disable"),
                        };
                        egui::ComboBox::from_id_salt("policy")
                            .selected_text(label(c.on_error))
                            .show_ui(ui, |ui| {
                                for policy in [OnError::Stop, OnError::HoldAndDisable] {
                                    ui.selectable_value(&mut c.on_error, policy, label(policy));
                                }
                            });
                    });
                    if !applied {
                        ui.label(tr("Controller draft"));
                    } else if !c.active {
                        ui.label(tr("Controller disabled"));
                    } else if let Some(error) = snapshot.drivers.get(&format!("SoftPLC/{}", c.id)) {
                        ui.colored_label(WARN, language.error(error));
                    } else if let Some(scan) = scan {
                        ui.label(format!("{} {}", tr("Last PLC scan, tick"), scan.tick))
                            .on_hover_text(format!(
                                "{} {:.6} ms",
                                tr("Simulation clock"),
                                scan.time.0 as f64 / 1_000_000.0
                            ));
                    } else {
                        ui.label(tr("Waiting for first PLC scan"));
                    }
                    egui::CollapsingHeader::new(tr("Program"))
                        .default_open(true)
                        .show(ui, |ui| {
                            program_editor(
                                ui,
                                &mut c.program,
                                &mut self.error,
                                language,
                                c.backend == "nautilus",
                            );
                        });
                    if c.backend == "nautilus"
                        || !c.libraries.is_empty()
                        || !c.tasks.is_empty()
                        || !c.initial.is_empty()
                    {
                        nautilus_options(ui, c, &mut self.error, language);
                    }
                    if c.backend == "nautilus"
                        && c.active
                        && project.controllers.iter().any(|applied| applied == c)
                    {
                        let selected = self.watched.as_deref() == Some(&c.id);
                        if ui
                            .selectable_label(selected, tr("Watch PLC variables"))
                            .clicked()
                        {
                            self.watched = (!selected).then(|| c.id.clone());
                            self.watch_requested = None;
                        }
                        if self.watched.as_deref() == Some(&c.id) {
                            let inspection = snapshot
                                .controller_inspection
                                .as_ref()
                                .filter(|inspection| inspection.id == c.id);
                            if inspection
                                .is_none_or(|inspection| inspection.sampled_at < snapshot.tick)
                            {
                                inspect = Some(c.id.clone());
                            }
                            show_watch(ui, language, inspection.map(AsRef::as_ref), scan.is_some());
                        }
                    }
                    ui.strong(tr("PLC signal bindings"));
                    let mut discard = None;
                    for (n, b) in c.bindings.iter_mut().enumerate() {
                        ui.horizontal(|ui| {
                            ui.add(egui::TextEdit::singleline(&mut b.signal).desired_width(90.));
                            egui::ComboBox::from_id_salt(("binding", n))
                                .selected_text(&b.tag)
                                .show_ui(ui, |ui| {
                                    for t in tags.values() {
                                        if ui.selectable_label(b.tag == t.id, &t.id).clicked() {
                                            b.tag = t.id.clone();
                                            b.direction = t.direction;
                                            b.value_type = t.value_type;
                                        }
                                    }
                                });
                            ui.monospace(iec_type(b.value_type));
                            ui.label(match b.direction {
                                Direction::Sensor => tr("PLC input"),
                                Direction::Actuator => tr("PLC output"),
                            });
                            if let Some(value) = scan.and_then(|scan| scan.values.get(&n)) {
                                ui.monospace(value_text(*value));
                            }
                            if ui.button("×").on_hover_text(tr("Remove binding")).clicked() {
                                discard = Some(n);
                            }
                        });
                    }
                    if let Some(i) = discard {
                        c.bindings.remove(i);
                    }
                    if ui.button(tr("Add binding")).clicked()
                        && let Some(t) = tags.values().next()
                    {
                        c.bindings.push(crate::softplc::Binding {
                            signal: format!("Signal{}", c.bindings.len() + 1),
                            tag: t.id.clone(),
                            direction: t.direction,
                            value_type: t.value_type,
                        });
                    }
                })
            });
        }
        if let Some(i) = remove {
            self.controllers.remove(i);
        }
        if let Some(id) = inspect
            && self
                .watch_requested
                .is_none_or(|when| when.elapsed() >= Duration::from_millis(150))
            && runtime.request_controller_inspection(id)
        {
            self.watch_requested = Some(Instant::now());
        }
        if check {
            self.error = self
                .prepare(project)
                .err()
                .map(|error| format!("{error:#}"));
            self.validated = self.error.is_none().then(|| self.controllers.clone());
        }
        if self.validated.as_ref() == Some(&self.controllers) {
            ui.label(tr("Controller configuration passed"));
        }
    }

    pub fn drivers(&self) -> anyhow::Result<Vec<Driver>> {
        self.profiles
            .iter()
            .map(|profile| {
                let mut driver = profile.driver.clone();
                match &mut driver.protocol {
                    Protocol::ModbusClient { address, .. }
                    | Protocol::ModbusServer { address, .. } => {
                        *address = profile.endpoint.trim().parse().map_err(|_| {
                            anyhow::anyhow!(
                                "{}: use IP address and port (e.g. 127.0.0.1:502)",
                                driver.id
                            )
                        })?;
                    }
                    Protocol::OpcUaClient { endpoint, .. } => {
                        *endpoint = profile.endpoint.trim().into()
                    }
                }
                Ok(driver)
            })
            .collect()
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        project: &Project,
        snapshot: &Snapshot,
        session: &mut Session,
        scene_dirty: bool,
        language: Language,
    ) {
        if self.section == Section::Embedded {
            if let Some(error) = &self.error {
                ui.colored_label(WARN, language.error(error));
            }
            self.embedded(ui, project, snapshot, &session.runtime.handle, language);
            return;
        }
        self.validated = None;
        if self.section == Section::ProjectSignals {
            if let Some(error) = &self.error {
                ui.colored_label(WARN, language.error(error));
            }
            self.project_signals(ui, language);
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.heading(language.text("PLC connections"));
            let io_enabled = session.external_io_enabled();
            let clicked = ui
                .add_enabled(
                    io_enabled
                        || (!snapshot.running && !scene_dirty && session.can_enable_external_io()),
                    egui::Button::new(language.text(if io_enabled {
                        "Disconnect external PLCs"
                    } else {
                        "Connect external PLCs"
                    })),
                )
                .on_disabled_hover_text(language.text(if project.replay.is_some() {
                    "External PLCs are unavailable during replay."
                } else {
                    "Pause and apply enabled external profiles before connecting."
                }))
                .on_hover_text(
                    language.text("Only applied profiles are used. Permission is not saved."),
                )
                .clicked();
            if clicked {
                let result = if io_enabled {
                    session.disable_external_io()
                } else {
                    session.enable_external_io()
                };
                self.error = result.err().map(|error| format!("{error:#}"));
                self.section = Section::Status;
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (index, profile) in self.profiles.iter().enumerate() {
                ui.selectable_value(&mut self.selected, index, &profile.driver.id);
            }
            if ui.button(language.text("Add connection")).clicked() {
                let id = (1..)
                    .map(|number| format!("plc-{number}"))
                    .find(|id| self.profiles.iter().all(|profile| &profile.driver.id != id))
                    .unwrap();
                self.selected = self.profiles.len();
                self.profiles.push(Profile {
                    driver: Driver {
                        id,
                        enabled: false,
                        poll_ms: 33,
                        on_disconnect: Disconnect::Hold,
                        protocol: protocol(0),
                    },
                    endpoint: "127.0.0.1:502".into(),
                });
                self.section = Section::Connection;
            }
        });
        ui.separator();
        if let Some(err) = &self.error {
            ui.colored_label(WARN, language.error(err));
        }
        if self.section == Section::Status {
            for (id, status) in &snapshot.drivers {
                ui.horizontal(|ui| {
                    ui.strong(id);
                    ui.label(language.text(status));
                });
            }
            if snapshot.drivers.is_empty() {
                ui.label(language.text("No PLC profiles are applied"));
            }
            return;
        }
        let Some(profile) = self.profiles.get_mut(self.selected) else {
            ui.label(language.text("Add a PLC connection to configure its endpoint and tags."));
            return;
        };
        match self.section {
            Section::Connection => {
                let remove = ui
                    .horizontal(|ui| {
                        ui.checkbox(&mut profile.driver.enabled, language.text("Enabled"));
                        ui.button(language.text("Remove connection")).clicked()
                    })
                    .inner;
                if remove {
                    self.profiles.remove(self.selected);
                    self.selected = self.selected.min(self.profiles.len().saturating_sub(1));
                } else {
                    connection(ui, profile, language);
                }
            }
            Section::Tags => mappings(
                ui,
                &mut profile.driver.protocol,
                project.tags_with_controller_tags(&self.controller_tags),
                language,
            ),
            Section::Status | Section::Embedded | Section::ProjectSignals => unreachable!(),
        }
    }
}

fn show_watch(
    ui: &mut Ui,
    language: Language,
    inspection: Option<&crate::sim::ControllerInspection>,
    scanned: bool,
) {
    let tr = |label| language.text(label);
    let Some(inspection) = inspection else {
        ui.label(tr("Reading PLC variables"));
        return;
    };
    match &inspection.result {
        Ok(Some(watch)) => {
            ui.label(format!(
                "{} {}",
                tr("Variables sampled at PLC tick"),
                watch.tick
            ));
            for task in &watch.tasks {
                ui.push_id(&task.name, |ui| {
                    ui.strong(format!("{} · {} {}", task.name, tr("Tick"), task.tick));
                    if task.variables.is_empty() {
                        ui.label(tr("No local scalar variables"));
                    }
                    egui::Grid::new("variables").striped(true).show(ui, |ui| {
                        for variable in &task.variables {
                            ui.monospace(&variable.name);
                            ui.monospace(&variable.kind);
                            ui.monospace(&variable.value);
                            ui.end_row();
                        }
                    });
                });
            }
        }
        Ok(None) if scanned => {
            ui.label(tr("Local variables unavailable"));
        }
        Ok(None) => {
            ui.label(tr("Waiting for first PLC scan"));
        }
        Err(error) => {
            ui.colored_label(WARN, language.error(error));
        }
    }
}

fn iec_type(value_type: ValueType) -> &'static str {
    match value_type {
        ValueType::Bool => "BOOL",
        ValueType::Int => "DINT",
        ValueType::Float => "REAL",
        ValueType::I16 => "INT",
        ValueType::I64 => "LINT",
        ValueType::U16 => "UINT",
        ValueType::U32 => "UDINT",
        ValueType::U64 => "ULINT",
        ValueType::F64 => "LREAL",
        ValueType::Time => "TIME",
    }
}

fn value_text(value: Value) -> String {
    match value {
        Value::Bool(value) => value.to_string().to_uppercase(),
        Value::Int(value) => value.to_string(),
        Value::Float(value) => value.to_string(),
        Value::Extended(value) => value.to_string(),
    }
}

fn value_kind_picker(ui: &mut Ui, value: &mut Value) {
    let mut kind = value.kind();
    egui::ComboBox::from_id_salt("type")
        .selected_text(iec_type(kind))
        .show_ui(ui, |ui| {
            for ty in ValueType::ALL {
                if ui.selectable_value(&mut kind, ty, iec_type(ty)).changed() {
                    *value = ty.zero();
                }
            }
        });
}

fn value_input(ui: &mut Ui, value: &mut Value) {
    match value {
        Value::Bool(v) => {
            let label = value_text(Value::Bool(*v));
            ui.checkbox(v, label);
        }
        Value::Int(v) => {
            ui.add(egui::DragValue::new(v));
        }
        Value::Float(v) => {
            ui.add(egui::DragValue::new(v).speed(0.1));
        }
        Value::Extended(v) => edit_extended_value(ui, v),
    }
}

fn edit_extended_value(ui: &mut Ui, value: &mut ExtendedValue) {
    let id = ui
        .scope_id()
        .with(("initial-value", value.kind().wire_kind()));
    let mut text = ui
        .data(|data| data.get_temp::<String>(id))
        .unwrap_or_else(|| value.to_string());
    let response = ui.add(
        egui::TextEdit::singleline(&mut text)
            .id(id)
            .desired_width(170.0),
    );
    if response.changed() {
        let text = text.trim();
        let updated = match value {
            ExtendedValue::I16(_) => text.parse().ok().map(ExtendedValue::I16),
            ExtendedValue::I64(_) => text.parse().ok().map(ExtendedValue::I64),
            ExtendedValue::U16(_) => text.parse().ok().map(ExtendedValue::U16),
            ExtendedValue::U32(_) => text.parse().ok().map(ExtendedValue::U32),
            ExtendedValue::U64(_) => text.parse().ok().map(ExtendedValue::U64),
            ExtendedValue::F64(_) => text
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite())
                .map(ExtendedValue::F64),
            ExtendedValue::Time(_) => text.parse().ok().map(ExtendedValue::Time),
        };
        if let Some(updated) = updated {
            *value = updated;
        }
    }
    if response.has_focus() {
        ui.data_mut(|data| data.insert_temp(id, text));
    } else {
        ui.data_mut(|data| data.remove::<String>(id));
    }
    if matches!(value, ExtendedValue::Time(_)) {
        ui.label("ns");
    }
}

fn source_dialog() -> rfd::FileDialog {
    rfd::FileDialog::new().add_filter("IEC 61131-3 Structured Text", &["st", "iecst"])
}

fn program_editor(
    ui: &mut Ui,
    source: &mut String,
    error: &mut Option<String>,
    language: Language,
    structured_text: bool,
) {
    let tr = |key| language.text(key);
    ui.horizontal_wrapped(|ui| {
        if ui.button(tr("Load program")).clicked()
            && let Some(path) = (if structured_text {
                source_dialog()
            } else {
                rfd::FileDialog::new()
            })
            .pick_file()
        {
            match std::fs::read_to_string(path) {
                Ok(text) => {
                    *source = text;
                    *error = None;
                }
                Err(err) => *error = Some(err.to_string()),
            }
        }
        if structured_text
            && ui.button(tr("Export ST and open externally")).clicked()
            && let Some(path) = source_dialog().set_file_name("program.st").save_file()
        {
            *error = std::fs::write(&path, source.as_bytes())
                .and_then(|_| open::that_detached(path))
                .err()
                .map(|err| err.to_string());
        }
    });
    ui.add(
        egui::TextEdit::multiline(source)
            .code_editor()
            .desired_rows(6),
    );
}

fn nautilus_options(ui: &mut Ui, c: &mut Config, error: &mut Option<String>, language: Language) {
    let tr = |key| language.text(key);
    ui.collapsing(tr("ST libraries"), |ui| {
        if ui.button(tr("Import ST library")).clicked()
            && let Some(paths) = source_dialog().pick_files()
        {
            match paths
                .into_iter()
                .map(std::fs::read_to_string)
                .collect::<std::io::Result<Vec<_>>>()
            {
                Ok(sources) => {
                    c.libraries.extend(sources);
                    *error = None;
                }
                Err(err) => *error = Some(err.to_string()),
            }
        }
        let mut remove = None;
        for (index, library) in c.libraries.iter_mut().enumerate() {
            ui.push_id(index, |ui| {
                ui.collapsing(format!("{} {}", tr("ST library"), index + 1), |ui| {
                    if ui.button(tr("Remove ST library")).clicked() {
                        remove = Some(index);
                    }
                    ui.add(
                        egui::TextEdit::multiline(library)
                            .code_editor()
                            .desired_rows(4),
                    );
                });
            });
        }
        if let Some(index) = remove {
            c.libraries.remove(index);
        }
    });
    ui.collapsing(tr("IEC tasks"), |ui| {
        if ui.button(tr("Add IEC task")).clicked() {
            let name = (1..)
                .map(|n| format!("Task{n}"))
                .find(|name| {
                    c.tasks
                        .iter()
                        .all(|task| !task.name.eq_ignore_ascii_case(name))
                })
                .unwrap();
            c.tasks.push(Task {
                program: format!("PROGRAM {name}\nEND_PROGRAM"),
                name,
                period_ticks: c.period_ticks,
            });
        }
        let mut remove = None;
        for (index, task) in c.tasks.iter_mut().enumerate() {
            ui.push_id(index, |ui| {
                egui::CollapsingHeader::new(&task.name)
                    .id_salt("task")
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.text_edit_singleline(&mut task.name);
                            ui.label(tr("Period, ticks"));
                            ui.add(
                                egui::DragValue::new(&mut task.period_ticks).range(1..=u32::MAX),
                            );
                            if ui.button(tr("Remove IEC task")).clicked() {
                                remove = Some(index);
                            }
                        });
                        program_editor(ui, &mut task.program, error, language, true);
                    });
            });
        }
        if let Some(index) = remove {
            c.tasks.remove(index);
        }
    });
    ui.collapsing(tr("Initial PLC variables"), |ui| {
        if ui.button(tr("Add initial value")).clicked() {
            let key = (1..)
                .map(|n| format!("Variable{n}"))
                .find(|key| !c.initial.contains_key(key))
                .unwrap();
            c.initial.insert(key, Value::Bool(false));
        }
        let mut rename = None;
        let mut remove = None;
        for (index, (key, value)) in c.initial.iter_mut().enumerate() {
            ui.push_id(index, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let mut name = key.clone();
                    if ui.text_edit_singleline(&mut name).changed() {
                        rename = Some((key.clone(), name));
                    }
                    value_kind_picker(ui, value);
                    value_input(ui, value);
                    if ui
                        .button("×")
                        .on_hover_text(tr("Remove initial value"))
                        .clicked()
                    {
                        remove = Some(key.clone());
                    }
                });
            });
        }
        if let Some(key) = remove {
            c.initial.remove(&key);
        } else if let Some((old, new)) = rename
            && !c.initial.contains_key(&new)
            && let Some(value) = c.initial.remove(&old)
        {
            c.initial.insert(new, value);
        }
    });
}

fn protocol(index: usize) -> Protocol {
    let address = "127.0.0.1:502".parse().unwrap();
    match index {
        0 => Protocol::ModbusClient {
            address,
            unit_id: 1,
            bindings: vec![],
        },
        1 => Protocol::ModbusServer {
            address,
            unit_id: 1,
            bindings: vec![],
        },
        _ => Protocol::OpcUaClient {
            endpoint: "opc.tcp://127.0.0.1:4840".into(),
            security: OpcSecurity::None,
            bindings: vec![],
        },
    }
}

fn connection(ui: &mut Ui, profile: &mut Profile, language: Language) {
    let protocols = ["Modbus TCP client", "Modbus TCP server", "OPC UA client"];
    let previous = match profile.driver.protocol {
        Protocol::ModbusClient { .. } => 0,
        Protocol::ModbusServer { .. } => 1,
        Protocol::OpcUaClient { .. } => 2,
    };
    let mut selected = previous;
    egui::ComboBox::from_label(language.text("Protocol"))
        .selected_text(language.text(protocols[previous]))
        .show_ui(ui, |ui| {
            for (index, label) in protocols.into_iter().enumerate() {
                if index != 2 || cfg!(feature = "opcua") || previous == 2 {
                    ui.selectable_value(&mut selected, index, language.text(label));
                }
            }
        });
    if previous != selected {
        profile.driver.protocol = match (&mut profile.driver.protocol, selected) {
            (
                Protocol::ModbusClient {
                    address,
                    unit_id,
                    bindings,
                },
                1,
            ) => Protocol::ModbusServer {
                address: *address,
                unit_id: *unit_id,
                bindings: std::mem::take(bindings),
            },
            (
                Protocol::ModbusServer {
                    address,
                    unit_id,
                    bindings,
                },
                0,
            ) => Protocol::ModbusClient {
                address: *address,
                unit_id: *unit_id,
                bindings: std::mem::take(bindings),
            },
            _ => {
                profile.endpoint = if selected == 2 {
                    "opc.tcp://127.0.0.1:4840"
                } else {
                    "127.0.0.1:502"
                }
                .into();
                protocol(selected)
            }
        };
    }
    ui.horizontal(|ui| {
        ui.label(language.text(if selected == 2 {
            "Endpoint URL"
        } else {
            "IP address and port"
        }));
        ui.text_edit_singleline(&mut profile.endpoint);
    });
    match &mut profile.driver.protocol {
        Protocol::ModbusClient { unit_id, .. } | Protocol::ModbusServer { unit_id, .. } => {
            ui.add(egui::DragValue::new(unit_id).prefix(format!("{} ", language.text("Unit ID"))));
        }
        Protocol::OpcUaClient { security, .. } => {
            let mut encrypted = matches!(security, OpcSecurity::SignAndEncrypt { .. });
            if ui
                .checkbox(&mut encrypted, language.text("Sign and encrypt"))
                .changed()
            {
                *security = if encrypted {
                    OpcSecurity::SignAndEncrypt {
                        pki_dir: Default::default(),
                    }
                } else {
                    OpcSecurity::None
                };
            }
            if let OpcSecurity::SignAndEncrypt { pki_dir } = security {
                let mut path = pki_dir.to_string_lossy().into_owned();
                ui.horizontal(|ui| {
                    ui.label(language.text("PKI directory"));
                    if ui.text_edit_singleline(&mut path).changed() {
                        *pki_dir = path.into();
                    }
                });
            }
        }
    }
    ui.add(
        egui::DragValue::new(&mut profile.driver.poll_ms)
            .range(5..=60_000)
            .prefix(format!("{} ", language.text("Polling interval, ms"))),
    );
    let mut reset = matches!(profile.driver.on_disconnect, Disconnect::Reset);
    if ui
        .checkbox(&mut reset, language.text("Reset outputs on disconnect"))
        .changed()
    {
        profile.driver.on_disconnect = if reset {
            Disconnect::Reset
        } else {
            Disconnect::Hold
        };
    }
}

fn mappings(
    ui: &mut Ui,
    protocol: &mut Protocol,
    mut tags: BTreeMap<String, Tag>,
    language: Language,
) {
    tags.retain(|_, tag| !tag.value_type.is_extended());
    let tag_picker = |ui: &mut Ui, selected: &mut String| {
        egui::ComboBox::from_id_salt("tag")
            .selected_text(
                tags.get(selected)
                    .map_or(selected.as_str(), |tag| &tag.name),
            )
            .width(200.0)
            .show_ui(ui, |ui| {
                for tag in tags.values() {
                    let direction = if tag.direction == Direction::Sensor {
                        "Sensor"
                    } else {
                        "Actuator"
                    };
                    ui.selectable_value(
                        selected,
                        tag.id.clone(),
                        format!("{} · {} · {}", tag.name, language.text(direction), tag.id),
                    );
                }
            });
    };
    let mut remove = None;
    match protocol {
        Protocol::ModbusClient { bindings, .. } | Protocol::ModbusServer { bindings, .. } => {
            let areas = [
                (Area::Coil, "Coil"),
                (Area::DiscreteInput, "Discrete input"),
                (Area::HoldingRegister, "Holding register"),
                (Area::InputRegister, "Input register"),
            ];
            for (index, binding) in bindings.iter_mut().enumerate() {
                ui.push_id(index, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        tag_picker(ui, &mut binding.tag);
                        let label = areas
                            .iter()
                            .find(|(area, _)| *area == binding.area)
                            .unwrap()
                            .1;
                        egui::ComboBox::from_id_salt("area")
                            .selected_text(language.text(label))
                            .show_ui(ui, |ui| {
                                for (area, label) in areas {
                                    ui.selectable_value(
                                        &mut binding.area,
                                        area,
                                        language.text(label),
                                    );
                                }
                            });
                        ui.add(
                            egui::DragValue::new(&mut binding.address)
                                .prefix(format!("{} ", language.text("Address"))),
                        );
                        if !binding.area.bit() {
                            ui.add(
                                egui::DragValue::new(&mut binding.scale)
                                    .prefix(format!("{} ", language.text("Scale"))),
                            );
                        }
                        if ui.button(language.text("Remove")).clicked() {
                            remove = Some(index);
                        }
                    });
                });
            }
            if let Some(index) = remove {
                bindings.remove(index);
            }
            if let Some(tag) = tags.first_key_value().map(|(_, tag)| tag)
                && ui.button(language.text("Add mapping")).clicked()
            {
                let area = if tag.value_type == crate::project::ValueType::Bool {
                    Area::Coil
                } else {
                    Area::HoldingRegister
                };
                let address = (0..=u16::MAX).find(|address| {
                    bindings
                        .iter()
                        .all(|row| row.area != area || row.address != *address)
                });
                if let Some(address) = address {
                    bindings.push(ModbusBinding {
                        tag: tag.id.clone(),
                        area,
                        address,
                        scale: 100.0,
                    });
                }
            }
        }
        Protocol::OpcUaClient { bindings, .. } => {
            for (index, binding) in bindings.iter_mut().enumerate() {
                ui.push_id(index, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        tag_picker(ui, &mut binding.tag);
                        ui.label(language.text("Node ID"));
                        ui.text_edit_singleline(&mut binding.node);
                        if ui.button(language.text("Remove")).clicked() {
                            remove = Some(index);
                        }
                    });
                });
            }
            if let Some(index) = remove {
                bindings.remove(index);
            }
            if let Some((id, _)) = tags.first_key_value()
                && ui.button(language.text("Add mapping")).clicked()
            {
                bindings.push(OpcBinding {
                    tag: id.clone(),
                    node: String::new(),
                });
            }
        }
    }
    if tags.is_empty() {
        ui.label(language.text("Place equipment with tags before adding mappings."));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn controller_draft_compiles_before_apply() -> anyhow::Result<()> {
        let mut project = Project::empty("cell");
        project.controllers = serde_json::from_value(json!([{
            "id": "line", "backend": "mock", "program": "{}", "period_ticks": 3, "bindings": []
        }]))?;
        let mut editor = Editor::new(&project);
        editor.controllers[0].program = "invalid JSON".into();
        let error = editor
            .prepare(&project)
            .err()
            .expect("invalid controller was accepted");
        assert!(format!("{error:#}").contains("load controller line"));
        assert!(!project.controllers[0].program.contains("invalid"));
        editor.controllers[0].program = "{ }".into();
        let candidate = editor.prepare(&project)?;
        assert_eq!(candidate.project.controllers, editor.controllers);
        Ok(())
    }

    #[test]
    fn project_signal_drafts_apply_run_and_remove_bound_tags() -> anyhow::Result<()> {
        use crate::runtime::{Action, Session};
        use anyhow::Context;

        let project = Project::empty("typed signals");
        let mut starting = Session::from_simulation(Simulation::new(project.clone())?, false)?;
        let mut editor = Editor::new(&project);
        editor.section = Section::ProjectSignals;
        editor.new_tag_name = "counter".into();

        let context = egui::Context::default();
        let frame = |editor: &mut Editor, session: &mut Session, events| {
            let snapshot = session.runtime.handle.snapshot();
            let mut output = context.run_ui(
                egui::RawInput {
                    events,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(900.0, 650.0),
                    )),
                    ..Default::default()
                },
                |ui| editor.show(ui, &project, &snapshot, session, false, Language::English),
            );
            output.textures_delta.clear();
            output
        };
        frame(&mut editor, &mut starting, vec![]);
        let button = frame(&mut editor, &mut starting, vec![])
            .shapes
            .into_iter()
            .find_map(|shape| match shape.shape {
                egui::Shape::Text(text) if text.galley.text() == "Add project signal" => {
                    Some(text.visual_bounding_rect().center())
                }
                _ => None,
            })
            .context("project signal button was not rendered")?;
        frame(
            &mut editor,
            &mut starting,
            vec![egui::Event::PointerMoved(button)],
        );
        for pressed in [true, false] {
            frame(
                &mut editor,
                &mut starting,
                vec![egui::Event::PointerButton {
                    pos: button,
                    pressed,
                    button: egui::PointerButton::Primary,
                    modifiers: Default::default(),
                }],
            );
        }
        let exact = Value::Extended(ExtendedValue::I64((1_i64 << 53) + 1));
        let counter = editor
            .controller_tags
            .get_mut("counter")
            .context("signal was not added")?;
        counter.default = exact;
        counter.unit = Some("items".into());
        editor.new_tag_name = "echo".into();
        editor.add_project_signal();
        let echo = editor.controller_tags.get_mut("echo").unwrap();
        echo.direction = Direction::Actuator;
        echo.default = ValueType::I64.zero();
        editor.controllers = serde_json::from_value(json!([{
            "id": "copy", "backend": "mock", "program": "{\"Out\":\"In\"}", "period_ticks": 3,
            "bindings": [
                {"signal":"In", "tag":"plc.counter", "direction":"sensor", "value_type":"i64"},
                {"signal":"Out", "tag":"plc.echo", "direction":"actuator", "value_type":"i64"}
            ]
        }]))?;
        assert!(project.tags().get("plc.counter").is_none());

        let simulation = editor.prepare(&project)?;
        let active = simulation.project.clone();
        let session = Session::from_simulation(simulation, false)?;
        session.runtime.handle.execute(Action::Step(3))?;
        let snapshot = session.runtime.handle.snapshot();
        assert_eq!(snapshot.tags["plc.echo"].value, exact);
        assert_eq!(
            snapshot.tags["plc.counter"].tag.unit.as_deref(),
            Some("items")
        );

        let bytes = crate::factory::encode_typed(crate::factory::Kind::Project, &active)?;
        let mut reader = crate::factory::Reader::new(&bytes)?;
        let restored: Project = serde_json::from_value(reader.content()?)?;
        assert_eq!(restored.controller_tags, active.controller_tags);

        let mut applied = restored;
        applied
            .tag_names
            .insert("plc.counter".into(), "Counter".into());
        applied.signal_faults.insert(
            "plc.counter".into(),
            crate::project::signal_fault::SignalFault::Fixed { value: exact },
        );
        editor.remove_project_signal("counter");
        let candidate = editor.prepare(&applied)?;
        assert!(!candidate.project.controllers[0].active);
        assert_eq!(candidate.project.controllers[0].bindings.len(), 1);
        assert!(!candidate.project.tags().contains_key("plc.counter"));
        assert!(!candidate.project.tag_names.contains_key("plc.counter"));
        assert!(!candidate.project.signal_faults.contains_key("plc.counter"));
        assert!(candidate.project.tags().contains_key("plc.echo"));
        assert!(applied.controllers[0].active);
        assert!(applied.tags().contains_key("plc.counter"));
        Ok(())
    }

    #[cfg(feature = "plc-nautilus")]
    #[test]
    #[ignore = "requires the pinned Nautilus library next to the test binary"]
    fn nautilus_draft_compiles_and_runs_with_library_and_tasks() -> anyhow::Result<()> {
        use crate::runtime::{Action, Session};

        let mut project: Project = serde_json::from_slice(include_bytes!(concat!(
            env!("OUT_DIR"),
            "/heated-tank.json"
        )))?;
        project.drivers.clear();
        let mut editor = Editor::new(&project);
        editor.controllers = serde_json::from_value(json!([{
            "id": "regulator", "backend": "nautilus", "period_ticks": 3,
            "program": "PROGRAM Main VAR_EXTERNAL Heater : REAL; END_VAR
                        VAR Start : REAL; END_VAR Heater := Twice(Start); END_PROGRAM",
            "initial": {"main::Start": 6.0},
            "libraries": ["FUNCTION Twice : REAL VAR_INPUT X : REAL; END_VAR
                           Twice := 2.0 * X; END_FUNCTION"],
            "tasks": [{
                "name": "Aux", "period_ticks": 2,
                "program": "PROGRAM Aux VAR_EXTERNAL Heater : REAL; END_VAR
                            Heater := 8.0; END_PROGRAM"
            }],
            "bindings": [{
                "signal": "Heater", "tag": "tank.heater_pct",
                "direction": "actuator", "value_type": "float"
            }]
        }]))?;
        let simulation = editor.prepare(&project)?;
        let applied = simulation.project.clone();
        let mut session = Session::from_simulation(simulation, false)?;
        let handle = session.runtime.handle.clone();
        for (step, tick, output) in [(2, 2, 8.0), (1, 3, 12.0), (3, 6, 8.0)] {
            handle.execute(Action::Step(step))?;
            let snapshot = handle.snapshot();
            let scan = &snapshot.controller_scans["regulator"];
            assert_eq!((scan.tick, scan.values[&0]), (tick, Value::Float(output)));
            assert_eq!(snapshot.tags["tank.heater_pct"].value, Value::Float(output));
        }

        handle.execute(Action::InspectController("regulator".into()))?;
        let observed = handle.snapshot().controller_inspection.clone().unwrap();
        let watch = observed.result.as_ref().unwrap().as_ref().unwrap();
        assert_eq!(watch.tick, 6);
        assert_eq!(watch.tasks[0].name, "main");
        assert!(
            watch.tasks[0]
                .variables
                .iter()
                .any(|v| v.name == "Start" && v.value == "6")
        );
        assert_eq!(watch.tasks[1].name, "Aux");
        editor.watched = Some("regulator".into());
        editor.section = Section::Embedded;
        let context = egui::Context::default();
        let render = |editor: &mut Editor, session: &mut Session| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200.0, 800.0),
                )),
                ..Default::default()
            };
            let snapshot = handle.snapshot();
            let mut output = context.run_ui(input, |ui| {
                editor.show(ui, &applied, &snapshot, session, false, Language::English);
            });
            output.textures_delta.clear();
            output
                .shapes
                .into_iter()
                .filter_map(|shape| match shape.shape {
                    egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let applied_labels = render(&mut editor, &mut session);
        assert!(
            applied_labels
                .iter()
                .any(|label| label == "Variables sampled at PLC tick 6")
        );
        assert!(applied_labels.iter().any(|label| label == "Start"));
        assert!(
            applied_labels
                .iter()
                .any(|label| label == "Last PLC scan, tick 6")
        );
        assert!(applied_labels.iter().any(|label| label == "8"));
        editor.controllers[0].program = "PROGRAM broken".into();
        let draft_labels = render(&mut editor, &mut session);
        assert!(draft_labels.iter().any(|label| label == "Controller draft"));
        assert!(
            !draft_labels
                .iter()
                .any(|label| label == "Last PLC scan, tick 6")
        );
        let error = editor
            .prepare(&project)
            .err()
            .expect("invalid ST was accepted");
        assert!(format!("{error:#}").contains("load controller regulator"));
        assert_eq!(handle.snapshot().controller_scans["regulator"].tick, 6);
        handle.execute(Action::Reset)?;
        assert!(handle.snapshot().controller_inspection.is_none());
        Ok(())
    }

    #[test]
    fn equipment_edits_preserve_open_plc_drafts() -> anyhow::Result<()> {
        let mut project = Project::empty("cell");
        project.controllers = serde_json::from_value(json!([{
            "id": "line", "backend": "mock", "program": "{}", "period_ticks": 3,
            "bindings": [{"signal":"v","tag":"left.speed","direction":"sensor","value_type":"float"}]
        }]))?;
        project.drivers = serde_json::from_value(json!([{
            "id":"external", "protocol":"opc_ua_client", "endpoint":"opc.tcp://localhost:4840",
            "bindings":[{"tag":"left.speed","node":"left"},{"tag":"right.speed","node":"right"}]
        }]))?;
        let mut editor = Editor::new(&project);
        editor.controllers[0].program = "unsaved program".into();
        editor.profiles[0].endpoint = "opc.tcp://localhost:4850".into();
        let mut drive = project.controllers[0].clone();
        drive.id = "equipment/right/drive".into();
        drive.bindings[0].tag = "right.speed".into();
        project.controllers.push(drive);
        editor.equipment_added(&project, "right");
        assert_eq!(editor.equipment_removed("left"), ["line"]);
        assert_eq!(editor.controllers[0].program, "unsaved program");
        assert!(!editor.controllers[0].active);
        assert!(editor.controllers[0].bindings.is_empty());
        assert!(editor.controllers[1].active);
        assert_eq!(editor.controllers[1].bindings[0].tag, "right.speed");
        let drivers = editor.drivers()?;
        assert_eq!(drivers[0].mapped_tags(), ["right.speed"]);
        assert!(
            matches!(&drivers[0].protocol, Protocol::OpcUaClient {endpoint,..} if endpoint == "opc.tcp://localhost:4850")
        );
        Ok(())
    }
}
