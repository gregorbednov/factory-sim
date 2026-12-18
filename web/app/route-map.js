const {formatDuration}=await import("./planning-inputs.js"+new URL(import.meta.url).search);
const {cardWidth, dragCard, socket, wireDrag, drawSelectableWire, titleHeight} =
  await import("./network-editor.js" + new URL(import.meta.url).search);
const svgNS = "http://www.w3.org/2000/svg";
const portRow = 26;
const owns = (record, key) => record && Object.hasOwn(record, key);
const lookup = (record, key) => owns(record, key) ? record[key] : undefined;
const sameEnd = (a, b) => a?.card === b.card && a.pair === b.pair;

export const routeViewEdit = (kind, fields = {}) => ({kind:"route_view", edit:{kind, ...fields}});

// Drafts are visible but remain outside DES until the model accepts a connection.
export function projectRoute(route, view) {
  const steps = new Map(route.steps.map(step => [step.id, step]));
  for (const step of Object.values(view.drafts ?? {})) {
    if (!steps.has(step.id)) steps.set(step.id, step);
  }
  return {...route, steps:[...steps.values()]};
}

// An attachment is explicit. Never substitute another clone, even when its step matches.
export function cardEndpoint(link, end, view, cards) {
  const id = lookup(view.attachments, link.id)?.[end];
  const card = cards.get(id);
  return card?.step === link[end].step ? card : undefined;
}

export function routeMapDiagnostic(system) {
  if (system.routes.length > 1) {
    return "Документ содержит несколько старых техкарт. Редактирование маршрутов недоступно: объединение может изменить заказы и исполняемые ветви.";
  }
  return null;
}

function stepDetails(step, graph, products) {
  const {kind, id} = step.target;
  if (kind === "operation") {
    const operation = graph.system.operations.find(op => op.id === id);
    return {name:operation?.name || id, operation};
  }
  const node = graph.nodes.find(node => node.id === id);
  const materialId = lookup(graph.system.route_view.materials, step.id);
  const material = node?.materials?.find(material => material.id === materialId);
  const product = material?.product;
  return {name:material?.name || lookup(products, product)?.name || product || node?.name || id, node, material};
}

// stepDetails returns the actual material record. Different visits share that
// object, while identically named records on different machines stay distinct.
export function arrowProduct(details, links, link) {
  function terminal(end) {
    const material = details.get(link[end].step)?.material;
    if (!material) return;
    return material.product || links.find(other => other.id !== link.id &&
      details.get(other[end].step)?.material === material)?.product;
  }
  const from = terminal("from"), to = terminal("to");
  return from && to && from !== to ? {conflict:[from,to]} : {code:from || to};
}

const codeHint = "Для кода используйте буквы, цифры, дефис или подчёркивание.";
const validCode = value => /^[\p{Alphabetic}\p{N}_-]+$/u.test(value.trim());
const validAmount = value => Number.isSafeInteger(value) && value >= 1 && value <= 100000;

