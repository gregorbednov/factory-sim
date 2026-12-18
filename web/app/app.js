const byId = (id) => document.getElementById(id);
const projectControls = ["import"];
const controls = ["playback", "step", "reset", "scene-toggle", "library", "inspector", "remove", "cut-part", "copy-part", "paste-part", "playback-speed", "diagram-scene-toggle", "diagram-inspector", ...projectControls];
const playback = byId("playback");
const formatTime = new Intl.NumberFormat("ru", { minimumFractionDigits: 1, maximumFractionDigits: 3 });
const notice = byId("notice");
const errorText = (error) => error instanceof Error ? error.message : String(error);

function showNotice(text) {
  notice.textContent = text;
  notice.hidden = !text;
}

async function startGraphics(startApp, history) {
  if (navigator.gpu) {
    try {
      return { demo: await startApp(byId("scene"), false, history.share()), backend: "WebGPU" };
    } catch (error) {
      console.info("Factory Sim: WebGPU initialization failed; trying WebGL2", error);
      const canvas = byId("scene");
      // A canvas that already had a WebGPU context cannot open a WebGL2 context.
      canvas.replaceWith(canvas.cloneNode(false));
    }
  }

  byId("boot").textContent = "Запускается режим совместимости WebGL2…";
  try {
    return { demo: await startApp(byId("scene"), true, history.share()), backend: "WebGL2" };
  } catch (error) {
    console.error("Factory Sim: WebGL2 initialization failed", error);
    throw new Error("Браузер не смог запустить WebGPU или WebGL2. Проверьте, что аппаратное ускорение включено.");
  }
}

let physicalBoot;
let physicalDemo;
let productionModule;
let projectDocument;
let projectFilename = "line.factory";
let projectBusy = false;
let productionDirty = false;
let sceneDirty = false;
let historyController;
const tabs = [{name: "Производственная ячейка", filename: projectFilename, workspace: location.hash || "#physical"}];
let activeTab = tabs[0];

async function historyState(tab = activeTab) {
  if (!tab) return new (await projectEngine()).BrowserHistory();
  tab.historyPromise ??= projectEngine().then(engine => new engine.BrowserHistory());
  const history = await tab.historyPromise;
  tab.history = history;
  if (tab === activeTab) historyController = history;
  return history;
}

function renderProjectTabs(reveal = false) {
  const strip = byId("project-tabs");
  const children = tabs.map(tab => {
    const card = document.createElement("div");
    card.className = "project-tab" + (tab === activeTab ? " active" : "");
    const choose = document.createElement("button");
    choose.type = "button";
    choose.textContent = tab.name;
    choose.title = tab.name + (tab.dirty ? " · Есть несохранённые изменения" : "");
    choose.setAttribute("aria-pressed", String(tab === activeTab));
    if (tab === activeTab) choose.id = "project-name";
    if (tab.dirty) {
      const mark = document.createElement("span");
      mark.className = "project-change";
      mark.textContent = " •";
      mark.setAttribute("aria-hidden", "true");
      choose.append(mark);
    }
    choose.addEventListener("click", () => projectAction(() => switchProject(tab)));
    const close = document.createElement("button");
    close.type = "button";
    close.textContent = "×";
    close.setAttribute("aria-label", "Закрыть проект «" + tab.name + "»");
    close.title = close.getAttribute("aria-label");
    close.addEventListener("click", () => projectAction(() => closeProject(tab)));
    card.append(choose, close);
    return card;
  });
  const add = document.createElement("button");
  add.type = "button";
  add.id = "new-tab";
  add.textContent = "+";
  add.title = "Создать проект";
  add.setAttribute("aria-label", add.title);
  add.addEventListener("click", () => byId("new").click());
  strip.replaceChildren(...children, add);
  if (reveal) {
    const target = strip.querySelector(".active") ?? add;
    const bounds = strip.getBoundingClientRect();
    const tabBounds = target.getBoundingClientRect();
    if (tabBounds.left < bounds.left) strip.scrollLeft -= bounds.left - tabBounds.left;
    else if (tabBounds.right > bounds.right) strip.scrollLeft += tabBounds.right - bounds.right;
  }
}

function syncTabDirty() {
  if (!activeTab) return;
  const dirty = sceneDirty || productionDirty;
  if (activeTab.dirty !== dirty) {
    activeTab.dirty = dirty;
    renderProjectTabs();
  }
}

function hasUnsavedProjects() {
  return tabs.some(tab => tab.dirty) || sceneDirty || productionDirty
    || (physicalDemo && JSON.parse(physicalDemo.status()).unsaved);
}

window.addEventListener("beforeunload", event => {
  if (hasUnsavedProjects()) {
    event.preventDefault();
    event.returnValue = true;
  }
});
function refreshDocumentCommands() {
  const running = Boolean(physicalDemo && JSON.parse(physicalDemo.status()).running);
  byId("open").disabled = projectBusy;
  byId("stand-experiment-tab").disabled=projectBusy || !activeTab;
  byId("new").disabled = projectBusy;
  byId("save").disabled = projectBusy || !activeTab;
  byId("save-as").disabled = projectBusy || !activeTab;
  byId("instructor-settings").disabled = projectBusy || !activeTab;
  byId("close-project").disabled = projectBusy || !activeTab;
  if (byId("new-tab")) byId("new-tab").disabled = projectBusy;
  for (const redo of [false, true]) {
    byId(redo ? "redo" : "undo").disabled = projectBusy || !activeTab || running || !historyController?.can_step(redo);
  }
}

