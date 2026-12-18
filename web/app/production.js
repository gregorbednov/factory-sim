const revision = new URL(import.meta.url).search;
const { mountInputs,formatDuration } = await import("./planning-inputs.js"+revision);
const { showTravelTimes,mountTravelReview }=await import("./transfer-review.js"+revision);
const { mountMeasurementReview } = await import("./measurement-review.js" + revision);
const { mountAdmission } = await import("./admission.js" + revision);
const { mountOptimizer, dispatchLabel } = await import("./optimization.js" + revision);
const { mountRouteEditor } = await import("./route-editor.js" + revision);
const { loadEngine } = await import("./engine.js" + revision);
const byId = (id) => document.getElementById(id);
const scenario = byId("scenario");
const pageSize = 12;
const time = new Intl.NumberFormat("ru", { maximumFractionDigits: 3 });
const runs = [];
let savedExperiments = [],
  savedExperimentCount = 0,
  currentExperiment,
  inputAssignment,
  inputCommands;
export function projectExperiments() {
  return savedExperiments;
}
export function restoreArchivedExperiments(records) {
  savedExperiments = records;
  savedExperimentCount = records.length;
  refreshExperimentLibrary();
}
function refreshExperimentLibrary() {
  const list = byId("saved-experiment");
  list.replaceChildren(
    new Option("Выберите эксперимент", ""),
    ...savedExperiments.map((r, i) => new Option(r.name + " · " + r.line, String(i)))
  );
  byId("experiment-name").value = currentExperiment?.name ?? "";
  byId("repeat-experiment").checked = false;
  byId("repeat-experiment").disabled = !currentExperiment?.scene;
  updateSaveExperiment();
}
function updateSaveExperiment() {
  const name = byId("experiment-name").value.trim();
  const copy = currentExperiment && { ...currentExperiment, name };
  byId("export-experiment").disabled = !copy || !name;
  byId("keep-experiment").disabled =
    !copy || !name || savedExperiments.some((e) => JSON.stringify(e) === JSON.stringify(copy));
}
function reviewSaved(record) {
  byId("experiment-source").value = "current";
  byId("experiment-source").dispatchEvent(new Event("change"));
  currentExperiment = record;
  byId("capture").value = record.mode;
  byId("capture").dispatchEvent(new Event("change"));
  byId("ticks").value = record.ticks;
  byId("seeds").value = record.seeds.join(",");
  const r = record.results;
  observations = undefined;
  byId("observations-state").textContent = "Наблюдения не загружены";
  transferTimes = r["transfer-times.json"] ?? [];
  byId("review-observations").hidden = !r["physical-observations.factory"];
  byId("save-observations").disabled = !r["physical-observations.factory"];
  byId("save-observations").onclick = null;
  experimentDownloads = {};
  byId("feedback-latest").checked = false;
  updateFeedbackState();
  for (const id of [
    "save-transfers",
    "save-transfer-events",
    "save-feedback",
    "save-revision",
    "save-comparison"
  ]) {
    byId(id).hidden = true;
    byId(id).onclick = null;
  }
  if (r["physical-observations.factory"]) {
    const text = JSON.stringify(r["physical-observations.factory"]);
    setObservations(text);
    byId("save-observations").onclick = () => download(text, "physical-observations.json");
  } else measureReview.refresh();
  if (r["material-transfers.factory"])
    rememberDownload(
      "save-transfers",
      JSON.stringify(r["material-transfers.factory"]),
      "material-transfers.json"
    );
  if (r["material-transfer-events.csv"])
    rememberDownload(
      "save-transfer-events",
      r["material-transfer-events.csv"],
      "material-transfer-events.csv",
      "text/csv"
    );
  if (r["transfer-feedback.factory"])
    rememberDownload(
      "save-feedback",
      JSON.stringify(r["transfer-feedback.factory"]),
      "transfer-feedback.json"
    );
  paintTransferTimes();
  refreshExperimentLibrary();
  status("physics-status", "Открыт эксперимент · " + record.name);
}
byId("saved-experiment").onchange = (e) => {
  if (e.target.value !== "") reviewSaved(savedExperiments[Number(e.target.value)]);
};
byId("experiment-name").oninput = updateSaveExperiment;
byId("repeat-experiment").onchange = () => byId("capture").dispatchEvent(new Event("change"));
byId("keep-experiment").onclick = () => {
  currentExperiment = { ...currentExperiment, name: byId("experiment-name").value.trim() };
  savedExperiments = [...savedExperiments, currentExperiment];
  refreshExperimentLibrary();
  refreshDraftStatus();
  status("physics-status", "Эксперимент добавлен в проект · " + currentExperiment.name);
};
byId("export-experiment").onclick = () =>
  download(
    JSON.stringify({ ...currentExperiment, name: byId("experiment-name").value.trim() }),
    "experiment.factory"
  );
export async function importFactoryInput(kind, value, name) {
  if (kind === "experiment") {
    reviewSaved(value);
    return;
  }
  if (kind === "commands") {
    inputCommands = JSON.stringify(value);
    byId("experiment-script").value = "file";
    byId("commands").value = "";
    byId("experiment-script").dispatchEvent(new Event("change"));
  } else if (kind === "assignment") {
    inputAssignment = JSON.stringify(value);
    byId("capture").value = "assignment";
    byId("capture").dispatchEvent(new Event("change"));
    byId("assignment-file").required = false;
  } else {
    const key = {
      observations: "physical-observations.factory",
      transfers: "material-transfers.factory",
      feedback: "transfer-feedback.factory"
    }[kind];
    if (!key) throw new Error("Неизвестный тип документа");
    const results = { [key]: value };
    if (kind === "transfers")
      results["transfer-times.json"] = JSON.parse(
        (await loadEngine()).factory_transfer_times(JSON.stringify(value))
      );
    reviewSaved({
      name,
      line: "",
      mode: { transfers: "transfers", observations: "durations", feedback: "assignment" }[kind],
      ticks: value.horizon_ticks ?? 7200,
      seeds: [],
      results
    });
  }
  status("physics-status", "Открыт файл · " + name);
}

const eventLabels = {
  setup_started:"Переналадка начата",setup_finished:"Переналадка завершена",waiting_operator:"Ожидание оператора",waiting_technician:"Ожидание наладчика",waiting_maintenance:"Плановое ТО",operation_resumed:"Обработка продолжена",repair_started:"Начало ремонта",
  maintenance_started: "Начало ТО", maintenance_finished: "Завершение ТО",
  machine_failed: "Отказ центра", repair_finished: "Ремонт завершён",
  finished: "Выпуск завершён",
  released: "Задание поступило",
  delivered_to_inventory: "Компонент поступил",
  component_released: "Задание на компонент создано",
  component_completed: "Компонент выпущен",
  component_scrap: "Компонент забракован",
  component_consumed: "Компонент списан",
  material_accepted: "Принято узлом",
  operation_started: "Обработка началась",
  operation_completed: "Обработка завершена",
  ready_for_transfer: "Готово к передаче",
  blocked: "Узел заблокирован",
  unblocked: "Узел освобождён",
  supply_arrived: "Партия заготовок поступила",
  supply_delayed: "Поставка задержана",
  route_shortage: "Остановка ветви из-за недостающей детали",
  buffer_released: "Выход из накопителя",
  buffer_accepted: "Принято буфером",
  good_output: "Годный выпуск",
  scrap: "Брак",
};
const stateLabels = {
  not_released: "не поступило",
  processing: "в обработке",
  in_process: "в работе",
  blocked: "станок заблокирован",
  source_queue: "входная очередь",
  buffer_queue: "в буфере",
};

