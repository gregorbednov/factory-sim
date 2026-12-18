use eframe::egui::{self, Align2, Color32, FontId, Rect, Stroke, Ui, pos2, vec2};

use super::{
    model_workspace::inputs_ui,
    Language,
    editor_ui::{ACCENT, PANEL, TEXT, WARN, form_row},
};
use crate::{
    des::{
        self, Edit, Editor, GraphTarget, Number, OperationDefinition, OperationKind, Placement,
        Supply,
    },
    project::{Part, Project},
};

#[derive(Default, Clone, Copy, PartialEq)]
pub(super) enum View {
    Route,
    Operations,
    Equipment,
    #[default]
    Technology,
}

#[derive(PartialEq, Eq)]
struct GraphSelection {
    target: GraphTarget,
    insert: bool,
}

enum GraphAction {
    Select(GraphSelection),
    Move {
        from: GraphTarget,
        before: GraphTarget,
    },
}

#[derive(Default)]
pub(super) struct RouteEditor {
    pub(super) library_open: bool,
    view: View,
    pub(super) technology: super::technology_ui::Canvas,
    product: String,
    component: String,
    quantity: u64,
    new_product: String,
    stage: String,
    cell_edit: String,
    cell_name: String,
    buffer: usize,
    output_accumulator: Option<String>,
    operation: String,
    definition_id: String,
    definition_name: String,
    definition_input: String,
    definition_output: String,
    new_input_type: String,
    new_output_type: String,
    definition_assembly: bool,
    definition_ms: String,
    definition_scrap: String,
    equipment: String,
    equipment_search: String,
    return_to_route: bool,
    catalog_from_equipment: bool,
    confirm_removal: Option<(String, String, String)>,
    node_name: String,
    node_type: usize,
    duration_ms: String,
    probability: String,
    graph_selection: Option<GraphSelection>,
    graph_fit: bool,
    graph_stage: String,
    graph_operation: String,
    graph_consume: bool,
    message: Option<String>,
    feedback: Option<String>,
}

#[derive(Default, Clone, Copy)]
pub(super) enum SceneChange {
    #[default]
    None,
    Physical,
    Document,
}

impl RouteEditor {
    pub fn take_experiment_target(&mut self) -> Option<String> {
        self.technology.experiment_target.take()
    }

    pub fn open_transfer(&mut self, map: &str, link: &str) {
        self.select_view(View::Technology);
        self.technology.open_transfer(map, link);
    }

    pub fn focus_equipment(&mut self, node: &crate::des::technology::Node) {
        self.select_technology_page(super::network_ui::Page::Equipment);
        self.technology.select_node(node);
    }

    pub fn show_library(&mut self, ui: &mut Ui, lang: Language, json: &mut String) {
        let Ok(mut editor) = Editor::parse(json) else {
            return;
        };
        let Some(graph) = &editor.scenario.technology else {
            return;
        };
        let Some(edit) = self.technology.library(ui, lang, graph) else {
            return;
        };
        match editor
            .apply(Edit::Technology {
                edit: crate::des::technology::Change::Network { edit },
            })
            .and_then(|_| editor.json())
        {
            Ok(value) => {
                *json = value;
                self.message = None;
            }
            Err(error) => self.message = Some(error.to_string()),
        }
    }

    pub fn clear_equipment_selection(&mut self) {
        self.technology.clear_selection();
    }

    pub fn selected_equipment(&self) -> &str {
        &self.technology.selected
    }

    pub fn technology_page(&self) -> super::network_ui::Page {
        self.technology.page()
    }

    pub fn select_technology_page(&mut self, page: super::network_ui::Page) {
        self.select_view(View::Technology);
        self.technology.select_page(page);
    }

    pub fn view(&self) -> View {
        self.view
    }

    pub fn select_view(&mut self, view: View) {
        if view != self.view {
            self.return_to_route = false;
            self.catalog_from_equipment = false;
        }
        self.view = view;
    }

    pub fn reset_operation(&mut self) {
        self.load_operation("", &OperationDefinition::default());
    }

    pub fn refresh_properties_graph(&mut self,graph:&des::technology::Technology) {
        self.technology.refresh_properties(graph);
    }

    pub fn restore_graph(&mut self) {
        let page = self.technology.page();
        self.technology = Default::default();
        self.technology.select_page(page);
        self.cell_edit.clear();
        self.cell_name.clear();
        self.buffer = 0;
        self.output_accumulator = None;
        self.graph_selection = None;
        self.return_to_route = false;
        self.feedback = None;
        self.message = None;
    }