const appRevision = new URL(import.meta.url).search;
const projectEngine = async () => (await import("./engine.js" + appRevision)).loadEngine();

function ensureProductionModule() {
  productionModule ??= import("./production.js" + appRevision).then(async module => {
    module.connectProjectHistory(await historyState(), () => physicalDemo?.record_scene_history());
    if (activeTab?.source && (JSON.parse(activeTab.source).production_model || JSON.parse(activeTab.source).experiments?.length)) {
      module.openProjectModel(JSON.parse(activeTab.source), "", await projectEngine());
    }
    return module;
  }).catch(error => {
    productionModule = undefined;
    throw error;
  });
  return productionModule;
}

async function currentProject() {
  if(activeTab?.deferred) return activeTab.source;
  if (physicalDemo) return physicalDemo.project_json();
  if (projectDocument) return projectDocument;
  const engine = await projectEngine();
  return physicalDemo?.project_json() ?? (projectDocument ??= engine.default_project_file());
}

function syncProjectIdentity(name, unsaved) {
  if (!activeTab) return;
  const translated = name === "Production cell" ? "Производственная ячейка" : name;
  if (activeTab.name !== translated) {
    activeTab.name = translated;
    renderProjectTabs();
  }
  sceneDirty = unsaved;
  syncTabDirty();
}

document.addEventListener("production-draft-change", event => {
  productionDirty = event.detail;
  syncTabDirty();
  refreshDocumentCommands();
});

function projectFeedback(message, error = false) {
  const target = byId("project-feedback");
  // Keep the testbed height stable when opening a project or undoing an edit.
  const footer = byId("physical-workspace").querySelector(".status");
  if (!error && !byId("physical-workspace").hidden) footer.append(target);
  else byId("empty-workspace").before(target);
  target.textContent = message;
  target.hidden = !message;
  target.classList.toggle("error", error);
}

async function notifyProductionModule(){notifyProduction(await ensureProductionModule());}
function notifyProduction(module) {
  module?.setCurrentScene(currentProject, true, physicalDemo, addMissingStandEquipment);
}

async function addMissingStandEquipment(model) {
  if (projectBusy) throw new Error("Дождитесь завершения операции с проектом.");
  projectBusy = true;
  refreshDocumentCommands();
  try {
    const engine = await projectEngine();
    await hydrateActiveProject();
    const history = await historyState();
    const source = await currentProject();
    if (physicalDemo) {
      const count = physicalDemo.add_missing_technology_equipment(model);
      const {name, unsaved} = JSON.parse(physicalDemo.status());
      syncProjectIdentity(name, unsaved);
      return count;
    }
    const {project, count} = JSON.parse(engine.materialize_technology_project_file(source, model));
    if (count) {
      history.record_scene(source, project);
      projectDocument = project;
      syncProjectIdentity(JSON.parse(project).name, true);
    }
    return count;
  } finally {
    projectBusy = false;
    refreshDocumentCommands();
  }
}

async function downloadProject(module, filename = projectFilename) {
  await hydrateActiveProject();
  const engine = await projectEngine();
  const input = await currentProject();
  const draft = module?.draftForProject(window.location.hash === "#production-model");
  const value=JSON.parse(input);
  if(module) value.experiments=module.projectExperiments();
  const json = engine.prepare_project_file(JSON.stringify(value), draft);
  const bytes=engine.factory_pack("project",json);
  if (draft && physicalDemo) physicalDemo.store_production_model(draft);
  projectDocument = json;
  const href = URL.createObjectURL(new Blob([bytes], {type: "application/octet-stream"}));
  const link = document.createElement("a");
  link.href = href;
  link.download = filename;
  link.click();
  setTimeout(() => URL.revokeObjectURL(href), 1000);
  projectFilename = filename;
  activeTab.filename = filename;
  activeTab.source = json;
  physicalDemo?.mark_saved();
  module?.projectSaved();
  notifyProduction(module);
  syncProjectIdentity(JSON.parse(json).name, false);
}

function confirmClosingProject(tab) {
  const dialog = byId("project-close-dialog");
  byId("closing-project-name").textContent = tab.name;
  dialog.returnValue = "cancel";
  return new Promise(resolve => {
    dialog.addEventListener("close", () => resolve(dialog.returnValue), {once: true});
    dialog.showModal();
  });
}

async function projectAction(action) {
  if (projectBusy) return;
  projectBusy = true;
  refreshDocumentCommands();
  try {
    await action();
  } catch (error) {
    projectFeedback(errorText(error), true);
  } finally {
    projectBusy = false;
    refreshDocumentCommands();
  }
}

let preferredQuality;
const checkLayers = ["layout-conflicts", "staff-routes", "access-zones"].map(id => byId(id));
function updateCheckLayers() {
  physicalDemo?.set_check_layers(...checkLayers.map(input => input.checked));
}
for (const input of checkLayers) input.addEventListener("change", updateCheckLayers);
byId("settings").addEventListener("click", () => {
  byId("settings-dialog").showModal();
});
byId("graphics-quality").addEventListener("change", ({currentTarget}) => {
  preferredQuality = currentTarget.value;
  physicalDemo?.set_graphics_quality(preferredQuality);
});
byId("reset-view").addEventListener("click", () => physicalDemo?.reset_view());

