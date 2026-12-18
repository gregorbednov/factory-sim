pub(super) use super::diagram_controls::{new_id, pick};
use super::{Edit, Language, Project, Ui, WARN, egui};
use crate::project::diagram::{
    AnalyzerDesignation, BinaryLogic, Circuit, DesignEdit, Designation, Device, DeviceOutline, DevicePlacement, DeviceSymbol,
    EquipmentAnchor, EquipmentSide, LayoutItem, LimitMark, PipeAnchor, PipeEnds, QUANTITY_CODES,
    LogicComparison, LogicFunction, LogicTerminal, ProcessingFunction, ProcessingParameter,
    ProcessingSignalType, SafetyEnclosureForm, Signal, SignalDirection, SignalKind, SignalProcessing,
    WirelessMark, WorkingLimits,
};
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Controls {
    draft: Option<DesignEdit>,
    error: Option<String>,
    reveal: bool,
}

impl Controls {
    pub fn focus(&mut self, project: &Project, item: LayoutItem) {
        let design = &project.automation_design;
        self.draft = match item {
            LayoutItem::Circuit(id) => design.circuits.get(&id).cloned()
                .map(|circuit| DesignEdit::PutCircuit { id, circuit }),
            LayoutItem::Device(id) => design.devices.get(&id).cloned()
                .map(|device| DesignEdit::PutDevice { id, device }),
            LayoutItem::OffSheet(_) => None,
        };
        self.error = None;
        self.reveal = self.draft.is_some();
    }

    pub fn has_draft(&self) -> bool {
        self.draft.is_some()
    }