export function renderRouteMap({block, graph, state, refresh, openOperation, element, button, row, form,
  products, outputPlan, syncError, legacyMappings, previewDelete, migration, inspector, commit, text, number, choices, pathControls, equipmentIcon}) {
  const system = graph.system;
  const diagnostic = routeMapDiagnostic(system);
  if (diagnostic) {
    const notice = element("p", diagnostic, "route-error");
    notice.setAttribute("role", "status");
    block.append(notice);
    const maps = element("ul");
    for (const route of system.routes) maps.append(element("li", `${route.name} (${route.id}) · шагов: ${route.steps.length} · передач: ${route.links.length}`));
    block.append(maps);
    if (migration) renderMigration({block, migration, element, button});
    return;
  }
  const unresolved = legacyMappings.filter(entry => entry.candidates.length !== 1);
  const openNode = node => {
    state.networkPage = "equipment";
    state.routeSetup = undefined;
    state.equipmentPane = undefined;
    state.link = undefined;
    state.hideProperties = false;
    if (state.draft?.id !== node.id) state.draft = structuredClone(node);
    state.revealNode = node.id;
    state.physicalLink = undefined;
    refresh();
  };
  if (unresolved.length) {
    const panel = form(element("strong", "Сопоставление материалов старого маршрута"), element("p",
      "Проверьте связь между прежними шагами и записями оборудования. Пока сопоставление не подтверждено, маршрут не меняется."));
    const selected = new Map();
    const resolve = button("Подтвердить сопоставление", () => commit(routeViewEdit("resolve_legacy", {materials:Object.fromEntries(selected)})), false);
    for (const {step, node:id, products, candidates} of unresolved) {
      const node = graph.nodes.find(node => node.id === id);
      const heading = `${node?.name ?? id} (${id}) · шаг ${step}${products.length ? " · передачи: " + products.join(", ") : ""}`;
      const item = form(element("strong", heading));
      if (!candidates.length) item.append(element("p", products.length > 1
        ? "Шаг обслуживает разные изделия. Один локальный материал не может заменить этот шаг без изменения расчётной схемы."
        : "Нет подходящих локальных записей. Добавьте совместимую заготовку или изделие в свойствах оборудования."));
      else item.append(choices("Локальная запись", "", [["", "Выберите ID"], ...candidates.map(key => {
        const record = node?.materials?.find(material => material.id === key);
        const caption = record?.name || record?.product;
        return [key, caption ? `${caption} (${key})` : key];
      })], value => {
        if (value) selected.set(step,value); else selected.delete(step);
        resolve.disabled = selected.size !== unresolved.length;
      }));
      if (node) item.append(button("Свойства оборудования", () => openNode(node)));
      panel.append(item);
    }
    if (unresolved.every(entry => entry.candidates.length)) panel.append(resolve);
    block.append(panel);
    return;
  }
  const [route] = system.routes;
  const view = system.route_view;
  if (syncError || !route || !view) {
    block.append(element("p", syncError || "Подготовка схемы маршрутов…", syncError ? "route-error" : ""));
    return;
  }
  const active = projectRoute(route, view);
  const steps = new Map(active.steps.map(step => [step.id, step]));
  const details = new Map(active.steps.map(step => [step.id, stepDetails(step, graph, products)]));
  const label = id => details.get(id)?.name ?? id;
  const definitions = new Map(view.cards.filter(card => steps.has(card.step) && !owns(view.hidden, card.step)).map(card => [card.id, card]));
  const positions = new Map([...definitions.values()].map(card => [card.id, card.position]));
  const cards = new Map();
  state.route = active.id;
  if (!definitions.has(state.card)) state.card = [...definitions.values()].find(card => card.step === state.step)?.id;
  state.step = undefined; // one-shot navigation from equipment inspector
  if (!definitions.has(state.logicalOutput?.card)) state.logicalOutput = undefined;
  let hovered;

  const edit = (kind, fields) => commit(routeViewEdit(kind, fields));
  const save = patch => commit({kind:"save_route", route:{...active, ...patch}});
  const removeLink = link => {
    if (save({links:active.links.filter(item => item.id !== link.id)})) state.link = undefined;
  };
  const empty = !definitions.size && !Object.keys(view.hidden ?? {}).length;
  if (state.routeSetup ?? empty) {
    const panel = element("section", "", "route-setup");
    panel.append(element("h2", "Маршрут изделия"),
      element("p", "Связи оборудования описывают линию. Для маршрута нужны заготовки, назначенные операции и изделия."));
    const list = element("div", "", "route-setup-list");
    for (const [kind, action] of [["source","Добавить заготовку"], ["machine","Назначить операцию"],
      ["assembly","Назначить операцию"], ["sink","Добавить изделие"]]) {
      for (const node of graph.nodes.filter(item => item.kind === kind)) {
        const start = button(action, () => {
          if (["source","sink"].includes(kind) && state.materialEditor?.node !== node.id) {
            state.materialEditor = {node:node.id, name:"", product:""};
          }
          openNode(node);
        });
        start.setAttribute("aria-label", action + " · " + node.name);
        list.append(row(equipmentIcon(kind), element("span", node.name), start));
      }
    }
    panel.append(list);
    if (["source","sink"].some(kind => !graph.nodes.some(node => node.kind === kind))) {
      panel.append(element("p","Добавьте источник и потребителя на схему оборудования."));
    }
    const actions = row(button("К оборудованию", () => {
      state.routeSetup = undefined;
      state.networkPage = "equipment";
      refresh();
    }));
    actions.append(button(empty ? "Параметры маршрута" : "К маршрутам", () => { state.routeSetup = false; refresh(); }));
    panel.append(actions);
    block.classList.add("route-setup-canvas");
    block.append(panel);
    return;
  }
  const setup = button("Состав маршрута", () => { state.routeSetup = true; refresh(); });
  const copy = button("Копировать карточку", () => {
    if (definitions.has(state.card)) edit("clone", {card:state.card});
  }, definitions.has(state.card));
  copy.id = "copy-route-card";
  copy.title = "Копировать карточку · Ctrl+C";
  copy.setAttribute("aria-label", "Копировать карточку");
  copy.setAttribute("aria-keyshortcuts", "Control+C Meta+C");
  const copyIcon = document.querySelector("#copy-part svg");
  if (copyIcon) {
    copy.className = "icon-command";
    copy.replaceChildren(copyIcon.cloneNode(true));
  }
  const fitButton = button("Вписать", () => setFit(true));
  const actualButton = button("100%", () => setFit(false));
  const scaleLabel = element("small");
  const zoom = row(fitButton, actualButton, scaleLabel);
  zoom.setAttribute("role", "group");
  zoom.setAttribute("aria-label", "Масштаб схемы маршрутов");
  let amount = 1;
  const quantityField = number("Количество на новой стрелке", amount, value => { amount = value; }, 1, 100000);
  const quantityInput = quantityField.querySelector("input");
  quantityInput.required = true;
  quantityField.classList.add("route-quantity");
  const hint = element("small", "Изделие определяется по карточкам или выбирается после соединения.");
  block.append(row(setup, copy, zoom, quantityField, hint));
  if (definitions.size && !active.links.length) {
    const missing = ["source","sink"].some(kind => !active.steps.some(step => step.target.kind === kind));
    block.append(element("small", missing
      ? "Добавьте недостающие заготовки и изделия через «Состав маршрута»."
      : "Соедините выход одной карточки со входом следующей."));
  }
  if (!definitions.size && !empty) block.append(element("p", "Нет видимых карточек. Добавьте заготовки, изделия или операции в свойствах оборудования либо восстановите скрытую карточку."));

  const selection = element("div");
  inspector.append(selection);
  const productChoices = new Map(Object.entries(products).map(([id, item]) => [id, item.name || id]));
  for (const {product} of active.links) if (!productChoices.has(product)) productChoices.set(product, product);
  const productList = element("datalist");
  productList.id = "route-link-products";
  for (const [id, name] of productChoices) productList.append(new Option(name, id));
  const prompt = row();
  prompt.classList.add("route-connection");
  prompt.hidden = true;
  block.append(productList, prompt);

  const hidden = element("details");
  hidden.open = Boolean(state.hiddenRoutesOpen);
  hidden.addEventListener("toggle", () => { if (hidden.isConnected) state.hiddenRoutesOpen = hidden.open; });
  const hiddenSteps = Object.keys(view.hidden ?? {}).filter(id => steps.has(id));
  hidden.append(element("summary", `Скрытые (${hiddenSteps.length})`));
  for (const id of hiddenSteps) {
    const context = details.get(id).node?.name;
    hidden.append(row(element("span", `${label(id)}${context ? " · " + context : ""} (${id})`),
      button("Восстановить", () => edit("restore", {step:id}))));
  }
  if (hiddenSteps.length) inspector.append(hidden);

  const settings = element("section", "", "route-settings");
  let routeName = active.name;
  const nameControl=text("Название маршрута",routeName,value=>{routeName=value;});
  nameControl.onchange=()=>{if(routeName.trim()) save({name:routeName});};
  settings.append(element("strong","Параметры маршрута"),form(row(nameControl)));
  const after = state.capacityAfter || null;
  const limit = system.capacities.find(norm => norm.route === active.id && norm.after === after);
  const capacity = {route:active.id, after, slots:limit?.slots ?? null, share:limit?.share ?? null};
  settings.append(form(element("strong", "Нормы накопления"), row(
    choices("Последняя операция", after ?? "", [["", "После источника"], ...system.operations.filter(op => route.steps.some(step => step.target.kind === "operation" && step.target.id === op.id)).map(op => [op.id, op.name])],
      value => { state.capacityAfter = value; refresh(); }),
    number("Число мест (пусто — без лимита)", capacity.slots, value => { capacity.slots = Number.isFinite(value) ? value : null; }, 0),
    number("Доля на деталь, %", capacity.share == null ? "" : capacity.share/100,
      value => { capacity.share = Number.isFinite(value) ? Math.round(value*100) : null; }, 0, 100, .01))));
  settings.addEventListener("change",e=>{if(e.target.type==="number" && e.target.reportValidity())commit({kind:"capacity",capacity});});
  inspector.append(settings);

  const board = element("div", "", "technology-canvas route-map-canvas");
  board.tabIndex = 0;
  board.setAttribute("role", "region");
  board.setAttribute("aria-label", "Схема маршрутов");
  const stage = element("div", "", "route-map-stage");
  const space = element("div", "", "technology-diagram route-map");
  const wires = document.createElementNS(svgNS, "svg");
  space.append(wires);
  stage.append(space);
  board.append(stage);
  block.append(board);

  const camera = state.routeMapCamera?.route === active.id ? state.routeMapCamera
    : (state.routeMapCamera = {route:active.id, fit:true, scroll:[0,0]});
  const padding = 14; // Screen pixels around the painted card bounds, including sockets.
  let scale = 1;
  const graphPoint = ({clientX, clientY}) => {
    const rect = space.getBoundingClientRect();
    return [(clientX-rect.left)/scale, (clientY-rect.top)/scale];
  };
  function cardBounds() {
    let left = Infinity, top = Infinity, right = 0, bottom = 0;
    for (const [id, card] of cards) {
      const [x,y] = positions.get(id);
      left = Math.min(left,x);
      top = Math.min(top,y);
      right = Math.max(right,x+cardWidth);
      bottom = Math.max(bottom,y+card.offsetHeight);
    }
    return {left:cards.size ? left : 0, top:cards.size ? top : 0, right, bottom};
  }
  function sizeWorld({right, bottom}) {
    // Only the stage sets scroll extents; the transformed world keeps its original coordinates.
    const worldWidth = right+65, worldHeight = bottom+40;
    stage.style.width = camera.fit ? "100%" : worldWidth+"px";
    stage.style.height = camera.fit ? "100%" : worldHeight+"px";
    space.style.width = worldWidth+"px";
    space.style.height = worldHeight+"px";
  }
  function layout() {
    const bounds = cardBounds();
    const {left,top,right,bottom} = bounds;
    const width = board.clientWidth, height = board.clientHeight;
    const padX = Math.min(padding,width/4), padY = Math.min(padding,height/4);
    scale = camera.fit && cards.size && width > 0 && height > 0 ? Math.min(1,
      (width-2*padX)/(right-left), (height-2*padY)/(bottom-top)) : 1;
    const x = camera.fit ? padX-left*scale : 0;
    const y = camera.fit ? padY-top*scale : 0;
    sizeWorld(bounds);
    space.style.transform = `translate(${x}px, ${y}px) scale(${scale})`;
    fitButton.setAttribute("aria-pressed", String(camera.fit));
    actualButton.setAttribute("aria-pressed", String(!camera.fit));
    scaleLabel.textContent = camera.fit ? (scale < .01 ? "< 1 %" : `${Math.floor(scale*100)} %`) : "";
  }
  function setFit(fit) {
    if (fit === camera.fit) return;
    camera.fit = fit;
    board.dataset.fit = String(fit);
    layout();
    if (fit) board.scrollTo(0,0);
    else {
      const {left,top} = cardBounds();
      board.scrollTo(Math.max(0,left-padding),Math.max(0,top-padding));
      camera.scroll = [board.scrollLeft,board.scrollTop];
    }
  }
  board.dataset.fit = String(camera.fit);
  board.addEventListener("scroll", () => {
    if (!camera.fit && board.isConnected) camera.scroll = [board.scrollLeft,board.scrollTop];
  });
  const observer = new ResizeObserver(entries => {
    if (!board.isConnected) { observer.disconnect(); return; }
    if (entries.some(({target}) => target !== board)) updateCards();
    else layout();
  });
  function updateCards() {
    for (const card of cards.values()) card.style.setProperty("--graph-title-height", titleHeight(card)+"px");
    layout();
    const focused = wires.contains(document.activeElement);
    draw();
    if (focused) wires.querySelector('.transfer-hit[aria-pressed="true"]')?.focus({preventScroll:true});
  }
  space.addEventListener("graph-mounted", () => {
    updateCards();
    if (!camera.fit) board.scrollTo(...camera.scroll);
    observer.observe(board);
    for (const card of cards.values()) observer.observe(card);
  }, {once:true});

  let pending;
  function resetConnection() {
    pending = state.logicalOutput = undefined;
    prompt.hidden = true;
    prompt.replaceChildren();
    wires.querySelector(".pending-transfer")?.remove();
    hint.hidden = false;
    amount = 1;
    quantityInput.value = "1";
    paintOutput();
  }
  function connect(from, to) {
    const source = definitions.get(from.card), target = definitions.get(to.card);
    if (!source || !target) return;
    state.logicalOutput = undefined;
    pending = {from, to};
    paintOutput();
    let i = 1;
    while (active.links.some(link => link.id === `flow-${i}`)) i++;
    const link = {id:`flow-${i}`, from:{step:source.step,pair:from.pair}, to:{step:target.step,pair:to.pair}};
    const {code, conflict} = arrowProduct(details, active.links, link);
    function submit(product) {
      if (!quantityInput.reportValidity() || !validAmount(amount) || !validCode(product)) return;
      const accepted = edit("connect", {link:{...link,product:product.trim(),quantity:amount}, from_card:source.id, to_card:target.id});
      if (accepted || code) resetConnection();
    }
    if (code && validAmount(amount)) {
      submit(code);
      return;
    }
    pending.conflict = Boolean(conflict);
    draw();
    hint.hidden = true;
    prompt.hidden = false;
    prompt.replaceChildren(element("strong", `${label(source.step)} → ${label(target.step)}`));
    const cancel = button("Отмена", resetConnection);
    if (conflict) {
      const reason = element("span", `Изделия различаются (${conflict.join(" ≠ ")}). Между карточками нужна операция.`, "route-error");
      reason.setAttribute("role", "alert");
      prompt.append(reason, cancel);
      cancel.focus();
      return;
    }
    const field = text("Код изделия", code ?? "", validate);
    const input = field.querySelector("input");
    input.readOnly = Boolean(code);
    input.placeholder = "Выберите или введите код";
    input.setAttribute("list", productList.id);
    const warning = element("small", "", "route-error");
    const accept = button("Соединить", () => submit(input.value));
    function validate() {
      accept.disabled = !validCode(input.value);
      warning.textContent = input.value.trim() && accept.disabled ? codeHint : "";
    }
    validate();
    field.addEventListener("keydown", event => {
      if (event.key === "Enter") { event.preventDefault(); accept.click(); }
    });
    prompt.append(field, accept, cancel, warning);
    if (!quantityInput.reportValidity()) quantityInput.focus();
    else input.focus();
  }
  wireDrag(space, connect, graphPoint);
  const selectLink = id => {
    resetConnection();
    state.link = id;
    state.card = state.logicalOutput = undefined;
    refresh();
  };
  const wireGroups = new Map();
  for (const link of active.links) {
    const from = cardEndpoint(link, "from", view, definitions), to = cardEndpoint(link, "to", view, definitions);
    if (!from || !to) continue;
    const key = JSON.stringify([from.id, link.from.pair, to.id, link.to.pair]);
    if (!wireGroups.has(key)) wireGroups.set(key, []);
    wireGroups.get(key).push({link, from, to});
  }
  function wirePath(ax, ay, bx, by, bend) {
    const path = document.createElementNS(svgNS, "path");
    path.setAttribute("d", `M ${ax} ${ay} C ${ax+30} ${ay+bend}, ${bx-30} ${by+bend}, ${bx} ${by}`);
    return path;
  }
  function draw() {
    wires.replaceChildren();
    if (pending) {
      const {from, to, conflict} = pending;
      const [x, y] = positions.get(from.card), [bx, ty] = positions.get(to.card);
      const ay = y + titleHeight(cards.get(from.card)) + 13 + portRow*from.pair;
      const by = ty + titleHeight(cards.get(to.card)) + 13 + portRow*to.pair;
      const preview = wirePath(x + cardWidth, ay, bx, by, 0);
      preview.classList.add("pending-transfer");
      preview.classList.toggle("conflict", conflict);
      wires.append(preview);
    }
    for (const group of wireGroups.values()) for (const [index, {link, from, to}] of group.entries()) {
      const bend = (index-(group.length-1)/2)*portRow;
      const [x,y] = positions.get(from.id), [bx,ty] = positions.get(to.id);
      const ax = x + cardWidth, ay = y + titleHeight(cards.get(from.id)) + 13 + portRow*link.from.pair;
      const by = ty + titleHeight(cards.get(to.id)) + 13 + portRow*link.to.pair;
      const path = wirePath(ax, ay, bx, by, bend), arrow = document.createElementNS(svgNS, "path");
      arrow.setAttribute("d", `M ${bx-15} ${by-4} L ${bx-6} ${by} ${bx-15} ${by+4}`);
      const caption = document.createElementNS(svgNS, "text");
      caption.textContent = `${link.product} ×${link.quantity}`;
      caption.setAttribute("x", (ax+bx)/2);
      const cramped = bx >= ax && bx-ax < caption.textContent.length*7;
      const below = Math.max(y+cards.get(from.id).offsetHeight, ty+cards.get(to.id).offsetHeight)+20;
      caption.setAttribute("y", cramped ? below+16*index : (ay+by)/2+bend*.75-4);
      caption.setAttribute("text-anchor", "middle");
      drawSelectableWire(wires, path, arrow, caption, caption.textContent, state.link === link.id, () => selectLink(link.id), () => removeLink(link));
    }
    // Keep diagonal wires behind the labels of neighbouring transfers.
    wires.append(...wires.querySelectorAll("text"));
  }
  function paintSelection() {
    const activeStep = definitions.get(state.card)?.step;
    for (const [id, card] of cards) {
      card.firstElementChild.setAttribute("aria-pressed", String(id === state.card));
      card.classList.toggle("route-card-active", id === state.card);
      card.classList.toggle("route-card-related", definitions.get(id).step === activeStep);
      card.classList.toggle("route-card-hovered", definitions.get(id).step === hovered);
    }
    copy.disabled = !definitions.has(state.card);
  }
  function paintOutput() {
    for (const control of space.querySelectorAll(".graph-socket")) {
      const selected = control.dataset.direction === "output" ? state.logicalOutput ?? pending?.from : pending?.to;
      control.setAttribute("aria-pressed", String(sameEnd(selected, {card:control.closest("[data-card]").dataset.card, pair:Number(control.dataset.pair)})));
    }
  }
  for (const definition of definitions.values()) {
    const step = steps.get(definition.step);
    const {operation} = details.get(step.id);
    const card = element("div", "", "technology-node route-card");
    card.dataset.card = definition.id;
    card.dataset.step = step.id;
    card.style.width = cardWidth + "px";
    function place(position) {
      positions.set(definition.id, position);
      [card.style.left, card.style.top] = position.map(value => value + "px");
    }
    place(definition.position);
    function selectCard(event) {
      if (pending || state.logicalOutput) resetConnection();
      const hadLink = Boolean(state.link);
      state.card = definition.id;
      state.link = undefined;
      paintSelection();
      renderSelection();
      if (hadLink) draw();
      if (event.detail === 2 && operation) openOperation(operation);
    }
    const title = button(label(step.id), selectCard);
    title.title = label(step.id);
    title.className = "technology-node-title";
    card.append(title, element("span", "", "route-card-handles"));
    card.lastChild.setAttribute("aria-hidden", "true");
    for (let pair = 0; pair < step.pairs; pair++) {
      const ports = element("div", "", "technology-ports");
      const end = {card:definition.id, pair};
      for (const direction of ["input", "output"]) {
        if ((direction === "input" && step.target.kind === "source") || (direction === "output" && step.target.kind === "sink")) continue;
        const control = button("", () => {
          if (direction === "input") {
            if (state.logicalOutput) connect(state.logicalOutput, end);
          } else {
            if (pending) resetConnection();
            state.logicalOutput = sameEnd(state.logicalOutput, end) ? undefined : end;
            paintOutput();
          }
        });
        control.dataset.pair = pair;
        socket(control, direction, 13+portRow*pair, `${label(step.id)} · ${direction === "input" ? "Вход" : "Выход"} ${pair+1}`, end);
        ports.append(control);
      }
      if (step.pairs > 1) ports.append(element("small", `Пара ${pair+1}`, "pair-caption"));
      card.append(ports);
    }
    card.addEventListener("pointerenter", () => { hovered = step.id; paintSelection(); });
    card.addEventListener("pointerleave", () => { hovered = undefined; paintSelection(); });
    dragCard(card, definition.position, position => {
      place(position);
      // Keep the fitted camera fixed during a drag; refit on the next render.
      sizeWorld(cardBounds());
      draw();
    }, position => {
      if (!edit("move", {card:definition.id, position})) { place(definition.position); layout(); draw(); }
    }, selectCard, graphPoint);
    cards.set(definition.id, card);
    space.append(card);
  }
  stage.addEventListener("click", event => {
    if (event.target !== stage && event.target !== space) return;
    if (pending || state.logicalOutput) resetConnection();
    else if (state.card || state.link) selectLink(undefined);
  });
  block.addEventListener("keydown", event => {
    if (event.key === "Escape" && (pending || state.logicalOutput)) {
      event.preventDefault();
      resetConnection();
      board.focus({preventScroll:true});
    }
  });
  paintSelection();
  paintOutput();

  function renderSelection() {
    selection.replaceChildren();
    const current = definitions.get(state.card);
    const focused = active.links.find(link => link.id === state.link);
    if (active.links.length) selection.append(choices("Передача", focused?.id ?? "", [["", "Выберите передачу"], ...active.links.map(link =>
      [link.id, `${label(link.from.step)} → ${label(link.to.step)} · ${link.product} ×${link.quantity}`])], selectLink));
    if (focused) {
      const draft = {...focused};
      const {code} = arrowProduct(details, active.links, focused);
      const product = text("Изделие", draft.product, value => { draft.product = value.trim(); validate(); });
      const input = product.querySelector("input");
      input.readOnly = Boolean(code);
      if (code) input.title = "Код задан карточкой материала";
      else input.setAttribute("list", productList.id);
      const warning = element("small", "", "route-error");
      const apply=()=>save({links:active.links.map(link => link === focused ? draft : link)});
      function validate() {

        warning.textContent = !validCode(draft.product) ? codeHint : !validAmount(draft.quantity) ? "Укажите целое количество от 1 до 100 000." : "";
      }
      const group = form(row(product,
        number("Количество", draft.quantity, value => { draft.quantity = value; validate(); }, 1, 100000),
        button("Удалить передачу", () => removeLink(focused))), warning);
      group.addEventListener("change",e=>{
        if(e.target.matches("input") && validCode(draft.product) && validAmount(draft.quantity))apply();
      });
      pathControls(group, focused);
      group.append(button("Показать на оборудовании", () => { state.networkPage = "equipment"; refresh(); }));
      selection.append(group);
    }
    if (!current) return;
    const step = steps.get(current.step);
    const {operation, material, node} = details.get(step.id);
    const group = form(element("strong", label(step.id)));
    if (operation) {
      const machines = system.assignments.filter(item => item.operation === operation.id);
      group.append(element("small", `${formatDuration(operation.duration_ms,operation.duration_unit,graph.workplace?.clock)} · брак ${operation.scrap/100}%`),
        element("small", "Исполнители · " + (machines.map(a => graph.nodes.find(n => n.id === a.equipment)?.name || a.equipment).join(", ") || "не назначены")),
        button("Свойства операции", () => openOperation(operation)),
        button("Добавить повторное посещение", () => edit("add_visit", {card:current.id})));
    }
    if (node) group.append(element("small", node.name + (material?.product ? " · " + material.product : "")),
      button("Свойства оборудования", () => openNode(node)));
    if (owns(view.drafts, step.id)) group.append(element("small", "Не подключено к исполняемому маршруту"));
    if (step.pairs < 16 && (step.target.kind === "source" || operation && !operation.assembly)) {
      group.append(button(step.target.kind === "source" ? "Добавить выход" : "Добавить пару портов", () => save({
        steps:active.steps.map(item => item === step ? {...item, pairs:item.pairs+1} : item),
      })));
    }
    const instances = [...definitions.values()].filter(card => card.step === step.id).length;
    if (instances > 1) group.append(button("Убрать экземпляр со схемы", () => edit("remove", {card:current.id})));
    else {
      const actions = element("details");
      actions.append(element("summary", "Убрать карточку…"), button("Скрыть на схеме", () => edit("remove", {card:current.id})));
      if (operation || material) actions.append(button("Удалить из модели…", () => displayDelete(actions, step)));
      else actions.append(element("small", "Старый шаг без локальной записи материала можно только скрыть."));
      actions.append(button("Отмена", () => { actions.open = false; actions.querySelector(".route-delete-preview")?.remove(); }));
      group.append(actions);
    }
    selection.append(group);
  }

  function displayDelete(container, step) {
    container.querySelector(".route-delete-preview")?.remove();
    const preview = form(element("strong", `Удалить «${label(step.id)}» из модели?`));
    preview.classList.add("route-delete-preview");
    appendDeleteImpact({preview, graph, step:step.id, outputPlan, previewDelete, element, button, row,
      confirm:() => edit("delete", {step:step.id})});
    container.append(preview);
  }
  renderSelection();
}