const fileMenu = byId("file-menu");
const samplesMenu = byId("examples-menu");

async function switchProject(next) {
  if (next === activeTab) return;
  if (physicalBoot) await physicalBoot;
  let module = await productionModule;
  if (module?.hasPendingCalculation()) throw new Error("Дождитесь завершения расчёта в текущем проекте.");
  if (activeTab) {
    activeTab.source = await currentProject();
    activeTab.workspace = location.hash || "#physical";
    activeTab.model = module?.captureProjectModel();
    activeTab.sceneDirty = physicalDemo ? JSON.parse(physicalDemo.status()).unsaved : sceneDirty;
    activeTab.dirty = activeTab.sceneDirty || productionDirty;
  }
  const engine = await projectEngine();
  const source = next ? (next.source ?? engine.default_project_file()) : engine.empty_project_file();
  const nextHistory = await historyState(next);
  const opened = JSON.parse(source);
  if (!module && (opened.production_model || opened.experiments?.length)) module = await ensureProductionModule();
  const fallback = module && !opened.production_model && !next?.model ? await module.defaultScenario() : "";
  if (physicalDemo) {
    const rendererSource=next?.deferred?engine.empty_project_file():source;
    const parked = physicalDemo.switch_document(rendererSource, nextHistory.share(), next?.parked);
    if (activeTab) activeTab.parked = parked;
    else parked.free();
    if (next) {
      next.parked = undefined;
      if (next.sceneDirty) physicalDemo.mark_project_unsaved();
      restoreRequestedView(physicalDemo, next);
    }
  }
  activeTab = next;
  projectFeedback("");
  projectDocument = next ? source : undefined;
  projectFilename = next?.filename ?? "line.factory";
  historyController = next ? nextHistory : undefined;
  sceneDirty = next?.sceneDirty ?? false;
  productionDirty = false;
  if (module) {
    module.connectProjectHistory(nextHistory, () => physicalDemo?.record_scene_history());
    if (next?.model) module.restoreProjectModel(next.model);
    else module.openProjectModel(opened, fallback, engine);
    notifyProduction(module);
  }
  if (next) {
    syncProjectIdentity(opened.name, sceneDirty);
    window.history.replaceState(null, "", next.workspace);
  }
  renderProjectTabs(true);
  showWorkspace();
}

async function hydrateActiveProject() {
  const tab = activeTab;
  if (!tab?.deferred) return;
  const engine = await projectEngine();
  if (tab !== activeTab || !tab.deferred) return;
  const value = JSON.parse(engine.factory_unpack(tab.deferred, "project")).value;
  const source = engine.prepare_project_file(JSON.stringify(value));
  physicalDemo?.replace_project(source);
  projectDocument = source;
  tab.source = source;
  tab.deferred = undefined;
  const module = await productionModule;
  if (tab === activeTab) module?.restoreArchivedExperiments(value.experiments ?? []);
}

async function installProject(source, filename, message, deferred) {
  const {name, production_model} = JSON.parse(source);
  const optimization = Boolean(production_model?.optimization_preset);
  const continueEditing = activeTab?.productionTab === "modeling" && production_model?.technology?.system;
  const tab = {name, source, filename,deferred, workspace: deferred || optimization || (production_model && !JSON.parse(source).parts.length) ? "#production-model" : "#physical",
    productionTab: optimization ? "optimization" : deferred && !continueEditing ? "calculation" : "modeling"};
  tabs.push(tab);
  try {
    await switchProject(tab);
  } catch (error) {
    tabs.splice(tabs.indexOf(tab), 1);
    throw error;
  }
  projectFeedback(message);
}

async function closeProject(tab) {
  const module = await productionModule;
  if (tab === activeTab && module?.hasPendingCalculation()) throw new Error("Дождитесь завершения расчёта в текущем проекте.");
  const dirty = tab === activeTab ? sceneDirty || productionDirty
    || (physicalDemo && JSON.parse(physicalDemo.status()).unsaved) : tab.dirty;
  if (dirty) {
    await switchProject(tab);
    const choice = await confirmClosingProject(tab);
    if (choice === "cancel") return;
    if (choice === "save") await downloadProject(await productionModule);
  }
  const index = tabs.indexOf(tab);
  if (activeTab === tab) await switchProject(tabs[index + 1] ?? tabs[index - 1]);
  tab.parked?.free();
  tab.history?.free();
  tabs.splice(index, 1);
  renderProjectTabs(true);
  refreshDocumentCommands();
}

for (const id of ["new", "open", "save-as", "instructor-settings", "close-project"]) byId(id).addEventListener("click", () => { fileMenu.open = false; });
byId("new").addEventListener("click", () => projectAction(async () => {
  const engine = await projectEngine();
  await installProject(engine.empty_project_file(), "line.factory", "Создан новый проект.");
}));
byId("close-project").addEventListener("click", () => projectAction(() => closeProject(activeTab)));
byId("open").addEventListener("click", () => byId("file").click());

