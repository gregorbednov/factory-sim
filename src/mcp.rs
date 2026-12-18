use anyhow::Result;
use rmcp::{
    ErrorData, ServerHandler, ServiceExt,
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::{CallToolResult, ServerCapabilities, ServerConfig},
    tool, tool_handler, tool_router,
};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value as JsonValue, json};

use crate::{
    des, examples,
    exchange::{self, AssignmentRequest},
    experiment,
    project::{Project, Value},
    runtime::{Action, Handle, Session},
};

struct Server {
    handle: Option<Handle>,
    project: Option<Project>,
    tool_router: ToolRouter<Self>,
}

#[derive(Deserialize, JsonSchema)]
struct TagId {
    id: String,
}

#[derive(Deserialize, JsonSchema)]
struct TagWrite {
    id: String,
    /// A Boolean or an integer or floating-point number matching the actuator type.
    value: JsonValue,
}

#[derive(Deserialize, JsonSchema)]
struct Step {
    /// Number of fixed physical ticks while paused.
    ticks: u32,
}

#[derive(Deserialize, JsonSchema)]
struct ExampleRequest {
    id: String,
}

#[derive(Deserialize, JsonSchema)]
struct DesInput {
    /// Versioned DES scenario JSON object.
    scenario: JsonValue,
}

#[derive(Deserialize, JsonSchema)]
struct PlanningInput {
    scenario: JsonValue,
    #[serde(default)]
    preview: Option<des::planning::PreviewInput>,
}

#[derive(Deserialize, JsonSchema)]
struct DesRoute {
    scenario: JsonValue,
    product: String,
}

#[derive(Deserialize, JsonSchema)]
struct DesEdit {
    /// Omit to use the project's own plan or start a diagram on an unplanned testbed.
    scenario: Option<JsonValue>,
    /// Optional testbed with equipment and products. Defaults to the loaded project.
    scene: Option<JsonValue>,
    /// Ordered edits. Start with add_from_stand and equipment IDs, add_all_from_stand,
    /// or technology/start for an empty diagram.
    actions: Vec<des::Edit>,
}

#[derive(Deserialize, JsonSchema)]
struct RouteDeletePreview {
    scenario: JsonValue,
    /// Logical step ID, not a card ID.
    step: String,
}

#[derive(Deserialize, JsonSchema)]
struct RouteMigrationPreview {
    /// Exact source .factory archive, base64 encoded.
    factory_base64: String,
}

#[derive(Deserialize, JsonSchema)]
struct RouteMigrationApply {
    /// Exact source .factory archive, base64 encoded.
    factory_base64: String,
    /// SHA-256 reported by the corresponding preview.
    source_sha256: String,
}

#[derive(Deserialize, JsonSchema)]
struct DesEditStand {
    /// Scene JSON. Omit to use the loaded project's initial scene.
    scene: Option<JsonValue>,
    scenario: JsonValue,
    /// Ordered actions with kind: place, activate, or store_model.
    actions: Vec<des::StandEdit>,
}

#[derive(Deserialize, JsonSchema)]
struct RunDes {
    /// Versioned DES scenario JSON object.
    scenario: JsonValue,
    /// Include the complete model-time event log.
    #[serde(default)]
    events: bool,
    /// Include passport, summary and events CSV as strings ready to save.
    #[serde(default)]
    files: bool,
}

#[derive(Deserialize, JsonSchema)]
struct ExportAssignment {
    scenario: JsonValue,
    order: String,
    to_node: String,
    from_port: String,
    to_port: String,
    input_product: String,
    within_ms: u64,
}