    pub fn reset_graph(&mut self) {
        self.view = View::Technology;
        self.product.clear();
        self.return_to_route = false;
        self.catalog_from_equipment = false;
        self.confirm_removal = None;
        self.restore_graph();
        self.technology
            .select_page(super::network_ui::Page::Equipment);
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        language: Language,
        json: &mut String,
        project: &mut Project,
        paused: bool,
    ) -> SceneChange {
        let Ok(editor) = Editor::parse(json) else {
            ui.label(language.text("Open a valid JSON document to edit the route."));
            return SceneChange::None;
        };
        let mut change = SceneChange::None;
        let products: Vec<String> = editor.scenario.products.keys().cloned().collect();
        if !products.contains(&self.product) {
            self.product = editor.selected_product("").unwrap_or_default().to_owned();
        }
        let stages: Vec<String> = editor
            .scenario
            .stages
            .iter()
            .map(|stage| stage.id.clone())
            .collect();
        let operations = editor.operations();
        let material_names = editor.material_choices();
        let mut action = None;
        let notice_above_canvas = self.view == View::Technology;
        if notice_above_canvas
            && let Some(notice) = self.message.as_ref().or(self.feedback.as_ref())
        {
            egui::ScrollArea::vertical()
                .id_salt("technology-edit-notice")
                .max_height((ui.available_height() * 0.2).clamp(1.0, 80.0))
                .show(ui, |ui| {
                    if self.message.is_some() {
                        ui.colored_label(WARN, language.text(notice));
                    } else {
                        ui.label(notice);
                    }
                });
        }
        match self.view {
            View::Technology => {
                action =
                    self.technology
                        .show(ui, language, &editor, project, &mut self.library_open);
                if self.technology.take_materialize_request()
                    && let Some(graph) = &editor.scenario.technology
                {
                    match super::library::materialize_technology(project, graph) {
                        Ok(count) => {
                            self.message = None;
                            self.feedback = Some(if count == 0 {
                                language.text("No missing equipment").to_owned()
                            } else {
                                change = SceneChange::Physical;
                                format!(
                                    "{} {count}",
                                    language.text("Equipment added to the testbed")
                                )
                            });
                        }
                        Err(error) => {
                            self.feedback = None;
                            self.message = Some(format!("{error:#}"));
                        }
                    }
                }
            }
            View::Route => {
                ui.horizontal_wrapped(|ui| {
                    if choose(ui, "route-product", &mut self.product, &products) {
                        self.graph_selection = None;
                    }
                    if !products.is_empty()
                        && ui
                            .button(language.text(if self.graph_fit {
                                "Actual size"
                            } else {
                                "Fit route"
                            }))
                            .clicked()
                    {
                        self.graph_fit = !self.graph_fit;
                    }
                    ui.add(
                        egui::TextEdit::singleline(&mut self.new_product)
                            .hint_text(language.text("Product ID"))
                            .desired_width(130.0),
                    );
                    if ui.button(language.text("Add product")).clicked() {
                        action = Some(Edit::Product {
                            id: self.new_product.trim().into(),
                        });
                        self.product = self.new_product.trim().into();
                    }
                });
                if let Some(product) = editor.scenario.products.get(&self.product) {
                    let mut make = product.supply == Supply::Make;
                    if ui
                        .checkbox(&mut make, language.text("Produce shortages on demand"))
                        .changed()
                    {
                        action = Some(Edit::Supply {
                            product: self.product.clone(),
                            make,
                        });
                    }
                    match editor.graph(&self.product) {
                        Ok(graph) => {
                            ui.label(language.text("Select a step to edit it. Drag it to a plus within its branch to reorder."));
                            if let Some(interaction) = show_graph(
                                ui,
                                &graph,
                                self.graph_selection.as_ref(),
                                language,
                                self.graph_fit,
                            ) {
                                match interaction {
                                    GraphAction::Select(selection) => {
                                        let target = &selection.target;
                                        let branch = &editor.scenario.products[&target.product];
                                        let step = (!selection.insert)
                                            .then(|| &branch.route[target.index]);
                                        self.graph_stage =
                                            step.map(|step| step.stage.clone()).unwrap_or_default();
                                        self.graph_operation = step
                                            .map(|step| step.operation.clone())
                                            .unwrap_or_default();
                                        self.graph_consume =
                                            step.is_some_and(|step| step.consume_bom);
                                        self.graph_selection = Some(selection);
                                    }
                                    GraphAction::Move { from, before } => {
                                        let to =
                                            before.index - usize::from(from.index < before.index);
                                        if to != from.index {
                                            action = Some(Edit::MoveStep {
                                                product: from.product,
                                                index: from.index,
                                                to,
                                            });
                                            self.graph_selection = None;
                                        }
                                    }
                                }
                            }
                            if let Some(selection) = &self.graph_selection
                                && graph.nodes.iter().any(|node| {
                                    node.target.as_ref() == Some(&selection.target)
                                        && (selection.insert || node.kind != "output")
                                })
                            {
                                let target = &selection.target;
                                let count = editor.scenario.products[&target.product].route.len();
                                ui.group(|ui| {
                                    ui.strong(format!(
                                        "{} · {}",
                                        target.product,
                                        language.text(if selection.insert {
                                            "Insert route step"
                                        } else {
                                            "Edit route step"
                                        })
                                    ));
                                    ui.horizontal_wrapped(|ui| {
                                        let pairs = editor.route_pairs();
                                        if self.graph_stage.is_empty()
                                            && let Some((stage, operation)) = pairs.first()
                                        {
                                            self.graph_stage.clone_from(stage);
                                            self.graph_operation.clone_from(operation);
                                        }
                                        let previous_step=(self.graph_stage.clone(),self.graph_operation.clone(),self.graph_consume);
                                        let description = |stage: &str, operation: &str| {
                                            format!(
                                                "{} · {}",
                                                operations
                                                    .get(operation)
                                                    .map_or(operation, |definition| &definition
                                                        .name),
                                                editor.scenario.stage_name(stage)
                                            )
                                        };
                                        let available = pairs.iter().any(|pair| {
                                            pair.0 == self.graph_stage
                                                && pair.1 == self.graph_operation
                                        });
                                        egui::ComboBox::from_id_salt("route-pair")
                                            .selected_text(if self.graph_stage.is_empty() {
                                                language.text("No executable operations").into()
                                            } else {
                                                description(
                                                    &self.graph_stage,
                                                    &self.graph_operation,
                                                )
                                            })
                                            .show_ui(ui, |ui| {
                                                for (stage, operation) in &pairs {
                                                    if ui
                                                        .selectable_label(
                                                            *stage == self.graph_stage
                                                                && *operation
                                                                    == self.graph_operation,
                                                            description(stage, operation),
                                                        )
                                                        .clicked()
                                                    {
                                                        self.graph_stage.clone_from(stage);
                                                        self.graph_operation.clone_from(operation);
                                                    }
                                                }
                                            });
                                        if !selection.insert {
                                            let info = editor.scenario.step_info(
                                                &target.product,
                                                target.index,
                                                &editor.scenario.products[&target.product].route,
                                            );
                                            if let Some(issue) = step_warning(&info, language) {
                                                ui.colored_label(WARN, issue);
                                            }
                                            if info.missing_executor
                                                && ui
                                                    .button(language.text("Assign executor"))
                                                    .clicked()
                                            {
                                                let step = &editor.scenario.products
                                                    [&target.product]
                                                    .route[target.index];
                                                self.stage.clone_from(&step.stage);
                                                self.operation.clone_from(&step.operation);
                                                self.equipment.clear();
                                                self.equipment_search.clear();
                                                self.return_to_route = true;
                                                self.view = View::Equipment;
                                            }
                                        }
                                        ui.checkbox(
                                            &mut self.graph_consume,
                                            language.text("Consume BOM"),
                                        );
                                        let changed=previous_step!=(self.graph_stage.clone(),self.graph_operation.clone(),self.graph_consume);
                                        if (selection.insert && ui.add_enabled(available,egui::Button::new(language.text("Add route step"))).clicked())
                                            || (!selection.insert && changed && (available || (stages.contains(&self.graph_stage) && operations.contains_key(&self.graph_operation)))) {
                                            let product = target.product.clone();
                                            let stage = self.graph_stage.clone();
                                            let operation = self.graph_operation.clone();
                                            let consume_bom = self.graph_consume;
                                            action = Some(if selection.insert {
                                                Edit::InsertStep {
                                                    product,
                                                    before: target.index,
                                                    stage,
                                                    operation,
                                                    consume_bom,
                                                }
                                            } else {
                                                Edit::Step {
                                                    product,
                                                    index: Some(target.index),
                                                    stage,
                                                    operation,
                                                    consume_bom,
                                                }
                                            });
                                        }
                                        if !selection.insert {
                                            for (label, to) in [
                                                ("Move step earlier", target.index.checked_sub(1)),
                                                (
                                                    "Move step later",
                                                    (target.index + 1 < count)
                                                        .then_some(target.index + 1),
                                                ),
                                            ] {
                                                if ui
                                                    .add_enabled(
                                                        to.is_some(),
                                                        egui::Button::new(language.text(label)),
                                                    )
                                                    .clicked()
                                                    && let Some(to) = to
                                                {
                                                    action = Some(Edit::MoveStep {
                                                        product: target.product.clone(),
                                                        index: target.index,
                                                        to,
                                                    });
                                                }
                                            }
                                            if ui.button(language.text("Remove step")).clicked() {
                                                action = Some(Edit::RemoveStep {
                                                    product: target.product.clone(),
                                                    index: target.index,
                                                });
                                            }
                                        }
                                    });
                                });
                            }
                        }
                        Err(error) => {
                            ui.colored_label(WARN, format!("{error:#}"));
                        }
                    }
                    ui.collapsing(language.text("Component list"), |ui| {
                        for (component, quantity) in &product.bom {
                            ui.horizontal(|ui| {
                                ui.label(format!("{component} × {quantity}"));
                                if ui
                                    .button("×")
                                    .on_hover_text(language.text("Remove"))
                                    .clicked()
                                {
                                    action = Some(Edit::Component {
                                        product: self.product.clone(),
                                        component: component.clone(),
                                        quantity: 0,
                                    });
                                }
                            });
                        }
                        ui.horizontal_wrapped(|ui| {
                            let choices: Vec<_> = products
                                .iter()
                                .filter(|item| **item != self.product)
                                .cloned()
                                .collect();
                            choose(ui, "route-component", &mut self.component, &choices);
                            positive(ui, &mut self.quantity);
                            if ui.button(language.text("Set component quantity")).clicked() {
                                action = Some(Edit::Component {
                                    product: self.product.clone(),
                                    component: self.component.clone(),
                                    quantity: self.quantity,
                                });
                            }
                        });
                    });
                } else {
                    ui.label(language.text("Add a product to build its route."));
                }
            }
            View::Operations => {
                if self.catalog_from_equipment
                    && ui.button(language.text("Back to equipment")).clicked()
                {
                    self.catalog_from_equipment = false;
                    self.view = View::Equipment;
                }
                ui.heading(language.text("Operation catalog"));
                let mut operation = self.definition_id.clone();
                let title = operations
                    .get(&operation)
                    .map_or(language.text("New operation"), |definition| {
                        &definition.name
                    });
                egui::ComboBox::from_label(language.text("Operation"))
                    .selected_text(title)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut operation,
                            String::new(),
                            language.text("New operation"),
                        );
                        for (id, definition) in &operations {
                            ui.selectable_value(&mut operation, id.clone(), &definition.name)
                                .on_hover_text(id);
                        }
                    });
                if operation != self.definition_id {
                    self.load_operation(
                        &operation,
                        operations
                            .get(&operation)
                            .unwrap_or(&OperationDefinition::default()),
                    );
                }
                ui.small(
                    language.text("The catalog includes operations already used on equipment."),
                );
                let previous=self.definition_fields();
                field(ui, language.text("Name"), &mut self.definition_name);
                ui.horizontal(|ui| {
                    ui.selectable_value(
                        &mut self.definition_assembly,
                        false,
                        language.text("Machining operation"),
                    );
                    ui.selectable_value(
                        &mut self.definition_assembly,
                        true,
                        language.text("Assembly operation"),
                    );
                });
                let mut choices = editor.material_choices();
                for (id, label) in &mut choices {
                    if id == label
                        && let Some(product) = project.products.get(id)
                    {
                        label.clone_from(&product.name);
                    }
                }
                if self.definition_assembly {
                    ui.label(language.text("Assembly uses the bill of materials of the result."));
                    let assembly_choices = editor
                        .scenario
                        .products
                        .keys()
                        .map(|id| {
                            (
                                id.clone(),
                                choices.get(id).cloned().unwrap_or_else(|| id.clone()),
                            )
                        })
                        .collect();
                    material_selector(
                        ui,
                        language,
                        "Result type",
                        &mut self.definition_output,
                        None,
                        &assembly_choices,
                    );
                } else {
                    ui.label(
                        language
                            .text("The result can be selected as the input of the next operation."),
                    );
                    material_selector(
                        ui,
                        language,
                        "Input material",
                        &mut self.definition_input,
                        Some(&mut self.new_input_type),
                        &choices,
                    );
                    material_selector(
                        ui,
                        language,
                        "Result type",
                        &mut self.definition_output,
                        Some(&mut self.new_output_type),
                        &choices,
                    );
                }
                field(
                    ui,
                    language.text("Duration, ms or formula"),
                    &mut self.definition_ms,
                );
                field(
                    ui,
                    language.text("Scrap probability or formula"),
                    &mut self.definition_scrap,
                );
                let creating_types = (self.definition_input != NEW_TYPE
                    || !self.new_input_type.trim().is_empty())
                    && (self.definition_output != NEW_TYPE
                        || !self.new_output_type.trim().is_empty());
                let assign = self.catalog_from_equipment && self.definition_id.is_empty();
                let compatible = !assign
                    || editor
                        .equipment_rows(Some(project))
                        .iter()
                        .find(|row| row.id == self.equipment)
                        .and_then(|row| row.assembly)
                        .is_none_or(|assembly| assembly == self.definition_assembly);
                let can_save = !self.definition_name.trim().is_empty()
                    && (self.definition_assembly || creating_types)
                    && compatible;
                if !compatible {
                    ui.colored_label(
                        WARN,
                        language.text("Operation kind does not match this equipment"),
                    );
                }
                if (self.definition_id.is_empty() && ui.add_enabled(can_save,egui::Button::new(language.text(if assign {"Create and assign"} else {"Create operation"}))).clicked())
                    || (!self.definition_id.is_empty() && can_save && previous!=self.definition_fields()) {
                    let id = if self.definition_id.is_empty() {
                        editor.next_operation_id()
                    } else {
                        self.definition_id.clone()
                    };
                    let definition = OperationDefinition {
                        name: self.definition_name.trim().into(),
                        kind: if self.definition_assembly {
                            OperationKind::Assembly
                        } else {
                            OperationKind::Machining
                        },
                        input: selected_type(&self.definition_input),
                        output: selected_type(&self.definition_output),
                        duration_ms: number(&self.definition_ms),
                        scrap_probability: number(&self.definition_scrap),
                    };
                    let new_input =
                        if self.definition_input == NEW_TYPE && !self.definition_assembly {
                            self.new_input_type.trim().into()
                        } else {
                            String::new()
                        };
                    let new_output =
                        if self.definition_output == NEW_TYPE && !self.definition_assembly {
                            self.new_output_type.trim().into()
                        } else {
                            String::new()
                        };
                    action = Some(
                        if self.catalog_from_equipment && self.definition_id.is_empty() {
                            Edit::SaveAndAssign {
                                id,
                                definition,
                                new_input,
                                new_output,
                                stage: self.stage.clone(),
                                equipment: self.equipment.clone(),
                            }
                        } else {
                            Edit::SaveOperation {
                                id,
                                definition,
                                new_input,
                                new_output,
                            }
                        },
                    );
                }
            }
            View::Equipment => {
                ui.collapsing(language.text("Equipment library"), |ui| {
                    let presets = [
                        (Placement::Machine, "Machine"),
                        (Placement::ManualAssembly, "Manual assembly table"),
                        (Placement::AutomaticAssembly, "Automatic assembly table"),
                    ];
                    ui.horizontal_wrapped(|ui| {
                        for (index, (_, name)) in presets.iter().enumerate() {
                            ui.selectable_value(&mut self.node_type, index, language.text(name));
                        }
                    });
                    field(ui, language.text("Name (optional)"), &mut self.node_name);
                    if ui
                        .add_enabled(paused, egui::Button::new(language.text("Add to testbed")))
                        .clicked()
                    {
                        let (preset, label) = presets[self.node_type];
                        match editor.with_new_equipment(
                            project,
                            &self.node_name,
                            language.text(label),
                            preset,
                        ) {
                            Ok((updated, id)) => {
                                *project = updated;
                                self.equipment = id;
                                self.stage.clear();
                                self.node_name.clear();
                                self.message = None;
                                change = SceneChange::Physical;
                            }
                            Err(error) => self.message = Some(format!("{error:#}")),
                        }
                    }
                });
                ui.collapsing(language.text("Production cells"), |ui| {
                    let before=(self.cell_edit.clone(),self.cell_name.clone(),self.buffer,self.output_accumulator.clone());
                    ui.horizontal_wrapped(|ui| {
                        if choose_cell(
                            ui,
                            "edit-cell",
                            &mut self.cell_edit,
                            &editor.scenario,
                            language.text("New cell"),
                        ) {
                            if let Some(cell) = editor
                                .scenario
                                .stages
                                .iter()
                                .find(|cell| cell.id == self.cell_edit)
                            {
                                self.cell_name = cell.label().into();
                                self.buffer = cell.buffer_capacity;
                                self.output_accumulator.clone_from(&cell.output_accumulator);
                            } else {
                                self.cell_name.clear();
                                self.buffer = 0;
                                self.output_accumulator = None;
                            }
                        }
                        ui.label(language.text("Cell name"));
                        ui.add(
                            egui::TextEdit::singleline(&mut self.cell_name).desired_width(180.0),
                        );
                        ui.label(language.text("Output buffer capacity"));
                        ui.add(egui::DragValue::new(&mut self.buffer));
                    });
                    buffer_accumulator(
                        ui,
                        language,
                        project,
                        &mut self.output_accumulator,
                        self.buffer,
                    );
                    let valid=!self.cell_name.trim().is_empty();
                    if (self.cell_edit.is_empty() && ui.add_enabled(valid,egui::Button::new(language.text("Create cell"))).clicked())
                        || (valid && !self.cell_edit.is_empty() && before.0==self.cell_edit &&
                            (before.1!=self.cell_name || before.2!=self.buffer || before.3!=self.output_accumulator)) {
                        action = Some(Edit::SaveStage {
                            id: (!self.cell_edit.is_empty()).then(|| self.cell_edit.clone()),
                            name: self.cell_name.clone(),
                            capacity: self.buffer,
                            accumulator: Some(des::AccumulatorBinding {
                                part: self.output_accumulator.clone(),
                            }),
                        });
                    }
                });
                let repair = self
                    .return_to_route
                    .then(|| {
                        let target = &self.graph_selection.as_ref()?.target;
                        let step = editor
                            .scenario
                            .products
                            .get(&target.product)?
                            .route
                            .get(target.index)?;
                        Some((target, step))
                    })
                    .flatten();
                if let Some((target, step)) = repair {
                    form_row(ui, |ui| {
                        ui.strong(format!(
                            "{} · {} {} · {} · {}",
                            target.product,
                            language.text("Step"),
                            target.index + 1,
                            editor.scenario.stage_name(&step.stage),
                            operations
                                .get(&step.operation)
                                .map_or(&step.operation, |op| &op.name)
                        ));
                        if ui.button(language.text("Back to route")).clicked() {
                            self.return_to_route = false;
                            self.view = View::Route;
                        }
                    });
                }
                let repair_stage = repair.map(|(_, step)| step.stage.clone());
                let equipment = editor.equipment_rows(Some(project));
                let mut dropped = false;
                ui.horizontal_top(|ui| {
                    let width = (ui.available_width() * 0.28).clamp(200.0, 320.0);
                    ui.allocate_ui_with_layout(
                        vec2(width, 440.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |list| {
                            list.set_width(width);
                            list.strong(language.text("Equipment"));
                            list.add(
                                egui::TextEdit::singleline(&mut self.equipment_search)
                                    .hint_text(language.text("Search equipment")),
                            );
                            let search = self.equipment_search.trim().to_lowercase();
                            egui::ScrollArea::vertical()
                                .id_salt("technology-equipment")
                                .max_height(390.0)
                                .show(list, |ui| {
                                    let mut group = None;
                                    for row in equipment.iter().filter(|row| {
                                        if repair_stage.as_ref().is_some_and(|stage| {
                                            row.stage
                                                .as_ref()
                                                .is_some_and(|assigned| assigned != stage)
                                        }) {
                                            return false;
                                        }
                                        format!(
                                            "{} {} {}",
                                            row.name,
                                            row.id,
                                            row.stage
                                                .as_deref()
                                                .map_or("", |id| editor.scenario.stage_name(id))
                                        )
                                        .to_lowercase()
                                        .contains(&search)
                                    }) {
                                        if group != Some(row.stage.as_deref()) {
                                            group = Some(row.stage.as_deref());
                                            ui.strong(row.stage.as_deref().map_or(
                                                language.text("Unassigned equipment"),
                                                |id| editor.scenario.stage_name(id),
                                            ));
                                        }
                                        let label = if row.on_stand {
                                            row.name.clone()
                                        } else {
                                            format!("{} · {}", row.name, language.text("DES only"))
                                        };
                                        let selected = row.id == self.equipment
                                            && row
                                                .stage
                                                .as_ref()
                                                .is_none_or(|stage| *stage == self.stage);
                                        let response = ui
                                            .selectable_label(selected, label)
                                            .on_hover_text(&row.id);
                                        let payload = response.dnd_release_payload::<String>();
                                        if response.clicked() || payload.is_some() {
                                            self.equipment.clone_from(&row.id);
                                            if let Some(stage) = &row.stage {
                                                self.stage.clone_from(stage);
                                            } else if !self.return_to_route {
                                                self.stage.clear();
                                            }
                                            let operation = payload
                                                .as_deref()
                                                .cloned()
                                                .unwrap_or_else(|| self.operation.clone());
                                            self.select_assignment(&editor, operation);
                                            if payload.is_some() {
                                                dropped = true;
                                            }
                                        }
                                    }
                                    if equipment.is_empty() {
                                        ui.label(language.text(
                                            "Add equipment from the library to get started.",
                                        ));
                                    }
                                });
                        },
                    );
                    ui.separator();
                    ui.vertical(|card| {
                        let selected = equipment.iter().find(|row| {
                            row.id == self.equipment
                                && row.stage.as_ref().is_none_or(|stage| *stage == self.stage)
                        });
                        let Some(selected) = selected else {
                            card.label(language.text("Select equipment to see its operations."));
                            return;
                        };
                        card.heading(&selected.name);
                        if selected.stage.is_none() {
                            card.label(language.text("Choose a cell for this equipment"));
                            if choose_cell(
                                card,
                                "assignment-stage",
                                &mut self.stage,
                                &editor.scenario,
                                "—",
                            ) {
                                self.select_assignment(&editor, self.operation.clone());
                            }
                        } else {
                            card.label(editor.scenario.stage_name(&self.stage));
                        }
                        if let Some(node) = editor
                            .scenario
                            .stages
                            .iter()
                            .find(|stage| stage.id == self.stage)
                            .and_then(|stage| {
                                stage.nodes.iter().find(|node| {
                                    node.equipment.as_deref().unwrap_or(&node.id) == self.equipment
                                })
                            })
                        {
                            card.strong(language.text("Assigned operations"));
                            for (id, parameters) in &node.operations {
                                let definition = &operations[id];
                                card.group(|ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        if ui
                                            .selectable_label(
                                                *id == self.operation,
                                                &definition.name,
                                            )
                                            .clicked()
                                        {
                                            self.select_assignment(&editor, id.clone());
                                        }
                                        if ui
                                            .small_button("×")
                                            .on_hover_text(language.text("Remove assignment"))
                                            .clicked()
                                        {
                                            self.confirm_removal = Some((
                                                self.stage.clone(),
                                                node.id.clone(),
                                                id.clone(),
                                            ));
                                        }
                                    });
                                    ui.label(material_flow(definition, &material_names, language));
                                    ui.small(setting_text(
                                        language,
                                        "Duration, ms",
                                        &parameters.duration_ms,
                                        &definition.duration_ms,
                                        editor.scenario.default_duration_ms.unwrap_or(0),
                                        parameters.observation.is_some(),
                                    ));
                                    ui.small(setting_text(
                                        language,
                                        "Scrap probability",
                                        &parameters.scrap_probability,
                                        &definition.scrap_probability,
                                        0,
                                        false,
                                    ));
                                });
                            }
                        }
                        card.collapsing(language.text("Operation catalog"), |ui| {
                            egui::ScrollArea::vertical()
                                .id_salt("technology-catalog")
                                .max_height(170.0)
                                .show(ui, |ui| {
                                    for (id, op) in &operations {
                                        let compatible = selected.assembly.is_none_or(|assembly| {
                                            assembly == (op.kind == OperationKind::Assembly)
                                        });
                                        if !compatible {
                                            continue;
                                        }
                                        let entry = ui.add(
                                            egui::Button::selectable(
                                                self.operation == *id,
                                                &op.name,
                                            )
                                            .sense(egui::Sense::click_and_drag()),
                                        );
                                        entry.dnd_set_drag_payload(id.clone());
                                        if entry.clicked() {
                                            self.select_assignment(&editor, id.clone());
                                        }
                                    }
                                });
                        });
                        if card
                            .add_enabled(
                                !self.stage.is_empty(),
                                egui::Button::new(language.text("New operation and assign")),
                            )
                            .clicked()
                        {
                            self.reset_operation();
                            self.definition_assembly = selected.assembly.unwrap_or(false);
                            self.catalog_from_equipment = true;
                            self.view = View::Operations;
                        }
                        let compatible = operations.get(&self.operation).is_some_and(|op| {
                            selected.assembly.is_none_or(|assembly| {
                                assembly == (op.kind == OperationKind::Assembly)
                            })
                        });
                        let previous=(self.duration_ms.clone(),self.probability.clone());
                        if !self.operation.is_empty() {
                            card.strong(
                                operations
                                    .get(&self.operation)
                                    .map_or(self.operation.as_str(), |op| &op.name),
                            );
                            let assignment=assigned_operation(&editor,&self.stage,&self.equipment,&self.operation);
                            let definition=operations.get(&self.operation);
                            let mut own_field=|label, text:&mut String, metric, standard:Option<&Number>| {
                                let fixed=matches!(number(text).as_ref().or(standard),None|Some(Number::Fixed(_)));
                                let measurable=assignment.is_some_and(|op| metric!=inputs_ui::Metric::Duration || op.observation.is_none());
                                form_row(card,|ui| {
                                    ui.label(language.text(label));
                                    let response=ui.add(egui::TextEdit::singleline(text).desired_width(210.));
                                    if fixed && measurable && let Some(node)=&selected.node {
                                        inputs_ui::stats(ui,&response,inputs_ui::key(metric,node,&self.operation),"ms");
                                    }
                                });
                            };
                            own_field("Own duration",&mut self.duration_ms,inputs_ui::Metric::Duration,definition.and_then(|d|d.duration_ms.as_ref()));
                            own_field("Own scrap probability",&mut self.probability,inputs_ui::Metric::Scrap,definition.and_then(|d|d.scrap_probability.as_ref()));
                        }
                        let assigned = assigned_operation(
                            &editor,
                            &self.stage,
                            &self.equipment,
                            &self.operation,
                        );
                        let valid=!self.stage.is_empty() && compatible;
                        if (assigned.is_none() && (card.add_enabled(valid,egui::Button::new(language.text("Assign for DES"))).clicked() || (valid && dropped)))
                            || (assigned.is_some() && valid && (previous.0!=self.duration_ms || previous.1!=self.probability)) {
                            action = Some(Edit::Assign {
                                stage: self.stage.clone(),
                                equipment: self.equipment.clone(),
                                operation: self.operation.clone(),
                                duration_ms: number(&self.duration_ms),
                                scrap_probability: number(&self.probability),
                            });
                        }
                        if selected.on_stand {
                            card.separator();
                            if let Some(op) = project.active_operations.get(&self.equipment) {
                                card.label(format!(
                                    "{} · {}",
                                    language.text("Active recipe"),
                                    operations.get(op).map_or(op, |op| &op.name)
                                ));
                            }
                            if card
                                .add_enabled(
                                    paused && assigned.is_some() && compatible,
                                    egui::Button::new(language.text("Activate testbed recipe")),
                                )
                                .clicked()
                            {
                                let result = des::activate_operation(
                                    project,
                                    &editor,
                                    &self.stage,
                                    &self.equipment,
                                    &self.operation,
                                );
                                if result.is_ok() {
                                    change = SceneChange::Physical;
                                }
                                self.message = result.err().map(|error| format!("{error:#}"));
                            }
                        }
                    });
                });
                if let Some((stage, node, operation)) = self.confirm_removal.clone() {
                    let modal = egui::Modal::new(egui::Id::unique("remove-des-assignment")).show(
                        ui.ctx(),
                        |ui| {
                            ui.heading(language.text("Remove assignment"));
                            let affected = editor.affected_routes(&stage, &operation);
                            if affected.is_empty() {
                                ui.label(language.text("No routes use this assignment"));
                            } else {
                                ui.label(language.text("Affected route steps"));
                                for step in affected {
                                    ui.label(format!("{} · {}", step.product, step.index + 1));
                                }
                            }
                            ui.horizontal(|ui| {
                                let remove = ui.button(language.text("Remove")).clicked();
                                let cancel = ui.button(language.text("Cancel")).clicked();
                                (remove, cancel)
                            })
                            .inner
                        },
                    );
                    if modal.inner.0 {
                        action = Some(Edit::Unassign {
                            stage,
                            node,
                            operation,
                        });
                    }
                    if modal.inner.0 || modal.inner.1 || modal.should_close() {
                        self.confirm_removal = None;
                    }
                }
            }
        }
        if let Some(action) = action {
            let mut editor = editor;
            let closes_graph = matches!(
                &action,
                Edit::InsertStep { .. } | Edit::MoveStep { .. } | Edit::RemoveStep { .. }
            );
            let assignment = match &action {
                Edit::Assign {
                    stage, equipment, ..
                } => Some(format!(
                    "{} · {} / {equipment}",
                    language.text("Operations available in DES"),
                    editor.scenario.stage_name(stage)
                )),
                _ => None,
            };
            let returning = matches!(&action, Edit::SaveAndAssign { .. } | Edit::Assign { .. })
                && self.return_to_route;
            let created_cell = matches!(&action, Edit::SaveStage { id: None, .. });
            let saved_cell = matches!(&action, Edit::SaveStage { .. });
            let added_node = matches!(
                &action,
                Edit::Technology {
                    edit: des::technology::Change::Add { .. }
                }
            );
            let saved_node = match &action {
                Edit::Technology { edit: des::technology::Change::Save { node } } => Some(node.id.clone()),
                _ => None,
            };
            let created_assignment = matches!(&action, Edit::SaveAndAssign { .. });
            let saved_operation = match &action {
                Edit::SaveOperation { id, .. } | Edit::SaveAndAssign { id, .. } => Some(id.clone()),
                _ => None,
            };
            self.feedback = None;
            if notice_above_canvas {
                ui.ctx().request_repaint();
            }
            self.message = editor
                .apply_with_project(action, Some(project))
                .and_then(|()| editor.json())
                .map(|value| *json = value)
                .err()
                .map(|error| format!("{error:#}"));
            if self.message.is_none() {
                self.feedback = assignment;
                if let Some(id) = saved_node
                    && let Some(node) = editor.scenario.technology.as_ref()
                        .and_then(|graph| graph.nodes.iter().find(|node| node.id == id))
                {
                    self.technology.node_saved(node);
                }
                if added_node
                    && let Some(node) = editor
                        .scenario
                        .technology
                        .as_ref()
                        .and_then(|graph| graph.nodes.last())
                {
                    self.technology.select_node(node);
                }
                if saved_cell {
                    if created_cell && let Some(cell) = editor.scenario.stages.last() {
                        self.cell_edit.clone_from(&cell.id);
                    }
                    self.feedback = Some(language.text("Cell saved").into());
                }
                if let Some(id) = saved_operation {
                    self.load_operation(&id, &editor.scenario.operation_catalog[&id]);
                    self.feedback = Some(language.text("Operation saved").into());
                }
                if created_assignment {
                    self.catalog_from_equipment = false;
                    self.view = View::Equipment;
                    self.select_assignment(&editor, self.definition_id.clone());
                }
                if returning
                    && self.graph_selection.as_ref().is_some_and(|selection| {
                        let target = &selection.target;
                        let route = &editor.scenario.products[&target.product].route;
                        !editor
                            .scenario
                            .step_info(&target.product, target.index, route)
                            .missing_executor
                    })
                {
                    self.return_to_route = false;
                    self.view = View::Route;
                }
                if closes_graph {
                    self.graph_selection = None;
                }
            }
        }
        if !notice_above_canvas {
            if let Some(message) = &self.message {
                ui.colored_label(WARN, message);
            } else if matches!(self.view, View::Equipment | View::Operations)
                && let Some(feedback) = &self.feedback
            {
                ui.label(feedback);
            }
        }
        change
    }
    fn select_assignment(&mut self, editor: &Editor, operation: String) {
        self.operation = operation;
        let assigned = assigned_operation(editor, &self.stage, &self.equipment, &self.operation);
        self.duration_ms = assigned
            .map(|value| number_text(&value.duration_ms))
            .unwrap_or_default();
        self.probability = assigned
            .map(|value| number_text(&value.scrap_probability))
            .unwrap_or_default();
    }

    fn definition_fields(&self)->([String;7],bool){
        ([self.definition_name.clone(),self.definition_ms.clone(),self.definition_scrap.clone(),
        self.definition_input.clone(),self.definition_output.clone(),self.new_input_type.clone(),self.new_output_type.clone()],self.definition_assembly)
    }

    fn load_operation(&mut self, id: &str, definition: &OperationDefinition) {
        self.definition_id = id.into();
        self.definition_name.clone_from(&definition.name);
        self.definition_assembly = definition.kind == OperationKind::Assembly;
        self.definition_input = definition.input.clone().unwrap_or_default();
        self.definition_output = definition.output.clone().unwrap_or_default();
        self.new_input_type.clear();
        self.new_output_type.clear();
        self.definition_ms = number_text(&definition.duration_ms);
        self.definition_scrap = number_text(&definition.scrap_probability);
        self.feedback = None;
    }
}