const instructorOptions = [
  ["hide_fault_settings", "instructor-hide-fault-settings", true],
  ["hide_scene", "instructor-hide-scene", false],
  ["hide_inspector", "instructor-hide-inspector", false],
];
const instructorDialog = byId("instructor-dialog");

function restoreRequestedView(demo, tab) {
  if (tab?.showFullView) {
    demo.show_full_view();
    tab.showFullView = false;
  }
}

byId("instructor-settings").addEventListener("click", () => projectAction(async () => {
  await hydrateActiveProject();
  const {instructor_view: view} = JSON.parse(await currentProject());
  for (const [key, id, defaultValue] of instructorOptions) {
    byId(id).checked = view?.[key] ?? defaultValue;
  }
  instructorDialog.returnValue = "cancel";
  instructorDialog.showModal();
}));

instructorDialog.addEventListener("close", () => {
  const action = instructorDialog.returnValue;
  if (action !== "apply" && action !== "show-all") return;
  const view = Object.fromEntries(instructorOptions.map(([key, id]) => [key, byId(id).checked]));
  projectAction(async () => {
    if (physicalBoot) await physicalBoot;
    if (action === "show-all") activeTab.showFullView = true;
    if (physicalDemo) {
      physicalDemo.set_instructor_view(view.hide_fault_settings, view.hide_scene, view.hide_inspector);
      restoreRequestedView(physicalDemo, activeTab);
      const {name, unsaved} = JSON.parse(physicalDemo.status());
      syncProjectIdentity(name, unsaved);
    } else {
      const project = JSON.parse(await currentProject());
      if (instructorOptions.some(([key, , fallback]) => view[key] !== (project.instructor_view?.[key] ?? fallback))) {
        project.instructor_view = view;
        projectDocument = JSON.stringify(project);
        activeTab.source = projectDocument;
        syncProjectIdentity(project.name, true);
      }
    }
  });
});
byId("save").addEventListener("click", () => projectAction(async () => {
  await downloadProject(await productionModule);
  projectFeedback("Проект скачан · " + projectFilename);
}));
byId("save-as").addEventListener("click", () => {
  const dialog = byId("project-save-as-dialog");
  const field = byId("project-save-as-name");
  dialog.returnValue = "cancel";
  field.value = projectFilename;
  dialog.showModal();
  field.select();
});
byId("project-save-as-dialog").addEventListener("close", ({currentTarget}) => {
  if (currentTarget.returnValue !== "save") return;
  const name = byId("project-save-as-name").value.trim().replace(/[\/]/g, "-");
  if (!name) return;
  projectAction(async () => {
    await downloadProject(await productionModule, /\.factory$/i.test(name) ? name : name + ".factory");
    projectFeedback("Проект скачан · " + projectFilename);
  });
});

byId("file").addEventListener("change", ({currentTarget}) => {
  const [file] = currentTarget.files;
  currentTarget.value = "";
  if (!file) return;
  projectAction(async () => {
    const engine = await projectEngine();
    const bytes=new Uint8Array(await file.arrayBuffer());
    if(location.hash==="#production-model") {
      const preview=engine.factory_planning_overview(bytes);
      if(preview){await installProject(preview,file.name,"Открыт проект · "+file.name,bytes);return;}
    }
    const {kind,value}=JSON.parse(engine.factory_unpack(bytes,""));
    if(kind==="project"){await installProject(engine.prepare_project_file(JSON.stringify(value)),file.name,"Открыт проект · "+file.name);return;}
    if(!activeTab)await installProject(engine.empty_project_file(),"line.factory","Создан новый проект.");
    await hydrateActiveProject();
    if(kind==="equipment"){
      const dialog=byId("add-equipment-dialog");
      byId("equipment-destination").textContent=value.name+" → "+activeTab.name;
      dialog.returnValue="cancel";
      const choice=new Promise(resolve=>dialog.addEventListener("close",()=>resolve(dialog.returnValue),{once:true}));
      dialog.showModal();
      if(await choice!=="add")return;
      location.hash="#physical";showWorkspace();if(physicalBoot)await physicalBoot;
      if(!physicalDemo)throw new Error("Сначала откройте имитационный стенд.");
      physicalDemo.import_equipment(bytes);projectFeedback("Оборудование добавлено · "+file.name);return;
    }
    await showStandExperiment();
    await (await ensureProductionModule()).importFactoryInput(kind,value,file.name);

  });
});

samplesMenu.addEventListener("toggle", async () => {
  if (!samplesMenu.open || byId("example-actions").childElementCount) return;
  const message = byId("samples-message");
  message.hidden = false;
  message.textContent = "Готовятся миниатюры…";
  try {
    const engine = await projectEngine();
    const cards = JSON.parse(engine.project_samples()).map(({title, description}, index) => {
      const button = document.createElement("button");
      button.type = "button";
      button.className = "sample-card";
      const canvas = document.createElement("canvas");
      canvas.setAttribute("aria-hidden", "true");
      const bytes = engine.sample_project_preview(index);
      [canvas.width, canvas.height] = bytes;
      const context = canvas.getContext("2d");
      context?.putImageData(new ImageData(new Uint8ClampedArray(bytes.subarray(2)), canvas.width, canvas.height), 0, 0);
      const copy = document.createElement("span");
      const heading = document.createElement("strong");
      heading.textContent = title;
      const note = document.createElement("small");
      note.textContent = description;
      copy.append(heading, note);
      button.append(canvas, copy);
      button.addEventListener("click", () => {
        samplesMenu.open = false;
        samplesMenu.querySelector("summary").focus();
        projectAction(() => installProject(engine.sample_project_file(index), "line.factory", "Открыт пример · " + title));
      });
      return button;
    });
    byId("example-actions").replaceChildren(...cards);
    message.hidden = true;
  } catch (error) {
    message.textContent = errorText(error);
  }
});