    pub fn show(&mut self, ui: &mut Ui, project: &Project, language: Language, edit: &mut Edit) {
        let design = &project.automation_design;
        let reveal = std::mem::take(&mut self.reveal);
        egui::CollapsingHeader::new(language.text("Circuit components")).open(reveal.then_some(true)).show(ui, |ui| {
            let mut selected = None;
            ui.horizontal_wrapped(|ui| {
                if ui.button(language.text("New composed circuit")).clicked() {
                    let number = (1..=u32::MAX)
                        .find(|number| {
                            design
                                .circuits
                                .values()
                                .all(|circuit| circuit.number != *number)
                                && project
                                    .automation_loops
                                    .iter()
                                    .all(|circuit| circuit.number != *number)
                        })
                        .unwrap_or(1);
                    selected = Some(DesignEdit::PutCircuit {
                        id: new_id(&design.circuits, "circuit"),
                        circuit: Circuit {
                            number,
                            name: String::new(),
                            function: String::new(),
                            overview_device: None,
                            overview_designation: None,
                        },
                    });
                }
                if ui.button(language.text("Add instrument")).clicked() {
                    let id = new_id(&design.devices, "instrument");
                    selected = Some(DesignEdit::PutDevice {
                        id,
                        device: Device {
                            circuit: None,
                            name: String::new(),
                            position: String::new(),
                            symbol: DeviceSymbol::FieldInstrument,
                            binary_logic: None,
                            signal_processing: None,
                            outline: DeviceOutline::Standard,
                            manual_override: false,
                            placement: None,
                            designation: None,
                            working_limits: None,
                            simulation_tag: None,
                            plc_symbol: None,
                        },
                    });
                }
                if ui
                    .add_enabled(
                        design.devices.len() >= 2,
                        egui::Button::new(language.text("Add signal line")),
                    )
                    .clicked()
                {
                    selected = Some(DesignEdit::PutSignal {
                        id: new_id(&design.signals, "signal"),
                        signal: Signal {
                            from: String::new(),
                            to: String::new(),
                            kind: SignalKind::Electrical,
                            wireless_mark: None,
                            from_terminal: None,
                            to_terminal: None,
                        },
                    });
                }
            });
            egui::ScrollArea::vertical()
                .id_salt("fsa-components")
                .max_height(140.0)
                .show(ui, |ui| {
                    for (id, circuit) in &design.circuits {
                        if ui
                            .selectable_label(
                                false,
                                format!(
                                    "{} {} · {}",
                                    language.text("Loop"),
                                    circuit.number,
                                    circuit.name
                                ),
                            )
                            .clicked()
                        {
                            selected = Some(DesignEdit::PutCircuit {
                                id: id.clone(),
                                circuit: circuit.clone(),
                            });
                        }
                    }
                    for (id, device) in &design.devices {
                        if ui
                            .selectable_label(
                                false,
                                format!("{} · {}", device.position, device.name),
                            )
                            .clicked()
                        {
                            selected = Some(DesignEdit::PutDevice {
                                id: id.clone(),
                                device: device.clone(),
                            });
                        }
                    }
                    for (id, signal) in &design.signals {
                        let from = signal_label_endpoint(&design.devices[&signal.from], signal.from_terminal);
                        let to = signal_label_endpoint(&design.devices[&signal.to], signal.to_terminal);
                        if ui
                            .selectable_label(
                                false,
                                format!(
                                    "{from} → {to} · {}",
                                    language.text(signal_label(signal.kind))
                                ),
                            )
                            .clicked()
                        {
                            selected = Some(DesignEdit::PutSignal {
                                id: id.clone(),
                                signal: signal.clone(),
                            });
                        }
                    }
                });
            if selected.is_some() {
                self.draft = selected;
                self.error = None;
            }
            let Some(draft) = self.draft.as_mut() else {
                return;
            };
            let available = ui.clip_rect().bottom() - ui.next_widget_position().y;
            let (deletion, duplicate) = egui::ScrollArea::vertical()
                .id_salt("fsa-component-form")
                .max_height((available - 60.0).max(24.0))
                .auto_shrink([false, true])
                .show(ui, |ui| match draft {
                    DesignEdit::PutCircuit { id, circuit } => {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(language.text("Position number"));
                            ui.add(egui::DragValue::new(&mut circuit.number).range(1..=u32::MAX));
                            input(ui, language, "Name", &mut circuit.name);
                            input(ui, language, "Circuit function", &mut circuit.function);
                        });
                        designation_form(ui, language, "Simplified circuit designation", &mut circuit.overview_designation);
                        let choices = design
                            .devices
                            .iter()
                            .filter(|(_, device)| {
                                device.circuit.as_ref() == Some(id)
                                    && !device.symbol.draws_separately_in_overview()
                                    && device
                                        .placement
                                        .as_ref()
                                        .is_some_and(DevicePlacement::is_process_mount)
                            })
                            .map(|(key, device)| {
                                (
                                    Some(key.clone()),
                                    format!("{} · {}", device.position, device.name),
                                )
                            });
                        if choices.clone().next().is_some() {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(language.text("Instrument locating the simplified loop"));
                                pick(
                                    ui,
                                    "overview-mount",
                                    &mut circuit.overview_device,
                                    [(None, language.text("Automatic").to_owned())]
                                        .into_iter()
                                        .chain(choices),
                                );
                            });
                        }
                        (
                            design
                                .circuits
                                .contains_key(id)
                                .then(|| DesignEdit::DeleteCircuit { id: id.clone() }),
                            None,
                        )
                    }
                    DesignEdit::PutDevice { id, device } => {
                        device_form(ui, project, language, id, device);
                        if design.devices.contains_key(id) {
                            let mut copy = device.clone();
                            copy.position.clear();
                            if let Some(limits) = &mut copy.working_limits {
                                limits.signal = None;
                            }
                            (
                                Some(DesignEdit::DeleteDevice { id: id.clone() }),
                                Some(DesignEdit::PutDevice {
                                    id: new_id(&design.devices, "instrument"),
                                    device: copy,
                                }),
                            )
                        } else {
                            (None, None)
                        }
                    }
                    DesignEdit::PutSignal { id, signal } => {
                        ui.horizontal_wrapped(|ui| {
                            for (label, endpoint, terminal, output) in [
                                ("Signal source", &mut signal.from, &mut signal.from_terminal, true),
                                ("Signal target", &mut signal.to, &mut signal.to_terminal, false),
                            ] {
                                let previous = endpoint.clone();
                                ui.label(language.text(label));
                                pick(
                                    ui,
                                    label,
                                    endpoint,
                                    design.devices.iter().map(|(id, device)| {
                                        (id.clone(), format!("{} · {}", device.position, device.name))
                                    }),
                                );
                                if *endpoint != previous {
                                    *terminal = None;
                                }
                                let logic = design.devices.get(endpoint).and_then(|device| device.binary_logic);
                                logic_terminal(ui, language, label, logic, terminal, output);
                            }
                            pick(
                                ui,
                                "signal-kind",
                                &mut signal.kind,
                                SignalKind::ALL
                                    .into_iter()
                                    .map(|kind| (kind, language.text(signal_label(kind)).into())),
                            );
                            if signal.kind == SignalKind::Wireless {
                                ui.label(language.text("Wireless line mark"));
                                let previous = signal.wireless_mark.unwrap_or_default();
                                let mut mark = previous;
                                pick(ui, "wireless-mark", &mut mark, [
                                    (WirelessMark::Wave, language.text("Wave (variant a)").into()),
                                    (WirelessMark::Zigzag, language.text("Zigzag (variant b)").into()),
                                ]);
                                if mark != previous {
                                    signal.wireless_mark = Some(mark);
                                }
                            } else {
                                signal.wireless_mark = None;
                            }
                        });
                        (
                            design
                                .signals
                                .contains_key(id)
                                .then(|| DesignEdit::DeleteSignal { id: id.clone() }),
                            None,
                        )
                    }
                    _ => (None, None),
                })
                .inner;
            let mut action = None;
            let mut next_draft = None;
            let mut cancel = false;
            ui.horizontal_wrapped(|ui| {
                if ui.button(language.text("Save")).clicked() {
                    action = Some(draft.clone());
                }
                if let Some(copy) = duplicate {
                    if ui.button(language.text("Duplicate")).clicked() {
                        next_draft = Some(copy);
                    }
                }
                if let Some(deletion) = deletion {
                    ui.menu_button(language.text("Delete…"), |ui| {
                        if ui.button(language.text("Confirm deletion")).clicked() {
                            action = Some(deletion);
                            ui.close();
                        }
                    });
                }
                cancel = ui.button(language.text("Cancel")).clicked();
            });
            if let Some(action) = action {
                match design.edited(&project.automation_loops, vec![action]) {
                    Ok(updated) => {
                        edit.automation_design = Some(updated);
                        cancel = true;
                    }
                    Err(error) => self.error = Some(format!("{error:#}")),
                }
            }
            if let Some(draft) = next_draft {
                self.draft = Some(draft);
                self.error = None;
            }
            if cancel {
                self.draft = None;
                self.error = None;
            }
            if let Some(error) = &self.error {
                ui.colored_label(WARN, error);
            }
        });
    }
}