#[derive(Deserialize, JsonSchema)]
struct ApplyObservations {
    scenario: JsonValue,
    observations: JsonValue,
    physical_node: String,
    node: String,
    operation: String,
    /// mean or sample. Omit for mean.
    mode: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct ApplyTransfer {
    scenario: JsonValue,
    feedback: JsonValue,
    /// Replication number, starting from one. Omit for the first replication.
    replication: Option<usize>,
}

#[derive(Deserialize, JsonSchema)]
struct SceneInput {
    /// Physical scene JSON object or exact JSON text. Omit to use the loaded scene.
    scene: Option<JsonValue>,
}

#[derive(Deserialize, JsonSchema)]
struct FsaInspectionInput {
    /// Project .factory archive as base64. Omit to inspect the loaded project.
    factory_base64: Option<String>,
    /// Inspect one sheet by ID (main or variant/<id>).
    sheet: Option<String>,
    /// Inspect one loop by stable ID. Omit when selecting a sheet.
    loop_id: Option<u32>,
}

#[derive(Deserialize, JsonSchema)]
struct FsaEditInput {
    /// Original project .factory archive as base64.
    factory_base64: String,
    /// Operations applied in order and validated as a single batch.
    actions: Vec<crate::project::diagram::DesignEdit>,
}

#[derive(Deserialize, JsonSchema)]
struct FsaSheetEditInput {
    /// Original project .factory archive as base64.
    factory_base64: String,
    /// Target sheet ID (main or variant/<id>).
    sheet: String,
    /// Operations applied to the target sheet and validated as one batch.
    actions: Vec<crate::project::diagram::SheetEdit>,
}

#[derive(Deserialize, JsonSchema)]
struct FsaCreateSheetInput {
    factory_base64: String,
    /// New variant ID, without the variant/ prefix.
    id: String,
    name: String,
    /// SPDS view. Omit when supplying a technology drawing kind.
    view: Option<crate::project::diagram::SpdsView>,
    /// Technology drawing kind (iso_pfd or iso_pid). Omit when supplying an SPDS view.
    technology: Option<crate::project::diagram::DiagramKind>,
    /// Circuit ID. Required with the structural view.
    circuit: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct FsaReviewInput {
    /// Project .factory archive as base64. Omit to review the loaded project.
    factory_base64: Option<String>,
    /// Review one SPDS sheet (main or variant/<id>). Omit to review all SPDS sheets.
    sheet: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct FsaExportInput {
    /// Project .factory archive as base64. Omit to publish the loaded project.
    factory_base64: Option<String>,
    /// Sheet IDs. An empty list selects all SPDS sheets.
    #[serde(default)]
    sheets: Vec<String>,
    #[serde(default)]
    language: crate::i18n::Language,
    /// Allow a marked draft when drawing checks are incomplete.
    #[serde(default)]
    draft: bool,
}

#[derive(Deserialize, JsonSchema)]
struct PhysicalInput {
    /// Physical scene JSON object or the exact JSON text. Omit to use the loaded scene.
    scene: Option<JsonValue>,
    /// Ordered array of actuator commands, or its exact JSON text.
    commands: Option<JsonValue>,
    ticks: u64,
    /// One seed per offline replication. Omit for the scene seed.
    #[serde(default)]
    seeds: Vec<u64>,
    #[serde(flatten)]
    execution: experiment::Execution,
}

#[derive(Deserialize, JsonSchema)]
struct ReplayAssignment {
    assignment: JsonValue,
    #[serde(flatten)]
    input: PhysicalInput,
}

type Reply = Result<CallToolResult, ErrorData>;

#[tool_router]
impl Server {
    fn new(handle: Option<Handle>, project: Option<Project>) -> Self {
        Self {
            handle,
            project,
            tool_router: Self::tool_router(),
        }
    }

    #[tool(description = "Read simulation state, guard conflicts, staff routes, exposed robot zones, positions, drivers and tags")]
    fn state(&self) -> Reply {
        encode(&*self.live_handle()?.snapshot())
    }

    #[tool(description = "List project tags, their roles, types, quality, and current values")]
    fn list_tags(&self) -> Reply {
        encode(&self.live_handle()?.snapshot().tags)
    }

    #[tool(description = "Read the tag with the given stable ID")]
    fn read_tag(&self, Parameters(args): Parameters<TagId>) -> Reply {
        let snapshot = self.live_handle()?.snapshot();
        let tag = snapshot
            .tags
            .get(&args.id)
            .ok_or_else(|| ErrorData::invalid_params(format!("unknown tag {}", args.id), None))?;
        encode(tag)
    }

    #[tool(description = "Set an actuator tag with a Boolean or a typed number")]
    fn set_actuator(&self, Parameters(args): Parameters<TagWrite>) -> Reply {
        let value = serde_json::from_value::<Value>(args.value)
            .map_err(|err| ErrorData::invalid_params(err.to_string(), None))?;
        self.apply(Action::Write(vec![(args.id, value)]))
    }

    #[tool(description = "Start real-time simulation")]
    fn start(&self) -> Reply {
        self.apply(Action::Run)
    }

    #[tool(description = "Pause physical time")]
    fn pause(&self) -> Reply {
        self.apply(Action::Pause)
    }

    #[tool(description = "Reset project bodies and commands, and pause physical time")]
    fn reset(&self) -> Reply {
        self.apply(Action::Reset)
    }

    #[tool(description = "Advance the paused physical scene by a given number of fixed ticks")]
    fn step(&self, Parameters(args): Parameters<Step>) -> Reply {
        self.apply(Action::Step(args.ticks))
    }

    #[tool(description = "Read the physical project loaded at MCP startup")]
    fn physical_project(&self) -> Reply {
        encode(self.project.as_ref().ok_or_else(no_scene)?)
    }

    #[tool(
        description = "List built-in production models, physical scenes, equipment and command scripts"
    )]
    fn list_examples(&self) -> Reply {
        let examples: Vec<_> = examples::catalog()
            .map(
                |(kind, example)| json!({ "id": example.id, "kind": kind, "title": example.title }),
            )
            .collect();
        encode(&json!({ "examples": examples }))
    }

