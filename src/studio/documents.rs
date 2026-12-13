use super::*;

pub(super) struct Config {
    pub backend: Backend,
    pub settings: Settings,
    pub path_for_settings: Option<PathBuf>,
    pub gpu: String,
    pub fps_limit: Option<u32>,
}

struct Tab {
    id: u64,
    studio: Studio,
}

#[derive(Default)]
struct Closing {
    window: bool,
    approved: Vec<u64>,
}

pub(super) struct Window {
    updates: update::Check,
    config: Config,
    equipment_import: Option<(u64, PathBuf, String)>,
    tabs: Vec<Tab>,
    next_id: u64,
    active: usize,
    close: Option<Closing>,
    notice: Option<String>,
    sample_previews: Vec<egui::TextureHandle>,
    reveal_active: bool,
    settings_open: bool,
    instructor_open: bool,
    instructor_packages: Vec<(String,String)>,
    shown: bool,
    exit: bool,
}

impl Config {
    fn document(
        &self,
        project: Project,
        path: Option<PathBuf>,
        session: Session,
    ) -> Result<Studio> {
        let mut model = model_workspace::ModelWorkspace::default();
        model.load_project_model(&project)?;
        let workspace = if project
            .production_model
            .as_ref()
            .is_some_and(|m| m.optimization_preset.is_some() || project.parts.is_empty())
        {
            Workspace::Production
        } else {
            Workspace::Physical
        };
        let view = project.instructor_view;
        Ok(Studio {
            deferred_project: None,
            history_base: project.clone(),
            project,
            session,
            backend: self.backend,
            settings: self.settings.clone(),
            gpu: self.gpu.clone(),
            path,
            selection: None,
            clipboard: None,
            camera: viewport::Camera::default(),
            show_zones: true,
            process: process_ui::View::default(),
            object_drag: None,
            dirty: false,
            unsaved: false,
            notice: None,
            dialog: None,
            serial: 0,
            show_tags: !view.hide_fault_settings && !view.hide_inspector,
            show_fault_settings: !view.hide_fault_settings,
            tag_rename: None,
            fps_limit: self.fps_limit,
            rates: Rates::default(),
            workspace,
            stand_ribbon: StandRibbon::default(),
            diagram_view: false,
            panels: [PanelVisibility::on_open(view); 2],
            plc: None,
            playback_speed: 1.0,
            speed_input: "1".into(),
            model,
            robot: None,
            open_robot_template: None,
            teaching: Default::default(),
            history: History::default(),
            scene_changed: false,
        })
    }
}

impl Window {
    pub fn new(
        config: Config,
        project: Project,
        path: Option<PathBuf>,
        session: Session,
        ctx: &egui::Context,
    ) -> Result<Self> {
        let studio = config.document(project, path, session)?;
        Ok(Self {
            updates: update::Check::start(ctx.clone()),
            config,
            equipment_import: None,
            tabs: vec![Tab { id: 0, studio }],
            next_id: 1,
            active: 0,
            close: None,
            notice: None,
            sample_previews: Vec::new(),
            reveal_active: true,
            settings_open: false,
            instructor_open: false,
            instructor_packages:Vec::new(),
            shown: false,
            exit: false,
        })
    }