fn device_form(ui: &mut Ui, project: &Project, language: Language, id: &str, device: &mut Device) {
    ui.horizontal_wrapped(|ui| {
        if let Some(apparatus) = device.symbol.electrical_apparatus() {
            ui.label(language.text("Electrical position"));
            ui.add(egui::TextEdit::singleline(&mut device.position).desired_width(120.0)
                .hint_text(apparatus.position_example))
                .on_hover_text(apparatus.symbol_standard);
        } else {
            input(ui, language, "Instrument position", &mut device.position);
        }
        input(ui, language, "Name", &mut device.name);
        let circuits = project
            .automation_design
            .circuits
            .iter()
            .map(|(id, circuit)| {
                (
                    Some(id.clone()),
                    format!("{} · {}", circuit.number, circuit.name),
                )
            });
        pick(
            ui,
            "circuit",
            &mut device.circuit,
            [(None, language.text("Standalone instrument").into())]
                .into_iter()
                .chain(circuits),
        );
        pick(
            ui,
            "instrument-symbol",
            &mut device.symbol,
            DeviceSymbol::ALL
                .into_iter()
                .map(|symbol| (symbol, language.text(symbol_label(symbol)).into())),
        );
        let outlines = device.symbol.outlines();
        if !outlines.contains(&device.outline) {
            device.outline = DeviceOutline::Standard;
        }
        if outlines.len() > 1 {
            ui.label(language.text("Symbol outline"));
            pick(
                ui,
                "instrument-outline",
                &mut device.outline,
                outlines.iter().copied().map(|outline| {
                    let label = match outline {
                        DeviceOutline::Standard => "Standard outline",
                        DeviceOutline::Square => "Square",
                        DeviceOutline::Rectangle => "Rectangle",
                        DeviceOutline::DiamondInSquare => "Diamond inside square",
                        DeviceOutline::DiamondInRectangle => "Diamond inside rectangle",
                    };
                    (outline, language.text(label).into())
                }),
            );
        }
        if device.symbol.is_actuator() {
            ui.checkbox(
                &mut device.manual_override,
                language.text("Additional manual drive"),
            );
        } else {
            device.manual_override = false;
            if matches!(device.placement, Some(DevicePlacement::OnRegulatingValve { .. })) {
                device.placement = None;
            }
        }
    });
    if device.symbol == DeviceSymbol::BinaryLogic {
        let logic = device.binary_logic.get_or_insert_with(|| BinaryLogic::new(LogicFunction::And));
        logic_form(ui, language, logic);
        if device.placement.as_ref().is_some_and(DevicePlacement::is_process_mount) {
            device.placement = None;
        }
    } else {
        device.binary_logic = None;
    }
    let electrical = device.symbol.electrical_apparatus().is_some();
    if electrical {
        device.designation = None;
        device.working_limits = None;
        if matches!(device.placement, None | Some(DevicePlacement::InCommunication { .. }
            | DevicePlacement::InProcessLine { .. }))
        {
            device.placement = Some(DevicePlacement::Local);
        }
    }
    ui.horizontal_wrapped(|ui| {
        use DevicePlacement::*;

        let regulating_valves = project.automation_design.process_equipment.iter()
            .filter(|(_, item)| item.kind.is_regulating_valve());
        let mut kind = match device.placement {
            None => 0,
            Some(Local) => 1,
            Some(OnEquipment { .. }) => 2,
            Some(InCommunication { .. }) => 3,
            Some(Cabinet { .. }) => 4,
            Some(Panel { .. }) => 5,
            Some(OnProcessEquipment { .. }) => 6,
            Some(InProcessLine { .. }) => 7,
            Some(SafetyEnclosure { .. }) => 8,
            Some(OnRegulatingValve { .. }) => 9,
        };
        let previous = kind;
        ui.label(language.text("Instrument placement"));
        pick(
            ui,
            "instrument-placement",
            &mut kind,
            [
                "Unspecified",
                "Local instruments",
                "On equipment",
                "In process line",
                "Cabinet",
                "Panel",
                "On drawing equipment",
                "In drawing line",
                "Safety-only enclosure",
                "On regulating valve",
            ]
            .into_iter()
            .enumerate()
            .filter(|(id, _)| device.binary_logic.is_none() || ![2, 3, 6, 7].contains(id))
            .filter(|(id, _)| !electrical || ![0, 3, 7].contains(id))
            .filter(|(id, _)| *id != 9 || device.symbol.is_actuator())
            .map(|(id, label)| (id, language.text(label).to_owned())),
        );
        if kind != previous {
            device.placement = match kind {
                1 => Some(Local),
                2 => Some(OnEquipment {
                    reference: String::new(),
                    anchor: None,
                }),
                3 => Some(InCommunication {
                    reference: String::new(),
                    anchor: None,
                }),
                4 => Some(Cabinet {
                    name: String::new(),
                }),
                5 => Some(Panel {
                    name: String::new(),
                }),
                6 => Some(OnProcessEquipment {
                    equipment: project.automation_design.process_equipment.keys().next().cloned().unwrap_or_default(),
                    side: EquipmentSide::Top,
                    fraction: 0.5,
                }),
                7 => Some(InProcessLine {
                    line: project.automation_design.process_lines.keys().next().cloned().unwrap_or_default(),
                    fraction: 0.5,
                }),
                8 => Some(SafetyEnclosure {
                    name: String::new(),
                    form: SafetyEnclosureForm::Cabinet,
                    omit_diamond: false,
                }),
                9 => Some(OnRegulatingValve {
                    equipment: regulating_valves.clone().next().map(|(id, _)| id.clone()).unwrap_or_default(),
                }),
                _ => None,
            };
        }
        match device.placement.as_mut() {
            Some(OnEquipment { reference, anchor }) => {
                equipment_mount(ui, project, language, anchor, reference)
            }
            Some(InCommunication { reference, anchor }) => {
                pipe_mount(ui, project, language, anchor, reference)
            }
            Some(OnProcessEquipment { equipment, side, fraction }) => {
                ui.label(language.text("Drawing equipment"));
                pick(ui, "drawing-equipment-anchor", equipment,
                    project.automation_design.process_equipment.iter().map(|(id, item)|
                        (id.clone(), format!("{} · {}", item.reference, item.name))));
                super::technology_ui::side(ui, language, "drawing-anchor-side", side);
                mount_fraction(ui, language, "Position along side", fraction);
            }
            Some(OnRegulatingValve { equipment }) => {
                ui.label(language.text("Drawing equipment"));
                pick(ui, "regulating-valve-anchor", equipment,
                    regulating_valves.map(|(id, item)| (id.clone(), format!("{} · {}", item.reference, item.name))));
            }
            Some(InProcessLine { line, fraction }) => {
                ui.label(language.text("Drawing line"));
                pick(ui, "drawing-line-anchor", line,
                    project.automation_design.process_lines.iter().map(|(id, item)|
                        (id.clone(), format!("{} · {id}", item.reference))));
                mount_fraction(ui, language, "Position along line", fraction);
            }
            Some(Cabinet { name } | Panel { name }) => input(ui, language, "Name", name),
            Some(SafetyEnclosure { name, form, .. }) => {
                input(ui, language, "Name", name);
                pick(ui, "safety-enclosure-form", form, SafetyEnclosureForm::ALL.into_iter()
                    .map(|form| (form, language.text(form.label()).into())));
            }
            Some(Local) | None => {}
        }
    });
    if !electrical {
        designation_form(ui, language, "Instrument designation", &mut device.designation);
    }
    if device.symbol.supports_signal_processing() {
        processing_form(ui, language, &mut device.signal_processing);
    } else {
        device.signal_processing = None;
    }
    if !electrical {
        ui.horizontal_wrapped(|ui| {
            let mut show = device.working_limits.is_some();
            if ui
                .checkbox(&mut show, language.text("Working limits"))
                .changed()
            {
                device.working_limits = show.then(|| WorkingLimits {
                    minimum: None,
                    maximum: Some(0.0),
                    unit: String::new(),
                    signal: None,
                });
            }
            if let Some(limits) = &mut device.working_limits {
                for (bound, label) in [
                    (&mut limits.minimum, "Working minimum"),
                    (&mut limits.maximum, "Working maximum"),
                ] {
                    let mut enabled = bound.is_some();
                    if ui.checkbox(&mut enabled, language.text(label)).changed() {
                        *bound = enabled.then_some(0.0);
                    }
                    if let Some(value) = bound {
                        ui.add(egui::DragValue::new(value).speed(0.1));
                    }
                }
                input(ui, language, "Unit", &mut limits.unit);
                let design = &project.automation_design;
                let signals = design.signals.iter().filter(|(_, line)| line.from == id || line.to == id);
                if signals.clone().next().is_some() {
                    ui.label(language.text("Signal line for working limits"));
                    pick(
                        ui,
                        "working-limit-signal",
                        &mut limits.signal,
                        std::iter::once((None, language.text("Automatic").to_owned())).chain(
                            signals.map(|(id, line)| (Some(id.clone()), format!(
                                "{} → {} · {id}", design.devices[&line.from].position, design.devices[&line.to].position,
                            ))),
                        ),
                    );
                }
            }
        });
    }
    let can_omit = device.symbol == DeviceSymbol::PanelSafetyDevice && device.has_safety_modifier();
    if let Some(DevicePlacement::SafetyEnclosure { omit_diamond, .. }) = &mut device.placement
        && device.symbol == DeviceSymbol::PanelSafetyDevice
    {
        if !can_omit {
            *omit_diamond = false;
        }
        let response = ui.add_enabled(
            can_omit,
            egui::Checkbox::new(omit_diamond, language.text("Omit diamond inside the safety enclosure")),
        );
        response.on_disabled_hover_text(language.text("Set quantity modifier Z for the panel safety device"));
    } else if let Some(DevicePlacement::SafetyEnclosure { omit_diamond, .. }) = &mut device.placement {
        *omit_diamond = false;
    }
    ui.horizontal_wrapped(|ui| {
        let tags = project.tags();
        let missing = device
            .simulation_tag
            .as_ref()
            .filter(|tag| !tags.contains_key(*tag))
            .map(|tag| {
                (
                    Some(tag.clone()),
                    format!("{} · {tag}", language.text("Binding lost")),
                )
            });
        ui.label(language.text("Simulation tag"));
        pick(
            ui,
            "simulation-tag",
            &mut device.simulation_tag,
            [(None, language.text("Unbound").into())]
                .into_iter()
                .chain(missing)
                .chain(tags.into_keys().map(|tag| (Some(tag.clone()), tag))),
        );
        optional_input(ui, language, "PLC symbol", &mut device.plc_symbol);
    });
}