    #[tool(description = "Read a built-in example by ID, including its JSON document")]
    fn get_example(&self, Parameters(args): Parameters<ExampleRequest>) -> Reply {
        let (kind, example) = examples::catalog()
            .find(|(_, example)| example.id == args.id)
            .ok_or_else(|| {
                ErrorData::invalid_params(format!("unknown example {}", args.id), None)
            })?;
        let content = serde_json::from_str::<JsonValue>(example.json).map_err(invalid)?;
        encode(&json!({ "id": example.id, "kind": kind, "content": content }))
    }

    #[tool(
        description = "List editable planning inputs and duration units, or preview a distribution or numeric series. Apply with des_edit planning_value."
    )]
    fn des_planning(&self, Parameters(args): Parameters<PlanningInput>) -> Reply {
        let editor = des::Editor::parse(&json_input(&args.scenario)).map_err(invalid)?;
        encode(&des::planning::inspect(&editor.scenario, args.preview).map_err(invalid)?)
    }

    #[tool(description = "Validate a discrete-event production scenario")]
    fn des_validate(&self, Parameters(args): Parameters<DesInput>) -> Reply {
        let scenario = des::Scenario::parse(&args.scenario.to_string()).map_err(invalid)?;
        encode(
            &json!({ "name": scenario.name, "stages": scenario.stages.len(), "orders": scenario.orders.len() }),
        )
    }

    #[tool(
        description = "Read the route graph for a product, including independent component branches and eligible equipment"
    )]
    fn des_route(&self, Parameters(args): Parameters<DesRoute>) -> Reply {
        let editor = des::Editor::parse(&json_input(&args.scenario)).map_err(invalid)?;
        encode(&editor.graph(&args.product).map_err(invalid)?)
    }

    #[tool(
        description = "List unified route steps, graphical cards, hidden objects and legacy route IDs"
    )]
    fn des_routes(&self, Parameters(args): Parameters<DesInput>) -> Reply {
        let editor = des::Editor::parse(&json_input(&args.scenario)).map_err(invalid)?;
        encode(&editor.routes().map_err(invalid)?)
    }

    #[tool(description = "Preview dependencies affected by deleting a logical object from Routes")]
    fn des_route_delete_preview(&self, Parameters(args): Parameters<RouteDeletePreview>) -> Reply {
        let editor = des::Editor::parse(&json_input(&args.scenario)).map_err(invalid)?;
        encode(&editor.route_delete_impact(&args.step).map_err(invalid)?)
    }

    #[tool(
        description = "Preview safe conversion of an exact legacy .factory archive without modifying it"
    )]
    fn des_route_migration_preview(
        &self,
        Parameters(args): Parameters<RouteMigrationPreview>,
    ) -> Reply {
        use base64::{Engine as _, engine::general_purpose::STANDARD};
        let bytes = STANDARD.decode(args.factory_base64).map_err(invalid)?;
        encode(&des::technology::route_migration::preview_route_migration(&bytes).map_err(invalid)?)
    }

    #[tool(
        description = "After preview and confirmation, return a separate converted .factory archive as base64"
    )]
    fn des_route_migration_apply(
        &self,
        Parameters(args): Parameters<RouteMigrationApply>,
    ) -> Reply {
        use base64::{Engine as _, engine::general_purpose::STANDARD};
        let bytes = STANDARD.decode(args.factory_base64).map_err(invalid)?;
        let updated =
            des::technology::route_migration::apply_route_migration(&bytes, &args.source_sha256)
                .map_err(invalid)?;
        encode(&json!({ "factory_base64": STANDARD.encode(updated) }))
    }

    #[tool(
        description = "Apply typed production edits, including technology material and route-view actions"
    )]
    fn des_edit(&self, Parameters(args): Parameters<DesEdit>) -> Reply {
        let scene: Option<Project> = args
            .scene
            .as_ref()
            .map(|scene| serde_json::from_str(&json_input(scene)))
            .transpose()
            .map_err(invalid)?;
        let project = scene.as_ref().or(self.project.as_ref());
        let mut editor = if let Some(scenario) = args.scenario {
            des::Editor::parse(&json_input(&scenario)).map_err(invalid)?
        } else if let Some(plan) = project.and_then(|p| p.production_model.as_ref()) {
            des::Editor {
                scenario: plan.clone(),
            }
        } else if args.actions.first().is_some_and(des::Edit::starts_diagram) {
            des::Editor::parse(&des::Editor::empty_technology("New model")).map_err(invalid)?
        } else {
            return Err(invalid("Provide a scenario or start a technology diagram"));
        };
        for action in args.actions {
            editor
                .apply_with_project(action, project)
                .map_err(invalid)?;
        }
        encode(&editor.scenario)
    }

    #[tool(
        description = "Place equipment, activate recipes, or store the DES draft; return a revised testbed project"
    )]
    fn des_edit_stand(&self, Parameters(args): Parameters<DesEditStand>) -> Reply {
        let mut scene: Project = match args.scene {
            Some(scene) => serde_json::from_str(&json_input(&scene)).map_err(invalid)?,
            None => self.project.clone().ok_or_else(no_scene)?,
        };
        let editor = des::Editor::parse(&json_input(&args.scenario)).map_err(invalid)?;
        for action in args.actions {
            action.apply(&mut scene, &editor).map_err(invalid)?;
        }
        scene.validate().map_err(invalid)?;
        encode(&scene)
    }

    #[tool(
        description = "Run DES offline and return its summary, with optional events and downloadable artifacts"
    )]
    async fn des_run(&self, Parameters(args): Parameters<RunDes>) -> Reply {
        offline(move || {
            let scenario = des::Scenario::parse(&args.scenario.to_string())?;
            let run = des::run(&scenario)?;
            let mut result = json!({ "run_id": run.run_id, "summary": run.summary });
            if args.events {
                result["events"] = serde_json::to_value(&run.events)?;
            }
            if args.files {
                result["files"] = serde_json::to_value(run.files()?)?;
            }
            Ok(result)
        })
        .await
    }

    #[tool(
        description = "Export a fixed DES handoff for one order and its planned receiving machine"
    )]
    async fn des_export_assignment(&self, Parameters(args): Parameters<ExportAssignment>) -> Reply {
        offline(move || {
            let scenario = des::Scenario::parse(&args.scenario.to_string())?;
            exchange::export_assignment(
                &des::run(&scenario)?,
                AssignmentRequest {
                    instance: &args.order,
                    to_node: &args.to_node,
                    from_port: &args.from_port,
                    to_port: &args.to_port,
                    input_product: &args.input_product,
                    within_ms: args.within_ms,
                },
            )
        })
        .await
    }

    #[tool(
        description = "Create a revised DES scenario using measured physical operation durations"
    )]
    async fn des_apply_observations(
        &self,
        Parameters(args): Parameters<ApplyObservations>,
    ) -> Reply {
        offline(move || {
            let scenario = des::Scenario::parse(&args.scenario.to_string())?;
            let observed = des::ObservationFile::parse(&args.observations.to_string())?;
            des::apply_observations(
                &scenario,
                observed,
                args.physical_node,
                &args.node,
                &args.operation,
                args.mode.as_deref().unwrap_or("mean").parse()?,
            )
        })
        .await
    }

    #[tool(
        description = "Return a revised DES scenario and before/after comparison from a confirmed physical handoff"
    )]
    async fn des_apply_transfer(&self, Parameters(args): Parameters<ApplyTransfer>) -> Reply {
        offline(move || {
            let scenario = des::Scenario::parse(&args.scenario.to_string())?;
            let feedback = exchange::Feedback::parse(&args.feedback.to_string())?;
            exchange::apply_feedback(&scenario, &feedback, args.replication.unwrap_or(1))
        })
        .await
    }

    #[tool(description = "Inspect automation diagram sheets, loops, process mounting positions and binding diagnostics for the loaded project")]
    fn fsa_inspect(&self, Parameters(args): Parameters<FsaInspectionInput>) -> Reply {
        use base64::{Engine as _, engine::general_purpose::STANDARD};

        let supplied = args
            .factory_base64
            .as_ref()
            .map(|encoded| {
                let bytes = STANDARD.decode(encoded).map_err(invalid)?;
                Project::from_factory(&bytes).map_err(invalid)
            })
            .transpose()?;
        let project = supplied
            .as_ref()
            .or(self.project.as_ref())
            .ok_or_else(no_scene)?;
        let inspection =
            crate::project::diagram::inspect(project, args.sheet.as_deref(), args.loop_id)
                .map_err(invalid)?;
        // Keep the drawing coordinates identical to the CLI's JSON output.
        // Serializing directly into a Value widens f32 coordinates before rounding.
        let value = serde_json::to_vec(&inspection).and_then(|json| serde_json::from_slice(&json));
        value
            .map(CallToolResult::structured)
            .map_err(|err| ErrorData::internal_error(err.to_string(), None))
    }

    #[tool(description = "Apply a batch of typed FSA edits and return the revised .factory archive")]
    fn fsa_edit(&self, Parameters(args): Parameters<FsaEditInput>) -> Reply {
        use base64::{Engine as _, engine::general_purpose::STANDARD};

        let bytes = STANDARD.decode(args.factory_base64).map_err(invalid)?;
        let edited = crate::project::diagram::edit_archive(&bytes, args.actions)
            .map_err(|error| invalid(format!("{error:#}")))?;
        encode(&json!({"factory_base64": STANDARD.encode(edited)}))
    }

    #[tool(description = "Edit positions, signal routes, scope and continuations on one SPDS sheet")]
    fn fsa_edit_sheet(&self, Parameters(args): Parameters<FsaSheetEditInput>) -> Reply {
        use base64::{Engine as _, engine::general_purpose::STANDARD};

        let bytes = STANDARD.decode(args.factory_base64).map_err(invalid)?;
        let edited = crate::project::diagram::edit_sheet_archive(&bytes, &args.sheet, args.actions)
            .map_err(|error| invalid(format!("{error:#}")))?;
        encode(&json!({"factory_base64": STANDARD.encode(edited)}))
    }

    #[tool(description = "Create an SPDS sheet or technology drawing and return the revised .factory archive")]
    fn fsa_create_sheet(&self, Parameters(args): Parameters<FsaCreateSheetInput>) -> Reply {
        use base64::{Engine as _, engine::general_purpose::STANDARD};

        let bytes = STANDARD.decode(args.factory_base64).map_err(invalid)?;
        let edited = crate::project::diagram::create_sheet_archive(
            &bytes, &args.id, &args.name, args.view, args.technology, args.circuit.as_deref(),
        )
            .map_err(invalid)?;
        encode(&json!({"factory_base64": STANDARD.encode(edited)}))
    }

    #[tool(description = "Review composed SPDS sheets for layout findings and pending engineer checks")]
    fn fsa_review(&self, Parameters(args): Parameters<FsaReviewInput>) -> Reply {
        use base64::{Engine as _, engine::general_purpose::STANDARD};

        let supplied = args.factory_base64.as_ref().map(|encoded| {
            let bytes = STANDARD.decode(encoded).map_err(invalid)?;
            Project::from_factory(&bytes).map_err(invalid)
        }).transpose()?;
        let project = supplied.as_ref().or(self.project.as_ref()).ok_or_else(no_scene)?;
        encode(&crate::project::diagram::review(project, args.sheet.as_deref()).map_err(invalid)?)
    }

    #[tool(description = "Publish selected FSA sheets as vector PDF. Return the report and PDF as base64 when checks pass or a draft is requested.")]
    fn fsa_export(&self, Parameters(args): Parameters<FsaExportInput>) -> Reply {
        use base64::{Engine as _, engine::general_purpose::STANDARD};

        let supplied = args.factory_base64.as_ref().map(|encoded| {
            let bytes = STANDARD.decode(encoded).map_err(invalid)?;
            Project::from_factory(&bytes).map_err(invalid)
        }).transpose()?;
        let project = supplied.as_ref().or(self.project.as_ref()).ok_or_else(no_scene)?;
        let release = crate::fsa_release::export(project, &args.sheets, args.language, args.draft)
            .map_err(invalid)?;
        encode(&json!({
            "report": release.report,
            "pdf_base64": release.pdf.map(|pdf| STANDARD.encode(pdf)),
        }))
    }

    #[tool(description = "List FSA quantity codes, instrument symbols and process equipment designations with connection sides")]
    fn fsa_catalog(&self) -> Reply {
        encode(&crate::project::diagram::notation_catalog())
    }


    #[tool(description = "Validate a physical project and report object, port and tag counts, guard conflicts, staff routes and perimeter exposure")]
    fn physical_validate(&self, Parameters(args): Parameters<SceneInput>) -> Reply {
        let provided;
        let project = if let Some(scene) = &args.scene {
            provided = serde_json::from_str::<Project>(&json_input(scene)).map_err(invalid)?;
            &provided
        } else {
            self.project.as_ref().ok_or_else(no_scene)?
        };
        project.validate().map_err(invalid)?;
        encode(&json!({
            "name": project.name,
            "parts": project.parts.len(),
            "stand_checks": crate::sim::stand_checks(project),
            "tags": project.tags().len(),
            "material_ports": project.materials.ports.len(),
            "material_links": project.materials.links.len(),
        }))
    }

    #[tool(description = "Replay physical replications offline and return machine operation times")]
    async fn physical_observe(&self, Parameters(args): Parameters<PhysicalInput>) -> Reply {
        let (scene, script) = self.physical_inputs(&args)?;
        offline(move || {
            experiment::observe(&scene, script.as_deref(), args.ticks, &args.seeds, args.execution)
        })
        .await
    }

    #[tool(
        description = "Trace confirmed physical material transfers offline and return the report and journal CSV"
    )]
    async fn physical_trace_transfers(&self, Parameters(args): Parameters<PhysicalInput>) -> Reply {
        let (scene, script) = self.physical_inputs(&args)?;
        offline(move || {
            let report = experiment::trace_transfers(
                &scene,
                script.as_deref(),
                args.ticks,
                &args.seeds,
                args.execution,
            )?;
            Ok(json!({ "events_csv": report.events_csv()?, "report": report }))
        })
        .await
    }

    #[tool(
        description = "Replay a fixed DES assignment on a physical scene and return readiness, receipt and deadline outcomes"
    )]
    async fn physical_replay_assignment(
        &self,
        Parameters(args): Parameters<ReplayAssignment>,
    ) -> Reply {
        let (scene, script) = self.physical_inputs(&args.input)?;
        offline(move || {
            let assignment = exchange::Assignment::parse(&args.assignment.to_string())?;
            experiment::replay_assignment(
                assignment,
                &scene,
                script.as_deref(),
                args.input.ticks,
                &args.input.seeds,
                args.input.execution,
            )
        })
        .await
    }

    fn physical_inputs(&self, args: &PhysicalInput) -> Result<(String, Option<String>), ErrorData> {
        let scene = match &args.scene {
            Some(scene) => json_input(scene),
            None => serde_json::to_string(self.project.as_ref().ok_or_else(no_scene)?)
                .map_err(invalid)?,
        };
        Ok((scene, args.commands.as_ref().map(json_input)))
    }

    fn live_handle(&self) -> Result<&Handle, ErrorData> {
        self.handle.as_ref().ok_or_else(no_scene)
    }

    fn apply(&self, action: Action) -> Reply {
        self.live_handle()?
            .execute(action)
            .map_err(|err| ErrorData::invalid_params(err.to_string(), None))?;
        let snapshot = self.live_handle()?.snapshot();
        Ok(CallToolResult::structured(
            json!({ "running": snapshot.running, "tick": snapshot.tick }),
        ))
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build()).with_instructions(
            "FactorySim provides offline DES and physical experiments, and live controls when a scene is loaded. Obtain a built-in input with list_examples and get_example. Use stable tag IDs returned by list_tags.",
        )
    }
}