export function appendDeleteImpact({preview, graph, step, outputPlan, previewDelete, element, button, row, confirm}) {
  const cancel = button("Не удалять", () => preview.remove());
  let result;
  try { result = previewDelete(step); }
  catch (error) {
    preview.append(element("p", "Не удалось получить последствия удаления: " + String(error), "route-error"), cancel);
    return;
  }
  const impact = result.impact ?? result;
  const name = id => graph.nodes.find(node => node.id === id)?.name ?? id;
  const orderLabel = order => `${name(order.sink)} · ${order.product} · ${order.quantity} шт. · срок ${order.deadline_ms} мс`;
  const entries = [
    ["Шаги", impact.steps],
    ["Передачи", impact.links],
    ["Назначения", impact.assignments.map(a => name(a.equipment) + " · " + a.operation)],
    ["Заказы, выполнение которых может измениться", impact.orders.map(([id, order]) => `${name(id)} · ${order.count} шт. / ${order.interval_ms} мс`)],
    ["Заказы портфеля", (result.portfolio_orders ?? []).map(orderLabel)],
    ["Заказы принятого плана", (result.accepted_orders ?? []).map(orderLabel)],
    ["Нормы накопления для маршрутов", impact.capacities],
  ];
  for (const [heading, items] of entries) preview.append(element("small", heading + ": " + (items.join(", ") || "нет")));
  if (result.impact ? result.output_plan : outputPlan?.route === graph.system.routes[0]?.id) {
    preview.append(element("small", "Затронут текущий план выпуска."));
  }
  const blockers = result.blockers ?? [];
  if (blockers.length) {
    const list = element("ul", "", "route-error");
    for (const blocker of blockers) {
      list.append(element("li", typeof blocker === "string" ? blocker : blocker.reason || blocker.message || blocker.code || "Удаление заблокировано."));
    }
    preview.append(element("strong", "Удаление недоступно:"), list);
  }
  preview.append(row(button("Подтвердить удаление", confirm, !blockers.length), cancel));
}