fn assigned_operation<'a>(
    editor: &'a Editor,
    stage: &str,
    equipment: &str,
    operation: &str,
) -> Option<&'a des::Operation> {
    editor
        .scenario
        .stages
        .iter()
        .find(|item| item.id == stage)?
        .nodes
        .iter()
        .find(|node| node.equipment.as_deref().unwrap_or(&node.id) == equipment)?
        .operations
        .get(operation)
}

fn material_flow(
    definition: &OperationDefinition,
    materials: &std::collections::BTreeMap<String, String>,
    language: Language,
) -> String {
    let label = |id: Option<&String>| {
        id.map_or_else(
            || language.text("Unspecified").to_owned(),
            |id| materials.get(id).unwrap_or(id).clone(),
        )
    };
    format!(
        "{} → {}",
        label(definition.input.as_ref()),
        label(definition.output.as_ref())
    )
}

fn setting_text(
    language: Language,
    label: &str,
    local: &Option<Number>,
    catalog: &Option<Number>,
    default: u64,
    measured: bool,
) -> String {
    let label = language.text(label);
    if measured && local.is_none() {
        return format!("{label} · {}", language.text("From measurements"));
    }
    let value = local
        .as_ref()
        .or(catalog.as_ref())
        .map(|value| number_text(&Some(value.clone())))
        .unwrap_or_else(|| default.to_string());
    let source = if local.is_some() {
        "Equipment override"
    } else if catalog.is_some() {
        "From catalog"
    } else {
        "Scenario default"
    };
    format!("{label} · {value} · {}", language.text(source))
}