for (const redo of [false, true]) {
  byId(redo ? "redo" : "undo").addEventListener("click", () => projectAction(async () => {
    const history = await historyState();
    physicalDemo?.record_scene_history();
    const entry = history.step(redo);
    if (!entry) return;
    const {scene, model} = JSON.parse(entry);
    if (scene !== undefined) {
      if (physicalDemo) {
        physicalDemo.restore_scene_history(scene);
        const status = JSON.parse(physicalDemo.status());
        syncProjectIdentity(status.name, status.unsaved);
      } else {
        const restored = JSON.parse(scene);
        const current = JSON.parse(await currentProject());
        restored.production_model = current.production_model;
        restored.instructor_view = current.instructor_view;
        projectDocument = JSON.stringify(restored);
        syncProjectIdentity(restored.name, true);
      }
      notifyProduction(await productionModule);
    } else {
      (await ensureProductionModule()).restoreHistoryModel(model);
    }
    projectFeedback(redo ? "Правка повторена." : "Правка отменена.");
  }));
}

document.addEventListener("pointerdown", event => {
  for (const menu of [fileMenu, samplesMenu]) if (!menu.contains(event.target)) menu.open = false;
});
// Handle object shortcuts before the canvas consumes keyboard events.
document.addEventListener("keydown", event => {
  if (!(event.ctrlKey || event.metaKey) || event.altKey || event.shiftKey || event.repeat ||
      !activeTab || projectBusy || fileMenu.open || samplesMenu.open || document.querySelector("dialog[open]") ||
      event.target.closest?.("input,textarea,select,[contenteditable]") || getSelection()?.isCollapsed === false) return;
  const command = {c: "copy", x: "cut", v: "paste"}[event.key.toLowerCase()];
  if (!command) return;
  if (!byId("production-workspace").hidden) {
    const button = (command === "copy" ? byId("copy-route-card") : null) ?? byId(command + "-equipment");
    if (!button || button.disabled || !button.getClientRects().length) return;
    button.click();
  } else {
    if (!physicalDemo || location.hash === "#process-diagram") return;
    try {
      if (!physicalDemo[command + "_equipment"](true)) return;
    } catch (error) { projectFeedback(errorText(error), true); }
  }
  event.preventDefault();
  event.stopPropagation();
}, true);

document.addEventListener("keydown", event => {
  if (event.key === "Escape") {
    for (const menu of [fileMenu, samplesMenu]) if (menu.open) {
      menu.open = false;
      menu.querySelector("summary").focus();
    }
  }
  if (event.key === "Delete" && !event.defaultPrevented && !event.repeat
      && !event.ctrlKey && !event.metaKey && !event.altKey && !event.shiftKey
      && activeTab && !projectBusy && !byId("physical-workspace").hidden
      && location.hash !== "#process-diagram" && !fileMenu.open && !samplesMenu.open
      && !document.querySelector("dialog[open]")
      && !(event.target instanceof HTMLElement && event.target.closest("input,textarea,select,[contenteditable]"))
      && physicalDemo?.delete_selected_from_shortcut()) {
    event.preventDefault();
  }
  if (!(event.ctrlKey || event.metaKey) || event.altKey || event.repeat
      || document.querySelector("dialog[open]")) return;
  const key = event.key.toLowerCase();
  const editingText = event.target instanceof HTMLElement && event.target.closest("input,textarea,[contenteditable]");
  const commands = event.shiftKey ? {s: "save-as", z: editingText ? null : "redo"}
    : {o: "open", s: "save", z: editingText ? null : "undo", y: editingText ? null : "redo"};
  const command = commands[key];
  if (command) {
    event.preventDefault();
    byId(command).click();
  }
});

function applyPhysicalView() {
  const diagram = window.location.hash === "#process-diagram";
  physicalDemo?.set_process_diagram(diagram);
  byId("physical-stage").setAttribute("aria-label", diagram ? "Схема автоматизации" : "Трёхмерная сцена");
  byId("scene").setAttribute("aria-label", diagram
    ? "Схема водяного контура. Выбирайте и перемещайте оборудование и линии."
    : "Производственная линия. Перетаскивайте оборудование на паузе.");
}

const workspaceSwitcher = byId("workspace-switcher");
const workspaceOptions = ["physical-mode", "production-mode", "process-mode"];
for (const id of workspaceOptions) byId(id).addEventListener("click", () => {
  workspaceSwitcher.open = false;
  workspaceSwitcher.querySelector("summary").focus();
});
document.addEventListener("pointerdown", (event) => {
  if (!workspaceSwitcher.contains(event.target)) workspaceSwitcher.open = false;
});
workspaceSwitcher.addEventListener("keydown", event => {
  if (event.key === "Escape") {
    workspaceSwitcher.open = false;
    workspaceSwitcher.querySelector("summary").focus();
  }
});