fn signal_label_endpoint(device: &Device, terminal: Option<LogicTerminal>) -> String {
    match device.binary_logic.zip(terminal) {
        Some((logic, port)) => format!("{} / {}", device.position, port.label(logic.function)),
        None => device.position.clone(),
    }
}

fn designation_form(ui: &mut Ui, language: Language, label: &str, value: &mut Option<Designation>) {
    ui.horizontal_wrapped(|ui| {
        let mut has_code = value.is_some();
        if ui
            .checkbox(&mut has_code, language.text(label))
            .changed()
        {
            *value = has_code.then(|| Designation {
                quantity: 'P',
                modifier: None,
                attributes: String::new(),
                functions: String::new(),
                limit: None,
                explanation: None,
                analysis: None,
            });
        }
        if let Some(code) = value {
            ui.label(language.text("Measured quantity"));
            pick(
                ui,
                "quantity-code",
                &mut code.quantity,
                QUANTITY_CODES
                    .into_iter()
                    .map(|(code, label)| (code, format!("{code} · {}", language.text(label)))),
            );
            let mut modifier = code
                .modifier
                .map(|value| value.to_string())
                .unwrap_or_default();
            ui.label(language.text("Quantity modifier"));
            if ui
                .add(
                    egui::TextEdit::singleline(&mut modifier)
                        .char_limit(1)
                        .desired_width(24.0),
                )
                .changed()
            {
                code.modifier = modifier
                    .chars()
                    .next()
                    .map(|value| value.to_ascii_uppercase());
            }
            input(ui, language, "Instrument attributes", &mut code.attributes);
            input(ui, language, "Functions", &mut code.functions);
            pick(
                ui,
                "limit",
                &mut code.limit,
                [
                    (None, language.text("No limit mark").into()),
                    (Some(LimitMark::L), "L".into()),
                    (Some(LimitMark::LL), "LL".into()),
                    (Some(LimitMark::M), "M".into()),
                    (Some(LimitMark::H), "H".into()),
                    (Some(LimitMark::HH), "HH".into()),
                ],
            );
            optional_input(
                ui,
                language,
                "Designation explanation",
                &mut code.explanation,
            );
        }
    });
    if let Some(code) = value {
        if code.quantity != 'A' {
            code.analysis = None;
            return;
        }
        let mut analysis = code.analysis.is_some();
        if ui.checkbox(&mut analysis, language.text("Analyzer details")).changed() {
            code.analysis = analysis.then(AnalyzerDesignation::default);
        }
        if let Some(details) = &mut code.analysis {
            egui::Grid::new("fsa-analyzer-fields").num_columns(2).show(ui, |ui| {
                for (label, field) in [
                    ("Analyzer type", &mut details.analyzer_type),
                    ("Analyzed quantity", &mut details.parameter),
                    ("Analyzer measurement range", &mut details.range),
                ] {
                    input(ui, language, label, field);
                    ui.end_row();
                }
            });
        }
    }
}