fn step_warning(info: &des::StepInfo, language: Language) -> Option<String> {
    Some(match info.problem.as_ref()? {
        des::StepProblem::UnknownStage => {
            language.text("The cell is missing from the model").into()
        }
        des::StepProblem::MissingExecutor => language.text("No equipment can run this step").into(),
        des::StepProblem::MaterialMismatch => format!(
            "{} · {} → {}",
            language.text("Incompatible materials"),
            info.previous_output.as_deref().unwrap_or("—"),
            info.input.as_deref().unwrap_or("—")
        ),
    })
}

fn show_graph(
    ui: &mut Ui,
    graph: &crate::des::RouteGraph,
    selected: Option<&GraphSelection>,
    language: Language,
    fit: bool,
) -> Option<GraphAction> {
    let mut action = None;
    let columns = graph
        .nodes
        .iter()
        .map(|node| node.column)
        .max()
        .unwrap_or(0)
        + 1;
    let rows = graph.nodes.iter().map(|node| node.row).max().unwrap_or(0) + 1;
    let size = vec2(columns as f32 * 190.0, rows as f32 * 82.0);
    let height = (ui.available_height() - 100.0).clamp(250.0, 530.0);
    let scale = if fit {
        (ui.available_width() / size.x)
            .min(height / size.y)
            .min(1.0)
    } else {
        1.0
    };
    egui::ScrollArea::both()
        .id_salt("route-dag")
        .max_height(height)
        .show(ui, |ui| {
            let (response, painter) = ui.allocate_painter(size * scale, egui::Sense::hover());
            let rect = |index: usize| {
                let node = &graph.nodes[index];
                Rect::from_min_size(
                    response.rect.min
                        + vec2(
                            node.column as f32 * 190.0 + 26.0,
                            node.row as f32 * 82.0 + 8.0,
                        ) * scale,
                    vec2(148.0, 60.0) * scale,
                )
            };
            for &[a, b] in &graph.edges {
                let start = rect(a).right_center();
                let end = rect(b).left_center();
                let middle = end.x - 11.0 * scale;
                let stroke = Stroke::new(1.5, ACCENT);
                painter.add(egui::Shape::line(
                    vec![start, pos2(middle, start.y), pos2(middle, end.y)],
                    stroke,
                ));
                painter.arrow(pos2(middle, end.y), end - pos2(middle, end.y), stroke);
            }
            for (index, node) in graph.nodes.iter().enumerate() {
                let cell = rect(index);
                painter.rect_filled(cell, 4.0, PANEL);
                let detail = if let Some(step) = &node.step {
                    format!(
                        "{} · {} {}
{} → {}",
                        node.detail,
                        language.text("Machines"),
                        step.executors,
                        step.input.as_deref().unwrap_or("—"),
                        step.output.as_deref().unwrap_or("—")
                    )
                } else if node.detail.is_empty() {
                    language.text(node.kind).to_owned()
                } else {
                    node.detail.clone()
                };
                if let Some(target) = &node.target {
                    let add_rect = Rect::from_center_size(
                        cell.left_center() - vec2(12.0, 18.0) * scale,
                        vec2(23.0, 25.0) * scale,
                    );
                    let add = ui.put(
                        add_rect,
                        egui::Button::new(egui::RichText::new("+").size(13.0 * scale))
                            .min_size(egui::Vec2::ZERO),
                    );
                    painter.rect_stroke(
                        cell,
                        4.0,
                        Stroke::new(
                            1.0,
                            if selected.is_some_and(|s| s.target == *target) {
                                ACCENT
                            } else {
                                Color32::DARK_GRAY
                            },
                        ),
                        egui::StrokeKind::Inside,
                    );
                    let accepts = |from: &GraphTarget| {
                        from.product == target.product
                            && target.index != from.index
                            && target.index != from.index + 1
                    };
                    if add
                        .dnd_hover_payload::<GraphTarget>()
                        .is_some_and(|from| accepts(&from))
                    {
                        painter.rect_stroke(
                            add_rect,
                            4.0,
                            Stroke::new(2.0, ACCENT),
                            egui::StrokeKind::Inside,
                        );
                    }
                    if let Some(from) = add
                        .dnd_release_payload::<GraphTarget>()
                        .filter(|from| accepts(from))
                    {
                        action = Some(GraphAction::Move {
                            from: (*from).clone(),
                            before: target.clone(),
                        });
                    }
                    if add
                        .on_hover_text(language.text("Insert route step"))
                        .clicked()
                    {
                        action = Some(GraphAction::Select(GraphSelection {
                            target: target.clone(),
                            insert: true,
                        }));
                    }
                    if node.kind != "output" {
                        let card = ui.interact(
                            cell,
                            ui.scope_id().with(("graph-step", target)),
                            egui::Sense::click_and_drag(),
                        );
                        card.dnd_set_drag_payload(target.clone());
                        if card.clicked() {
                            action = Some(GraphAction::Select(GraphSelection {
                                target: target.clone(),
                                insert: false,
                            }));
                        }
                        card.on_hover_cursor(egui::CursorIcon::Grab)
                            .on_hover_text(format!(
                                "{}\n{}{}",
                                node.label,
                                detail,
                                node.step
                                    .as_ref()
                                    .and_then(|step| step.issue.as_ref())
                                    .map_or(String::new(), |issue| format!(
                                        "\n{}",
                                        language.error(issue)
                                    ))
                            ));
                    }
                }
                let color = if node.step.as_ref().is_some_and(|step| step.issue.is_some()) {
                    WARN
                } else if node.kind == "output" {
                    ACCENT
                } else {
                    TEXT
                };
                let text = painter.with_clip_rect(cell.shrink(4.0 * scale));
                text.text(
                    cell.center_top() + vec2(0.0, 12.0) * scale,
                    Align2::CENTER_TOP,
                    &node.label,
                    FontId::proportional(13.0 * scale),
                    color,
                );
                text.text(
                    cell.center_bottom() - vec2(0.0, 9.0) * scale,
                    Align2::CENTER_BOTTOM,
                    &detail,
                    FontId::proportional(10.0 * scale),
                    Color32::LIGHT_GRAY,
                );
                if node.target.is_none() || node.kind == "output" {
                    ui.interact(cell, ui.scope_id().with(index), egui::Sense::hover())
                        .on_hover_text(format!("{}\n{detail}", node.label));
                }
            }
        });
    action
}

