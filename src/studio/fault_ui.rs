use eframe::egui::{self, DragValue, Ui};

use crate::project::{Tag, Value, ValueType, signal_fault::SignalFault};

use super::{i18n::Language, inspector};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    AlwaysOn,
    AlwaysOff,
    Fixed,
    Offset,
    Intermittent,
}

impl Mode {
    fn label(self) -> &'static str {
        match self {
            Self::AlwaysOn => "Always on",
            Self::AlwaysOff => "Always off",
            Self::Fixed => "Fixed value",
            Self::Offset => "Measurement or setpoint offset",
            Self::Intermittent => "Intermittent replacement",
        }
    }

    fn of(fault: SignalFault) -> Self {
        match fault {
            SignalFault::AlwaysOn => Self::AlwaysOn,
            SignalFault::AlwaysOff => Self::AlwaysOff,
            SignalFault::Fixed { .. } => Self::Fixed,
            SignalFault::Offset { .. } => Self::Offset,
            SignalFault::Intermittent { .. } => Self::Intermittent,
        }
    }
}

#[derive(Clone, Copy)]
struct Draft {
    active: Option<SignalFault>,
    mode: Mode,
    value: Value,
    amount: f32,
    period_ticks: u32,
    active_ticks: u32,
}

impl Draft {
    fn new(tag: &Tag, active: Option<SignalFault>) -> Self {
        let mut draft = Self {
            active,
            mode: active.map_or(Mode::AlwaysOff, Mode::of),
            value: tag.default,
            amount: 0.0,
            period_ticks: 120,
            active_ticks: 60,
        };
        match active {
            Some(SignalFault::Fixed { value }) => draft.value = value,
            Some(SignalFault::Offset { amount }) => draft.amount = amount,
            Some(SignalFault::Intermittent {
                value,
                period_ticks,
                active_ticks,
            }) => {
                draft.value = value;
                draft.period_ticks = period_ticks;
                draft.active_ticks = active_ticks;
            }
            _ => {}
        }
        if let (ValueType::Float, Value::Int(value)) = (tag.value_type, draft.value) {
            draft.value = Value::Float(value as f32);
        }
        draft
    }

    fn fault(self) -> SignalFault {
        match self.mode {
            Mode::AlwaysOn => SignalFault::AlwaysOn,
            Mode::AlwaysOff => SignalFault::AlwaysOff,
            Mode::Fixed => SignalFault::Fixed { value: self.value },
            Mode::Offset => SignalFault::Offset {
                amount: self.amount,
            },
            Mode::Intermittent => SignalFault::Intermittent {
                value: self.value,
                period_ticks: self.period_ticks,
                active_ticks: self.active_ticks,
            },
        }
    }
}

pub(super) fn editor(
    ui: &mut Ui,
    language: Language,
    tag: &Tag,
    active: Option<SignalFault>,
) -> Option<Option<SignalFault>> {
    let title = active.map_or_else(
        || language.text("Configure signal fault").to_owned(),
        |fault| {
            format!(
                "{} · {}",
                language.text("Active signal fault"),
                language.text(Mode::of(fault).label())
            )
        },
    );
    egui::CollapsingHeader::new(title)
        .id_salt("signal-fault-editor")
        .show(ui, |ui| {
            let key = ui.make_persistent_id(("signal-fault-draft", &tag.id));
            let mut draft = ui
                .data(|data| data.get_temp::<Draft>(key))
                .filter(|draft| {
                    draft.active == active
                        && std::mem::discriminant(&draft.value)
                            == std::mem::discriminant(&tag.default)
                })
                .unwrap_or_else(|| Draft::new(tag, active));
            let options = [
                (Mode::AlwaysOn, SignalFault::supports_always_on(tag)),
                (Mode::AlwaysOff, true),
                (Mode::Fixed, true),
                (Mode::Offset, tag.value_type == ValueType::Float),
                (Mode::Intermittent, true),
            ];
            egui::ComboBox::from_id_salt("fault-mode")
                .selected_text(language.text(draft.mode.label()))
                .show_ui(ui, |ui| {
                    for (mode, available) in options {
                        if available {
                            ui.selectable_value(&mut draft.mode, mode, language.text(mode.label()));
                        }
                    }
                });
            if matches!(draft.mode, Mode::Fixed | Mode::Intermittent) {
                ui.horizontal(|ui| {
                    ui.label(language.text("Replacement signal value"));
                    inspector::tag_input(ui, tag, &mut draft.value);
                });
            }
            if draft.mode == Mode::Offset {
                ui.horizontal(|ui| {
                    ui.label(language.text("Offset in signal units"));
                    ui.add(DragValue::new(&mut draft.amount).speed(0.1));
                });
            }
            if draft.mode == Mode::Intermittent {
                ui.horizontal(|ui| {
                    ui.label(language.text("Period in ticks (120/s)"));
                    ui.add(DragValue::new(&mut draft.period_ticks).range(1..=u32::MAX));
                });
                ui.horizontal(|ui| {
                    ui.label(language.text("Active ticks in each period"));
                    ui.add(DragValue::new(&mut draft.active_ticks).range(1..=draft.period_ticks));
                });
            }
            let fault = draft.fault();
            let valid = fault.validate(tag).is_ok();
            ui.data_mut(|data| data.insert_temp(key, draft));
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        valid && active != Some(fault),
                        egui::Button::new(language.text("Apply fault")),
                    )
                    .clicked()
                {
                    Some(Some(fault))
                } else if active.is_some() && ui.button(language.text("Clear fault")).clicked() {
                    Some(None)
                } else {
                    None
                }
            })
            .inner
        })
        .body_returned
        .flatten()
}
