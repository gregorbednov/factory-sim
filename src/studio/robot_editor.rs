use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::{Arc, mpsc};
use std::time::Duration;

use super::{Language, egui};
use crate::model_io::ModelDocument;
use crate::robotics::{RobotCell, Runner};
use crate::sim::backend::{self, Kind};

pub(super) mod geometry;
mod plan_view;

enum Motion {
    Run,
    Pause,
    Step,
    Reset,
}
struct Playback {
    commands: mpsc::Sender<Motion>,
    updates: mpsc::Receiver<Result<Value, String>>,
}
pub(super) struct RobotEditor {
    cell: Arc<RobotCell>,
    backend: Kind,
    compatibility: std::collections::BTreeMap<&'static str, Value>,
    identity: Option<crate::model_io::Identity>,
    passport: Option<crate::project::robot_evidence::ModelPassport>,
    axes: Vec<String>,
    playback: Option<Playback>,
    snapshot: Value,
    error: Option<String>,
    step_index: usize,
    advanced_text: String,
    geometry: Option<Result<geometry::Geometry, String>>,
    draft_changed: bool,
    links: Vec<(String, String)>,
}

impl RobotEditor {
    pub fn model(doc: ModelDocument) -> Result<Self> {
        let name = doc
            .identity()?
            .map(|i| i.model)
            .unwrap_or_else(|| "Robot cell".to_owned());
        Self::new(RobotCell {
            name,
            model: doc,
            backend: None,
            program: json!({"schema_version":1,"period_ticks":5,"horizon_ticks":10000,
            "signals":{},"steps":[{"op":"wait_ticks","ticks":100}]}),
        })
    }
    pub fn new(cell: RobotCell) -> Result<Self> {
        cell.model.validate()?;
        let compatibility = backend::compatibility(&cell.model)?;
        let axes = backend::axis_limits(&cell.model)
            .unwrap_or_default()
            .into_keys()
            .collect();
        let identity = cell.model.identity()?;
        let passport = crate::project::equipment_repository::model_passport(&cell.model.fingerprint()?)?;
        let backend = cell.backend.unwrap_or_else(|| {
            if compatibility["native"]["model_compatible"] == true
                && cell.program.get("cell").is_none()
            {
                Kind::Native
            } else if cell.program.get("cell").is_none()
                && compatibility["kinematic"]["model_compatible"] == true
            {
                Kind::Kinematic
            } else {
                Kind::Gazebo
            }
        });
        let tree = roxmltree::Document::parse(if cell.model.sdf.is_empty() {
            cell.model.urdf().context("missing URDF")?
        } else {
            &cell.model.sdf
        })?;
        let links = tree
            .descendants()
            .filter(|n| n.has_tag_name("joint"))
            .filter_map(|j| {
                let name = |tag: &str| {
                    let n = j.children().find(|n| n.has_tag_name(tag))?;
                    n.text().or_else(|| n.attribute("link")).map(str::to_owned)
                };
                Some((name("parent")?, name("child")?))
            })
            .collect();
        let advanced_text = serde_json::to_string_pretty(&cell.program)?;
        Ok(Self {
            cell: Arc::new(cell),
            backend,
            compatibility,
            identity,
            passport,
            axes,
            playback: None,
            snapshot: Value::Null,
            geometry: None,
            error: None,
            step_index: 0,
            advanced_text,
            draft_changed: false,
            links,
        })
    }
    pub fn name(&self) -> &str {
        &self.cell.name
    }
    fn apply_draft(&mut self) -> Result<()> {
        if self.draft_changed {
            let value: Value =
                serde_json::from_str(&self.advanced_text).context("Invalid program JSON")?;
            let previous = std::mem::replace(&mut Arc::make_mut(&mut self.cell).program, value);
            if let Err(error) = self.cell.validate() {
                Arc::make_mut(&mut self.cell).program = previous;
                return Err(error);
            }
            self.edit();
            self.step_index = 0;
            self.draft_changed = false;
        }
        Ok(())
    }
    pub fn save(&mut self, path: &Path) -> Result<()> {
        self.apply_draft()?;
        Arc::make_mut(&mut self.cell).backend = Some(self.backend);
        self.cell.validate()?;
        crate::project::save_bytes(
            path,
            &crate::factory::encode_typed(crate::factory::Kind::RobotCell, &*self.cell)?,
        )
    }
    fn dispatch(&mut self, command: Motion) {
        if let Err(error) = self.apply_draft() {
            self.error = Some(format!("{error:#}"));
            return;
        }
        if self.playback.is_none() {
            let (tx, rx) = mpsc::channel();
            let (updates, view) = mpsc::channel();
            let cell = self.cell.clone();
            let kind = self.backend;
            std::thread::spawn(move || {
                let run = || -> Result<()> {
                    let mut runner = Runner::new(&cell.model, kind, &cell.program)?;
                    let mut playing = false;
                    loop {
                        let next = if playing {
                            match rx.try_recv() {
                                Ok(x) => Some(x),
                                Err(mpsc::TryRecvError::Empty) => None,
                                Err(_) => break,
                            }
                        } else {
                            match rx.recv() {
                                Ok(x) => Some(x),
                                Err(_) => break,
                            }
                        };
                        match next {
                            Some(Motion::Run) => playing = true,
                            Some(Motion::Pause) => playing = false,
                            Some(Motion::Step) => {
                                playing = false;
                                runner.step(1)?;
                            }
                            Some(Motion::Reset) => {
                                playing = false;
                                runner = Runner::new(&cell.model, kind, &cell.program)?;
                            }
                            None => {}
                        }
                        if playing {
                            runner.step(25)?;
                        }
                        let snapshot = runner.snapshot();
                        if snapshot["completed"] == true || snapshot["horizon_reached"] == true {
                            playing = false;
                        }
                        if updates.send(Ok(snapshot)).is_err() {
                            break;
                        }
                    }
                    Ok(())
                };
                if let Err(e) = run() {
                    let _ = updates.send(Err(format!("{e:#}")));
                }
            });
            self.playback = Some(Playback {
                commands: tx,
                updates: view,
            });
        }
        if self
            .playback
            .as_ref()
            .unwrap()
            .commands
            .send(command)
            .is_err()
        {
            self.playback = None;
        }
    }
    fn edit(&mut self) {
        self.playback = None;
        self.snapshot = Value::Null;
        self.error = None;
    }
    pub fn ui(&mut self, ui: &mut egui::Ui, lang: Language) -> bool {
        let label =
            |en: &'static str, ru: &'static str| if lang == Language::Russian { ru } else { en };
        let mut failed = false;
        if let Some(p) = &self.playback {
            for update in p.updates.try_iter() {
                match update {
                    Ok(s) => self.snapshot = s,
                    Err(e) => {
                        self.error = Some(e);
                        failed = true;
                    }
                }
            }
            ui.ctx().request_repaint_after(Duration::from_millis(50));
        }
        if failed {
            self.playback = None;
        }
        ui.heading(&self.cell.name);
        if let Some(i) = &self.identity {
            ui.label(format!("{} · {} · {}", i.manufacturer, i.model, i.version));
        }
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            if ui.button(lang.text("Run")).clicked() {
                self.dispatch(Motion::Run);
            }
            if ui.button(lang.text("Pause")).clicked() && self.playback.is_some() {
                self.dispatch(Motion::Pause);
            }
            if ui.button(lang.text("Step")).clicked() {
                self.dispatch(Motion::Step);
            }
            if ui.button(lang.text("Reset")).clicked() {
                self.dispatch(Motion::Reset);
            }
            ui.label(format!(
                "{} ms",
                self.snapshot["state"]["time_ns"].as_u64().unwrap_or(0) as f64 / 1e6
            ));
            if self.snapshot["completed"] == true {
                ui.label(lang.text("Completed"));
            } else if self.snapshot["horizon_reached"] == true {
                ui.label(label("Horizon reached", "Достигнут горизонт"));
            }
        });
        if let Some(e) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, e);
        }
        egui::ScrollArea::vertical().show(ui,|ui|{
            let old=self.backend;
            ui.collapsing(label("Model and physics","Модель и физика"),|ui|{
                for (kind,name) in [(Kind::Native,"native"),(Kind::Gazebo,"gazebo"),(Kind::Kinematic,"kinematic")]{
                    let info=&self.compatibility[name];
                    let enabled=info["model_compatible"]==true && !(kind!=Kind::Gazebo && self.cell.program.get("cell").is_some());
                    ui.horizontal_wrapped(|ui|{ui.add_enabled_ui(enabled,|ui|{ui.radio_value(&mut self.backend,kind,name);});
                        if let Some(why)=info["limitation"].as_str(){ui.label(why);}});
                }
                if let Some(identity) = &self.identity {
                    ui.collapsing(label("Package source", "Источник пакета"), |ui| {
                        if identity.source.starts_with("https://") || identity.source.starts_with("http://") {
                            ui.hyperlink_to(&identity.source, &identity.source);
                        } else {
                            ui.label(&identity.source);
                        }
                        ui.label(format!("{} · {}", label("Source revision", "Ревизия источника"), identity.revision));
                        ui.label(format!("{} · {}", label("Declared license", "Заявленная лицензия"), identity.license));
                    });
                }
                if let Some(passport) = &self.passport {
                    super::library::model_passport(ui, lang, passport);
                } else {
                    ui.label(lang.text("Validation unknown"));
                    if let Some(identity) = &self.identity {
                        for (feature, level) in &identity.fidelity {
                            ui.label(format!("{feature} · {level}"));
                        }
                    }
                }
            });
            if old!=self.backend{self.edit();Arc::make_mut(&mut self.cell).backend=Some(self.backend);changed=true;}
            ui.separator();
            if self.cell.model.urdf().is_some() {
                egui::CollapsingHeader::new(label("3D collision geometry","Геометрия столкновений в 3D")).default_open(true).show(ui,|ui|{
                    match self.geometry.get_or_insert_with(||geometry::Geometry::new(&self.cell.model).map_err(|e|e.to_string())) {
                        Ok(view)=>if let Err(e)=view.draw(ui,&self.snapshot["state"]) {ui.label(e.to_string());},
                        Err(e)=>{ui.label(e.as_str());}
                    }
                });
            }
            plan_view::draw(ui,&self.cell.program,&self.snapshot["state"],&self.links);
            ui.add_enabled_ui(!self.draft_changed, |ui| {
            let labels=self.cell.program["steps"].as_array().map(|ss|ss.iter().map(|s|s["op"].as_str().unwrap_or("?").to_owned()).collect::<Vec<_>>()).unwrap_or_default();
            ui.horizontal_wrapped(|ui|{
                ui.label(label("Program","Программа"));
                egui::ComboBox::from_id_salt("robot-instruction").selected_text(labels.get(self.step_index).map(|s|format!("{} · {s}",self.step_index+1)).unwrap_or_default()).show_ui(ui,|ui|{
                    for (i,name) in labels.iter().enumerate(){ui.selectable_value(&mut self.step_index,i,format!("{} · {name}",i+1));}
                });
            });
            // Clone the nominal package only when applying a user edit during playback.
            let mut step=self.cell.program["steps"].get(self.step_index).cloned().unwrap_or(Value::Null);
            let mut step_changed=false;
            if let Some(fields)=step.as_object_mut(){
                for (key,value) in fields.iter_mut().filter(|(k,_)|k.as_str()!="op"){
                    ui.horizontal_wrapped(|ui|{
                        ui.label(key);
                        match value{
                            Value::Object(map)=>{for (field,v) in map{ui.label(field);step_changed|=edit_scalar(ui,v);}},
                            Value::Array(items)=>{for v in items{step_changed|=edit_scalar(ui,v);}},
                            _=>step_changed|=edit_scalar(ui,value),
                        }
                    });
                }
            }
            if step_changed{self.edit();Arc::make_mut(&mut self.cell).program["steps"][self.step_index]=step;changed=true;}
            ui.horizontal_wrapped(|ui|{
                let add=if ui.button(label("Add wait","Добавить ожидание")).clicked(){Some(json!({"op":"wait_ticks","ticks":100}))}
                else if !self.axes.is_empty() && ui.button(label("Add movement","Добавить движение")).clicked(){
                    Some(json!({"op":"move_joints","positions":self.axes.iter().map(|id|(id,0.)).collect::<std::collections::BTreeMap<_,_>>(),
                        "speed":0.5,"acceleration":1.0,"tolerance":0.002}))
                }else{None};
                let up=ui.add_enabled(self.step_index>0,egui::Button::new("↑")).clicked();
                let down=ui.add_enabled(self.step_index+1<labels.len(),egui::Button::new("↓")).clicked();
                let remove=ui.add_enabled(labels.len()>1,egui::Button::new(label("Remove","Удалить"))).clicked();
                if add.is_some()||up||down||remove{
                    self.edit();
                    if let Some(steps)=Arc::make_mut(&mut self.cell).program["steps"].as_array_mut(){
                        if let Some(add)=add{steps.push(add);self.step_index=steps.len()-1;}
                        else if remove{steps.remove(self.step_index);self.step_index=self.step_index.min(steps.len()-1);}
                        else{let dest=if up{self.step_index-1}else{self.step_index+1};steps.swap(self.step_index,dest);self.step_index=dest;}
                        changed=true;
                    }
                }
            });
            });
            if changed && !self.draft_changed{self.advanced_text=serde_json::to_string_pretty(&self.cell.program).unwrap_or_default();}
            ui.collapsing(label("Controllers, signals and fixtures","Контроллеры, сигналы и оборудование"),|ui|{
                if ui.add(egui::TextEdit::multiline(&mut self.advanced_text).code_editor().desired_rows(12).desired_width(f32::INFINITY)).changed() {
                    self.edit();
                    self.draft_changed=true;
                    changed=true;
                }
                if ui.add_enabled(self.draft_changed,egui::Button::new(label("Apply program","Применить программу"))).clicked() {
                    if let Err(error)=self.apply_draft() {self.error=Some(format!("{error:#}"));}
                }
            });
            if let Some(values)=self.snapshot["signals"].as_object(){
                ui.separator();
                for (name,value) in values{ui.label(format!("{name}  {value}"));}
            }
            if let Some(joints)=self.snapshot["state"]["joints"].as_object(){
                ui.collapsing(label("Joint positions","Положения суставов"),|ui|{for (name,q) in joints{ui.label(format!("{name}  {:.5}",q.as_f64().unwrap_or_default()));}});
            }
        });
        changed
    }
}

fn edit_scalar(ui: &mut egui::Ui, value: &mut Value) -> bool {
    match value {
        Value::String(x) => ui.text_edit_singleline(x).changed(),
        Value::Bool(x) => ui.checkbox(x, "").changed(),
        Value::Number(x) if x.is_u64() => {
            let mut n = x.as_u64().unwrap();
            if ui.add(egui::DragValue::new(&mut n)).changed() {
                *value = n.into();
                true
            } else {
                false
            }
        }
        Value::Number(x) => {
            let mut n = x.as_f64().unwrap();
            if ui.add(egui::DragValue::new(&mut n).speed(0.005)).changed() {
                *value = n.into();
                true
            } else {
                false
            }
        }
        _ => false,
    }
}