    fn activate(&mut self, index: usize) {
        if index != self.active {
            if let Some(tab) = self.tabs.get_mut(self.active) {
                tab.studio.record_scene_history();
            }
            self.active = index;
        }
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.studio.settings.clone_from(&self.config.settings);
        }
        self.reveal_active = true;
    }

    fn insert(&mut self, project: Project, path: Option<PathBuf>) -> Result<()> {
        let session = Session::new(project.clone(), false)?;
        let studio = self.config.document(project, path, session)?;
        self.tabs.push(Tab {
            id: self.next_id,
            studio,
        });
        self.next_id += 1;
        self.activate(self.tabs.len() - 1);
        Ok(())
    }

    fn new_project(&mut self) -> Result<()> {
        self.insert(
            Project::empty(self.config.settings.language.text("Untitled line")),
            None,
        )
    }

    pub(super) fn open_project(&mut self, path: PathBuf) -> Result<()> {
        let canonical = fs::canonicalize(&path)?;
        if let Some(index) = self.tabs.iter().position(|tab| {
            tab.studio
                .path
                .as_ref()
                .and_then(|path| fs::canonicalize(path).ok())
                .as_ref()
                == Some(&canonical)
        }) {
            self.activate(index);
            return Ok(());
        }
        if matches!(canonical.extension().and_then(|s|s.to_str()),Some("sdf"|"urdf")) {
            let model=crate::model_io::ModelDocument::import(&canonical,&[],&[],false,&[])?;
            let editor=robot_editor::RobotEditor::model(model)?;
            self.insert(Project::empty(editor.name()),None)?;
            let studio=&mut self.tabs[self.active].studio;
            studio.robot=Some(editor);
            studio.unsaved=true;
            return Ok(());
        }
        let data = fs::read(&canonical)?;
        let mut file = crate::factory::Reader::new(&data)?;
        let kind = file.kind();
        if matches!(kind,crate::factory::Kind::RobotCell | crate::factory::Kind::Model) {
            let editor=if kind==crate::factory::Kind::RobotCell {robot_editor::RobotEditor::new(serde_json::from_value(file.content()?)?)?}
                else {robot_editor::RobotEditor::model(serde_json::from_value(file.content()?)?)?};
            let doc=Project::empty(editor.name());
            self.insert(doc,(kind==crate::factory::Kind::RobotCell).then_some(canonical))?;
            self.tabs[self.active].studio.robot=Some(editor);
            return Ok(());
        }
        if kind == crate::factory::Kind::Project {
            if file.has_plan()
                && self
                    .tabs
                    .get(self.active)
                    .is_some_and(|t| t.studio.workspace == Workspace::Production)
            {
                let preview: Project = serde_json::from_value(file.planning_overview()?)?;
                let placeholder = Project::empty(&preview.name);
                self.insert(placeholder, Some(canonical))?;
                let doc = &mut self.tabs[self.active].studio;
                doc.model.load_project_model(&preview)?;
                doc.model.open_calculation();
                doc.workspace = Workspace::Production;
                doc.history_base = preview.clone();
                doc.project = preview;
                doc.deferred_project = Some(data);
                return Ok(());
            }
            let project: Project = serde_json::from_value(file.content()?)?;
            project.validate()?;
            return self.insert(project, Some(canonical));
        }
        if self.tabs.is_empty() {
            self.new_project()?;
        }
        let doc = &mut self.tabs[self.active].studio;
        doc.hydrate_project()?;
        if kind == crate::factory::Kind::Equipment {
            anyhow::ensure!(
                !doc.session.runtime.handle.snapshot().running,
                "Приостановите стенд для добавления оборудования"
            );
            let label = file.content()?["name"]
                .as_str()
                .unwrap_or("Оборудование")
                .to_owned();
            self.equipment_import = Some((self.tabs[self.active].id, canonical, label));
            return Ok(());
        }
        doc.model.open_input(kind, &canonical, file.content()?)?;
        doc.workspace = Workspace::Physical;
        doc.stand_ribbon = StandRibbon::Experiment;
        Ok(())
    }

    fn report(&mut self, result: Result<()>) {
        self.notice = result.err().map(|error| format!("{error:#}"));
    }

    fn remove(&mut self, index: usize) {
        self.tabs.remove(index);
        self.active = if index < self.active {
            self.active - 1
        } else {
            self.active.min(self.tabs.len().saturating_sub(1))
        };
        self.activate(self.active);
    }

    fn request_close_tab(&mut self, index: usize) {
        if self.tabs[index].studio.has_project_changes() {
            self.activate(index);
            self.close = Some(Closing::default());
        } else {
            self.remove(index);
        }
    }

    fn finish_close(&mut self, mut closing: Closing, ctx: &egui::Context) {
        if closing.window {
            closing.approved.push(self.tabs[self.active].id);
            if let Some(index) = self.next_dirty(&closing) {
                self.activate(index);
                self.tabs[index].studio.dialog = None;
                self.close = Some(closing);
            } else {
                self.exit = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        } else {
            self.remove(self.active);
        }
    }

    fn next_dirty(&self, closing: &Closing) -> Option<usize> {
        self.tabs.iter().enumerate().find_map(|(index, tab)| {
            (tab.studio.has_project_changes() && !closing.approved.contains(&tab.id))
                .then_some(index)
        })
    }

    fn close_prompt(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        let Some(closing) = self.close.take() else {
            return;
        };
        let studio = &mut self.tabs[self.active].studio;
        let language = self.config.settings.language;
        let response = egui::Modal::new(egui::Id::unique("close project")).show(ctx, |ui| {
            ui.set_width(430.0);
            ui.heading(language.text("Unsaved project"));
            ui.label(language.text("Save changes before closing this project?"));
            ui.strong(&studio.project.name);
            ui.horizontal(|ui| {
                let save = ui.button(language.text("Save")).clicked();
                let discard = ui.button(language.text("Close without saving")).clicked();
                let cancel = ui.button(language.text("Cancel")).clicked();
                (save, discard, cancel)
            })
            .inner
        });
        let (save, discard, cancel) = response.inner;
        if discard {
            self.finish_close(closing, ctx);
        } else if save {
            if studio.save_project_command(false, frame) {
                self.finish_close(closing, ctx);
            }
        } else if !cancel && !response.should_close() {
            self.close = Some(closing);
        }
    }

    fn preferences(&mut self, ctx: &egui::Context) {
        if !self.settings_open {
            return;
        }
        let settings = &mut self.config.settings;
        let language = settings.language;
        let quality = settings.graphics_quality;
        let workers = settings.replication_workers;
        let backend = settings.backend;
        egui::Window::new(language.text("Language and graphics"))
            .open(&mut self.settings_open)
            .id(egui::Id::unique("studio-preferences"))
            .anchor(egui::Align2::RIGHT_TOP, [-12.0, 40.0])
            .resizable(false)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(language.text("Language"));
                    ui.radio_value(&mut settings.language, Language::Russian, "Русский");
                    ui.radio_value(&mut settings.language, Language::English, "English");
                });
                ui.separator();
                ui.label(language.text("Physical replication workers"));
                let native = crate::experiment::native_workers().get();
                let mut automatic = settings.replication_workers.is_none();
                if ui
                    .checkbox(
                        &mut automatic,
                        format!("{} ({native})", language.text("Automatic")),
                    )
                    .changed()
                {
                    settings.replication_workers = if automatic {
                        None
                    } else {
                        std::num::NonZeroUsize::new(native)
                    };
                }
                if let Some(limit) = settings.replication_workers {
                    let mut count = limit.get();
                    if ui
                        .add(egui::DragValue::new(&mut count).range(1..=native))
                        .changed()
                    {
                        settings.replication_workers = std::num::NonZeroUsize::new(count);
                    }
                }
                ui.separator();
                editor_ui::graphics_quality(ui, language, &mut settings.graphics_quality);
                ui.separator();
                ui.label(format!(
                    "{} · {} · {}",
                    language.text("Active"),
                    self.config.backend.label(),
                    self.config.gpu
                ));
                #[cfg(target_os = "macos")]
                ui.radio_value(&mut settings.backend, Backend::Metal, "Metal");
                ui.radio_value(&mut settings.backend, Backend::Vulkan, "Vulkan");
                #[cfg(not(target_os = "macos"))]
                ui.radio_value(&mut settings.backend, Backend::OpenGl, "OpenGL");
                if settings.backend != self.config.backend {
                    ui.label(language.text("Applied on next launch."));
                }
                if ui
                    .add_enabled(
                        self.tabs.get(self.active).is_some(),
                        egui::Button::new(language.text("Reset view")),
                    )
                    .clicked()
                {
                    self.tabs[self.active].studio.camera = viewport::Camera::default();
                }
            });
        if settings.language != language
            || settings.replication_workers != workers
            || settings.graphics_quality != quality
            || settings.backend != backend
        {
            self.notice = (|| {
                let path = self
                    .config
                    .path_for_settings
                    .as_ref()
                    .context("no settings directory")?;
                fs::create_dir_all(path.parent().context("invalid settings path")?)?;
                fs::write(path, serde_json::to_vec_pretty(settings)?)?;
                Ok::<_, anyhow::Error>(())
            })()
            .err()
            .map(|error| format!("{error:#}"));
            ctx.request_repaint();
        }
    }

    fn instructor_settings(&mut self, ctx: &egui::Context) {
        if !self.instructor_open {
            return;
        }
        let Some(tab) = self.tabs.get_mut(self.active) else {
            self.instructor_open = false;
            return;
        };
        let language = self.config.settings.language;
        let studio = &mut tab.studio;
        let mut view = studio.project.instructor_view;
        let mut allowed=studio.project.library_allowlist.clone();
        let mut show_all = false;
        let body = egui::Modal::new(egui::Id::unique("instructor-settings")).show(ctx, |ui| {
            ui.heading(language.text("Instructor mode"));
            ui.label(language.text("Hide when reopening this project"));
            ui.checkbox(
                &mut view.hide_fault_settings,
                language.text("Fault settings"),
            );
            ui.checkbox(&mut view.hide_scene, language.text("Scene tree"));
            ui.checkbox(
                &mut view.hide_inspector,
                language.text("Properties and tags"),
            );
            let ru=language==Language::Russian;
            let mut restricted=allowed.is_some();
            if ui.checkbox(&mut restricted, if ru {"Ограничить оборудование в библиотеке"} else {"Limit available equipment"}).changed() {
                allowed=restricted.then(||self.instructor_packages.iter().map(|(id,_)|id.clone()).collect());
            }
            if let Some(ids)=&mut allowed {
                egui::ScrollArea::vertical().max_height(180.).show(ui, |ui| {
                    for (id,name) in &self.instructor_packages {
                        let mut selected=ids.contains(id);
                        if ui.checkbox(&mut selected,name).on_hover_text(id).changed() {
                            if selected {ids.insert(id.clone());} else {ids.remove(id);}
                        }
                    }
                });
            }
            ui.separator();
            ui.horizontal(|ui| {
                show_all = ui.button(language.text("Show everything now")).clicked();
                ui.button(language.text("Close")).clicked()
            })
            .inner
        });
        studio.set_instructor_view(view);
        if allowed != studio.project.library_allowlist {
            studio.history_base.library_allowlist.clone_from(&allowed);
            studio.project.library_allowlist=allowed;
            if matches!(studio.dialog,Some(Dialog::Library(_))) {
                studio.dialog=Some(Dialog::Library(library::Library::new(&studio.project,language)));
            }
            studio.unsaved=true;
        }
        if show_all {
            studio.show_full_view();
        }
        if body.inner || show_all || body.should_close() {
            self.instructor_open = false;
        }
    }

    fn toolbar(&mut self, ui: &mut Ui, frame: &eframe::Frame) {
        use command_icons::Icon;
        let language = self.config.settings.language;
        let doc = self.tabs.get(self.active).map(|tab| &tab.studio);
        let allowed = !self.updates.available()
            && self.close.is_none()
            && !self.instructor_open
            && doc.is_none_or(|doc| !doc.model.replacing_draft() && doc.tag_rename.is_none());
        let save_enabled = allowed && doc.is_some();
        let history_enabled =
            save_enabled && doc.is_some_and(|doc| !doc.session.runtime.handle.snapshot().running);
        let mut select = None;
        let mut close = None;
        let mut new = false;
        let mut open = false;
        let mut save = None;
        let mut history = None;
        let mut example = None;
        let mut settings = false;
        let mut instructor = false;
        egui::Panel::top("document-toolbar").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Factory Sim").strong().color(ACCENT));
                ui.separator();
                let shortcut = |key, modifiers| {
                    ui.input_mut(|input| {
                        input.consume_shortcut(&egui::KeyboardShortcut::new(modifiers, key))
                    })
                };
                let command = egui::Modifiers::COMMAND;
                open = allowed && shortcut(egui::Key::O, command);
                if save_enabled && shortcut(egui::Key::W, command) {
                    close = Some(self.active);
                }
                if save_enabled && shortcut(egui::Key::S, command | egui::Modifiers::SHIFT) {
                    save = Some(true);
                } else if save_enabled && shortcut(egui::Key::S, command) {
                    save = Some(false);
                }
                let history_keys = history_enabled && !ui.ctx().text_edit_focused();
                let redo_key = history_keys
                    && (shortcut(egui::Key::Z, command | egui::Modifiers::SHIFT)
                        || shortcut(egui::Key::Y, command));
                let undo_key = history_keys && !redo_key && shortcut(egui::Key::Z, command);
                let samples = language.text("Samples");
                let button = command_icons::button(ui, Icon::Samples, samples, samples, allowed);
                egui::Popup::menu(&button).show(|ui| example = self.sample_menu(ui));
                let file = ui.add(egui::Button::new(language.text("File")).frame(false));
                egui::Popup::menu(&file).show(|ui| {
                    if ui
                        .add_enabled(allowed, egui::Button::new(language.text("New project")))
                        .clicked()
                    {
                        new = true;
                        ui.close();
                    }
                    if ui
                        .add_enabled(
                            allowed,
                            egui::Button::new(language.text("Open project"))
                                .shortcut_text("Ctrl+O"),
                        )
                        .clicked()
                    {
                        open = true;
                        ui.close();
                    }
                    if ui
                        .add_enabled(
                            save_enabled,
                            egui::Button::new(language.text("Save project as"))
                                .shortcut_text("Ctrl+Shift+S"),
                        )
                        .clicked()
                    {
                        save = Some(true);
                        ui.close();
                    }
                    if ui
                        .add_enabled(
                            save_enabled,
                            egui::Button::new(language.text("Instructor mode")),
                        )
                        .clicked()
                    {
                        instructor = true;
                        ui.close();
                    }
                    if ui
                        .add_enabled(
                            save_enabled,
                            egui::Button::new(language.text("Close project"))
                                .shortcut_text("Ctrl+W"),
                        )
                        .clicked()
                    {
                        close = Some(self.active);
                        ui.close();
                    }
                });
                let label = language.text("Save project");
                if command_icons::button(
                    ui,
                    Icon::Save,
                    label,
                    &format!("{label} · Ctrl+S"),
                    save_enabled,
                )
                .clicked()
                {
                    save = Some(false);
                }
                for (redo, icon, label, keys, key) in [
                    (false, Icon::Undo, "Undo", "Ctrl+Z", undo_key),
                    (true, Icon::Redo, "Redo", "Ctrl+Shift+Z", redo_key),
                ] {
                    let enabled =
                        history_enabled && self.tabs[self.active].studio.history.can_step(redo);
                    let label = language.text(label);
                    if command_icons::button(ui, icon, label, &format!("{label} · {keys}"), enabled)
                        .clicked()
                        || enabled && key
                    {
                        history = Some(redo);
                    }
                }
                ui.separator();
                let tabs_width =
                    (ui.available_width() - 29.0 - ui.spacing().item_spacing.x).max(0.0);
                ui.scope(|ui| {
                    ui.style_mut().always_scroll_the_only_direction = true;
                    egui::ScrollArea::horizontal()
                        .max_width(tabs_width)
                        .min_scrolled_width(0.0)
                        .id_salt("project-tabs")
                        .auto_shrink([false, true])
                        .max_height(30.0)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                for (index, tab) in self.tabs.iter().enumerate() {
                                    let active = self.active == index;
                                    let studio = &tab.studio;
                                    let title = if studio.has_project_changes() {
                                        format!("{}  •", studio.project.name)
                                    } else {
                                        studio.project.name.clone()
                                    };
                                    let font = egui::TextStyle::Button.resolve(ui.style());
                                    let width = (ui
                                        .painter()
                                        .layout_no_wrap(title.clone(), font, TEXT)
                                        .size()
                                        .x
                                        + 24.0)
                                        .clamp(70.0, 258.0);
                                    let buttons = ui.push_id(tab.id, |ui| {
                                        let fill = if active {
                                            Color32::from_rgb(57, 63, 67)
                                        } else {
                                            Color32::from_rgb(33, 39, 43)
                                        };
                                        egui::Frame::new().fill(fill).corner_radius(5).show(
                                            ui,
                                            |ui| {
                                                ui.spacing_mut().item_spacing.x = 0.0;
                                                ui.horizontal(|ui| {
                                                    let title = if active {
                                                        RichText::new(title).strong()
                                                    } else {
                                                        RichText::new(title).color(MUTE)
                                                    };
                                                    let response = ui
                                                        .add_enabled_ui(allowed, |ui| {
                                                            ui.add_sized(
                                                                [width, 25.0],
                                                                egui::Button::new(title)
                                                                    .truncate()
                                                                    .frame(false),
                                                            )
                                                        })
                                                        .inner
                                                        .on_hover_text(studio.project_path_text(
                                                            &studio.project.name,
                                                        ));
                                                    if response.clicked() {
                                                        select = Some(index);
                                                    }
                                                    if ui
                                                        .add_enabled(
                                                            allowed,
                                                            egui::Button::new("×")
                                                                .frame(false)
                                                                .min_size(egui::vec2(29.0, 25.0)),
                                                        )
                                                        .on_hover_text(
                                                            language.text("Close project"),
                                                        )
                                                        .clicked()
                                                    {
                                                        close = Some(index);
                                                    }
                                                });
                                            },
                                        );
                                    });
                                    if active && self.reveal_active {
                                        buttons.response.scroll_to_me(None);
                                    }
                                }
                                if ui
                                    .add_enabled(
                                        allowed,
                                        egui::Button::new("+")
                                            .frame(false)
                                            .min_size(egui::vec2(26.0, 25.0)),
                                    )
                                    .on_hover_text(language.text("New project"))
                                    .clicked()
                                {
                                    new = true;
                                }
                            });
                        });
                });
                self.reveal_active = false;
                let label = language.text("Settings");
                settings =
                    command_icons::button(ui, Icon::Settings, label, label, allowed).clicked();
            });
        });
        if instructor {
            let mut items=std::collections::BTreeMap::new();
            if let Some(tab)=self.tabs.get(self.active){
                let repo=crate::project::equipment_repository::Repository::load();
                for p in repo.physical {items.insert(p.id,p.name);}
                for p in crate::project::equipment_package::builtins().iter().cloned()
                    .chain(tab.studio.project.equipment_library.values().cloned())
                    .chain(repo.packages) {
                    items.entry(p.id.clone()).or_insert_with(||language.text(&p.name).to_owned());
                }
            }
            self.instructor_packages=items.into_iter().collect();
            self.instructor_open = true;
        }
        if settings {
            self.settings_open = !self.settings_open;
        }
        if open {
            let current = self
                .tabs
                .get(self.active)
                .and_then(|tab| tab.studio.path.as_deref());
            if let Some(path) = file_dialog(frame, language.text("Open project"), current)
                .add_filter("Factory Sim / SDF / URDF", &["factory","sdf","urdf"])
                .pick_file()
            {
                let result = self.open_project(path);
                self.report(result);
            }
        }
        if let Some(example) = example {
            egui::Popup::close_all(ui.ctx());
            let result = example
                .project()
                .map_err(anyhow::Error::from)
                .and_then(|project| self.insert(project, None));
            self.report(result);
        }
        if new {
            let result = self.new_project();
            self.report(result);
        }
        if let Some(index) = select {
            self.activate(index);
        }
        if let Some(redo) = history {
            self.tabs[self.active].studio.step_history(redo);
        }
        if let Some(save_as) = save {
            self.tabs[self.active]
                .studio
                .save_project_command(save_as, frame);
        }
        if let Some(index) = close {
            self.request_close_tab(index);
        }
    }
    fn sample_menu(&mut self, ui: &mut Ui) -> Option<&'static examples::Example> {
        let language = self.config.settings.language;
        let mut selected = None;
        if self.sample_previews.is_empty() {
            for example in examples::PROJECTS {
                let image = (|| {
                    let project = example.project()?;
                    let snapshot = crate::sim::Simulation::new(project.clone())?.snapshot();
                    Ok::<_, anyhow::Error>(viewport::project_thumbnail(&project, &snapshot))
                })()
                .unwrap_or_else(|_| {
                    egui::ColorImage::filled([176, 104], Color32::from_rgb(23, 32, 37))
                });
                self.sample_previews.push(ui.ctx().load_texture(
                    example.id,
                    image,
                    egui::TextureOptions::LINEAR,
                ));
            }
        }
        ui.heading(language.text("Samples"));
        egui::ScrollArea::vertical()
            .max_height(450.0)
            .show(ui, |ui| {
                for (example, preview) in examples::PROJECTS.iter().zip(&self.sample_previews) {
                    let title = language.text(example.title);
                    let description = language.text(examples::project_description(example.id));
                    let (rect, response) =
                        ui.allocate_exact_size(egui::vec2(328.0, 64.0), egui::Sense::click());
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::Role::Button,
                            true,
                            format!("{title}. {description}"),
                        )
                    });
                    let style = ui.style().interact(&response);
                    ui.painter().rect(
                        rect,
                        5.0,
                        style.weak_bg_fill,
                        style.bg_stroke,
                        egui::StrokeKind::Inside,
                    );
                    let image = egui::Rect::from_min_size(
                        rect.min + egui::vec2(5.0, 5.0),
                        egui::vec2(91.0, 54.0),
                    );
                    ui.painter().image(
                        preview.id(),
                        image,
                        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                    draw_card_text(ui, rect, 106.0, title, description);
                    if response.clicked() {
                        selected = Some(example);
                        ui.close();
                    }
                }
            });
        selected
    }
}