const desJobs = new Map();
const parallelDesRuns = 2;
let nextDesNumber = 1;
let activeWorker;
let task;
let observations;
let transferTimes = [];
let experimentDownloads = {};
let previousScenario;
let appliedScenario;
let page = 0;
let reportPage = "overview";
let measurementPage = "binding-panel";
let lastHorizon = 60000;
let currentScene;
let currentStand;
let addMissingStandEquipment;
let savedScenario = "";
let projectHistory;
let flushSceneHistory;
let lastScenario = "";

export function connectProjectHistory(history, flushScene) {
  projectHistory = history;
  flushSceneHistory = flushScene;
}

export function restoreHistoryModel(text) {
  routeEditor.restoreGraph();
  setScenario(text, false, false);
}

function trackScenario(value) {
  if (projectHistory && value !== lastScenario) {
    flushSceneHistory?.();
    projectHistory.record_model(lastScenario, value);
  }
  lastScenario = value;
}

function refreshDraftStatus() {
  const dirty = hasUnsavedDraft();
  if (dirty) window.addEventListener("beforeunload", protectDraft);
  else window.removeEventListener("beforeunload", protectDraft);
  document.dispatchEvent(new CustomEvent("production-draft-change", {detail: dirty}));
}

function protectDraft(event) {
  event.preventDefault();
  event.returnValue = true;
}

function markScenarioSaved() {
  savedScenario = scenario.value;
  refreshDraftStatus();
}

export function hasUnsavedDraft() {
  return scenario.value !== savedScenario || savedExperiments.length!==savedExperimentCount;
}

export function draftForProject(includeCurrent) {
  return (includeCurrent || scenario.value !== savedScenario) && scenario.value.trim() ? scenario.value : undefined;
}

export function projectSaved() {
  savedExperimentCount=savedExperiments.length;
  markScenarioSaved();
}

export function hasPendingCalculation() {
  return Boolean(task) || desJobs.size > 0 || optimizer.running() || admission.running();
}

export function captureProjectModel() {
  return {standStart:routeEditor.captureStart(), savedExperiments, savedExperimentCount, currentExperiment, inputAssignment,inputCommands, draft: scenario.value, saved: savedScenario, optimization:optimizer.capture(), admission:admission.capture(), runs: [...runs], nextDesNumber, observations, transferTimes, experimentDownloads,
    standSettings: {source:byId("experiment-source").value,script:byId("experiment-script").value,capture:byId("capture").value,seeds:byId("seeds").value,ticks:byId("ticks").value},
    previousScenario, appliedScenario, page, reportPage, measurementPage, lastHorizon,
    compactReport: byId("show-report").getAttribute("aria-pressed") === "true", selectedRun: byId("runs").value,
    feedback: byId("scenario-status").firstChild?.textContent ?? "",
    feedbackError: byId("scenario-status").classList.contains("error")};
}

export function restoreProjectModel(model) {
  byId("experiment-target").hidden = true;
  savedExperiments=model.savedExperiments??[]; savedExperimentCount=model.savedExperimentCount??savedExperiments.length;
  currentExperiment=model.currentExperiment; inputAssignment=model.inputAssignment;inputCommands=model.inputCommands;
  refreshExperimentLibrary();
  ({previousScenario, appliedScenario, page} = model);
  reportPage = model.reportPage ?? "overview";
  lastHorizon = model.lastHorizon ?? 60000;
  routeEditor.reset(model.standStart);
  setScenario(model.draft, true);
  optimizer.restore(model.optimization);
  admission.restore(model.admission);
  savedScenario = model.saved;
  refreshDraftStatus();
  runs.splice(0, runs.length, ...model.runs);
  nextDesNumber = model.nextDesNumber ?? runs.length + 1;
  byId("runs").replaceChildren(...runs.map((run, index) => new Option(run.label, String(index))));
  byId("runs").value = model.selectedRun;
  if (runs.length && byId("runs").selectedIndex < 0) byId("runs").selectedIndex = 0;
  byId("results").hidden = !runs.length;
  showCompactReport(model.compactReport ?? Boolean(runs.length));
  byId("no-des-results").hidden = Boolean(runs.length);
  showAssignmentChoices();
  if (runs.length) showRun();
  for(const id of ["experiment-scene","commands","assignment-file","transfer-feedback-file"])byId(id).value="";
  status("comparison-status");
  status("travel-status");
  byId("experiment-source").value=model.standSettings?.source??"current";
  byId("experiment-script").value=model.standSettings?.script??"file";
  byId("capture").value=model.standSettings?.capture??"durations";
  byId("seeds").value=model.standSettings?.seeds??"";
  byId("ticks").value=model.standSettings?.ticks??"7200";
  for(const id of ["experiment-source","experiment-script","capture"])byId(id).dispatchEvent(new Event("change"));
  for(const id of ["save-transfers","save-transfer-events","save-feedback","save-revision","save-comparison"]){byId(id).hidden=true;byId(id).onclick=null;}
  experimentDownloads={};
  byId("feedback-latest").checked = false;
  for(const [id,entry] of Object.entries(model.experimentDownloads??{})) rememberDownload(id,...entry);
  byId("measurement-line").value="current";
  byId("measurement-name").value="Вариант по замерам";
  observations = undefined;
  transferTimes = model.transferTimes ?? [];
  paintTransferTimes();
  byId("observations").value = "";
  byId("review-observations").hidden = !model.observations;
  status("physics-status");status("binding-status");
  byId("review-orders").hidden=true;
  byId("save-observations").disabled = !model.observations;
  byId("save-observations").onclick = model.observations
    ? () => download(model.observations, "physical-observations.json") : null;
  if (model.observations) setObservations(model.observations);
  else measureReview.refresh();
  updateFeedbackState();
  selectMeasurement(model.measurementPage ?? "binding-panel");
  if (model.feedbackError && model.feedback) modelError(model.feedback, scenario.value);
  else status("scenario-status", model.feedback);
}

export function openProjectModel(project, fallback, engine) {
  const initial=project.production_model ?? (fallback && JSON.parse(fallback));
  if (initial && !initial.planning_origin) {
    const origin = initial.technology?.workplace?.clock?.start ?? project.production?.start;
    if (origin) initial.planning_origin = origin;
  }
  let draft=initial ? JSON.stringify(initial,null,2) : fallback;
  let preset = project.production_model?.optimization_preset;
  let feedback = "";
  // Keep archived runs unchanged. A draft with an invalid calendar can still be repaired.
  if (initial?.horizon_work || initial?.accepted_plan || initial?.portfolio || preset) {
    try {
      draft = engine.recalculate_planning_dates(draft);
      preset = JSON.parse(draft).optimization_preset;
    } catch (error) {
      feedback = errorText(error);
    }
  }
  restoreProjectModel({savedExperiments:project.experiments??[],draft, saved: draft, runs: [], page: 0, selectedRun: "", feedback,
    optimization: preset && {config:preset}});
}

