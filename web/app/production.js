const revision = new URL(import.meta.url).search;
const { mountRouteEditor } = await import("./route-editor.js" + revision);
const { loadEngine } = await import("./engine.js" + revision);
const byId = (id) => document.getElementById(id);
const scenario = byId("scenario");
const pageSize = 12;
const time = new Intl.NumberFormat("ru", { maximumFractionDigits: 3 });
const runs = [];
const eventLabels = {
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
  route_shortage: "Остановка ветви из-за недостающей детали",
  buffer_released: "Выход из накопителя",
  buffer_accepted: "Принято буфером",
  good_output: "Годный выпуск",
  scrap: "Брак",
};
const stateLabels = {
  not_released: "не поступило",
  processing: "в обработке",
  blocked: "станок заблокирован",
  source_queue: "входная очередь",
  buffer_queue: "в буфере",
};

let activeWorker;
let task;
let observations;
let observationNodes = new Map();
let previousScenario;
let appliedScenario;
let page = 0;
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
  return scenario.value !== savedScenario;
}

export function draftForProject(includeCurrent) {
  return (includeCurrent || hasUnsavedDraft()) && scenario.value.trim() ? scenario.value : undefined;
}

export function projectSaved() {
  markScenarioSaved();
}

export function hasPendingCalculation() {
  return Boolean(task);
}

export function captureProjectModel() {
  return {draft: scenario.value, saved: savedScenario, runs: [...runs], observations,
    previousScenario, appliedScenario, page, selectedRun: byId("runs").value,
    feedback: byId("scenario-status").textContent};
}

export function restoreProjectModel(model) {
  byId("experiment-target").hidden = true;
  ({previousScenario, appliedScenario, page} = model);
  setScenario(model.draft, true);
  savedScenario = model.saved;
  refreshDraftStatus();
  runs.splice(0, runs.length, ...model.runs);
  byId("runs").replaceChildren(...runs.map((run, index) => new Option(index + 1 + ". " + run.scenario_name, String(index))));
  byId("runs").value = model.selectedRun;
  if (runs.length && byId("runs").selectedIndex < 0) byId("runs").selectedIndex = 0;
  byId("results").hidden = !runs.length;
  byId("no-des-results").hidden = Boolean(runs.length);
  if (runs.length) showRun();
  showAssignmentChoices();
  showMeasurementPage("physics-panel");
  observations = undefined;
  observationNodes.clear();
  byId("physical-node").replaceChildren(new Option("Наблюдений нет", ""));
  byId("save-observations").disabled = !model.observations;
  byId("save-observations").onclick = model.observations
    ? () => download(model.observations, "physical-observations.json") : null;
  if (model.observations) setObservations(model.observations);
  else showSampleCount();
  status("scenario-status", model.feedback);
}

export function openProjectModel(project, fallback) {
  const draft = project.production_model ? JSON.stringify(project.production_model, null, 2) : fallback;
  restoreProjectModel({draft, saved: draft, runs: [], page: 0, selectedRun: "", feedback: ""});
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
  source.dispatchEvent(new Event("change"));
}

function status(id, message = "", error = false) {
  const element = byId(id);
  element.textContent = message;
  element.classList.toggle("error", error);
}

function errorText(error) {
  return error instanceof Error ? error.message : String(error);
}

function download(content, filename, mime = "application/json") {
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
  if (!loaded && runs.length && currentRun()) showRun();
  byId("scenario-status").replaceChildren();
  scenario.removeAttribute("aria-invalid");
  byId("run").disabled = Boolean(task) || !value.trim();
  byId("validate-des").disabled = Boolean(task) || !value.trim();
  byId("undo-binding").disabled = !previousScenario || value !== appliedScenario;
  if (loaded) {
    savedScenario = value;
    routeEditor.reset();
  }
  refreshDraftStatus();
  routeEditor.refresh();
}

function setBusy(kind) {
  task = kind;
  for (const id of ["run", "validate-des", "observe", "apply", "make-assignment", "apply-transfer"]) {
    byId(id).disabled = Boolean(kind);
  }
  byId("cancel").disabled = kind !== "observe";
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
    activeWorker = new Worker(new URL("./production-worker.js" + revision, import.meta.url), { type: "module" });
    activeWorker.onmessage = ({ data }) => {
      if (data.completed !== undefined) {
        handlers.progress?.(data.completed);
        return;
      }
      finish();
      if (data.error) handlers.error(data.error);
      else handlers.result(data.result);
    };
    activeWorker.onerror = (event) => {
      finish();
      handlers.error(event.message || "Не удалось загрузить вычислительный модуль.");
    };
    activeWorker.postMessage({ ...payload, kind });
  } catch (error) {
    finish();
    handlers.error(errorText(error));
  }
}