impl eframe::App for Window {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        for tab in &mut self.tabs {
            tab.studio
                .model
                .poll_des(ctx, self.config.settings.language);
        }
        if !self.shown {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            self.shown = true;
        }
        if self.exit || !ctx.input(|input| input.viewport().close_requested()) {
            return;
        }
        let closing = Closing {
            window: true,
            ..Default::default()
        };
        if let Some(index) = self.next_dirty(&closing) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            if self.close.as_ref().is_none_or(|closing| !closing.window) {
                self.settings_open = false;
                self.instructor_open = false;
                self.activate(index);
                self.tabs[index].studio.dialog = None;
                self.close = Some(closing);
            }
            ctx.request_repaint();
        }
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let can_prompt = self.close.is_none()
            && !self.settings_open
            && !self.instructor_open
            && self.tabs.get(self.active).is_none_or(|tab| {
                tab.studio.dialog.is_none() && !tab.studio.model.replacing_draft()
            });
        if can_prompt {
            self.updates.poll();
        }
        self.toolbar(ui, frame);
        if let Some(path)=self.tabs.get_mut(self.active).and_then(|t|t.studio.open_robot_template.take()){
            let result=(||->Result<()> {
                let bytes=fs::read(path)?;
                let mut file=crate::factory::Reader::new(&bytes)?;
                let editor=if file.kind()==crate::factory::Kind::RobotCell {
                    robot_editor::RobotEditor::new(serde_json::from_value(file.content()?)?)?
                }else{robot_editor::RobotEditor::model(serde_json::from_value(file.content()?)?)?};
                self.insert(Project::empty(editor.name()),None)?;
                self.tabs[self.active].studio.robot=Some(editor);
                self.tabs[self.active].studio.unsaved=true;
                Ok(())
            })();
            self.report(result);
        }
        if let Some((id, path, name)) = self.equipment_import.take()
            && let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id)
        {
            let language = self.config.settings.language;
            let modal =
                egui::Modal::new(egui::Id::unique("add_equipment_document")).show(ui.ctx(), |ui| {
                    ui.heading(language.text("Add equipment to the project?"));
                    ui.label(format!("{name} → {}", tab.studio.project.name));
                    ui.horizontal(|ui| {
                        let cancel = ui.button(language.text("Cancel")).clicked();
                        let add = ui.button(language.text("Add equipment")).clicked();
                        (cancel, add)
                    })
                    .inner
                });
            let (cancel, add) = modal.inner;
            if add {
                let result = tab.studio.import_equipment(&path);
                self.report(result);
            } else if !cancel && !modal.should_close() {
                self.equipment_import = Some((id, path, name));
            }
        }
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.studio.settings.clone_from(&self.config.settings);
            tab.studio.ui(
                ui,
                self.close.is_none()
                    && !self.settings_open
                    && !self.instructor_open
                    && !self.updates.available(),
                frame,
            );
        } else {
            egui::CentralPanel::default().show(ui, |ui| {
                ui.centered_and_justified(|ui| {
                    ui.label(self.config.settings.language.text("No open projects"))
                });
            });
        }
        if let Some(project) = self
            .tabs
            .get_mut(self.active)
            .and_then(|tab| tab.studio.model.replay_request.take())
        {
            let result = self.insert(project, None);
            if result.is_ok() {
                let tab = &mut self.tabs[self.active].studio;
                tab.workspace = Workspace::Physical;
                tab.stand_ribbon = StandRibbon::Simulation;
            }
            self.report(result);
        }
        if let Some(error) = &self.notice {
            egui::Area::new(egui::Id::unique("document-error"))
                .anchor(egui::Align2::RIGHT_BOTTOM, [-12.0, -36.0])
                .show(ui.ctx(), |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| ui.colored_label(WARN, error))
                });
        }
        self.preferences(ui.ctx());
        self.instructor_settings(ui.ctx());
        self.close_prompt(ui.ctx(), frame);
        if can_prompt && let Err(error) = self.updates.show(ui.ctx(), self.config.settings.language)
        {
            self.notice = Some(error.to_string());
        }
    }
}
