const revision = new URL(import.meta.url).search;
const { loadEngine } = await import("./engine.js" + revision);
const { renderTechnology } = await import("./technology-editor.js" + revision);
const { statistic } = await import("./planning-inputs.js" + revision);
const { routeViewEdit } = await import("./route-map.js" + revision);

function element(tag, text, className) {
  const node = document.createElement(tag);
  if (text) node.textContent = text;
  if (className) node.className = className;
  return node;
}

function button(text, action, enabled = true) {
  const node = element("button", text);
  node.type = "button";
  node.disabled = !enabled;
  node.addEventListener("click", action);
  return node;
}

function field(label, input) {
  const node = element("label");
  node.append(label, input);
  return node;
}

function input(value = "", type = "text") {
  const node = element("input");
  node.type = type;
  node.value = value;
  if (type === "number") node.min = "0";
  return node;
}

function select(value, choices) {
  const node = element("select");
  for (const choice of choices) {
    const [key, label] = typeof choice === "string" ? [choice, choice] : choice;
    node.add(new Option(label, key));
  }
  if (choices.some(choice => (typeof choice === "string" ? choice : choice[0]) === value)) node.value = value;
  return node;
}

function checkbox(checked) {
  const node = element("input");
  node.type = "checkbox";
  node.checked = checked;
  return node;
}

function row(...items) {
  const node = element("div", "", "actions route-row");
  node.append(...items);
  return node;
}

function form(...items) {
  const node = element("div", "", "route-form");
  node.append(...items);
  return node;
}

function numericOrFormula(input) {
  const text = input.value.trim();
  if (!text) return null;
  const value = Number(text);
  return Number.isFinite(value) ? value : text;
}

const kinds = { input: "Вход", stock: "Из запаса", output: "Выпуск", unassigned: "Назначьте станок" };

function stepWarning(step) {
  return {
    unknown_stage: "Ячейка отсутствует в модели",
    missing_executor: "Для шага нет исполнителя",
    material_mismatch: "Несовместимые материалы · " + (step?.previous_output ?? "—") + " → " + (step?.input ?? "—"),
  }[step?.problem];
}

function dropTarget(element, effect, accepts, drop) {
  element.addEventListener("dragover", event => {
    if (!accepts()) return;
    event.preventDefault();
    event.dataTransfer.dropEffect = effect;
    element.classList.add("drop-hover");
  });
  element.addEventListener("dragleave", event => {
    if (!element.contains(event.relatedTarget)) element.classList.remove("drop-hover");
  });
  element.addEventListener("drop", event => {
    element.classList.remove("drop-hover");
    if (!accepts()) return;
    event.preventDefault();
    drop();
  });
}

function drawGraph(graph, selected, selectStep, moveStep, fit) {
  const viewport = element("div", "", "route-viewport");
  viewport.tabIndex = 0;
  viewport.setAttribute("role", "region");
  viewport.setAttribute("aria-label", "Маршрут изделия");
  const area = element("div", "", "route-dag");
  const nodeSize = [164, 72], step = [238, 98], inset = 48;
  let dragged;
  const width = Math.max(1, ...graph.nodes.map(n => n.column + 1)) * step[0];
  const height = Math.max(1, ...graph.nodes.map(n => n.row + 1)) * step[1];
  area.style.width = width + "px";
  area.style.height = height + "px";
  const canvas = element("canvas");
  canvas.width = width;
  canvas.height = height;
  canvas.setAttribute("aria-hidden", "true");
  area.append(canvas);
  const context = canvas.getContext("2d");
  if (context) {
    context.strokeStyle = "#77e3c1";
    context.lineWidth = 1.5;
    for (const [a, b] of graph.edges) {
      const from = graph.nodes[a], to = graph.nodes[b];
      const x1 = from.column * step[0] + inset + nodeSize[0], y1 = from.row * step[1] + 53;
      const x2 = to.column * step[0] + inset, y2 = to.row * step[1] + 53;
      const bend = x2 - 16;
      context.beginPath();
      context.moveTo(x1, y1);
      context.lineTo(bend, y1);
      context.lineTo(bend, y2);
      context.lineTo(x2 - 2, y2);
      context.lineTo(x2 - 8, y2 - 4);
      context.moveTo(x2 - 2, y2);
      context.lineTo(x2 - 8, y2 + 4);
      context.stroke();
    }
  }
  const predecessors = new Map();
  for (const [from, to] of graph.edges) {
    if (!predecessors.has(to)) predecessors.set(to, []);
    predecessors.get(to).push(graph.nodes[from].label);
  }
  for (const [index, {target, ...node}] of graph.nodes.entries()) {
    const editable = target && node.kind !== "output";
    const card = element(editable ? "button" : "div", "", "route-node " + node.kind);
    const detail = node.step ? node.detail + " · станков: " + node.step.executors : node.detail || kinds[node.kind] || "Операция";
    const flow = node.step && (node.step.input ?? "—") + " → " + (node.step.output ?? "—");
    card.style.left = (node.column * step[0] + inset) + "px";
    card.style.top = node.row * step[1] + "px";
    const previous = predecessors.get(index);
    if (previous) card.setAttribute("aria-description", "После " + previous.join(", "));
    card.title = [node.label, detail, flow, stepWarning(node.step)].filter(Boolean).join("\n");
    if (node.step?.issue) card.classList.add("route-node-issue");
    card.append(element("strong", node.label), element("small", detail));
    if (flow) card.append(element("small", flow));
    const matchesSelection = target && selected?.product === target.product && selected.index === target.index;
    if (editable) {
      card.dataset.step = JSON.stringify(target);
      card.type = "button";
      card.draggable = true;
      card.setAttribute("aria-pressed", String(matchesSelection && !selected.insert));
      card.addEventListener("click", () => selectStep(target, false));
      card.addEventListener("dragstart", event => {
        dragged = target;
        event.dataTransfer.effectAllowed = "move";
        event.dataTransfer.setData("text/plain", node.label);
      });
      card.addEventListener("dragend", () => {
        dragged = undefined;
        area.querySelectorAll(".drop-hover").forEach(node => node.classList.remove("drop-hover"));
      });
    }
    area.append(card);
    if (target) {
      const insert = button("+", () => selectStep(target, true));
      insert.className = "route-insert";
      insert.dataset.step = JSON.stringify(target);
      insert.title = node.kind === "output" ? "Добавить шаг в конец" : "Вставить шаг перед «" + node.label + "»";
      insert.setAttribute("aria-label", insert.title + " · " + target.product);
      insert.setAttribute("aria-pressed", String(matchesSelection && selected.insert));
      insert.style.left = node.column * step[0] + "px";
      insert.style.top = node.row * step[1] + "px";
      dropTarget(insert, "move",
        () => dragged?.product === target.product && target.index !== dragged.index && target.index !== dragged.index + 1,
        () => moveStep(dragged, target));
      area.append(insert);
    }
  }
  viewport.append(area);
  if (fit) {
    requestAnimationFrame(() => {
      if (!viewport.isConnected) return;
      const margin = parseFloat(getComputedStyle(viewport).paddingInlineStart) * 2;
      area.style.zoom = String(Math.min(1, (viewport.clientWidth - margin) / width, (viewport.clientHeight - margin) / height));
    });
  }
  return viewport;
}