async function readExample(file) {
  const response = await fetch(new URL("./production-examples/" + file + revision, import.meta.url));
  if (!response.ok) throw new Error("Файл примера недоступен.");
  return response.text();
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
  byId("export-assignment").hidden = choose.options.length === 0;
}

function showRun() {
  const { summary, events, technology, input } = currentRun();
  const current = input === scenario.value;
  byId("run-version").hidden = current;
  const graph = JSON.parse(input).technology;
  const nodes = new Map(graph?.nodes.map(node => [node.id, node]));
  const operations = new Map(graph?.system?.operations.map(op => [op.id, op.name]));

  byId("metrics").replaceChildren();
  for (const [label, value] of [
    ["Годные", summary.good],
    ["Брак", summary.scrap],
    ...(summary.components_good || summary.components_scrap ? [
      ["Компонентов выпущено", summary.components_good ?? 0],
      ["Компонентов забраковано", summary.components_scrap ?? 0],
    ] : []),
    [technology ? "Узлов с остатком" : "Осталось заданий", summary.remaining.length],
    ["Время, с", time.format(summary.end_ms / 1000)],
  ]) {
    const metric = document.createElement("div");
    const term = document.createElement("dt");
    const number = document.createElement("dd");
    term.textContent = label;
    number.textContent = value;
    metric.append(term, number);
    byId("metrics").append(metric);
  }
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
  const processing = Object.entries(summary.nodes).map(([node, metrics]) => (
    node + "   обработка " + time.format(metrics.processing_ms / 1000)
      + " с   блокировка " + time.format(metrics.blocked_ms / 1000) + " с"
  ));
  const buffers = Object.entries(summary.buffer_peaks).map(([stage, peak]) => stage + "   пик буфера " + peak);
  if (technology) {
    for (const [node, peak] of Object.entries(summary.accumulator_peaks ?? {})) buffers.push(node + "   пик загрузки " + time.format(peak / 100) + "%");
  }
  const pending = summary.remaining.map(({ order, state, missing }) => {
    const deficit = Object.entries(missing).map(([part, count]) => part + " × " + count).join(", ");
    return order + "   " + (stateLabels[state] ?? state) + (deficit ? "   дефицит " + deficit : "");
  });
  const source = "Входная очередь   пик " + summary.source_queue_peak;
  byId("details").textContent = [...processing, source, ...buffers, ...pending].join("\n");
}

function showSampleCount() {
  const counts = observationNodes.get(byId("physical-node").value);
  if (!counts) {
    status("sample-count", observations ? "В файле нет замеров обработки." : "");
    return;
  }
  status("sample-count", "Прогонов — " + counts.runs + ", завершено — " + counts.completed
    + ", не завершено — " + counts.unfinished + ".");
}

function setObservations(content) {
  const file = JSON.parse(content);
  if (file.version !== 1 || !Array.isArray(file.replications)) {
    throw new Error("Ожидается файл наблюдений версии 1.");
  }
  const counts = new Map();
  for (const { samples } of file.replications) {
    for (const sample of samples) {
      if (typeof sample.node !== "string") throw new Error("В замере отсутствует ID станка.");
      const count = counts.get(sample.node) ?? { runs: file.replications.length, completed: 0, unfinished: 0 };
      if (sample.end_tick == null) count.unfinished += 1;
      else count.completed += 1;
      counts.set(sample.node, count);
    }
  }
  const nodes = [...counts.keys()].sort();
  observations = content;
  observationNodes = counts;
  byId("physical-node").replaceChildren(...(nodes.length
    ? nodes.map((id) => new Option(id, id))
    : [new Option("Наблюдений нет", "")]));
  showSampleCount();
}