fn processing_form(ui: &mut Ui, language: Language, processing: &mut Option<SignalProcessing>) {
    let mut enabled = processing.is_some();
    if ui.checkbox(&mut enabled, language.text("Signal processing")).changed() {
        *processing = enabled.then(|| SignalProcessing::new(ProcessingFunction::Convert));
    }
    let Some(processing) = processing else { return };
    ui.horizontal_wrapped(|ui| {
        let previous = processing.function;
        pick(ui, "signal-processing-function", &mut processing.function,
            ProcessingFunction::ALL.into_iter().map(|function| (function, language.text(function.label()).into())));
        if previous != processing.function {
            processing.parameter = SignalProcessing::new(processing.function).parameter;
        }
        processing_parameter(ui, language, processing);
    });
    ui.horizontal_wrapped(|ui| {
        ui.label(language.text(if processing.function.requires_definition() {
            "Function formula or description"
        } else {
            "Processing annotation note"
        }));
        ui.add(egui::TextEdit::singleline(&mut processing.definition).desired_width(235.).char_limit(160));
    });
}

fn processing_parameter(ui: &mut Ui, language: Language, processing: &mut SignalProcessing) {
    use ProcessingFunction as F;
    use ProcessingParameter as P;
    match processing.function {
        F::Convert => {
            let (mut input, mut output) = match processing.parameter {
                Some(P::Conversion { input, output }) => (input, output),
                _ => (ProcessingSignalType::Current, ProcessingSignalType::Pneumatic),
            };
            for (key, label, selection) in [
                ("conversion-input", "Input signal type", &mut input),
                ("conversion-output", "Output signal type", &mut output),
            ] {
                ui.label(language.text(label));
                pick(ui, key, selection, ProcessingSignalType::ALL.into_iter().map(|kind| {
                    (kind, format!("{} · {}", kind.code(), language.text(kind.label())))
                }));
            }
            processing.parameter = Some(P::Conversion { input, output });
            if input == output {
                ui.colored_label(WARN, language.text("Select different input and output signal types"));
            }
        }
        F::Power => {
            let mut exponent = match processing.parameter {
                Some(P::Power { exponent }) => Some(exponent),
                _ => None,
            };
            let mut numeric = exponent.is_some();
            if ui.checkbox(&mut numeric, language.text("Numeric exponent")).changed() {
                exponent = numeric.then_some(2);
            }
            if let Some(value) = &mut exponent {
                ui.add(egui::DragValue::new(value).speed(0.25));
            }
            processing.parameter = exponent.map(|exponent| P::Power { exponent });
        }
        F::Root => {
            let (mut form, mut degree) = match processing.parameter {
                Some(P::Root { degree: Some(value) }) => (2, value),
                Some(P::Root { degree: None }) => (1, 3),
                _ => (0, 3),
            };
            pick(ui, "root-order-form", &mut form, [
                (0, language.text("Square root").into()),
                (1, language.text("Symbolic root order").into()),
                (2, language.text("Numeric root order").into()),
            ]);
            if form == 2 {
                ui.add(egui::DragValue::new(&mut degree).range(2..=u16::MAX));
            }
            processing.parameter = (form != 0).then_some(P::Root { degree: (form == 2).then_some(degree) });
        }
        F::Proportional | F::ReverseProportional => {
            let mut use_p = matches!(processing.parameter, Some(P::Proportional { use_p: true }));
            pick(ui, "processing-coefficient", &mut use_p, [(false, "K".into()), (true, "P".into())]);
            processing.parameter = use_p.then_some(P::Proportional { use_p: true });
        }
        F::UpperClamp | F::LowerClamp => {
            let mut graphical = matches!(processing.parameter, Some(P::Clamp { graphical: true }));
            ui.checkbox(&mut graphical, language.text("Graphical limit symbol"));
            processing.parameter = graphical.then_some(P::Clamp { graphical: true });
        }
        F::AnalogSignal | F::BinarySignal => {
            let mut direction = match processing.parameter {
                Some(P::Signal { direction }) => direction,
                _ => SignalDirection::General,
            };
            pick(ui, "processing-signal-direction", &mut direction,
                SignalDirection::ALL.into_iter().map(|value| (value, language.text(value.label()).into())));
            processing.parameter = (direction != SignalDirection::General).then_some(P::Signal { direction });
        }
        _ => {}
    }
}