const NEW_TYPE: &str = ":new";

fn selected_type(id: &str) -> Option<String> {
    (id != NEW_TYPE && !id.is_empty()).then(|| id.to_owned())
}

fn material_selector(
    ui: &mut Ui,
    language: Language,
    title: &str,
    selected: &mut String,
    new_name: Option<&mut String>,
    options: &std::collections::BTreeMap<String, String>,
) {
    if new_name.is_none() && selected == NEW_TYPE {
        selected.clear();
    }
    let selected_label = if selected == NEW_TYPE {
        language.text("New material type…")
    } else if selected.is_empty() {
        language.text("Unspecified")
    } else {
        options
            .get(selected)
            .map_or(selected.as_str(), String::as_str)
    };
    egui::ComboBox::from_label(language.text(title))
        .selected_text(selected_label)
        .show_ui(ui, |ui| {
            ui.selectable_value(selected, String::new(), language.text("Unspecified"));
            for (id, label) in options {
                ui.selectable_value(selected, id.clone(), label)
                    .on_hover_text(id);
            }
            if new_name.is_some() {
                ui.selectable_value(
                    selected,
                    NEW_TYPE.into(),
                    language.text("New material type…"),
                );
            }
        });
    if selected == NEW_TYPE
        && let Some(name) = new_name
    {
        field(ui, language.text("New material name"), name);
    }
}