fn encode<T: serde::Serialize>(value: &T) -> Reply {
    serde_json::to_value(value)
        .map(CallToolResult::structured)
        .map_err(|err| ErrorData::internal_error(err.to_string(), None))
}

fn json_input(value: &JsonValue) -> String {
    match value {
        JsonValue::String(text) => text.clone(),
        other => other.to_string(),
    }
}

fn no_scene() -> ErrorData {
    ErrorData::invalid_params(
        "no physical scene is loaded; supply a scene or start MCP with a project",
        None,
    )
}

fn invalid(error: impl std::fmt::Display) -> ErrorData {
    ErrorData::invalid_params(error.to_string(), None)
}

async fn offline<T>(job: impl FnOnce() -> Result<T> + Send + 'static) -> Reply
where
    T: serde::Serialize + Send + 'static,
{
    let value = tokio::task::spawn_blocking(job)
        .await
        .map_err(|error| ErrorData::internal_error(error.to_string(), None))?
        .map_err(invalid)?;
    encode(&value)
}

pub fn run(project: Option<Project>, io: bool) -> Result<()> {
    let session = project
        .clone()
        .map(|project| Session::new(project, io))
        .transpose()?;
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(async {
        let handle = session
            .as_ref()
            .map(|session| session.runtime.handle.clone());
        let server = Server::new(handle, project)
            .serve(rmcp::transport::stdio())
            .await?;
        server.waiting().await?;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn planning_preview_returns_a_law_accepted_by_des_edit() -> Result<()> {
        let server = Server::new(None, None);
        let scenario: JsonValue = serde_json::from_str(include_str!(concat!(
            env!("OUT_DIR"),
            "/des-line.planning.json"
        )))?;
        let target = json!({"field":"scrap","node":"m1","operation":"cut"});
        let args = serde_json::from_value(json!({
            "scenario":scenario, "preview":{"target":target,"request":{"series":"5\n5\n20"}}
        }))?;
        let preview = server
            .des_planning(Parameters(args))
            .unwrap()
            .structured_content
            .unwrap();
        assert_eq!(preview["mean"], 10.0);
        let edit = serde_json::from_value(json!({
            "scenario":scenario, "actions":[{"kind":"planning_value","target":target,"law":preview["law"]}]
        }))?;
        let updated = server
            .des_edit(Parameters(edit))
            .unwrap()
            .structured_content
            .unwrap();
        assert_eq!(updated["random_inputs"][0]["law"], preview["law"]);
        Ok(())
    }

    #[test]
    fn stand_start_uses_loaded_project_and_rejects_missing_equipment() -> Result<()> {
        let project = Project::from_factory(include_bytes!("../examples/production-cell.factory"))?;
        let server = Server::new(None, Some(project));
        let validation = server.physical_validate(Parameters(SceneInput { scene: None })).unwrap();
        let report = &validation.structured_content.unwrap()["stand_checks"];
        assert_eq!(report["tunnels"].as_array().unwrap().len(), 3);
        assert_eq!(report["conflicts"], json!([]));
        assert_eq!(report["exposed_robots"], json!([]));
        assert_eq!(report["routes"].as_array().unwrap().len(), 4);
        let request = |id: &str| {
            serde_json::from_value::<DesEdit>(json!({
                "actions": [{"kind": "add_from_stand", "equipment": [id]}]
            }))
        };
        let result = server.des_edit(Parameters(request("cnc")?)).unwrap();
        let content = result.structured_content.unwrap();
        let nodes = content["technology"]["nodes"].as_array().unwrap();
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0]["equipment"], "cnc");
        assert!(server.des_edit(Parameters(request("missing")?)).is_err());
        assert!(server.project.as_ref().unwrap().production_model.is_none());
        Ok(())
    }
}