export function mountRouteEditor({root, read, write, stand, scene, showLegacyTools, addMissing, download,
  writeSynced = write, initializeEngine = loadEngine}) {
  let product = "";
  let tab;
  let technologyState = {};
  let equipmentSearch = "";
  let equipmentGroup;
  let routeReturn;
  let catalogFromEquipment = false;
  let assignmentRemoval;
  let selectedOperation = "";
  let stage = "";
  let cellEdit = "";
  let cellsOpen = false;
  let equipment = "";
  let assignmentOperation = "";
  let bomOpen = false;
  let graphSelection;
  let graphScroll = [0, 0];
  let graphFocus = false;
  let returnToStep;
  let graphFit = false;
  let revision = 0;
  let message = "";
  let messageError = false;
  let engine;
  let presets;
  let addingMissing = false;
  let syncedScenario;
  let syncError;
  let projectSource;

  const refresh = async () => {
    const current = ++revision;
    if (!read().trim()) return;
    try {
      engine ??= await initializeEngine();
      if (current !== revision) return;
      const source = stand()?.project_json() ?? await scene();
      if (current !== revision) return;
      projectSource = source;
      const json = read();
      const view = JSON.parse(engine.production_editor_state(json, product));
      const system = view.scenario.technology?.system;
      // Refresh property panels from committed state, including undo and calendar changes.
      if (technologyState.draft) technologyState.draft = structuredClone(view.scenario.technology?.nodes.find(n=>n.id===technologyState.draft.id));
      if (technologyState.operation?.id) technologyState.operation = structuredClone(system?.operations.find(o=>o.id===technologyState.operation.id));
      const unresolved = view.legacy_material_mappings?.some(entry => entry.candidates.length !== 1);
      if (technologyState.networkPage === "maps" && system && system.routes.length <= 1 && !unresolved && syncedScenario !== json) {
        syncedScenario = json;
        syncError = undefined;
        try {
          const synced = engine.production_editor_edit(json, JSON.stringify({kind:"technology", edit:{kind:"network", edit:routeViewEdit("sync")}}));
          if (JSON.stringify(JSON.parse(synced)) !== JSON.stringify(JSON.parse(json))) {
            syncedScenario = synced;
            writeSynced(synced);
            return;
          }
        } catch (error) {
          syncError = "Не удалось синхронизировать маршруты: " + String(error);
        }
      }
      const equipmentRows = tab === "equipment" || tab === "operations"
        ? JSON.parse(engine.production_equipment_rows(json, source ?? undefined)) : [];
      product = view.product || "";
      render(view, source ? JSON.parse(source) : undefined, equipmentRows, source && (view.scenario.technology || !tab || tab === "technology") ? JSON.parse(engine.production_stand_nodes(source)) : []);
    } catch (error) {
      for (const id of ["planning-add","planning-edit","planning-stand","planning-panels"]) {
        document.getElementById(id).hidden = true;
      }
      root.replaceChildren(element("p", String(error), "route-error"));
    }
  };

  window.addEventListener("resize", () => { if (graphFit && tab === "route") refresh(); });

  function update(action, success = "") {
    try {
      const edited = engine.production_editor_edit(read(), JSON.stringify(action), projectSource ?? undefined);
      if (action.kind === "technology" && ["add","paste"].includes(action.edit.kind)) {
        technologyState.physicalLink = undefined;
        technologyState.draft = JSON.parse(edited).technology.nodes.at(-1);
        if (action.edit.kind === "paste" || action.edit.equipment) {
          technologyState.revealNode = technologyState.draft.id;
          technologyState.output = technologyState.link = undefined;
        }
      }
      if (action.kind === "technology" && action.edit.kind === "remove") {
        technologyState.draft = technologyState.output = technologyState.physicalLink = undefined;
      }
      if (action.kind === "save_stage" && action.id == null) {
        cellEdit = JSON.parse(edited).stages.at(-1).id;
      }
      message = success;
      messageError = false;
      if (["insert_step", "move_step", "remove_step"].includes(action.kind)) {
        returnToStep = {product: action.product, index: action.to ?? action.before ?? action.index};
        graphSelection = undefined;
      }
      if (routeReturn && (action.kind === "assign" || action.kind === "save_and_assign")
          && action.stage === routeReturn.stage && (action.operation ?? action.id) === routeReturn.operation) {
        returnToStep = routeReturn.target;
        routeReturn = undefined;
        tab = "route";
      }
      write(edited);
      return true;
    } catch (error) {
      message = String(error);
      if (action.kind === "technology" && action.edit.kind === "network") {
        const errors = new Map([
          ["each source port has one outgoing arrow", "Выход заготовки уже занят. Добавьте выход в свойствах карточки."],
          ["assembly needs all component arrows and one output", "У сборки может быть только одна выходная стрелка."],
          ["each machining pair needs one input and at least one output", "Этот вход обработки уже занят. Добавьте пару портов в свойствах операции."],
          ["technological route contains a cycle", "Эта стрелка замыкает цикл. Для повторной обработки добавьте отдельное посещение операции."],
          ["specify a valid product and quantity on each arrow", "Проверьте код изделия и количество на стрелке (от 1 до 100 000)."],
        ]);
        message = errors.get(message) ?? message;
      }
      const notice = root.querySelector(".route-feedback");
      messageError = true;
      if (notice) {
        notice.classList.add("route-error");
        notice.textContent = message;
      }
      return false;
    }
  }

  function standAction(action, text) {
    try {
      action();
      message = text;
      messageError = false;
    } catch (error) { message = String(error); messageError = true; }
    refresh();
  }

  async function materialize() {
    if (addingMissing) return;
    addingMissing = true;
    refresh();
    try {
      const count = await addMissing(read());
      message = count ? "Добавлено объектов на стенд: " + count : "Все выбранные объекты уже есть на стенде.";
      messageError = false;
    } catch (error) {
      message = String(error);
      messageError = true;
    } finally {
      addingMissing = false;
      refresh();
    }
  }

  function render({scenario, operations, graph, pairs, material_choices: materials, next_operation_id: nextOperationId,
    legacy_material_mappings: legacyMappings, builtin_products: builtinProducts}, project, equipmentRows, standNodes) {
    const products = Object.keys(scenario.products);
    const productItem = scenario.products[product];
    const stages = scenario.stages.map(cell => [cell.id, cell.name?.trim() || cell.id]);
    const stageNames = new Map(stages);
    const stageName = id => stageNames.get(id) ?? id;
    const opChoices = Object.entries(operations).map(([key, op]) => [key, op.name]);
    const block = element("div", "", "route-editor");
    const system = Boolean(scenario.technology?.system);
    const cells = !scenario.technology;
    if (!cells) tab = "technology";
    else tab ??= "route";
    if (!system) technologyState.networkPage = "equipment";
    showLegacyTools(cells || system);

    const feedback = element("p", message, "route-feedback" + (messageError ? " route-error" : ""));
    feedback.setAttribute("role", "status");
    block.append(feedback);
    const equipmentPage = tab === "technology" && Boolean(scenario.technology) && technologyState.networkPage !== "maps";
    for (const id of ["planning-add","planning-edit","planning-stand"]) {
      const group = document.getElementById(id);
      group.hidden = !equipmentPage;
      group.firstElementChild.replaceChildren();
    }
    document.getElementById("planning-panels").hidden = !(equipmentPage || system);
    document.getElementById("planning-properties").hidden = !equipmentPage;
    document.getElementById("planning-properties").setAttribute("aria-pressed",String(!technologyState.hideProperties));
    for (const control of document.querySelectorAll("[data-technology-page]")) {
      control.hidden = !system && control.dataset.technologyPage !== "equipment";
      control.disabled = false;
      if (control.dataset.technologyPage === "catalog") {
        const readOnly = technologyState.networkPage === "maps" && (scenario.technology?.system?.routes.length > 1 ||
          Boolean(syncError) || legacyMappings?.some(entry => entry.candidates.length !== 1));
        control.disabled = readOnly;
        control.setAttribute("aria-pressed", String(!readOnly && Boolean(technologyState.libraryOpen)));
        continue;
      }
      const current = tab === "technology" && (technologyState.networkPage ?? "equipment") === control.dataset.technologyPage;
      control.dataset.current = String(current);
      control.setAttribute("aria-pressed",String(current && !document.getElementById("planning-graph-tools").hidden));
    }
    if (tab === "technology") {
      let passages = [];
      if (scenario.technology?.system) {
        try { passages = JSON.parse(engine.production_technology_passages(read())); }
        catch(error) { block.append(element("small",String(error),"route-error")); }
      }
      presets ??= JSON.parse(engine.production_stand_presets());
      renderTechnology({block, graph:scenario.technology, stand:standNodes, state:technologyState, passages,
        start: project?.production_model ? undefined : update,
        presets, calendarStart: scenario.planning_origin ?? project?.production?.start ?? "2026-01-05T08:00:00", sceneParts: project?.parts ?? [], materialize, canMaterialize: Boolean(project) && !addingMissing
          && !Boolean(stand() && JSON.parse(stand().status()).running),
        apply: edit => update({kind:"technology",edit}), refresh, element, button, row, field, input, select, form,
        products:{...builtinProducts, ...scenario.products, ...project?.products}, outputPlan:scenario.output_plan, syncError, legacyMappings,
        previewDelete: step => JSON.parse(engine.production_route_delete_impact(read(), step)),
        migration: download && {
          preview: bytes => JSON.parse(engine.preview_route_migration(bytes)),
          apply: (bytes, sha256) => engine.apply_route_migration(bytes, sha256),
          download: (bytes, name) => download(bytes, name, "application/octet-stream"),
        }});
    }

    if (tab === "route") {
      const choice = select(product, products);
      choice.addEventListener("change", () => {
        product = choice.value;
        graphSelection = undefined;
        refresh();
      });
      const id = input();
      const addProduct = element("details");
      addProduct.append(element("summary", "Добавить изделие"), row(field("ID нового изделия", id), button("Добавить изделие", () => {
        product = id.value.trim();
        update({kind: "product", id: product});
      })));
      const heading = element("div", "", "route-heading");
      if (productItem) heading.append(field("Изделие", choice));
      heading.append(addProduct);
      if (graph) heading.append(button(graphFit ? "Масштаб 100%" : "Вписать маршрут", () => {
        graphFit = !graphFit;
        refresh();
      }));
      block.append(heading);
      if (!productItem) {
        addProduct.open = true;
        block.append(element("p", "Добавьте изделие, чтобы построить его маршрут."));
      }
      if (productItem) {
        const make = checkbox(productItem.supply === "make");
        make.addEventListener("change", () => update({kind: "supply", product, make: make.checked}));
        const makeField = field("Изготавливать недостающие единицы", make);
        makeField.className = "route-checkbox";
        block.append(makeField);
        if (graph) {
          block.append(element("small", "Выберите шаг для редактирования. Чтобы изменить порядок, перетащите шаг на «+» в его ветви."));
          const viewport = drawGraph(graph, graphSelection, (target, insert) => {
            graphSelection = {...target, insert};
            graphFocus = true;
            refresh();
          }, (from, before) => {
            const to = before.index - Number(from.index < before.index);
            update({kind: "move_step", product: from.product, index: from.index, to});
          }, graphFit);
          viewport.dataset.product = product;
          block.append(viewport);
          const current = graphSelection;
          const route = scenario.products[current?.product]?.route;
          if (current && graph.nodes.some(node => node.target?.product === current.product
            && node.target.index === current.index && (current.insert || node.kind !== "output"))) {
            block.append(graphControls(current, route));
          }

        }
        const bom = element("details"), component = select("", products.filter(id => id !== product)), quantity = input("1", "number");
        bom.open = bomOpen;
        bom.addEventListener("toggle", () => { if (bom.isConnected) bomOpen = bom.open; });
        bom.append(element("summary", "Состав изделия"));
        for (const [id,count] of Object.entries(productItem.bom ?? {})) {
          bom.append(row(element("span", id + " × " + count), button("Удалить", () => update({kind: "component", product, component: id, quantity: 0}))));
        }
        bom.append(row(field("Компонент", component), field("Количество", quantity),
          button("Установить количество", () => update({kind: "component", product, component: component.value, quantity: Number(quantity.value)}))));
        block.append(bom);
      }
      function graphControls({product: branch, index, insert}, route) {
        const step = insert ? {} : route[index];
        const resolve = (stage, operation) => JSON.stringify([stage, operation]);
        const label = ([stage, operation]) => (operations[operation]?.name ?? operation) + " · " + stageName(stage);
        const choices = pairs.map(pair => [resolve(...pair), label(pair)]);
        const current = step.stage ? resolve(step.stage, step.operation) : "";
        if (current && !choices.some(([key])=>key === current)) choices.push([current, label([step.stage, step.operation]) + " · без станка"]);
        const place = select(current, choices), consume = checkbox(step.consume_bom);
        place.className = "route-stage-field";
        const fields = row(field("Операция и ячейка", place), field("Списать состав", consume));
        const target = {product: branch, index};
        const info = graph.nodes.find(node => node.target?.product === branch && node.target.index === index && node.step)?.step;
        if (!insert && info?.issue) {
          fields.append(element("span", stepWarning(info), "route-error"));
          if (info.missing_executor) fields.append(button("Назначить исполнителя", () => {
            routeReturn = {target, stage: step.stage, operation: step.operation};
            stage = step.stage;
            assignmentOperation = step.operation;
            equipment = "";
            equipmentGroup = undefined;
            equipmentSearch = "";
            tab = "equipment";
            refresh();
          }));
        }
        const saveStep = () => {
          const [stage, operation] = JSON.parse(place.value);
          update({kind: insert ? "insert_step" : "step", product: branch, ...(insert ? {before: index} : {index}),
            stage, operation, consume_bom: consume.checked});
        };
        if(insert)fields.append(button("Добавить шаг",saveStep,Boolean(choices.length)));
        else if(choices.length)fields.addEventListener("change",saveStep);
        if (!insert) {
          fields.append(
            button("Переместить раньше", () => update({kind: "move_step", product: branch, index, to: index - 1}), index > 0),
            button("Переместить позже", () => update({kind: "move_step", product: branch, index, to: index + 1}), index + 1 < route.length),
            button("Удалить шаг", () => update({kind: "remove_step", product: branch, index}))
          );
        }
        return form(element("strong", branch + " · " + (insert ? "Вставить шаг маршрута" : "Редактировать шаг маршрута")), fields);
      }
    }

    if (tab === "operations") {
      const operation = operations[selectedOperation] || {};
      const chooser = select(selectedOperation, [["", "Новая операция"], ...opChoices]);
      chooser.addEventListener("change", () => { selectedOperation = chooser.value; refresh(); });
      const name = input(operation.name);
      const machine = catalogFromEquipment ? equipmentRows.find(row => row.id === equipment) : undefined;
      const kind = select(operation.kind ?? (machine?.assembly ? "assembly" : "machining"), [["machining", "Обработка"], ["assembly", "Сборка"]]);
      const duration = input(operation.duration_ms ?? ""), scrap = input(operation.scrap_probability ?? "");
      const types = Object.entries(materials).map(([id, label]) => [id, label === id ? project?.products?.[id]?.name ?? label : label]);
      const newType = ":new";
      const description = element("p", "", "route-hint");
      const source = materialField("Входная заготовка", operation.input);
      const output = materialField("Тип результата", operation.output);
      const assembly = materialField("Тип результата", operation.kind === "assembly" ? operation.output : "", true);
      const saveAndAssign = catalogFromEquipment && !selectedOperation;
      const save = button(saveAndAssign ? "Создать и назначить" : "Создать операцию", () => {
        const assembling = kind.value === "assembly", result = assembling ? assembly : output;
        const id = selectedOperation || nextOperationId;
        if (update({kind: saveAndAssign ? "save_and_assign" : "save_operation", id,
          ...(saveAndAssign ? {stage, equipment} : {}), definition: {name: name.value.trim(), kind: kind.value,
          input: assembling ? null : source.selected(), output: result.selected(),
          duration_ms: numericOrFormula(duration), scrap_probability: numericOrFormula(scrap)},
          new_input: assembling ? "" : source.newName(), new_output: result.newName()}, "Операция сохранена")) {
          selectedOperation = id;
          if (saveAndAssign) {
            catalogFromEquipment = false;
            assignmentOperation = id;
            equipmentGroup = stage;
            if (tab !== "route") tab = "equipment";
          }
          refresh();
        }
      });
      function syncMaterials() {
        const assembling = kind.value === "assembly";
        source.wrapper.hidden = output.wrapper.hidden = assembling;
        assembly.wrapper.hidden = !assembling;
        description.textContent = assembling ? "Сборка использует состав изделия, выбранного как результат."
          : "Результат можно выбрать как заготовку для следующей операции.";
        const compatible = !saveAndAssign || machine?.assembly == null || machine.assembly === assembling;
        if (!compatible) description.textContent = "Тип операции не подходит выбранному оборудованию.";
        save.disabled = !compatible || !name.value.trim() || (!assembling && (!source.valid() || !output.valid()));
      }
      function materialField(label, selected, assemblyOnly = false) {
        let choices = assemblyOnly ? types.filter(([id]) => products.includes(id)) : types;
        choices = [["", "Не задано"], ...choices];
        if (!assemblyOnly) choices.push([newType, "Новый тип детали…"]);
        const choice = select(selected ?? "", choices);
        const nameInput = input();
        const newName = field("Название нового типа", nameInput);
        newName.hidden = true;
        const wrapper = form(field(label, choice), newName);
        choice.addEventListener("change", () => {
          newName.hidden = choice.value !== newType;
          syncMaterials();
          if (!newName.hidden) nameInput.focus();
        });
        nameInput.addEventListener("input", syncMaterials);
        return {wrapper, selected: () => choice.value === newType ? null : choice.value || null,
          newName: () => choice.value === newType ? nameInput.value.trim() : "",
          valid: () => choice.value !== newType || Boolean(nameInput.value.trim())};
      }
      kind.addEventListener("change", syncMaterials);
      name.addEventListener("input", syncMaterials);
      syncMaterials();
      const operationForm = form(element("strong", "Каталог операций"), field("Операция", chooser),
        element("p", "В каталог входят операции, уже используемые на оборудовании.", "route-hint"),
        row(field("Название", name), field("Тип операции", kind)), description, row(source.wrapper, output.wrapper, assembly.wrapper),
        row(field("Длительность, мс или формула", duration), field("Вероятность брака или формула", scrap)), save);
      if(selectedOperation){
        save.remove();
        operationForm.addEventListener("change",e=>{if(e.target!==chooser)save.click();});
      }
      operationForm.classList.add("operation-form");
      if (catalogFromEquipment) block.append(button("К оборудованию", () => {
        catalogFromEquipment = false;
        tab = "equipment";
        refresh();
      }));
      block.append(operationForm);
    }

    if (tab === "equipment") {
      if (routeReturn) block.append(row(
        element("strong", routeReturn.target.product + " · Шаг " + (routeReturn.target.index + 1)
          + " · " + stageName(routeReturn.stage) + " · " + (operations[routeReturn.operation]?.name ?? routeReturn.operation)),
        button("Вернуться к маршруту", () => {
          returnToStep = routeReturn.target;
          routeReturn = undefined;
          tab = "route";
          refresh();
        })));
      const placement = element("details");
      const type = select("", [["machine", "Станок"], ["manual_assembly", "Ручной сборочный стол"], ["automatic_assembly", "Автоматический сборочный стол"]]);
      const name = input();
      const running = Boolean(stand() && JSON.parse(stand().status()).running);
      placement.append(element("summary", "Библиотека оборудования"), row(field("Тип", type), field("Название (необязательно)", name)),
        button("Добавить на имитационный стенд", () => {
          standAction(() => {
            equipment = stand().add_production_equipment(read(), name.value, type.value);
            equipmentGroup = null;
            stage = "";
          }, "Элемент размещён на свободном месте.");
        }, Boolean(stand() && !running)));
      const cellEditor = element("details");
      cellEditor.open = cellsOpen;
      cellEditor.addEventListener("toggle", () => { if (cellEditor.isConnected) cellsOpen = cellEditor.open; });
      const editCell = scenario.stages.find(cell => cell.id === cellEdit);
      const cellChoice = select(editCell?.id ?? "", [["", "Новая ячейка"], ...stages]);
      const cellName = input(editCell ? stageName(editCell.id) : "");
      const capacity = input(editCell?.buffer_capacity ?? 0, "number");
      capacity.required = true;
      const accumulators = (project?.parts ?? []).filter(part => part.accumulator_capacity != null)
        .sort((a, b) => a.name.localeCompare(b.name) || a.id.localeCompare(b.id));
      const linkedPart = editCell?.output_accumulator ?? "";
      const accumulatorChoices = [["", "Без привязки"], ...accumulators.map(part => [
        part.id, accumulators.some(other => other.id !== part.id && other.name === part.name)
          ? part.name + " · " + part.id : part.name,
      ])];
      if (linkedPart && !accumulators.some(part => part.id === linkedPart)) {
        accumulatorChoices.push([linkedPart, "Накопитель недоступен"]);
      }
      const accumulator = select(linkedPart, accumulatorChoices);
      const comparison = element("small", "", "route-hint");
      comparison.setAttribute("role", "status");
      const saveCell = button("Создать ячейку", () => {
        update({kind: "save_stage", id: editCell?.id ?? null, name: cellName.value.trim(),
          capacity: capacity.valueAsNumber,
          accumulator: {part: accumulator.value || null}}, "Ячейка сохранена.");
      });
      function validateCell() {
        saveCell.disabled = !cellName.value.trim() || !capacity.validity.valid;
      }
      function compareCapacities() {
        const configured = accumulators.find(part => part.id === accumulator.value)?.accumulator_capacity;
        const expected = capacity.valueAsNumber;
        let warning = false;
        if (!accumulator.value) {
          comparison.textContent = accumulators.length ? "" : "Настройте накопитель в свойствах конвейера на стенде.";
        } else if (configured == null) {
          comparison.textContent = "Проверьте привязку к накопителю на стенде.";
          warning = true;
        } else if (capacity.validity.valid) {
          warning = configured !== expected;
          comparison.textContent = (warning ? "Вместимости различаются" : "Вместимости совпадают")
            + " · DES " + expected + " · Стенд " + configured;
        } else {
          comparison.textContent = "";
        }
        comparison.classList.toggle("route-error", warning);
      }
      cellName.addEventListener("input", validateCell);
      capacity.addEventListener("input", () => { validateCell(); compareCapacities(); });
      accumulator.addEventListener("change", compareCapacities);
      cellChoice.addEventListener("change", () => {
        cellEdit = cellChoice.value;
        cellsOpen = true;
        refresh();
      });
      validateCell();
      compareCapacities();
      cellEditor.append(element("summary", "Производственные ячейки"),
        row(field("Ячейка", cellChoice), field("Название ячейки", cellName), field("Ёмкость выходного буфера, шт.", capacity)),
        row(field("Накопитель на стенде", accumulator), comparison),
        ...(editCell?[]:[row(saveCell)]));
      if(editCell)for(const box of [cellName,capacity,accumulator])box.addEventListener("change",()=>saveCell.click());
      block.append(row(placement, cellEditor));
      const board = element("div", "", "technology-board");
      const list = form(element("strong", "Оборудование")), card = form();
      const search = input(equipmentSearch, "search");
      const items = element("div", "", "technology-equipment");
      list.append(field("Поиск оборудования", search), items);
      board.append(list, card);
      block.append(board);
      const chosen = equipmentRows.find(row => row.id === equipment && row.stage === equipmentGroup)
        ?? equipmentRows.find(row => row.id === equipment && row.stage === stage);
      if (chosen) equipmentGroup = chosen.stage;
      let dragOperation;
      function compatible(machine, operation) {
        return machine.assembly == null || (operations[operation]?.kind === "assembly") === machine.assembly;
      }
      function chooseMachine(machine) {
        equipment = machine.id;
        equipmentGroup = machine.stage;
        stage = machine.stage ?? routeReturn?.stage ?? "";
        assignmentRemoval = undefined;
      }
      function assign(machine, operation, targetStage, duration = null, scrap = null) {
        const success = update({kind:"assign", stage:targetStage, equipment:machine.id, operation,
          duration_ms:duration, scrap_probability:scrap}, "Операция доступна в DES · " + targetStage + " / " + machine.name);
        if (success) equipmentGroup = targetStage;
      }
      function renderList() {
        items.replaceChildren();
        const filter = search.value.trim().toLowerCase();
        let previous;
        for (const machine of equipmentRows) {
          if (routeReturn && machine.stage != null && machine.stage !== routeReturn.stage) continue;
          if (![machine.name, machine.id, stageName(machine.stage) ?? ""].some(s => s.toLowerCase().includes(filter))) continue;
          if (previous !== machine.stage) items.append(element("strong", stageName(machine.stage) ?? "Без назначения"));
          previous = machine.stage;
          const target = button(machine.name + (machine.on_stand ? "" : " · Только DES"), () => {
            chooseMachine(machine);
            refresh();
          });
          target.className = "equipment-target";
          target.setAttribute("aria-pressed", String(machine === chosen));
          dropTarget(target, "copy", () => Boolean(dragOperation && compatible(machine, dragOperation)), () => {
            chooseMachine(machine);
            assignmentOperation = dragOperation;
            const node = scenario.stages.find(cell => cell.id === stage)?.nodes.find(node => node.id === machine.node);
            if (stage && !node?.operations[dragOperation]) assign(machine, dragOperation, stage);
            else refresh();
          });
          items.append(target);
        }
        if (!items.childElementCount) items.append(element("p", filter ? "Оборудование не найдено." : "Добавьте оборудование из библиотеки."));
      }
      search.addEventListener("input", () => { equipmentSearch = search.value; renderList(); });
      renderList();
      if (!chosen) {
        card.append(element("p", "Выберите оборудование, чтобы увидеть его операции."));
      } else {
        card.append(element("strong", chosen.name));
        if (chosen.stage == null) {
          const cell = select(stage, [["", "Выберите ячейку"], ...stages]);
          cell.addEventListener("change", () => { stage = cell.value; refresh(); });
          card.append(field("Ячейка для оборудования", cell));
        } else card.append(element("small", stageName(stage)));
        const current = scenario.stages.find(cell => cell.id === stage);
        const node = current?.nodes.find(node => node.id === chosen.node);
        const material = id => id ? materials[id] ?? id : "—";
        const setting = (name, local, standard, fallback) => name + " · " + (local ?? standard ?? fallback)
          + " · " + (local != null ? "Для станка" : standard != null ? "Из каталога" : "По умолчанию в сценарии");
        const catalog = element("details");
        catalog.open = true;
        catalog.append(element("summary", "Каталог операций"));
        const available = element("div", "", "assignment-list");
        for (const [id, name] of opChoices.filter(([id])=>compatible(chosen,id))) {
          const source = button(name, () => { assignmentOperation = id; refresh(); });
          source.className = "operation-source";
          source.draggable = true;
          source.addEventListener("dragstart", event => {
            dragOperation = id;
            event.dataTransfer.effectAllowed = "copy";
            event.dataTransfer.setData("text/plain", name);
          });
          source.addEventListener("dragend", () => {
            dragOperation = undefined;
            items.querySelectorAll(".drop-hover").forEach(node=>node.classList.remove("drop-hover"));
          });
          available.append(source);
        }
        catalog.append(available, button("Создать и назначить операцию", () => {
          selectedOperation = "";
          catalogFromEquipment = true;
          tab = "operations";
          refresh();
        }, Boolean(stage)));
        for (const [id, local] of Object.entries(node?.operations ?? {})) {
          const op = operations[id];
          const assigned = form(row(button(op.name, () => { assignmentOperation = id; refresh(); }),
            button("Снять назначение", () => { assignmentRemoval = {stage, node:node.id, operation:id}; refresh(); })),
            element("span", material(op.input) + " → " + material(op.output)),
            element("small", local.observation && local.duration_ms == null ? "Длительность · По измерениям"
              : setting("Длительность, мс", local.duration_ms, op.duration_ms, scenario.default_duration_ms ?? 0)),
            element("small", setting("Вероятность брака", local.scrap_probability, op.scrap_probability, 0)));
          assigned.classList.add("technology-assignment");
          card.append(assigned);
        }
        if (assignmentRemoval && assignmentRemoval.stage === stage && assignmentRemoval.node === node?.id) {
          const pending = assignmentRemoval;
          const steps = JSON.parse(engine.production_assignment_impact(read(), stage, pending.operation))
            .map(step => step.product + " · " + (step.index + 1));
          card.append(form(element("strong", "Снять назначение?"),
            element("p", steps.length ? "Затронутые шаги маршрутов · " + steps.join(", ") : "Это назначение пока не используется в маршрутах."),
            row(button("Снять", () => { assignmentRemoval = undefined; update({kind:"unassign",...pending}); }),
              button("Отмена", () => { assignmentRemoval = undefined; refresh(); }))));
        }
        card.append(catalog);
        const existing = node?.operations[assignmentOperation];
        if (assignmentOperation) {
          const duration = input(existing?.duration_ms ?? ""), scrap = input(existing?.scrap_probability ?? "");
          const valid = Boolean(stage && operations[assignmentOperation] && compatible(chosen, assignmentOperation));
          const submitAssignment=()=>assign(chosen, assignmentOperation, stage, numericOrFormula(duration), numericOrFormula(scrap));
          if(existing && valid)for(const box of [duration,scrap])box.addEventListener("change",submitAssignment);
          const ownField = (name, box, metric, property) => {
            const control = field(name, box);
            const value = existing?.[property] ?? operations[assignmentOperation]?.[property] ?? 0;
            if (!existing || typeof value !== "number" || (metric==="duration" && existing.observation)) return control;
            const target = {field:metric,node:node.id,operation:assignmentOperation};
            const configured = scenario.random_inputs?.some(r => r.target.field===metric &&
              r.target.node===node.id && r.target.operation===assignmentOperation);
            return statistic(control,target,configured);
          };
          card.append(element("strong", operations[assignmentOperation]?.name ?? assignmentOperation),
            row(ownField("Своя длительность, мс", duration, "duration","duration_ms"),
              ownField("Своя вероятность брака", scrap, "scrap","scrap_probability")),
            ...(existing?[]:[button("Назначить для DES",submitAssignment,valid)]));
          if (chosen.on_stand) {
            const active = project?.active_operations?.[equipment];
            if (active) card.append(element("small", "Активный рецепт · " + (operations[active]?.name ?? active)));
            card.append(button("Активировать рецепт стенда", () => standAction(() => stand().activate_production_recipe(read(), stage, equipment, assignmentOperation),
              "Рецепт активирован · " + chosen.name), Boolean(stand() && !running && existing && valid)));
          }
        }
      }
    }

    const previousGraph = root.querySelector(".route-viewport");
    if (previousGraph) {
      graphScroll = previousGraph.dataset.product === product
        ? [previousGraph.scrollLeft, previousGraph.scrollTop] : [0, 0];
    }
    const focused = document.activeElement;
    const wireHadFocus = root.contains(focused) && focused.matches(".transfer-hit");
    const copyHadFocus = focused?.id === "copy-route-card";
    const cardHadFocus = focused?.matches(".route-card > .technology-node-title") && root.contains(focused);
    if (!block.querySelector(".route-map-canvas")) technologyState.routeMapCamera = undefined;
    root.replaceChildren(block);
    block.querySelector(".technology-diagram")?.dispatchEvent(new Event("graph-mounted"));
    if (wireHadFocus) block.querySelector('.transfer-hit[aria-pressed="true"]')?.focus({preventScroll:true});
    if (copyHadFocus) block.querySelector("#copy-route-card")?.focus({preventScroll:true});
    if (cardHadFocus) block.querySelector(".route-card-active > .technology-node-title")?.focus({preventScroll:true});
    block.querySelector(".route-viewport")?.scrollTo(...(graphFit ? [0, 0] : graphScroll));
    if (returnToStep) {
      const node = [...block.querySelectorAll("[data-step]")].find(el => el.dataset.step === JSON.stringify(returnToStep));
      (node ?? block.querySelector(".route-viewport"))?.focus();
      returnToStep = undefined;
    }
    if (graphFocus) {
      block.querySelector(".route-stage-field")?.focus();
      graphFocus = false;
    }
  }

  function restoreGraph() {
    graphSelection = routeReturn = undefined;
    syncedScenario = syncError = undefined;
    technologyState = {networkPage: technologyState.networkPage,clipboard:technologyState.clipboard,hideProperties:technologyState.hideProperties,libraryOpen:technologyState.libraryOpen};
    cellEdit = "";
    message = "";
  }
  return { refresh, restoreGraph,
    missingPaths() {
      try {
        const model = JSON.parse(read()).technology?.system;
        if (!model) return [];
        const paths = JSON.parse(engine.production_technology_passages(read()));
        const allowed = new Set(paths.filter(p=>!p.excluded).map(p=>JSON.stringify([p.route,p.link])));
        return model.routes.flatMap(map=>map.links.filter(link=>!allowed.has(JSON.stringify([map.id,link.id]))).map(link=>({map,link})));
      } catch { return []; }
    },
    selectTransfer(route, link) {
      tab = "technology";
      Object.assign(technologyState,{route,link,networkPage:"maps",routeSetup:false,step:undefined,card:undefined,logicalOutput:undefined,capacityAfter:undefined});
      refresh();
    },
    selectNode(node) {
    tab = "technology";
    technologyState.networkPage = "equipment";
    technologyState.physicalLink = undefined;
    technologyState.draft = structuredClone(node);
    technologyState.link = undefined;
    technologyState.revealNode = node.id;
    refresh();
  }, selectTechnologyPage(page) {
    if (page === "properties") technologyState.hideProperties = !technologyState.hideProperties;
    else if (page === "catalog") technologyState.libraryOpen = !technologyState.libraryOpen;
    else {
      technologyState.routeSetup = undefined;
      if (page === "maps" && technologyState.networkPage !== page) syncedScenario = undefined;
      technologyState.networkPage = page;
    }
    tab = "technology";
    routeReturn = assignmentRemoval = undefined;
    message = "";
    refresh();
  }, captureStart() {
    const {startDismissed, standSelection} = technologyState;
    return {startDismissed, standSelection};
  }, reset(start) {
    product = "";
    restoreGraph();
    graphScroll = [0, 0];
    cellsOpen = false;
    tab = undefined;
    technologyState = {...start};
    equipment = stage = assignmentOperation = equipmentSearch = "";
    equipmentGroup = routeReturn = assignmentRemoval = undefined;
    catalogFromEquipment = false;
    message = "";
  } };
}
