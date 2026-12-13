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
struct DesRoute {
    scenario: JsonValue,
    product: String,
}

#[derive(Deserialize, JsonSchema)]
struct DesEdit {
    scenario: JsonValue,
    /// Ordered actions with kind: technology, product, supply, component, stage, save_stage, operation,
    /// assign, unassign, step, insert_step, move_step, remove_step, order, remove_order, or stock.
    actions: Vec<des::Edit>,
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

    #[tool(description = "Read simulation state, positions, driver state, and the current tags")]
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

    #[tool(description = "List built-in production models, physical scenes, equipment and command scripts")]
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

    #[tool(description = "Apply production editor actions and return the updated scenario draft")]
    fn des_edit(&self, Parameters(args): Parameters<DesEdit>) -> Reply {
        let mut editor = des::Editor::parse(&json_input(&args.scenario)).map_err(invalid)?;
        for action in args.actions {
            editor.apply(action).map_err(invalid)?;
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

    #[tool(description = "Validate a physical project and report its object, port and tag counts")]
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
