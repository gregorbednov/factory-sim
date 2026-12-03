use eframe::egui::{self, Ui};

use crate::{
    project::{
        Area, Direction, Disconnect, Driver, ModbusBinding, OpcBinding, OpcSecurity, Project,
        Protocol,
    },
    sim::Snapshot,
};

use super::{editor_ui::WARN, i18n::Language};

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum Section {
    #[default]
    Connection,
    Tags,
    Status,
    Embedded,
}

impl Section {
    pub const ALL: [Self; 4] = [Self::Connection, Self::Tags, Self::Status, Self::Embedded];

    pub fn label(self) -> &'static str {
        match self {
            Self::Connection => "Connection",
            Self::Tags => "Tag mappings",
            Self::Status => "Connection status",
            Self::Embedded => "Embedded controllers",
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
    selected: usize,
    pub section: Section,
    pub error: Option<String>,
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
        }
    }

    pub fn equipment_added(&mut self, project: &Project, id: &str) {
        let owner = format!("equipment/{id}/");
        self.controllers.extend(project.controllers.iter().filter(|c| c.id.starts_with(&owner)).cloned());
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

    fn embedded(
        &mut self,
        ui: &mut Ui,
        project: &Project,
        snapshot: &Snapshot,
        language: Language,
    ) {
        let tr = |key| language.text(key);
        if ui.button(tr("Add embedded controller")).clicked() {
            let id = (1..)
                .map(|n| format!("embedded-{n}"))
                .find(|id| self.controllers.iter().all(|c| &c.id != id))
                .unwrap();
            let &(backend, starter) = self.backends.iter().find(|(id, _)| *id == "nautilus")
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
        let tags = project.tags();
        let mut remove = None;
        for (index, c) in self.controllers.iter_mut().enumerate() {
            ui.push_id(index, |ui| {
                ui.group(|ui| {
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut c.active, tr("Enabled"));
                        ui.text_edit_singleline(&mut c.id);
                        if ui.button(tr("Remove controller")).clicked() {
                            remove = Some(index)
                        }
                    });
                    ui.horizontal(|ui| {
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
                            && let Some((_, old)) = self.backends.iter().find(|(id, _)| *id == previous)
                            && c.program == *old
                            && let Some((_, starter)) = self.backends.iter().find(|(id, _)| *id == c.backend)
                        {
                            c.program = (*starter).into();
                        }
                        ui.label(tr("Period, ticks"));
                        ui.add(egui::DragValue::new(&mut c.period_ticks).range(1..=u32::MAX));
                    });
                    if ui.button(tr("Load program")).clicked()
                        && let Some(path) = rfd::FileDialog::new().pick_file()
                    {
                        match std::fs::read_to_string(path) {
                            Ok(s) => c.program = s,
                            Err(e) => self.error = Some(e.to_string()),
                        }
                    }
                    ui.add(
                        egui::TextEdit::multiline(&mut c.program)
                            .code_editor()
                            .desired_rows(6),
                    );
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
                            if let Some(state) = snapshot.tags.get(&b.tag) {
                                ui.monospace(format!("{:?}", state.value));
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
        language: Language,
    ) {
        if self.section == Section::Embedded {
            if let Some(error) = &self.error {
                ui.colored_label(WARN, language.error(error));
            }
            self.embedded(ui, project, snapshot, language);
            return;
        }
        ui.heading(language.text("PLC connections"));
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
            Section::Tags => mappings(ui, &mut profile.driver.protocol, project, language),
            Section::Status | Section::Embedded => unreachable!(),
        }
    }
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

fn mappings(ui: &mut Ui, protocol: &mut Protocol, project: &Project, language: Language) {
    let tags = project.tags();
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
        assert!(matches!(&drivers[0].protocol, Protocol::OpcUaClient {endpoint,..} if endpoint == "opc.tcp://localhost:4850"));
        Ok(())
    }
}