function selectStandTab(tab) {
  if (activeTab) activeTab.standTab = tab;
  const experiment=tab==="experiment" && location.hash!=="#process-diagram";
  byId("stand-experiment-page").hidden=!experiment;
  byId("physical-stage").hidden=experiment;
  byId("stand-experiment-tab").setAttribute("aria-pressed",String(experiment));
  if(experiment) byId("physics-panel").hidden=false;
  for (const [id, value] of [["simulation-tools", "simulation"], ["library", "library"], ["stand-view-tab", "view"]]) {
    byId(id).setAttribute("aria-pressed", String(tab === value));
    byId("stand-" + value + "-tools").hidden = tab !== value;
  }
}

function selectDiagramTab(tab) {
  if (activeTab) activeTab.diagramTab = tab;
  for (const value of ["drawing", "view"]) {
    byId("diagram-" + value + "-tab").setAttribute("aria-pressed", String(tab === value));
    byId("diagram-" + value + "-tools").hidden = tab !== value;
  }
}

for (const value of ["drawing", "view"]) {
  byId("diagram-" + value + "-tab").addEventListener("click", () => selectDiagramTab(value));
}

function selectProductionTab(tab) {
  if(tab==="modeling" && activeTab?.deferred && location.hash==="#production-model") {
    hydrateActiveProject().then(()=>notifyProductionModule()).catch(showProductionError);
  }
  if (["orders","optimization"].includes(tab) && byId(tab + "-view").hidden) tab = "calculation";
  byId("run").closest(".ribbon-group").hidden = tab !== "calculation";
  byId("planning-context").hidden = tab === "calculation";
  for (const hint of document.querySelectorAll("[data-planning-hint]")) {
    hint.hidden = hint.dataset.planningHint !== tab;
  }
  if (activeTab) activeTab.productionTab = tab;
  const graph = tab === "modeling";
  byId("planning-graph-tools").hidden = !graph;
  byId("planning-calculation-tools").hidden = graph;
  for (const control of document.querySelectorAll(".ribbon-tabs [data-technology-page]")) {
    control.setAttribute("aria-pressed",String(graph && control.dataset.current === "true"));
  }
  for (const button of document.querySelectorAll("[data-production-tab]")) {
    button.setAttribute("aria-pressed", String(button.dataset.productionTab === tab));
  }
  for (const panel of document.querySelectorAll("[data-production-content]")) {
    panel.hidden = panel.dataset.productionContent !== tab;
  }
}

async function showStandExperiment() {
  await hydrateActiveProject();
  const project=activeTab, module=await ensureProductionModule();
  if(!project||project!==activeTab)return;
  notifyProduction(module);
  activeTab.standTab="experiment";
  if(location.hash!=="#physical")location.hash="#physical";
  selectStandTab("experiment");
  byId("stand-experiment-page").scrollTop=0;
}
document.addEventListener("show-stand-experiment",()=>showStandExperiment().catch(showProductionError));
byId("stand-experiment-tab").onclick=()=>showStandExperiment().catch(showProductionError);
byId("back-to-scene").onclick=()=>selectStandTab("simulation");
document.addEventListener("go-to-planning",({detail})=>{
  if(!activeTab)return;
  activeTab.productionTab=detail;
  if(location.hash!=="#production-model")location.hash="#production-model";
  openProductionPanel(detail);
});
function openProductionPanel(tab) {
  selectProductionTab(tab);
  const panel = document.querySelector(`[data-production-content="${tab}"]`);
  panel?.scrollIntoView({block: "start"});
  panel?.focus({preventScroll: true});
}
byId("planning-open-routes").addEventListener("click", () => {
  document.querySelector('[data-technology-page="maps"]').click();
});
for (const control of document.querySelectorAll(".ribbon-tabs [data-technology-page]")) {
  control.addEventListener("click", () => selectProductionTab("modeling"));
}
document.addEventListener("production-panel", event => openProductionPanel(event.detail));
for (const button of document.querySelectorAll("[data-production-tab]")) {
  button.addEventListener("click", () => openProductionPanel(
    button.dataset.productionTab
  ));
}

function showWorkspace() {
  window.scrollTo(0, 0);
  projectFeedback("");
  byId("empty-workspace").hidden = Boolean(activeTab);
  document.querySelector(".mode-navigation").hidden = !activeTab;
  if (!activeTab) {
    byId("physical-workspace").hidden = true;
    byId("production-workspace").hidden = true;
    return;
  }
  selectStandTab(activeTab.standTab ?? "simulation");
  selectDiagramTab(activeTab.diagramTab ?? "drawing");
  selectProductionTab(activeTab.productionTab ?? "modeling");
  const hash = window.location.hash;
  const production = hash === "#production-model";
  const ribbon = production ? "production" : hash === "#process-diagram" ? "process" : "physical";
  for (const name of ["physical", "production", "process"]) byId(name + "-ribbon").hidden = name !== ribbon;
  byId("physical-workspace").hidden = production;
  byId("production-workspace").hidden = !production;
  const active = production ? "production-mode" : hash === "#process-diagram" ? "process-mode" : "physical-mode";
  byId("current-workspace").textContent = byId(active).querySelector("strong").textContent;
  byId("current-workspace-description").textContent = byId(active).querySelector("small").textContent;
  byId("current-workspace-icon").setAttribute("href", byId(active).querySelector("use").getAttribute("href"));
  for (const id of workspaceOptions) {
    if (id === active) byId(id).setAttribute("aria-current", "page");
    else byId(id).removeAttribute("aria-current");
  }
  if (production) {
    physicalDemo?.close_library();
    ensureProductionModule().then(notifyProduction).catch(showProductionError);
  } else {
    if(activeTab?.deferred){
      hydrateActiveProject().then(showWorkspace).catch(error=>{activeTab.productionTab="calculation";location.hash="#production-model";showProductionError(error);});
      return;
    }
    applyPhysicalView();
    physicalBoot ??= boot().catch((error) => {
      controls.forEach((id) => { byId(id).disabled = true; });
      byId("boot").textContent = `Не удалось запустить Factory Sim. ${errorText(error)}`;
      byId("state").textContent = "Сцена недоступна";
    });
  }
}