export async function defaultScenario() {
  return (await loadEngine()).empty_production_model();
}

export function setCurrentScene(provider, available, stand, addMissing) {
  currentScene = provider;
  currentStand = stand;
  addMissingStandEquipment = addMissing;
  routeEditor.refresh();
  const currentOption = byId("current-scene-option");
  const source = byId("experiment-source");
  if (available && currentOption.disabled && source.value === "file" && !byId("experiment-scene").files.length) {
    source.value = "current";
  }
  currentOption.disabled = !available;
  if (!available && source.value === "current") source.value = "file";
  byId("experiment-scene-field").hidden = source.value!=="file";
  byId("experiment-scene").required = source.value==="file";
}

function status(id, message = "", error = false) {
  const element = byId(id);
  element.textContent = message;
  element.classList.toggle("error", error);
}

function errorText(error) {
  return error instanceof Error ? error.message : String(error);
}

const factoryDownloads = {
  "transfer-assignment.json": "assignment",
  "physical-observations.json": "observations",
  "material-transfers.json": "transfers",
  "transfer-feedback.json": "feedback",
  "scenario-with-handoff.json": "planning",
  "experiment.factory": "experiment"
};
async function download(content, filename, mime = "application/json") {
  const kind = factoryDownloads[filename];
  if (kind) {
    try {
      const engine = await loadEngine();
      if (kind === "planning") {
        const plan = JSON.parse(content);
        content = JSON.stringify({ version: 2, name: plan.name, parts: [], production_model: plan });
      }
      content = engine.factory_pack(kind === "planning" ? "project" : kind, content);
      mime = "application/octet-stream";
      filename = filename.replace(/\.json$/i, ".factory");
    } catch (e) {
      status("physics-status", errorText(e), true);
      return;
    }
  }
  const url = URL.createObjectURL(new Blob([content], { type: mime }));
  const link = document.createElement("a");
  link.href = url;
  link.download = filename;
  link.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

function setScenario(value, loaded = false, record = true) {
  if (!loaded && record) trackScenario(value);
  else lastScenario = value;
  scenario.value = value;
  status("binding-status");
  try {
    const model = JSON.parse(value);
    byId("applied-portfolio").hidden=!model.portfolio;
    byId("plan-settings").hidden=Boolean(model.portfolio);
    for (const el of byId("plan-settings").querySelectorAll("input,select")) el.disabled=Boolean(model.portfolio);
    byId("plan-trials").value = model.trials ?? 1;
    if (model.horizon_ms != null) lastHorizon = model.horizon_ms;
    planningInputs.refresh(model, lastHorizon);
    byId("plan-unlimited").checked = model.horizon_ms == null;
    byId("plan-target").value = model.target_good ?? "";
    const routes = model.technology?.system?.routes ?? [];
    byId("output-mode-field").hidden = Boolean(model.portfolio) || (!routes.length && !model.output_plan);
    byId("output-mode").value = model.output_plan?.mode ?? "fixed";
    byId("output-route").replaceChildren(...routes.map(r => new Option(r.name, r.id)));
    if (!model.portfolio && routes.length && model.target_good == null) byId("plan-target").value = 10;
    if (model.output_plan) byId("output-route").value = model.output_plan.route;
    byId("reserve-basis").value = model.output_plan?.reserve?.basis ?? "loss";
    byId("reserve-percent").value = model.output_plan?.reserve?.percent ?? (model.output_plan?.mode === "fixed" ? 0 : 100);
    appliedExecution = model.output_plan?.execution;
    optimizer.refresh(model);
    admission.refresh(model);
    measureReview.refresh();
    paintTransferTimes();
    updateOutputFields();
  } catch { /* Keep incomplete scenario drafts editable. */ }
  if (!loaded && runs.length && currentRun()) showRun();
  byId("production-error").hidden = true;
  byId("scenario-status").replaceChildren();
  scenario.removeAttribute("aria-invalid");
  byId("run").disabled = byId("run-next").disabled = !value.trim();
  byId("validate-des").disabled = Boolean(task) || !value.trim();
  byId("undo-binding").disabled = !previousScenario || value !== appliedScenario;
  if (loaded) {
    savedScenario = value;
  }
  refreshDraftStatus();
  routeEditor.refresh();
}

function setBusy(kind) {
  task = kind;
  for (const id of ["validate-des", "observe", "apply", "make-assignment"]) {
    byId(id).disabled = Boolean(kind);
  }
  updateFeedbackState();
  byId("cancel").disabled = kind !== "observe";
  measureReview.update();

}

function work(kind, payload, handlers) {
  if (task) return;
  setBusy(kind);
  const finish = () => {
    activeWorker?.terminate();
    activeWorker = undefined;
    setBusy(undefined);
  };
  try {
    activeWorker = spawnWorker({...payload, kind}, {
      progress: handlers.progress,
      result(value) { finish(); handlers.result(value); },
      error(error) { finish(); handlers.error(error); }
    });
  } catch (error) {
    finish();
    handlers.error(errorText(error));
  }
}

function spawnWorker(payload, handlers) {
  const worker = new Worker(new URL("./production-worker.js" + revision, import.meta.url), {type:"module"});
  worker.onmessage = ({data}) => {
    if (data.completed !== undefined) handlers.progress?.(data.completed, data.total);
    else if (data.error) handlers.error(data.error);
    else handlers.result(data.result);
  };
  worker.onerror = event => handlers.error(event.message || "Не удалось загрузить вычислительный модуль.");
  try {
    worker.postMessage(payload);
  } catch (error) {
    worker.terminate();
    throw error;
  }
  return worker;
}

async function readFactory(file, kind) {
  if (!file) return undefined;
  const engine = await loadEngine();
  const bytes = new Uint8Array(await file.arrayBuffer());
  return JSON.stringify(JSON.parse(engine.factory_unpack(bytes, kind)).value);
}
async function readExample(file, kind) {
  const response = await fetch(new URL("./production-examples/" + file + revision, import.meta.url));
  if (!response.ok) throw new Error("Файл примера недоступен.");
  return readFactory(response, kind);
}

function currentRun() {
  return runs[Number(byId("runs").value)];
}

function row(table, values) {
  const tr = document.createElement("tr");
  for (const value of values) {
    const td = document.createElement("td");
    td.textContent = value ?? "—";
    tr.append(td);
  }
  table.append(tr);
}

function showAssignmentChoices() {
  const events = currentRun()?.events ?? [];
  const choose = byId("planned-handoff");
  const selected = choose.value;
  const ready = new Set();
  const options = document.createDocumentFragment();
  let retainSelection = false;
  for (const event of events) {
    if (event.kind === "ready_for_transfer") ready.add(event.order);
    if (event.kind === "material_accepted" && ready.delete(event.order)) {
      const id = String(event.id);
      options.append(new Option(event.order + " → " + event.node, id));
      retainSelection ||= id === selected;
    }
  }
  choose.replaceChildren(options);
  if (retainSelection) choose.value = selected;
  document.querySelector('[data-report="assignment"]').hidden = choose.options.length === 0;
}

function showMetrics(id, entries) {
  const metrics = byId(id);
  metrics.replaceChildren();
  for (const [label, value] of entries) {
    const metric = document.createElement("div");
    const term = document.createElement("dt");
    const number = document.createElement("dd");
    term.textContent = label;
    number.textContent = value;
    metric.append(term, number);
    metrics.append(metric);
  }
}

function showCompactReport(show) {
  byId("show-report").disabled = !runs.length;
  byId("show-report").setAttribute("aria-pressed", String(show));
  byId("show-setup").setAttribute("aria-pressed", String(!show));
  document.querySelector(".des-workbench").scrollTop = 0;
}
byId("show-setup").onclick = () => showCompactReport(false);
byId("show-report").onclick = () => showCompactReport(true);

function selectReport(name) {
  const tabs = document.querySelectorAll("[data-report]");
  reportPage = [...tabs].some(tab => tab.dataset.report === name && !tab.hidden) ? name : "overview";
  for (const tab of tabs) tab.setAttribute("aria-pressed", String(tab.dataset.report === reportPage));
  for (const panel of document.querySelectorAll("[data-report-panel]")) panel.hidden = panel.dataset.reportPanel !== reportPage;
  byId("first-trial-scope").hidden = reportPage === "overview" || reportPage === "summary" || !(currentRun()?.summary.monte_carlo?.trials > 1);
}
for (const tab of document.querySelectorAll("[data-report]")) {
  tab.onclick = () => {
    selectReport(tab.dataset.report);
    document.querySelector(".report-body").scrollTop = 0;
  };
}

function showEquipment(summary, nodes) {
  const body = byId("node-times"), supplies = byId("supply-rows");
  body.replaceChildren();
  supplies.replaceChildren();
  const maximum = Object.values(summary.nodes).reduce((max, n) => Math.max(max, n.processing_ms, n.blocked_ms), 1);
  for (const [id, n] of Object.entries(summary.nodes)) {
    row(body, [nodes.get(id)?.name ?? id, "", "", n.failures ?? 0, n.maintenance_ms ?? 0, n.repair_ms ?? 0]);
    for (const [index, value] of [[1, n.processing_ms], [2, n.blocked_ms]]) {
      const bar = document.createElement("span");
      bar.className = "timing-bar";
      bar.style.setProperty("--amount", (value / maximum * 100) + "%");
      body.lastElementChild.cells[index].append(bar, time.format(value / 1000));
    }
  }
  for (const [id, supply] of Object.entries(summary.supplies ?? {})) {
    row(supplies, [nodes.get(id)?.name ?? id, supply.deliveries, supply.delayed, supply.stock]);
  }
  byId("supply-report").hidden = !supplies.childElementCount;
}

function showRun() {
  const { summary, events, technology, input } = currentRun();
  const current = input === scenario.value;
  byId("run-version").hidden = current;
  const model = JSON.parse(input);
  const graph = model.technology;
  const nodes = new Map(graph?.nodes.map(node => [node.id, node]));
  const operations = new Map(graph?.system?.operations.map(op => [op.id, op.name]));

  const series = summary.monte_carlo, output = summary.planned_output;
  byId("trial-results").hidden = !series;
  byId("series-overview").hidden = !(series?.trials > 1);
  byId("des-attainment").hidden = series?.target_hits == null;
  byId("controller-errors").hidden = !series?.controller_error_trials;
  if (series?.controller_error_trials) byId("controller-errors").textContent = "Испытаний с ошибками контроллера · " + series.controller_error_trials;
  if (series?.target_hits != null) {
    byId("target-name").textContent = model.portfolio ? "Выполнение портфеля заказов" : "План годных · " + model.target_good + " шт.";
    byId("target-count").textContent = "Успешных испытаний · " + series.target_hits + " / " + series.trials;
    byId("target-rate").textContent = time.format(100 * series.target_hits / series.trials) + "%";
    byId("target-progress").max = series.trials;
    byId("target-progress").value = series.target_hits;
    byId("des-attainment").classList.toggle("no-hits", series.target_hits === 0);
  }
  if (series?.trials > 1) {
    byId("trial-heading").textContent = "Испытания Монте-Карло · " + series.trials;
    showMetrics("trial-metrics", [
      [model.portfolio ? "Годные по портфелю, среднее" : output ? "Годные по техкарте, среднее" : "Годные, среднее", time.format(series.good_mean)],
      ["Годные, мин–макс", series.good_min + "–" + series.good_max],
      ["Брак, среднее", time.format(series.scrap_mean)],
      ["Средняя длительность", time.format(series.end_mean_ms / 1000) + " с"],
      ["Длительность, P90", time.format(series.end_p90_ms / 1000) + " с"],
      ["Отказы, среднее", time.format(series.failures_mean)],
    ]);
  }
  byId("first-trial-heading").textContent = series?.trials > 1 ? "Первое испытание" : "Результат испытания";
  byId("route-output").hidden = !output;
  if (output) showMetrics("route-metrics", [
    ...(output.batch_target == null ? [] : [["Размер партии с резервом", output.batch_target]]),
    ["Запущено, шт.", output.started_units], ["Годные", output.good], ["Потери выпуска, шт.", output.lost_units],
  ]);
  showMetrics("metrics", [
    ["Годные", summary.good],
    ["Брак", summary.scrap],
    ...(summary.components_good || summary.components_scrap ? [
      ["Компонентов выпущено", summary.components_good ?? 0],
      ["Компонентов забраковано", summary.components_scrap ?? 0],
    ] : []),
    [graph?.system ? "Незавершённые партии" : technology ? "Узлов с остатком" : "Осталось заданий", summary.remaining.length],
    ["Время, с", time.format(summary.end_ms / 1000)],
  ]);
  byId("event-total").textContent = " · " + events.length;
  selectReport(reportPage);
  const journal = byId("events");
  journal.replaceChildren();
  const pages = Math.max(1, Math.ceil(events.length / pageSize));
  byId("page").textContent = (page + 1) + " / " + pages;
  byId("previous").disabled = page === 0;
  byId("next").disabled = page + 1 >= pages;
  for (const event of events.slice(page * pageSize, (page + 1) * pageSize)) {
    const job = event.order ?? event.product;
    row(journal, [time.format(event.at_ms / 1000), eventLabels[event.kind] ?? event.kind,
      job, nodes.get(event.node)?.name ?? event.node ?? event.stage,
      operations.get(event.operation) ?? event.operation, event.product, event.quantity]);
    const node = nodes.get(event.node);
    if (current && node) {
      const jump = document.createElement("button");
      jump.type = "button";
      jump.textContent = node.name;
      jump.title = "Показать на оборудовании · " + node.id;
      jump.onclick = () => {
        routeEditor.selectNode(node);
        document.dispatchEvent(new CustomEvent("production-panel", {detail:"modeling"}));
      };
      journal.lastElementChild.cells[3].replaceChildren(jump);
    }
  }
  if (!events.length) row(journal, ["—", "За период событий нет"]);
  showEquipment(summary, nodes);
  byId("des-summary").textContent = currentRun().files.summary;
  const buffers = Object.entries(summary.buffer_peaks).map(([stage, peak]) => stage + "   пик буфера " + peak);
  if (technology) {
    for (const [node, peak] of Object.entries(summary.accumulator_peaks ?? {})) buffers.push(node + "   пик загрузки " + time.format(peak / 100) + "%");
  }
  const pending = summary.remaining.map(({ order, state, missing }) => {
    const deficit = Object.entries(missing).map(([part, count]) => part + " × " + count).join(", ");
    return order + "   " + (stateLabels[state] ?? state) + (deficit ? "   дефицит " + deficit : "");
  });
  const source = "Входная очередь   пик " + summary.source_queue_peak;
  byId("details").textContent = [source, ...buffers, ...pending].join("\n");
}

function setObservations(content) {
  observations=content;
  byId("observations-state").textContent = content ? "Наблюдения загружены" : "Наблюдения не загружены";
  byId("review-observations").hidden=!content || byId("capture").value!=="durations";
  measureReview.refresh();
}

let appliedExecution;
byId("reset-optimization").onclick = () => {
  appliedExecution = undefined;
  updateOutputFields();
  savePlanSettings();
};

function updateOutputFields() {
  const mode = byId("output-mode-field").hidden ? null : byId("output-mode").value;
  const guidance = byId("output-guidance");
  byId("reset-optimization").hidden = !appliedExecution;
  const fixedReserve = mode === "fixed" && !appliedExecution;
  byId("reserve-basis-field").hidden = byId("reserve-percent-field").hidden = !fixedReserve;
  byId("reserve-percent").disabled = !fixedReserve;
  byId("reserve-percent").required = fixedReserve;
  guidance.hidden = !mode;
  guidance.textContent = mode === "good"
    ? "Потери восполняются целыми циклами до конца заданного времени. Изделия в работе входят в расчёт потребности."
    : "Размер партии задаётся до испытания. План считается по годным изделиям.";
  if (appliedExecution) guidance.textContent += " " + dispatchLabel(appliedExecution.dispatch) + " · Лимит циклов " + appliedExecution.max_cycles;
  byId("output-route-field").hidden = !mode;
  byId("output-route").required = Boolean(mode);
  byId("plan-target").required = Boolean(mode);
  const unlimited = byId("plan-unlimited");
  if (mode === "good") unlimited.checked = false;
  unlimited.disabled = mode === "good" || byId("plan-settings").hidden;
  byId("horizon-unit").disabled = byId("plan-horizon").disabled = unlimited.checked || byId("plan-settings").hidden;
  byId("plan-horizon").required = !unlimited.checked;
  byId("plan-unlimited").parentElement.title = mode === "good" ? "Для восполнения потерь нужна ограниченная длительность." : "";
  byId("plan-target-label").textContent = "План годных изделий, шт.";
}

byId("clear-portfolio").onclick=()=>{
  const model=JSON.parse(scenario.value);
  delete model.portfolio;
  setScenario(JSON.stringify(model,null,2));
};

function readPlan() {
  const optional = id => byId(id).value === "" ? null : byId(id).valueAsNumber;
  return {kind:"plan", trials:byId("plan-trials").valueAsNumber,
    horizon_ms:byId("plan-unlimited").checked ? null : planningInputs.read(), target_good:optional("plan-target"),
    output_plan:byId("output-mode-field").hidden ? null : {mode:byId("output-mode").value, route:byId("output-route").value,
      ...(appliedExecution ? {execution:appliedExecution} : byId("output-mode").value==="fixed" ? {reserve:{basis:byId("reserve-basis").value,percent:byId("reserve-percent").valueAsNumber}} : {})}};
}

function withPlan(engine, input, plan) {
  const model = JSON.parse(input);
  if (model.portfolio) return input;
  const work=plan.horizon_ms==null ? undefined : planningInputs.work();
  const unit=planningInputs.unit();
  const same=JSON.stringify(model.horizon_work)===JSON.stringify(work) && (model.horizon_unit??"min")===unit;
  if (same && (model.trials ?? 1) === plan.trials && (model.horizon_ms ?? null) === plan.horizon_ms
      && (model.target_good ?? null) === plan.target_good
      && model.output_plan?.mode === plan.output_plan?.mode && model.output_plan?.route === plan.output_plan?.route
      && model.output_plan?.execution?.dispatch === plan.output_plan?.execution?.dispatch && model.output_plan?.execution?.max_cycles === plan.output_plan?.execution?.max_cycles
      && model.output_plan?.reserve?.basis === plan.output_plan?.reserve?.basis && model.output_plan?.reserve?.percent === plan.output_plan?.reserve?.percent) return input;
  const result=JSON.parse(engine.production_editor_edit(input, JSON.stringify(plan)));
  if(unit)result.horizon_unit=unit;
  if(work) {
    result.horizon_work=work;
    return engine.recalculate_planning_dates(JSON.stringify(result));
  }
  delete result.horizon_work;
  return JSON.stringify(result,null,2);
}

byId("plan-settings").addEventListener("change", event => {
  if (event.target.id === "plan-unlimited") updateOutputFields();
  if (["output-mode","output-route"].includes(event.target.id)) {
    appliedExecution = undefined;
    updateOutputFields();
    if (byId("plan-target").required && byId("plan-target").value === "") byId("plan-target").value = 10;
    if (byId("plan-horizon").required && byId("plan-horizon").value === "") planningInputs.display(60000);
  }
  if (event.target.matches("input,select")) savePlanSettings();
});

async function savePlanSettings() {
  if (!byId("scenario-form").reportValidity()) return;
  const input = scenario.value, plan = readPlan();
  try {
    const engine = await loadEngine();
    if (scenario.value !== input) return;
    const updated = withPlan(engine, input, plan);
    if (updated !== input) setScenario(updated);
  } catch (error) { status("scenario-status", errorText(error), true); }
}

function removeJob(job) {
  job.worker?.terminate();
  desJobs.delete(job.number);
  job.row.remove();
}

function startWaitingJobs() {
  let running = [...desJobs.values()].filter(job => job.worker).length;
  for (const job of desJobs.values()) {
    if (running >= parallelDesRuns) break;
    if (job.worker) continue;
    const fail = error => {
      if (!desJobs.has(job.number)) return;
      removeJob(job);
      modelError(job.label + " · " + error, job.input);
      queueMicrotask(startWaitingJobs);
    };
    try {
      job.worker = spawnWorker({kind:"run", scenario:job.input}, {
        progress(count) { job.progress.textContent = count + " / " + job.trials; },
        result(result) {
          if (!desJobs.has(job.number)) return;
          removeJob(job);
          const select = !currentRun() || currentRun().number < job.number;
          runs.push({...result, input:job.input, label:job.label, number:job.number});
          byId("runs").add(new Option(job.label, String(runs.length - 1)));
          if (select) {
            byId("runs").value = String(runs.length - 1);
            page = 0;
            reportPage = "overview";
            document.querySelector(".report-body").scrollTop = 0;
            showAssignmentChoices();
            showRun();
          }
          byId("results").hidden = false;
          if (select) showCompactReport(true);
          byId("no-des-results").hidden = true;
          startWaitingJobs();
        },
        error:fail
      });
      running++;
      job.progress.textContent = "0 / " + job.trials;
    } catch (error) { fail(errorText(error)); }
  }
}

byId("scenario-form").addEventListener("submit", async event => {
  event.preventDefault();
  const draft = scenario.value, plan = readPlan();
  try {
    const engine = await loadEngine();
    const input = withPlan(engine, draft, plan);
    if (input !== draft && scenario.value === draft) setScenario(input);
    const number = nextDesNumber++;
    const model = JSON.parse(input);
    const duration = plan.horizon_ms === null ? "до завершения" : formatDuration(plan.horizon_ms,model.horizon_unit,model.technology?.workplace?.clock,model.horizon_work);
    const target = plan.target_good === null ? "" : " · план " + plan.target_good;
    const output = plan.output_plan;
    const route = output && model.technology.system.routes.find(r => r.id === output.route);
    const mode = output ? " · " + (output.mode === "fixed" ? "партия с резервом" : "до числа годных") + " · " + route.name : "";
    const label = "#" + number + " · " + model.name + " · " + duration + " · испытаний " + plan.trials + mode + target;
    const row = document.createElement("div");
    row.className = "actions";
    const progress = document.createElement("span");
    progress.textContent = "В очереди";
    const cancel = document.createElement("button");
    cancel.type = "button";
    cancel.textContent = "Отменить";
    cancel.setAttribute("aria-label", "Отменить расчёт №" + number);
    const job = {number, input, label, trials:plan.trials, row, progress};
    cancel.onclick = () => {
      removeJob(job);
      status("scenario-status", "Расчёт №" + number + " отменён.");
      startWaitingJobs();
    };
    row.append(label, progress, cancel);
    byId("des-jobs").append(row);
    desJobs.set(number, job);
    showCompactReport(false);
    status("scenario-status", "");
    document.dispatchEvent(new CustomEvent("production-panel", {detail:"calculation"}));
    startWaitingJobs();
  } catch (error) { modelError(errorText(error), draft); }
});
byId("validate-des").addEventListener("click", () => {
  const input = scenario.value;
  work("validate", { scenario: input }, {
    result: () => {
      if (input !== scenario.value) return;
      scenario.removeAttribute("aria-invalid");
      status("scenario-status", "Сценарий прошёл проверку.");
    },
    error: (error) => {
      if (input === scenario.value) scenario.setAttribute("aria-invalid", "true");
      modelError(error,input);
    },
  });
});
function modelError(error, input) {
  if (input !== scenario.value) return;
  const message = String(error).replace("add a source and a consumer to the route",
    "Маршрут не готов к расчёту. Соедините карточки заготовки и изделия через нужные операции.");
  status("scenario-status", message, true);
  const routes = document.querySelector('[data-technology-page="maps"]');
  let hasRoutes = false;
  try { hasRoutes = Boolean(JSON.parse(input).technology?.system); }
  catch { /* The original parser error is already shown. */ }
  if (hasRoutes) {
    const action = document.createElement("button");
    action.type = "button";
    action.textContent = "К маршрутам";
    action.onclick = () => routes.click();
    byId("scenario-status").append(action);
  }
  for (const issue of routeEditor.missingPaths()) {
    const action = document.createElement("button");
    action.type = "button";
    action.textContent = issue.map.name + " · " + issue.link.product + " ×" + issue.link.quantity + " · Проверить путь";
    action.onclick = () => {
      routeEditor.selectTransfer(issue.map.id,issue.link.id);
      document.dispatchEvent(new CustomEvent("production-panel", {detail:"modeling"}));
    };
    byId("scenario-status").append(action);
  }
}

byId("runs").addEventListener("change", () => {
  page = 0;
  document.querySelector(".report-body").scrollTop = 0;
  showAssignmentChoices();
  showRun();
});
byId("previous").addEventListener("click", () => { page -= 1; showRun(); });
byId("next").addEventListener("click", () => { page += 1; showRun(); });
for (const button of document.querySelectorAll("[data-export]")) {
  button.addEventListener("click", () => {
    const key = button.dataset.export;
    const extension = key === "events" ? "csv" : "json";
    const name = key + "-" + currentRun().number + "." + extension;
    download(currentRun().files[key], name, key === "events" ? "text/csv" : "application/json");
  });
}

byId("assignment-form").addEventListener("submit", (event) => {
  event.preventDefault();
  const run = currentRun();
  const acceptance = run.events.find(({ id }) => String(id) === byId("planned-handoff").value);
  if (!acceptance) return;
  work("export-assignment", {
    scenario: run.input,
    instance: acceptance.order,
    node: acceptance.node,
    fromPort: byId("assignment-from-port").value.trim(),
    toPort: byId("assignment-to-port").value.trim(),
    inputProduct: byId("assignment-input-product").value.trim(),
    withinMs: byId("assignment-within").value,
  }, {
    result: (result) => {
      download(result, "transfer-assignment.json");
      status("assignment-status", "Задание сохранено.");
    },
    error: (error) => status("assignment-status", error, true),
  });
});

function showExperimentDownloads() {
  updateFeedbackState();
  const capture=byId("capture").value;
  byId("save-observations").hidden=capture!=="durations";
  for(const [id,mode] of [["save-transfers","transfers"],["save-transfer-events","transfers"],["save-feedback","assignment"]]){
    byId(id).hidden=capture!==mode || !experimentDownloads[id];
  }
}
byId("capture").addEventListener("change", () => {
  showExperimentDownloads();
  byId("stand-observed-times").hidden=byId("capture").value!=="durations";
  byId("review-observations").hidden=!observations || byId("capture").value!=="durations";
  byId("travel-results").hidden=byId("capture").value!=="transfers";
  byId("review-travel").hidden=!transferTimes.length || byId("capture").value!=="transfers";
  byId("experiment-target").hidden = true;
  byId("timing-definition").textContent=byId("capture").value==="transfers" ? "Полное время — от готовности детали до приёма. Движение отсчитывается от освобождения станка-источника." : byId("capture").value==="durations" ? "Замер обработки включает остановки внутри цикла." : "";
  const selected = byId("capture").value === "assignment";
  byId("assignment-field").hidden = !selected;
  byId("assignment-file").disabled = !selected;
  byId("assignment-file").required = selected && !inputAssignment && !byId("repeat-experiment").checked;
});

document.addEventListener("production-experiment-node", ({detail}) => {

  const source = byId("experiment-source");
  source.value = "current";
  source.dispatchEvent(new Event("change"));
  byId("capture").value = "durations";
  byId("capture").dispatchEvent(new Event("change"));
  const target = byId("experiment-target");
  target.textContent = detail.id ? "Длительности на объекте · " + detail.name + " (" + detail.id + ")" : "";
  target.dataset.node = detail.id;
  target.hidden = !detail.id;
  document.dispatchEvent(new Event("show-stand-experiment"));
});
byId("experiment-source").addEventListener("change", () => {
  byId("experiment-target").hidden = true;
  const fromFile = byId("experiment-source").value === "file";
  byId("experiment-scene-field").hidden = !fromFile;
  byId("experiment-scene").required = fromFile;
});
byId("experiment-script").addEventListener("change", () => {
  byId("experiment-command-field").hidden = byId("experiment-script").value !== "file";
});

byId("physics-form").addEventListener("submit", async (event) => {
  event.preventDefault();
  if (task) return;
  setBusy("reading");
  status("physics-status", "Чтение файлов…");
  try {
    const source = byId("experiment-source").value;
    const script = byId("experiment-script").value;
    const saved=byId("repeat-experiment").checked?currentExperiment:undefined;
    const scene = saved?.scene ? JSON.stringify(saved.scene) : await (source === "current" ? currentScene?.()
      : source === "file" ? readFactory(byId("experiment-scene").files[0],"project") : readExample(source,"project"));
    if (!scene) throw new Error("Сначала откройте имитационный стенд.");
    const commands = saved ? (saved.commands && JSON.stringify(saved.commands)) : await (script === "file" ? (byId("commands").files[0] ? readFactory(byId("commands").files[0],"commands") : inputCommands) : readExample(script,"commands"));
    const ticks = byId("ticks").value;
    const seeds = byId("seeds").value;
    const capture = byId("capture").value;
    const target = byId("experiment-target");
    const observedNode = target.hidden ? undefined : target.dataset.node;
    const assignment = capture === "assignment" ? (saved ? JSON.stringify(saved.assignment) : (byId("assignment-file").files[0] ? await readFactory(byId("assignment-file").files[0],"assignment") : inputAssignment)) : undefined;
    if(capture==="assignment" && !assignment)throw new Error("Выберите задание на передачу.");
    const engine=await loadEngine();
    const label={durations:"Обработка",transfers:"Перемещения",assignment:"Проверка задания"}[capture];
    const sourceScene=JSON.parse(engine.factory_scene_snapshot(scene));
    const record={name:label+" · "+sourceScene.name, planning:saved?.planning ?? (scenario.value ? JSON.parse(scenario.value):null), line:saved?.line || JSON.parse(scenario.value||"{}").line_name || "Исходная линия",mode:capture,ticks:Number(ticks),
      seeds:seeds.split(",").map(s=>s.trim()).filter(Boolean),scene:sourceScene,commands:commands?JSON.parse(commands):null,assignment:assignment?JSON.parse(assignment):null,results:{}};
    function resultReady(results){record.results=results;currentExperiment=record;refreshExperimentLibrary();}
    const expected = seeds.trim() ? seeds.split(",").length : 1;
    setBusy(undefined);
    status("physics-status", "Выполнено 0 из " + expected + " прогонов.");
    work("observe", { scene, commands, ticks, seeds, capture, assignment }, {
      progress: (completed) => status("physics-status", "Выполнено " + completed + " из " + expected + " прогонов."),
      result: (result) => {
        if (capture === "assignment") {
          const counts = { on_time: 0, missed: 0, unknown: 0 };
          for (const run of JSON.parse(result).replications) counts[run.result.deadline] += 1;
          resultReady({"transfer-feedback.factory":JSON.parse(result)});
          rememberDownload("save-feedback",result,"transfer-feedback.json");
          status("physics-status", "В срок — " + counts.on_time + ", срок нарушен — "
            + counts.missed + ", исход неизвестен — " + counts.unknown + ".");
          return;
        }
        if (capture === "transfers") {
          const { report, events, times } = JSON.parse(result);
          resultReady({"material-transfers.factory":JSON.parse(report),"transfer-times.json":times,"material-transfer-events.csv":events});
          transferTimes=times;
          paintTransferTimes();
          const runs = JSON.parse(report).replications;
          const transfers = runs.reduce((sum, run) => sum + run.transfers.length, 0);
          const accepted = runs.reduce((sum, run) =>
            sum + run.transfers.filter((transfer) => transfer.outcome === "accepted").length, 0);
          rememberDownload("save-transfers",report,"material-transfers.json");
          rememberDownload("save-transfer-events",events,"material-transfer-events.csv","text/csv");
          status("physics-status", "Передач в журнале: " + transfers + ". Подтверждено приёмом: " + accepted + ".");
          return;
        }
        if (observedNode) {
          const observations = JSON.parse(result);
          for (const replication of observations.replications) replication.samples = replication.samples.filter(sample => sample.node === observedNode);
          result = JSON.stringify(observations);
        }
        resultReady({"physical-observations.factory":JSON.parse(result)});
        setObservations(result);
        byId("save-observations").onclick = () => download(result, "physical-observations.json");
        byId("save-observations").disabled = false;
        const series=JSON.parse(result);
        const samples=series.replications.flatMap(r=>r.samples);
        status("physics-status","Серия завершена · "+series.scene+" · завершённых замеров "+samples.filter(s=>s.end_tick!=null).length+" из "+samples.length+".");
      },
      error: (error) => status("physics-status", error === "scene has no material links"
        ? "В сцене нет связей материальных портов."
        : error, true),
    });
  } catch (error) {
    setBusy(undefined);
    status("physics-status", errorText(error), true);
  }
});
byId("cancel").addEventListener("click", () => {
  if (task !== "observe") return;
  activeWorker.terminate();
  activeWorker = undefined;
  setBusy(undefined);
  status("physics-status", "Эксперимент отменён.");
});

byId("observations").addEventListener("change", async ({currentTarget}) => {
  const file=currentTarget.files[0];
  if(!file)return;
  const original=scenario.value, previous=observations;
  try {
    const data=await readFactory(file,"observations");
    const engine=await loadEngine();
    engine.review_equipment_durations(original,data);
    if(scenario.value!==original || observations!==previous)return;
    setObservations(data);
    byId("save-observations").disabled=false;
    byId("save-observations").onclick=()=>download(data,"physical-observations.json");
    status("binding-status","Открыт "+file.name);
  } catch(error){status("binding-status",errorText(error),true);}
});
byId("undo-binding").onclick=()=>{
  if(!previousScenario || scenario.value!==appliedScenario)return;
  const restored=previousScenario;previousScenario=appliedScenario=undefined;
  setScenario(restored);byId("review-orders").hidden=true;status("binding-status","Исходный план восстановлен.");
};
byId("binding-form").onsubmit=event=>{
  event.preventDefault();
  const choices=measureReview.choices(),original=scenario.value;
  if(task||!observations||!choices.length)return;
  const newLine=!byId("measurement-destination").hidden && byId("measurement-line").value==="variant" ? byId("measurement-name").value.trim() : undefined;
  status("binding-status","Перенос длительностей…");
  work("apply",{scenario:original,observations,choices,newLine},{
    result(result) {
      if(scenario.value!==original){status("binding-status","План изменился во время переноса. Сверьте нормативы ещё раз.",true);return;}
      previousScenario=original;appliedScenario=result;setScenario(result);
      byId("review-orders").hidden=byId("orders-view").hidden;
      status("binding-status","Перенесено операций · "+choices.length+" · "+(newLine??"текущий план"));
    },error:e=>status("binding-status",errorText(e),true)
  });
};
function updateFeedbackState() {
  const file = byId("transfer-feedback-file");
  const available = Boolean(experimentDownloads["save-feedback"]);
  const latest = available && byId("feedback-latest").checked;
  byId("feedback-latest-field").hidden = !available;
  byId("review-feedback").hidden = !available || byId("capture").value !== "assignment" ||
    document.querySelector('[data-review="transfer-recalculation"]').hidden;
  file.disabled = latest;
  file.parentElement.hidden = latest;
  byId("apply-transfer").disabled = Boolean(task) || (!latest && !file.files.length);
  byId("feedback-state").textContent = latest ? "Ответ последнего эксперимента" :
    file.files.length ? "Файл ответа выбран" : available ? "Получен ответ стенда" : "Нужен ответ стенда";
}
byId("transfer-feedback-file").addEventListener("change", updateFeedbackState);
byId("feedback-latest").onchange = updateFeedbackState;
byId("review-feedback").onclick = () => {
  byId("feedback-latest").checked = true;
  updateFeedbackState();
  selectMeasurement("transfer-recalculation");
  document.dispatchEvent(new CustomEvent("go-to-planning", {detail:"measurements"}));
};
byId("recalculation-form").addEventListener("submit", async (event) => {
  event.preventDefault();
  if (task) return;
  if (!scenario.value.trim()) {
    status("comparison-status", "Откройте исходный сценарий DES.", true);
    return;
  }
  const input = scenario.value;
  const replication = byId("feedback-replication").value;
  setBusy("reading");
  try {
    const feedback = byId("transfer-feedback-file").disabled
      ? experimentDownloads["save-feedback"][0]
      : await readFactory(byId("transfer-feedback-file").files[0],"feedback");
    setBusy(undefined);
    status("comparison-status", "Выполняется пересчёт…");
    work("apply-transfer", { scenario: input, feedback, replication }, {
      result: ({ comparison, scenario: revision }) => {
        const scores = JSON.parse(comparison);
        const duration = (run) => run.planned_handoff_ms === null
          ? "передача по исходному назначению отсутствует"
          : time.format(run.planned_handoff_ms / 1000) + " с";
        rememberDownload("save-revision",revision,"scenario-with-handoff.json");
        rememberDownload("save-comparison",comparison,"handoff-comparison.json");
        status("comparison-status", "Передача до пересчёта — " + duration(scores.before)
          + ", после — " + duration(scores.after) + ".");
      },
      error: (error) => status("comparison-status", error, true),
    });
  } catch (error) {
    setBusy(undefined);
    status("comparison-status", errorText(error), true);
  }
});

function showLegacyTools(cells) {
  document.querySelector('[data-review="transfer-recalculation"]').hidden = !cells;
  updateFeedbackState();
  if (!cells && measurementPage === "transfer-recalculation") selectMeasurement("binding-panel");
}
function rememberDownload(id, content, filename, mime="application/json") {
  experimentDownloads[id]=[content,filename,mime];
  const control=byId(id);
  control.onclick=()=>download(content,filename,mime);
  control.hidden=false;
  showExperimentDownloads();
}
function paintTransferTimes(){
  const data=transferTimes,s=scenario.value;
  byId("transfers-state").textContent = data.length ? "Есть замеры перемещений" : "Вручную или по замерам стенда";
  showTravelTimes(byId("travel-results"),data);
  if(data.length)loadEngine().then(engine=>{
    if(data===transferTimes && s===scenario.value)showTravelTimes(byId("travel-results"),data,JSON.parse(engine.planned_transfer_norms(s)));
  }).catch(()=>{});
  byId("review-travel").hidden=!transferTimes.length || byId("capture").value!=="transfers";
  travelReview.refresh();
}
const travelReview=mountTravelReview({byId,loadEngine,scenario,times:()=>transferTimes,setScenario});
function selectMeasurement(id) {
  const tasks = document.querySelectorAll("[data-review]");
  measurementPage = [...tasks].some(task => task.dataset.review === id && !task.hidden) ? id : "binding-panel";
  for (const task of tasks) task.setAttribute("aria-pressed", String(task.dataset.review === measurementPage));
  for (const panel of document.querySelectorAll("[data-review-panel]")) panel.hidden = panel.id !== measurementPage;
  byId("observations-state").textContent = observations ? "Наблюдения загружены" : "Наблюдения не загружены";
  if (measurementPage === "planned-transfers") travelReview.refresh();
}
for (const task of document.querySelectorAll("[data-review]")) task.onclick = () => selectMeasurement(task.dataset.review);
byId("open-observations").onclick = () => byId("observations").click();
byId("review-travel").onclick=()=>{
  selectMeasurement("planned-transfers");
  document.dispatchEvent(new CustomEvent("go-to-planning",{detail:"measurements"}));
};
byId("review-observations").onclick=()=>{
  selectMeasurement("binding-panel");
  document.dispatchEvent(new CustomEvent("go-to-planning",{detail:"measurements"}));
};
const measureReview=mountMeasurementReview({byId,loadEngine,scenario,observations:()=>observations,busy:()=>!!task});
byId("review-orders").onclick=()=>document.dispatchEvent(new CustomEvent("go-to-planning",{detail:"orders"}));
byId("review-project").onclick=()=>document.dispatchEvent(new CustomEvent("go-to-planning",{detail:"modeling"}));
byId("launch-stand-experiment").onclick=()=>document.dispatchEvent(new CustomEvent("production-experiment-node",{detail:{}}));


const planningInputs = mountInputs({byId, scenario, loadEngine, setScenario, report:message=>status("scenario-status",message)});
const admission = mountAdmission({byId,scenario,spawnWorker,setScenario,loadEngine,scene:()=>currentScene?.()});
const optimizer = mountOptimizer({byId, scenario, spawnWorker, setScenario, download});
const routeEditor = mountRouteEditor({
  root: byId("route-editor"),
  read: () => scenario.value,
  write: setScenario,
  writeSynced: value => setScenario(value, false, false),
  download,
  stand: () => currentStand,
  addMissing: model => addMissingStandEquipment?.(model),
  scene: () => currentScene?.(),
  showLegacyTools,
});
byId("planning-properties").addEventListener("click", () => routeEditor.selectTechnologyPage("properties"));
for (const button of document.querySelectorAll("[data-technology-page]")) {
  button.addEventListener("click", () => routeEditor.selectTechnologyPage(button.dataset.technologyPage));
}
defaultScenario().then(value => {
  if (!scenario.value.trim()) setScenario(value, true);
}).catch(error => status("scenario-status", errorText(error), true));