fn choose(ui: &mut Ui, id: &str, selected: &mut String, options: &[String]) -> bool {
    if selected.is_empty()
        && let Some(first) = options.first()
    {
        selected.clone_from(first);
    }
    let mut changed = false;
    egui::ComboBox::from_id_salt(id)
        .selected_text(if selected.is_empty() {
            "—"
        } else {
            selected.as_str()
        })
        .show_ui(ui, |ui| {
            for option in options {
                changed |= ui
                    .selectable_value(selected, option.clone(), option)
                    .changed();
            }
        });
    changed
}

fn buffer_accumulator(
    ui: &mut Ui,
    language: Language,
    project: &Project,
    selected: &mut Option<String>,
    expected: usize,
) {
    let mut accumulators: Vec<_> = project
        .parts
        .iter()
        .filter(|part| part.accumulator_capacity.is_some())
        .collect();
    accumulators.sort_by_key(|part| (&part.name, &part.id));
    let name = |part: &Part| {
        if accumulators
            .iter()
            .any(|other| other.id != part.id && other.name == part.name)
        {
            format!("{} · {}", part.name, part.id)
        } else {
            part.name.clone()
        }
    };
    let missing = language.text("Accumulator unavailable");
    form_row(ui, |ui| {
        ui.label(language.text("Testbed accumulator"));
        let label = selected.as_deref().map_or_else(
            || language.text("No link").into(),
            |id| {
                accumulators
                    .iter()
                    .find(|part| part.id == id)
                    .map_or_else(|| missing.into(), |part| name(part))
            },
        );
        egui::ComboBox::from_id_salt("output-accumulator")
            .selected_text(label)
            .show_ui(ui, |ui| {
                ui.selectable_value(selected, None, language.text("No link"));
                for part in &accumulators {
                    ui.selectable_value(selected, Some(part.id.clone()), name(part))
                        .on_hover_text(&part.id);
                }
            });
        if let Some(id) = selected {
            let capacity = accumulators
                .iter()
                .find(|part| part.id == *id)
                .and_then(|part| part.accumulator_capacity);
            if let Some(capacity) = capacity {
                let matches = usize::try_from(capacity) == Ok(expected);
                ui.colored_label(
                    if matches { ACCENT } else { WARN },
                    format!(
                        "{} · DES {} · {} {}",
                        language.text(if matches {
                            "Capacities match"
                        } else {
                            "Capacities differ"
                        }),
                        expected,
                        language.text("Stand"),
                        capacity,
                    ),
                );
            } else {
                ui.colored_label(
                    WARN,
                    language.text("Check the link to the testbed accumulator."),
                );
            }
        } else if accumulators.is_empty() {
            ui.small(language.text("Set up an accumulator in the testbed conveyor properties."));
        }
    });
}