fn logic_form(ui: &mut Ui, language: Language, logic: &mut BinaryLogic) {
    ui.horizontal_wrapped(|ui| {
        ui.label(language.text("Binary logic function"));
        let previous = logic.function;
        pick(ui, "binary-logic-function", &mut logic.function,
            LogicFunction::ALL.into_iter().map(|function| (function, language.text(function.label()).into())));
        if logic.function != previous {
            *logic = BinaryLogic::new(logic.function);
        }
        if let Some(inputs) = &mut logic.inputs {
            ui.label(language.text("Number of logic inputs"));
            ui.add(egui::DragValue::new(inputs).range(LogicFunction::MIN_INPUTS..=LogicFunction::MAX_INPUTS));
        }
        if let Some((comparison, threshold)) = logic.comparison.as_mut().zip(logic.threshold.as_mut()) {
            let inputs = logic.inputs.unwrap_or(1);
            *threshold = (*threshold).min(inputs);
            ui.label(language.text("Number of true inputs"));
            pick(ui, "binary-logic-comparison", comparison,
                LogicComparison::ALL.into_iter().map(|comparison| (comparison, comparison.mark().into())));
            ui.add(egui::DragValue::new(threshold).range(0..=inputs));
        }
        if let Some(duration) = &mut logic.duration_s {
            ui.label(language.text("Duration in seconds"));
            ui.add(egui::DragValue::new(duration).speed(0.05));
        }
    });
}