byId("scenario-form").addEventListener("submit", (event) => {
  event.preventDefault();
  scenario.removeAttribute("aria-invalid");
  status("scenario-status", "Выполняется прогон…");
  const input = scenario.value;
  work("run", { scenario: input }, {
    result: (result) => {
      runs.push({ ...result, input });
      byId("runs").add(new Option(runs.length + ". " + result.scenario_name, String(runs.length - 1)));
      byId("runs").value = String(runs.length - 1);
      byId("results").hidden = false;
      byId("no-des-results").hidden = true;
      page = 0;
      showAssignmentChoices();
      showRun();
      status("scenario-status", "");
      document.dispatchEvent(new CustomEvent("production-panel", {detail:"calculation"}));
    },
    error: (error) => {
      scenario.setAttribute("aria-invalid", "true");
      modelError(error, input);
    },
  });
});
byId("validate-des").addEventListener("click", () => {
  const input = scenario.value;
  work("validate", { scenario: input }, {
    result: () => {
      scenario.removeAttribute("aria-invalid");
      status("scenario-status", input === scenario.value ? "Сценарий прошёл проверку." : "Проверена предыдущая версия модели.");
    },
    error: (error) => {
      scenario.setAttribute("aria-invalid", "true");
      modelError(error,input);
    },
  });
});
function modelError(error, input) {
  status("scenario-status", error, true);
  if (input !== scenario.value) return;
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
  showAssignmentChoices();
  showRun();
});
byId("previous").addEventListener("click", () => { page -= 1; showRun(); });
byId("next").addEventListener("click", () => { page += 1; showRun(); });
for (const button of document.querySelectorAll("[data-export]")) {
  button.addEventListener("click", () => {
    const key = button.dataset.export;
    const extension = key === "events" ? "csv" : "json";
    const name = key + "-" + (Number(byId("runs").value) + 1) + "." + extension;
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

byId("capture").addEventListener("change", () => {
  byId("experiment-target").hidden = true;
  const selected = byId("capture").value === "assignment";
  byId("assignment-field").hidden = !selected;
  byId("assignment-file").disabled = !selected;
  byId("assignment-file").required = selected;
});

document.addEventListener("production-experiment-node", ({detail}) => {
  showMeasurementPage("physics-panel");
  const source = byId("experiment-source");
  source.value = "current";
  source.dispatchEvent(new Event("change"));
  byId("capture").value = "durations";
  byId("capture").dispatchEvent(new Event("change"));
  const target = byId("experiment-target");
  target.textContent = "Длительности на объекте · " + detail.name + " (" + detail.id + ")";
  target.dataset.node = detail.id;
  target.hidden = false;
  document.dispatchEvent(new CustomEvent("production-panel", {detail:"measurements"}));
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
    const scene = await (source === "current" ? currentScene?.()
      : source === "file" ? byId("experiment-scene").files[0].text() : readExample(source));
    if (!scene) throw new Error("Сначала откройте имитационный стенд.");
    const commands = await (script === "file" ? byId("commands").files[0]?.text() : readExample(script));
    const ticks = byId("ticks").value;
    const seeds = byId("seeds").value;
    const capture = byId("capture").value;
    const target = byId("experiment-target");
    const observedNode = target.hidden ? undefined : target.dataset.node;
    const assignment = capture === "assignment" ? await byId("assignment-file").files[0].text() : undefined;
    const expected = seeds.trim() ? seeds.split(",").length : 1;
    setBusy(undefined);
    status("physics-status", "Выполнено 0 из " + expected + " прогонов.");
    work("observe", { scene, commands, ticks, seeds, capture, assignment }, {
      progress: (completed) => status("physics-status", "Выполнено " + completed + " из " + expected + " прогонов."),
      result: (result) => {
        if (capture === "assignment") {
          const counts = { on_time: 0, missed: 0, unknown: 0 };
          for (const run of JSON.parse(result).replications) counts[run.result.deadline] += 1;
          byId("save-feedback").onclick = () => download(result, "transfer-feedback.json");
          byId("save-feedback").hidden = false;
          status("physics-status", "В срок — " + counts.on_time + ", срок нарушен — "
            + counts.missed + ", исход неизвестен — " + counts.unknown + ".");
          return;
        }
        if (capture === "transfers") {
          const { report, events } = JSON.parse(result);
          const runs = JSON.parse(report).replications;
          const transfers = runs.reduce((sum, run) => sum + run.transfers.length, 0);
          const accepted = runs.reduce((sum, run) =>
            sum + run.transfers.filter((transfer) => transfer.outcome === "accepted").length, 0);
          byId("save-transfers").onclick = () => download(report, "material-transfers.json");
          byId("save-transfer-events").onclick = () => download(events, "material-transfer-events.csv", "text/csv");
          byId("save-transfer-events").hidden = false;
          byId("save-transfers").hidden = false;
          status("physics-status", "Передач в журнале: " + transfers + ". Подтверждено приёмом: " + accepted + ".");
          return;
        }
        if (observedNode) {
          const observations = JSON.parse(result);
          for (const replication of observations.replications) replication.samples = replication.samples.filter(sample => sample.node === observedNode);
          result = JSON.stringify(observations);
        }
        setObservations(result);
        byId("save-observations").onclick = () => download(result, "physical-observations.json");
        byId("save-observations").disabled = false;
        status("physics-status", "Эксперимент завершён. Наблюдения готовы к скачиванию.");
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

byId("observations").addEventListener("change", async ({ currentTarget }) => {
  const [file] = currentTarget.files;
  if (!file) return;
  try {
    setObservations(await file.text());
    status("binding-status", "Открыт " + file.name);
  } catch (error) {
    currentTarget.value = "";
    observations = undefined;
    observationNodes.clear();
    byId("physical-node").replaceChildren(new Option("Загрузите наблюдения", ""));
    showSampleCount();
    status("binding-status", errorText(error), true);
  }
});
byId("physical-node").addEventListener("change", showSampleCount);
byId("undo-binding").addEventListener("click", () => {
  if (!previousScenario || scenario.value !== appliedScenario) return;
  const restored = previousScenario;
  previousScenario = undefined;
  appliedScenario = undefined;
  setScenario(restored);
  status("binding-status", "Исходный сценарий восстановлен.");
});
byId("binding-form").addEventListener("submit", (event) => {
  event.preventDefault();
  if (!scenario.value.trim() || !observations) {
    status("binding-status", "Откройте сценарий и файл наблюдений.", true);
    return;
  }
  const original = scenario.value;
  status("binding-status", "Применяются наблюдения…");
  work("apply", {
    scenario: original,
    observations,
    physicalNode: byId("physical-node").value,
    node: byId("node").value.trim(),
    operation: byId("operation").value.trim(),
    mode: byId("sample-mode").value,
  }, {
    result: (result) => {
      if (scenario.value !== original) {
        download(result, "scenario-with-observations.json");
        status("binding-status", "Результат скачан. Открытый черновик изменился во время расчёта.");
        return;
      }
      previousScenario = original;
      appliedScenario = result;
      setScenario(result);
      download(result, "scenario-with-observations.json");
      status("binding-status", "Создан сценарий с наблюдениями.");
    },
    error: (error) => status("binding-status", error, true),
  });
});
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
    const feedback = await byId("transfer-feedback-file").files[0].text();
    setBusy(undefined);
    status("comparison-status", "Выполняется пересчёт…");
    work("apply-transfer", { scenario: input, feedback, replication }, {
      result: ({ comparison, scenario: revision }) => {
        const scores = JSON.parse(comparison);
        const duration = (run) => run.planned_handoff_ms === null
          ? "передача по исходному назначению отсутствует"
          : time.format(run.planned_handoff_ms / 1000) + " с";
        byId("save-revision").onclick = () => download(revision, "scenario-with-handoff.json");
        byId("save-comparison").onclick = () => download(comparison, "handoff-comparison.json");
        byId("save-revision").hidden = false;
        byId("save-comparison").hidden = false;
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

function showMeasurementPage(id) {
  for (const button of document.querySelectorAll("[data-measurement-page]")) {
    const page = button.dataset.measurementPage;
    button.setAttribute("aria-pressed", String(page === id));
    byId(page).hidden = page !== id;
  }
}

function showLegacyTools(cells) {
  for (const control of document.querySelectorAll("[data-measurement-page]")) {
    control.hidden = !cells;
  }
  if (!cells) showMeasurementPage("physics-panel");
}

const routeEditor = mountRouteEditor({
  root: byId("route-editor"),
  read: () => scenario.value,
  write: setScenario,
  stand: () => currentStand,
  addMissing: model => addMissingStandEquipment?.(model),
  scene: () => currentScene?.(),
  showLegacyTools,
});
byId("planning-properties").addEventListener("click", () => routeEditor.selectTechnologyPage("properties"));
for (const button of document.querySelectorAll("[data-technology-page]")) {
  button.addEventListener("click", () => routeEditor.selectTechnologyPage(button.dataset.technologyPage));
}
for (const button of document.querySelectorAll("[data-measurement-page]")) {
  button.addEventListener("click", () => showMeasurementPage(button.dataset.measurementPage));
}
defaultScenario().then(value => {
  if (!scenario.value.trim()) setScenario(value, true);
}).catch(error => status("scenario-status", errorText(error), true));