fn choose_cell(
    ui: &mut Ui,
    id: &str,
    selected: &mut String,
    scenario: &des::Scenario,
    empty_label: &str,
) -> bool {
    let mut changed = false;
    egui::ComboBox::from_id_salt(id)
        .selected_text(if selected.is_empty() {
            empty_label
        } else {
            scenario.stage_name(selected)
        })
        .show_ui(ui, |ui| {
            changed |= ui
                .selectable_value(selected, String::new(), empty_label)
                .changed();
            for cell in &scenario.stages {
                changed |= ui
                    .selectable_value(selected, cell.id.clone(), cell.label())
                    .on_hover_text(&cell.id)
                    .changed();
            }
        });
    changed
}

fn field(ui: &mut Ui, label: &str, value: &mut String) {
    form_row(ui, |ui| {
        ui.label(label);
        ui.add(egui::TextEdit::singleline(value).desired_width(240.0));
    });
}

fn positive(ui: &mut Ui, value: &mut u64) {
    if *value == 0 {
        *value = 1;
    }
    ui.add(egui::DragValue::new(value).range(1..=u64::MAX));
}

fn nonempty(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty()).then(|| value.into())
}

fn number(value: &str) -> Option<Number> {
    nonempty(value).map(|value| match value.parse() {
        Ok(number) => Number::Fixed(number),
        Err(_) => Number::Expression(value),
    })
}

fn number_text(value: &Option<Number>) -> String {
    match value {
        Some(Number::Fixed(value)) => value.to_string(),
        Some(Number::Expression(value)) => value.clone(),
        None => String::new(),
    }
}
