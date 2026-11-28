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
}

impl Section {
    pub const ALL: [Self; 3] = [Self::Connection, Self::Tags, Self::Status];

    pub fn label(self) -> &'static str {
        match self {
            Self::Connection => "Connection",
            Self::Tags => "Tag mappings",
            Self::Status => "Connection status",
        }
    }
}

struct Profile {
    driver: Driver,
    endpoint: String,
}

pub(super) struct Editor {
    profiles: Vec<Profile>,
    selected: usize,
    pub section: Section,
    pub error: Option<String>,
}

impl Editor {
    pub fn new(project: &Project) -> Self {
        Self {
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
            Section::Status => unreachable!(),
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
