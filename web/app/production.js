const byId = (id) => document.getElementById(id);
const scenario = byId("scenario");
const revision = new URL(import.meta.url).search;
const pageSize = 12;
const time = new Intl.NumberFormat("ru", { maximumFractionDigits: 3 });
const runs = [];
const eventLabels = {
  released: "Задание поступило",
  delivered_to_inventory: "Компонент поступил",
  component_consumed: "Компонент списан",
  material_accepted: "Принято узлом",
  operation_started: "Обработка началась",
  operation_completed: "Обработка завершена",
  ready_for_transfer: "Готово к передаче",
  blocked: "Узел заблокирован",
  unblocked: "Узел освобождён",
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
let page = 0;
let currentScene;

export function setCurrentScene(provider, available) {
  currentScene = provider;
  byId("current-scene-option").disabled = !available;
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

function setScenario(value) {
  scenario.value = value;
  scenario.removeAttribute("aria-invalid");
  byId("save-scenario").disabled = !value.trim();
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

async function loadExample(onlyWhenEmpty = false) {
  try {
    const choice = byId("production-example").value;
    const example = await readExample(choice);
    if (onlyWhenEmpty && scenario.value.trim()) return;
    setScenario(example);
    byId("scenario-file").value = "";
    if (choice === "handoff-des.json") {
      byId("assignment-from-port").value = "m1-out";
      byId("assignment-to-port").value = "m2-in";
      byId("assignment-input-product").value = "raw-blank";
    }
    status("scenario-status", choice === "example.json"
      ? "Измените buffer_capacity с 1 на 0, чтобы сравнить блокировку станка."
      : "Пример передачи между станками открыт.");
  } catch (error) {
    status("scenario-status", errorText(error), true);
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
  const { events } = currentRun();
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
  const { summary, events } = currentRun();
  byId("metrics").replaceChildren();
  for (const [label, value] of [
    ["Годные", summary.good],
    ["Брак", summary.scrap],
    ["Осталось заданий", summary.remaining.length],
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
      job, event.node ?? event.stage, event.operation]);
  }
  if (!events.length) row(journal, ["—", "За период событий нет"]);
  const processing = Object.entries(summary.nodes).map(([node, metrics]) => (
    node + "   обработка " + time.format(metrics.processing_ms / 1000)
      + " с   блокировка " + time.format(metrics.blocked_ms / 1000) + " с"
  ));
  const buffers = Object.entries(summary.buffer_peaks).map(([stage, peak]) => stage + "   пик буфера " + peak);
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

scenario.addEventListener("input", () => {
  scenario.removeAttribute("aria-invalid");
  byId("save-scenario").disabled = !scenario.value.trim();
  status("scenario-status");
});
byId("scenario-file").addEventListener("change", async ({ currentTarget }) => {
  const [file] = currentTarget.files;
  if (!file) return;
  try {
    setScenario(await file.text());
    status("scenario-status", "Открыт " + file.name);
  } catch (error) {
    status("scenario-status", errorText(error), true);
  }
});
byId("example").addEventListener("click", () => loadExample());
byId("save-scenario").addEventListener("click", () => download(scenario.value, "scenario.json"));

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
      byId("empty").hidden = true;
      page = 0;
      showAssignmentChoices();
      showRun();
      status("scenario-status", "Прогон завершён.");
    },
    error: (error) => {
      scenario.setAttribute("aria-invalid", "true");
      status("scenario-status", error, true);
    },
  });
});
byId("validate-des").addEventListener("click", () => {
  work("validate", { scenario: scenario.value }, {
    result: () => {
      scenario.removeAttribute("aria-invalid");
      status("scenario-status", "Сценарий прошёл проверку.");
    },
    error: (error) => {
      scenario.setAttribute("aria-invalid", "true");
      status("scenario-status", error, true);
    },
  });
});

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
  const selected = byId("capture").value === "assignment";
  byId("assignment-field").hidden = !selected;
  byId("assignment-file").disabled = !selected;
  byId("assignment-file").required = selected;
});

byId("experiment-source").addEventListener("change", () => {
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
    if (!scene) throw new Error("Сначала откройте физическую сцену.");
    const commands = await (script === "file" ? byId("commands").files[0]?.text() : readExample(script));
    const ticks = byId("ticks").value;
    const seeds = byId("seeds").value;
    const capture = byId("capture").value;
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
        setObservations(result);
        byId("save-observations").onclick = () => download(result, "physical-observations.json");
        byId("save-observations").disabled = false;
        status("physics-status", "Эксперимент завершён. Замеры доступны для применения.");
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
  setScenario(previousScenario);
  byId("undo-binding").disabled = true;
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
      previousScenario = scenario.value;
      setScenario(result);
      byId("undo-binding").disabled = false;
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

loadExample(true);