function showProductionError(error) {
  if (location.hash !== "#production-model") projectFeedback(errorText(error),true);
  const status = byId("production-error");
  status.hidden = false;
  status.textContent = errorText(error);
  status.classList.add("error");
}

async function boot() {
  byId("boot").textContent = "Загружается редактор Factory Sim…";
  const revision = new URL(import.meta.url).search;
  const { loadEngine } = await import("./engine.js" + revision);
  const { start_app } = await loadEngine();
  const { demo, backend } = await startGraphics(start_app, await historyState());
  if (projectDocument) {
    demo.replace_project(projectDocument);
    if (sceneDirty) demo.mark_project_unsaved();
  }
  physicalDemo = demo;
  restoreRequestedView(demo, activeTab);
  updateCheckLayers();
  if (preferredQuality) demo.set_graphics_quality(preferredQuality);
  else byId("graphics-quality").value = demo.graphics_quality();
  byId("reset-view").disabled = false;
  applyPhysicalView();
  productionModule?.then(notifyProduction).catch(showProductionError);
  byId("graphics").textContent = backend;
  byId("graphics").hidden = false;
  byId("splash").hidden = true;

  let last;
  let running = false;
  const modelDialog = byId("model-dialog");
  const openModelDialog = () => {
    if (!running && !modelDialog.open) {
      byId("model-form").reset();
      byId("model-error").hidden = true;
      modelDialog.showModal();
    }
  };
  function update() {
    const current = demo.status();
    if (!activeTab) return;
    refreshDocumentCommands();
    if (current === last) return;
    last = current;
    const { seconds, name, edited, good, scrap, library_open, library_category, playback_speed, can_remove, can_paste, inspector_open, scene_open, diagram_sheets_visible, diagram_grid_visible, diagram_panel, diagram_has_nodes, diagram_has_selection, running: isRunning, unsaved: isUnsaved } = JSON.parse(current);
    running = isRunning;
    syncProjectIdentity(name, isUnsaved);
    const nextAction = running ? "Пауза" : "Пуск";
    playback.disabled = false;
    playback.title = nextAction;
    byId("playback-label").textContent = nextAction;
    playback.setAttribute("aria-label", nextAction);
    byId("play-icon").toggleAttribute("hidden", running);
    byId("pause-icon").toggleAttribute("hidden", !running);
    byId("step").disabled = running;
    byId("reset").disabled = false;
    byId("playback-speed").disabled = false;
    byId("playback-speed").value = String(playback_speed);
    const speed = byId("playback-speed-value");
    speed.disabled = false;
    if (document.activeElement !== speed) speed.value = String(playback_speed);
    byId("library").disabled = running;
    byId("import-equipment").disabled = running;
    if (running && activeTab.standTab === "library") selectStandTab("simulation");
    for (const button of document.querySelectorAll("[data-library-category]")) {
      button.disabled = running;
      button.setAttribute("aria-pressed", library_open && library_category === Number(button.dataset.libraryCategory));
    }
    for (const prefix of ["", "diagram-"]) {
      for (const [key, pressed] of [["scene-toggle", scene_open], ["inspector", inspector_open]]) {
        const button = byId(prefix + key);
        button.disabled = false;
        button.setAttribute("aria-pressed", pressed);
      }
    }
    for (const button of document.querySelectorAll("[data-diagram-tool]")) {
      const command = button.dataset.diagramTool;
      const active = {sheets: diagram_sheets_visible, grid: diagram_grid_visible,
        properties: diagram_panel === "properties", connections: diagram_panel === "connections"};
      if (command in active) button.setAttribute("aria-pressed", String(active[command]));
      button.disabled = command === "sheets" || command === "grid" ? false
        : command === "properties" || command === "connections" ? !diagram_has_selection : !diagram_has_nodes;
    }
    byId("remove").disabled = !can_remove;
    byId("cut-part").disabled = !can_remove;
    byId("copy-part").disabled = !can_remove;
    byId("paste-part").disabled = !can_paste;
    for (const id of projectControls) byId(id).disabled = running;
    byId("state").textContent = running ? "В работе" : edited ? "Пауза. Пуск или шаг применит изменения" : "На паузе";
    byId("time").textContent = `${formatTime.format(seconds)} с`;
    byId("good").textContent = good ?? "—";
    byId("scrap").textContent = scrap ?? "—";
  }

  function action(fn) {
    return async () => {
      try {
        await fn();
        showNotice("");
        update();
      } catch (error) {
        showNotice(errorText(error));
      }
    };
  }

  playback.addEventListener("click", action(() => demo.set_running(!running)));
  byId("step").addEventListener("click", action(() => demo.step()));
  byId("cut-part").addEventListener("click", action(() => demo.cut_equipment(false)));
  byId("copy-part").addEventListener("click", action(() => demo.copy_equipment(false)));
  byId("paste-part").addEventListener("click", action(() => demo.paste_equipment(false)));
  const speed = byId("playback-speed-value");
  const setSpeed = value => {
    try {
      demo.set_playback_speed(value);
    } finally {
      speed.value = String(JSON.parse(demo.status()).playback_speed);
    }
  };
  byId("playback-speed").addEventListener("change", action(() => setSpeed(Number(byId("playback-speed").value))));
  speed.addEventListener("change", action(() => setSpeed(speed.value.trim() ? Number(speed.value.trim().replace(",", ".")) : NaN)));
  speed.addEventListener("keydown", event => { if (event.key === "Enter") speed.blur(); });
  byId("simulation-tools").addEventListener("click", action(() => {
    selectStandTab("simulation");
    demo.close_library();
  }));
  byId("stand-view-tab").addEventListener("click", action(() => {
    selectStandTab("view");
    demo.close_library();
  }));
  byId("library").addEventListener("click", action(() => {
    demo.set_library_category(0);
    selectStandTab("library");
  }));
  for (const button of document.querySelectorAll("[data-library-category]")) {
    button.addEventListener("click", action(() => demo.set_library_category(Number(button.dataset.libraryCategory))));
  }
  for (const prefix of ["", "diagram-"]) {
    byId(prefix + "scene-toggle").addEventListener("click", action(() => demo.toggle_scene()));
    byId(prefix + "inspector").addEventListener("click", action(() => demo.toggle_inspector()));
  }
  for (const button of document.querySelectorAll("[data-diagram-tool]")) {
    button.addEventListener("click", action(() => demo.diagram_command(button.dataset.diagramTool)));
  }
  byId("remove").addEventListener("click", action(() => demo.remove_selected()));
  byId("reset").addEventListener("click", action(() => demo.reset()));
  byId("import").addEventListener("click", openModelDialog);
  const equipmentFile = byId("equipment-file");
  byId("import-equipment").addEventListener("click", () => equipmentFile.click());
  equipmentFile.addEventListener("change", action(async () => {
    const file = equipmentFile.files[0];
    equipmentFile.value = "";
    if (!file) return;
    const tab = activeTab;
    const bytes = new Uint8Array(await file.arrayBuffer());
    if (activeTab === tab) demo.import_equipment(bytes);
  }));
  byId("model-cancel").addEventListener("click", () => modelDialog.close());
  byId("model-form").addEventListener("submit", async (event) => {
    event.preventDefault();
    const file = byId("model-file").files[0];
    if (!file) return;
    const error = byId("model-error");
    const submit = byId("model-submit");
    error.hidden = true;
    submit.disabled = true;
    try {
      if (file.size > 32 * 1024 * 1024) throw new Error("Модель превышает 32 МиБ.");
      demo.import_model(
        file.name,
        new Uint8Array(await file.arrayBuffer()),
        Number(byId("model-scale").value),
        byId("model-up").value === "z",
        Number(byId("model-mass").value),
      );
      modelDialog.close();
      update();
    } catch (cause) {
      error.textContent = errorText(cause);
      error.hidden = false;
    } finally {
      submit.disabled = false;
    }
  });
  const timer = setInterval(update, 200);
  window.addEventListener("pagehide", (event) => {
    if (!event.persisted) {
      clearInterval(timer);
      demo.destroy();
    }
  });
  update();
}