fn logic_terminal(
    ui: &mut Ui, language: Language, id: &str, logic: Option<BinaryLogic>,
    selected: &mut Option<LogicTerminal>, output: bool,
) {
    if let Some(logic) = logic {
        let terminals = if output {
            logic.output_terminals().to_vec()
        } else {
            logic.input_terminals().collect()
        };
        let unspecified = language.text("Select logic terminal");
        let label = match *selected {
            Some(port) if terminals.contains(&port) => port.label(logic.function),
            Some(port) => format!("{} · {}", port.label(logic.function), language.text("Logic terminal unavailable")),
            None => unspecified.into(),
        };
        egui::ComboBox::from_id_salt((id, "logic-terminal")).selected_text(label).show_ui(ui, |ui| {
            ui.selectable_value(selected, None, unspecified);
            for port in terminals {
                ui.selectable_value(selected, Some(port), port.label(logic.function));
            }
        });
    } else if selected.is_some() && ui.small_button(language.text("Clear logic terminal")).clicked() {
        *selected = None;
    }
}

fn equipment_mount(
    ui: &mut Ui,
    project: &Project,
    language: Language,
    anchor: &mut Option<EquipmentAnchor>,
    reference: &mut String,
) {
    let mut selected = anchor.as_ref().map(|value| value.part.clone());
    let parts = project
        .parts
        .iter()
        .filter(|part| crate::fsa_drawing::has_water_ports(part));
    let missing = selected
        .as_ref()
        .filter(|key| !parts.clone().any(|part| &part.id == *key))
        .map(|key| {
            (
                Some(key.clone()),
                format!("{} · {key}", language.text("Binding lost")),
            )
        });
    ui.label(language.text("Mounting equipment"));
    pick(
        ui,
        "mount-equipment",
        &mut selected,
        [(None, language.text("Choose mounting target").to_owned())]
            .into_iter()
            .chain(missing)
            .chain(parts.map(|part| {
                (
                    Some(part.id.clone()),
                    format!("{} · {}", part.name, part.id),
                )
            })),
    );
    if selected.as_ref() != anchor.as_ref().map(|value| &value.part) {
        *anchor = selected.map(|part| EquipmentAnchor {
            part,
            side: EquipmentSide::Top,
            fraction: 0.5,
        });
    }
    if let Some(anchor) = anchor {
        ui.label(language.text("Mounting side"));
        pick(
            ui,
            "mount-side",
            &mut anchor.side,
            [
                (EquipmentSide::Top, "Top"),
                (EquipmentSide::Right, "Right"),
                (EquipmentSide::Bottom, "Bottom"),
                (EquipmentSide::Left, "Left"),
            ]
            .map(|(side, label)| (side, language.text(label).to_owned())),
        );
        mount_fraction(ui, language, "Position along side", &mut anchor.fraction);
    } else if !reference.is_empty() {
        input(ui, language, "Mounting reference", reference);
    }
}