function renderMigration({block, migration, element, button}) {
  const panel = element("section", "", "route-form");
  panel.append(element("strong", "Проверить преобразование файла"), element("small",
    "Выберите сохранённый исходный .factory. Открытый документ и исходный файл не изменяются; результат сохраняется отдельной копией."));
  const label = element("label", "Исходный файл .factory");
  const source = element("input");
  source.type = "file";
  source.accept = ".factory";
  label.append(source);
  const status = element("p");
  status.setAttribute("role", "status");
  const report = element("div", "", "route-form");
  let revision = 0;
  function reset() {
    revision++;
    status.textContent = "";
    status.classList.remove("route-error");
    report.replaceChildren();
  }
  const cancel = button("Отмена", () => { reset(); source.value = ""; });
  source.addEventListener("change", async () => {
    reset();
    const version = revision;
    const file = source.files[0];
    if (!file) return;
    status.textContent = "Проверка файла…";
    const error = value => {
      status.textContent = String(value);
      status.classList.add("route-error");
    };
    try {
      const bytes = new Uint8Array(await file.arrayBuffer());
      if (version !== revision || !panel.isConnected) return;
      const preview = migration.preview(bytes);
      status.textContent = preview.applicable ? "Преобразование допустимо. Проверьте список изменений перед сохранением."
        : "Безопасное преобразование недоступно.";
      for (const entry of preview.routes) {
        const {route} = entry;
        const summary = element("details");
        summary.append(element("summary", `${route.name} (${route.id})`));
        const show = (heading, values) => {
          summary.append(element("strong", heading));
          if (!values.length) { summary.append(element("p", "Нет")); return; }
          const list = element("ul");
          for (const value of values) list.append(element("li", value));
          summary.append(list);
        };
        show("Заказы", entry.orders.map(({consumer_name, consumer_id, order, implicit, in_route}) =>
          `${consumer_name} (${consumer_id}) · ${order.count} шт. / ${order.interval_ms} мс${implicit ? " · неявный" : ""}${in_route ? "" : " · вне ветви"}`));
        show("Шаги", route.steps.map(step => `${step.id} · ${step.target.id} · пар портов: ${step.pairs}`));
        show("Передачи", route.links.map(link => `${link.from.step} → ${link.to.step} · ${link.product} ×${link.quantity}`));
        show("Выходы", entry.outputs.map(({consumer_id, product, units_per_cycle}) => `${consumer_id} · ${product} ×${units_per_cycle} / цикл`));
        show("Ссылки на карту", entry.references.map(reference => reference.pointer));
        report.append(summary);
      }
      for (const conflict of preview.material_conflicts ?? []) {
        const panel = element("details");
        const causes = {missing_node:"нет узла", mixed_products:"разные изделия в передачах", no_local_records:"нет локальных записей",
          no_compatible_record:"нет совместимой записи", multiple_compatible_records:"несколько совместимых записей"};
        panel.append(element("summary", `${conflict.route_id} · шаг ${conflict.step_id} · ${conflict.node_name || conflict.node_id}: ${causes[conflict.reason] ?? conflict.reason}`),
          element("p", `Передачи: ${conflict.incident_link_ids.join(", ") || "нет"}. Изделия: ${conflict.products.join(", ") || "нет"}.`));
        const records = element("ul");
        for (const record of conflict.local_records) {
          records.append(element("li", `${record.id} · ${[record.name,record.product].filter(Boolean).join(" · ")} · ${record.compatible ? "совместима" : "не подходит"}`));
        }
        panel.append(records);
        report.append(panel);
      }
      if (preview.blockers.length) {
        const blockers = element("ul", "", "route-error");
        for (const {route_id, reason} of preview.blockers) blockers.append(element("li", (route_id ? route_id + ": " : "") + reason));
        report.append(blockers);
      }
      if (preview.applicable) {
        report.append(element("p", `Останется: ${preview.retained_route}. Будут удалены: ${preview.removed_routes.join(", ") || "нет"}.`),
          button("Подтвердить и скачать отдельный .factory", async () => {
            if (version !== revision || !panel.isConnected) return;
            try {
              const result = migration.apply(bytes, preview.source_sha256);
              await migration.download(result, file.name.replace(/\.factory$/i, "") + "-routes.factory");
            } catch (failure) { error(failure); }
          }));
      }
    } catch (failure) { if (version === revision && panel.isConnected) error(failure); }
  });
  panel.append(label, cancel, status, report);
  block.append(panel);
}