window.addEventListener("hashchange", showWorkspace);
renderProjectTabs();
refreshDocumentCommands();
showWorkspace();

async function checkWebUpdate() {
  const current = new URL(import.meta.url).searchParams.get("v");
  if (!current) return;
  try {
    const response = await fetch("./build.json?t=" + Date.now(), {cache: "no-store"});
    if (!response.ok) return;
    const {revision, version} = await response.json();
    if (!/^\d+$/.test(revision) || revision === current || typeof version !== "string") return;

    const dialog = byId("update-dialog");
    const installed = document.querySelector('meta[name="factory-version"]').content;
    byId("update-version").textContent = installed === version
      ? "Доступна новая сборка веб-версии Factory Sim " + version + "."
      : "Factory Sim " + installed + " → " + version;
    byId("update-later").onclick = () => dialog.close();
    byId("update-apply").onclick = () => {
      if (projectBusy || hasUnsavedProjects()) {
        byId("update-save").hidden = false;
        return;
      }
      const url = new URL(location.href);
      url.searchParams.set("v", revision);
      location.replace(url);
    };
    function offer() {
      if (document.querySelector("dialog[open]")) return;
      document.removeEventListener("close", offer, true);
      dialog.showModal();
    }
    document.addEventListener("close", offer, true);
    offer();
  } catch {
    // Startup also works offline and on static hosts without a build manifest.
  }
}
void checkWebUpdate();