fn pipe_mount(
    ui: &mut Ui,
    project: &Project,
    language: Language,
    anchor: &mut Option<PipeAnchor>,
    reference: &mut String,
) {
    let mut selected = anchor.as_ref().map(|value| value.pipe.clone());
    let parts: BTreeMap<_, _> = project
        .parts
        .iter()
        .filter(|part| crate::fsa_drawing::has_water_ports(part))
        .map(|part| (part.id.as_str(), part.name.as_str()))
        .collect();
    let pipes = project
        .pipes
        .iter()
        .filter_map(|pipe| {
            let key = PipeEnds::from(pipe);
            let from = parts.get(key.from.as_str())?;
            let to = parts.get(key.to.as_str())?;
            let label = format!(
                "{from}:{} → {to}:{}",
                u16::from(key.from_port) + 1,
                u16::from(key.to_port) + 1
            );
            Some((Some(key), label))
        })
        .collect::<Vec<_>>();
    let missing = selected
        .as_ref()
        .filter(|key| !pipes.iter().any(|(pipe, _)| pipe.as_ref() == Some(*key)))
        .map(|key| {
            (
                Some(key.clone()),
                format!(
                    "{} · {} → {}",
                    language.text("Binding lost"),
                    key.from,
                    key.to
                ),
            )
        });
    ui.label(language.text("Process connection"));
    pick(
        ui,
        "mount-pipe",
        &mut selected,
        [(None, language.text("Choose mounting target").to_owned())]
            .into_iter()
            .chain(missing)
            .chain(pipes),
    );
    if selected.as_ref() != anchor.as_ref().map(|value| &value.pipe) {
        *anchor = selected.map(|pipe| PipeAnchor {
            pipe,
            fraction: 0.5,
        });
    }
    if let Some(anchor) = anchor {
        mount_fraction(ui, language, "Position along pipe", &mut anchor.fraction);
    } else if !reference.is_empty() {
        input(ui, language, "Mounting reference", reference);
    }
}

fn mount_fraction(ui: &mut Ui, language: Language, label: &str, fraction: &mut f64) {
    let mut percent = 100.0 * *fraction;
    ui.label(language.text(label));
    if ui
        .add(
            egui::DragValue::new(&mut percent)
                .range(0.0..=100.0)
                .speed(0.5)
                .suffix(" %"),
        )
        .changed()
    {
        *fraction = percent / 100.0;
    }
}

pub(super) fn input(ui: &mut Ui, language: Language, label: &str, value: &mut String) {
    ui.label(language.text(label));
    ui.add(egui::TextEdit::singleline(value).desired_width(120.0));
}

fn optional_input(ui: &mut Ui, language: Language, label: &str, field: &mut Option<String>) {
    let mut value = field.clone().unwrap_or_default();
    input(ui, language, label, &mut value);
    *field = (!value.trim().is_empty()).then_some(value);
}

fn symbol_label(symbol: DeviceSymbol) -> &'static str {
    match symbol {
        DeviceSymbol::FieldInstrument => "Field instrument",
        DeviceSymbol::PanelInstrument => "Panel instrument",
        DeviceSymbol::DigitalBlock => "Digital block",
        DeviceSymbol::BinaryLogic => "Binary logic block",
        DeviceSymbol::FieldSafetyDevice => "Field safety device",
        DeviceSymbol::PanelSafetyDevice => "Panel safety device",
        DeviceSymbol::Actuator => "Actuator",
        DeviceSymbol::ActuatorFailOpen => "Actuator · fail open",
        DeviceSymbol::ActuatorFailClosed => "Actuator · fail closed",
        DeviceSymbol::ActuatorFailInPlace => "Actuator · fail in place",
        DeviceSymbol::RegulatingElement => "Regulating element",
        DeviceSymbol::ElectricBell => "Electric bell",
        DeviceSymbol::ElectricSiren => "Electric siren",
        DeviceSymbol::SignalLamp => "Signal lamp",
        DeviceSymbol::LightAnnunciator => "Light annunciator",
        DeviceSymbol::ElectricMotor => "Electric motor",
    }
}

fn signal_label(kind: SignalKind) -> &'static str {
    match kind {
        SignalKind::ProcessImpulse => "Impulse line",
        SignalKind::Electrical => "Electrical signal",
        SignalKind::IntrinsicallySafeElectrical => "Intrinsically safe electrical signal",
        SignalKind::SystemNetwork => "System network",
        SignalKind::OpticalFiber => "Optical fiber",
        SignalKind::Wireless => "Wireless signal",
        SignalKind::Pneumatic => "Pneumatic signal",
    }
}
