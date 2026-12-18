const { durationField, maintenanceLength, statistic, formatDuration } = await import("./planning-inputs.js" + new URL(import.meta.url).search);
const revision = new URL(import.meta.url).search;
const {renderNetwork, emptyOperation, dragCard, socket, wireDrag, drawSelectableWire, fitGraphCards, titleHeight, cardWidth: width} = await import("./network-editor.js" + revision);
const {appendDeleteImpact, projectRoute, renderRouteMap, routeViewEdit} = await import("./route-map.js" + revision);
const kinds = {
  source: "Источник",
  machine: "Обрабатывающий центр",
  buffer: "Накопитель",
  assembly: "Сборочный стол",
  sink: "Потребитель",
};
const equipmentIcons = {
  source: "M2 5 L2 16 L12 16 L12 12 M5 8 L18 8 M14 4 L18 8 L14 12",
  machine: "M7 2 L13 2 L13 6 L11.5 8 L11.5 11 L10 13 L8.5 11 L8.5 8 L7 6 L7 2 M8.5 10 L11.5 8 M3 15 L17 15 L17 18 L3 18 L3 15",
  buffer: "M2 2 L2 18 M18 2 L18 18 M2 8 L18 8 M2 16 L18 16 M4 8 L4 3 L9 3 L9 8 M4 16 L4 11 L9 11 L9 16 M12 16 L12 11 L16 11 L16 16",
  assembly: "M2 12 L18 12 M4 12 L4 18 M16 12 L16 18 M3 4 L8 4 L8 6 L10 6 L10 8 L8 8 L8 10 L3 10 L3 4 M12 4 L17 4 L17 10 L12 10 L12 8 L14 8 L14 6 L12 6 L12 4",
  sink: "M8 12 L8 16 L18 16 L18 5 M2 8 L15 8 M11 4 L15 8 L11 12",
};
const rowHeight = 26;

const directions = ["input", "output"];
const portLabel = port => port.name || port.product;
const portCaption = port => portLabel(port) + (port.quantity > 1 ? " ×" + port.quantity : "");
const scrapHelp = "При малом объёме производства и экономии материала чаще учитывают брак отдельных изделий. При высокой серийности чаще оценивают брак всего раскроя за цикл.";
const samePort = (a, b) => a?.node === b.node && a?.port === b.port;
const svgNS = "http://www.w3.org/2000/svg";
function equipmentIcon(kind) {
  const svg = document.createElementNS(svgNS, "svg");
  svg.setAttribute("viewBox", "0 0 20 20");
  svg.setAttribute("aria-hidden", "true");
  svg.classList.add("equipment-kind-icon");
  const path = document.createElementNS(svgNS, "path");
  path.setAttribute("d", equipmentIcons[kind]);
  svg.append(path);
  return svg;
}

function nextId(prefix, values) {
  let i = 1;
  while (values.some(item => item.id === prefix + "-" + i)) i++;
  return prefix + "-" + i;
}

function renderStandStart({block, stand, total, state, start, refresh, element, button}) {
  const panel = element("section", "", "stand-start");
  panel.setAttribute("aria-label", "Оборудование со стенда");
  const summary = stand.length ? `Доступно для схемы · ${stand.length} из ${total}` : "На стенде нет подходящего оборудования";
  panel.append(element("h2", "Оборудование со стенда"), element("p", summary));

  const list = element("div", "", "stand-start-list");
  const checked = new Set(stand.filter(part => state.standSelection?.has(part.id)).map(part => part.id));
  state.standSelection = checked;
  const empty = button("Начать с пустой схемы", () => {
    state.startDismissed = true;
    state.standSelection = undefined;
    refresh();
  });
  const all = button("Добавить всё · " + stand.length, () => start({kind:"add_all_from_stand"}), stand.length > 0);
  const selected = button("", () => start({kind:"add_from_stand", equipment:[...checked]}));
  const updateCount = () => {
    selected.textContent = "Добавить выбранное · " + checked.size;
    selected.disabled = checked.size === 0;
  };
  updateCount();
  const names = new Map();
  for (const {name} of stand) names.set(name, (names.get(name) ?? 0) + 1);
  for (const part of stand) {
    const label = element("label");
    const name = names.get(part.name) > 1 ? part.name + " · " + part.id : part.name;
    label.title = part.id;
    const box = element("input");
    box.type = "checkbox";
    box.value = part.id;
    box.checked = checked.has(part.id);
    box.addEventListener("change", () => {
      if (box.checked) checked.add(part.id);
      else checked.delete(part.id);
      updateCount();
    });
    label.append(box, equipmentIcon(part.kind), element("span", name), element("small", kinds[part.kind]));
    list.append(label);
  }
  if (stand.length) panel.append(list);
  const actions = element("div", "", "stand-start-actions");
  actions.append(empty, all, selected);
  panel.append(actions);
  block.classList.add("stand-start-canvas");
  block.append(panel);
}

export function renderTechnology({block, graph, stand, state, start, apply, refresh, passages, presets, calendarStart, sceneParts, materialize, canMaterialize, element, button, row, field, input, select, form, products = {}, outputPlan, syncError, legacyMappings = [], previewDelete, migration, legacyMap = false}) {
  if (!graph) {
    block.append(element("p", "Постройте путь от источников до потребителей. DES рассчитает поток по соединённым портам."),
      button("Создать технологическую схему", () => apply({kind: "start"})));
    return;
  }
  const layout = element("div", "", state.networkPage === "maps" && !legacyMap ? "planning-layout route-map-layout" : "planning-layout");
  const canvas = element("div", "", "planning-graph");
  const inspector = element("aside", "", "graph-inspector");
  inspector.setAttribute("aria-label","Свойства");
  block.append(layout);
  layout.append(canvas, inspector);
  block = canvas;
  function openOperation(operation) {
    if (!operation.id || state.operation?.id !== operation.id) state.operation = structuredClone(operation);
    state.operationFilter = "";
    state.libraryOpen = state.revealOperation = true;
    refresh();
  }
  const renderRoutes = legacyMap ? undefined : controls => renderRouteMap({block, graph, state, refresh, openOperation,
    element, button, row, form, equipmentIcon, products, outputPlan, syncError, legacyMappings, previewDelete, migration, ...controls});
  const suppressLibrary = state.networkPage === "maps" && (graph.system?.routes.length > 1 || Boolean(syncError) ||
    legacyMappings.some(entry => entry.candidates.length !== 1));
  if (graph.system && renderNetwork({block,graph,state,apply,refresh,openOperation,element,button,row,input,select,field,form,passages,renderRoutes,suppressLibrary})) {
    return;
  }
  if (!graph.system) block.append(button("Разделить оборудование и технологические карты",()=>apply({kind:"network",edit:{kind:"enable"}})));
  const position = [20 + graph.nodes.length % 4 * 235, 20 + Math.floor(graph.nodes.length / 4) * 180];
  const palette = document.querySelector("#planning-add .ribbon-buttons");
  for (const [node_kind, name] of Object.entries(kinds)) {
    const add = button("", () => {
      let label = name;
      for (let i=2; graph.nodes.some(node => node.name === label); i++) label = name + " " + i;
      apply({kind:"add",node_kind,name:label,equipment:null,position});
    });
    add.className = "icon-command";
    add.title = name;
    add.setAttribute("aria-label", name);
    add.append(equipmentIcon(node_kind));
    palette.append(add);
  }
  const available = stand.filter(object => !graph.nodes.some(node =>
    (node.equipment ?? (node.stand_preset ? node.id : undefined)) === object.id));
  const equipment = select("", [["", "Добавить со стенда"], ...available.map(object => [
    object.id, available.some(other => other.name === object.name && other.id !== object.id) ? object.name + " · " + object.id : object.name,
  ])]);
  equipment.options[0].hidden = true;
  equipment.disabled = !available.length;
  equipment.setAttribute("aria-label","Добавить со стенда");
  equipment.addEventListener("change", () => {
    const object = available.find(item => item.id === equipment.value);
    equipment.value = "";
    if (object) equipment.disabled = apply({kind:"add",node_kind:object.kind,name:object.name,equipment:object.id,position});
  });
  const addMissing = button("Добавить недостающее на стенд", materialize,
    canMaterialize && graph.nodes.some(node => node.stand_preset));
  if (!graph.nodes.some(node => node.stand_preset)) addMissing.title = "Выберите тип из библиотеки в свойствах узла.";
  document.querySelector("#planning-stand .ribbon-buttons").append(equipment,addMissing);
  const selected = graph.nodes.find(node => node.id === state.draft?.id);
  const paste = button("Вставить", () => {
    if (state.clipboard) apply(state.clipboard);
  }, Boolean(state.clipboard));
  function copyEquipment(cut) {
    const operations = graph.system?.assignments.filter(a=>a.equipment===selected.id).map(a=>a.operation) ?? [];
    const snapshot = {kind:"paste",node:structuredClone(selected),operations};
    if (cut && !apply({kind:"remove",id:selected.id})) return;
    state.clipboard = snapshot;
    paste.disabled = false;
  }
  const cut = button("Вырезать", () => copyEquipment(true), Boolean(selected));
  const copy = button("Копировать", () => copyEquipment(false), Boolean(selected));
  cut.id = "cut-equipment";
  cut.title = "Вырезать оборудование · Ctrl+X";
  cut.setAttribute("aria-keyshortcuts", "Control+X Meta+X");
  copy.id = "copy-equipment";
  paste.id = "paste-equipment";
  copy.title = "Копировать оборудование · Ctrl+C";
  paste.title = "Вставить оборудование · Ctrl+V";
  const selectedLink = graph.links.find(link => state.physicalLink &&
    samePort(state.physicalLink.from,link.from) && samePort(state.physicalLink.to,link.to));
  const remove = button("Удалить", () => {
    if (selectedLink) removeLink(selectedLink);
    else if (selected) apply({kind:"remove",id:selected.id});
  }, Boolean(selected || selectedLink));
  const tools = document.querySelector("#planning-edit .ribbon-buttons");
  for (const [control, source] of [[cut,"cut-part"],[copy,"copy-part"],[paste,"paste-part"],[remove,"remove"]]) {
    const template = document.getElementById(source);
    const label = control.textContent;
    control.className = template.className;
    control.setAttribute("aria-label",label);
    control.title ||= label;
    control.replaceChildren(template.querySelector("svg").cloneNode(true));
    tools.append(control);
  }
  if (graph.nodes.length) {
    state.startDismissed = true;
    state.standSelection = undefined;
  } else if (start && graph.system && !state.startDismissed) {
    inspector.hidden = true;
    renderStandStart({block, stand, total:sceneParts.length, state, start, refresh, element, button});
    return;
  }
  inspector.hidden = Boolean(state.hideProperties);
  const board = element("div", "", "technology-canvas");
  const viewport = element("div", "", "technology-diagram");
  viewport.setAttribute("aria-label", "Схема потоков изделий");
  viewport.style.width = Math.max(0, ...graph.nodes.map(n => n.position[0] + width + 25)) + "px";
  const cards = new Map();
  function connect(from,to) {
    state.physicalLink=undefined;
    state.output = undefined;
    if (!apply({kind:"connect",link:{from,to}})) refresh();
  }
  wireDrag(viewport,connect);
  const wires = document.createElementNS(svgNS, "svg");

  viewport.append(wires);
  board.append(viewport);
  block.append(board);

  const positions = new Map(graph.nodes.map(node => [node.id, node.position]));
  const nodeById = id => graph.nodes.find(node => node.id === id);
  const portById = (node, id) => node?.ports.find(port => port.id === id);
  const rowOffset = row => (row+.5)*rowHeight;
  const point = end => {
    const node = nodeById(end.node), port = portById(node, end.port);
    if (!port) return;
    const offset = node.ports.filter(entry => entry.direction === port.direction).indexOf(port);
    const [x,y] = positions.get(end.node);
    const header = titleHeight(cards.get(node.id));
    return [x + (port.direction === "output" ? width : 0), y + (graph.system ? header/2 : header+rowOffset(offset))];
  };
  function removeLink(link) {
    if (apply({kind:"disconnect",link})) state.physicalLink=undefined;
  }
  viewport.addEventListener("click",event=>{
    if (event.target===viewport && selectedLink) { state.physicalLink=undefined; refresh(); }
  });
  function draw() {
    wires.replaceChildren();
    for (const link of graph.links) {
      const a = point(link.from), b = point(link.to);
      if (!a || !b) continue;
      const bend = Math.max(24, Math.abs(b[0]-a[0])/2);
      const path = document.createElementNS(svgNS, "path");
      path.setAttribute("d", `M ${a.join(" ")} C ${a[0]+bend} ${a[1]}, ${b[0]-bend} ${b[1]}, ${b.join(" ")}`);
      const arrow = document.createElementNS(svgNS, "path");
      arrow.setAttribute("d", `M ${b[0]-10} ${b[1]-4} L ${b[0]-2} ${b[1]} ${b[0]-10} ${b[1]+4}`);
      const name = nodeById(link.from.node).name + " → " + nodeById(link.to.node).name;
      drawSelectableWire(wires,path,arrow,null,name,link===selectedLink,()=>{
        state.physicalLink=link;
        state.draft=state.output=state.link=undefined;
        refresh();
      },()=>removeLink(link));
    }
    if (graph.system && state.link) {
      for (const passage of passages) {
        if (passage.route !== state.route || passage.link !== state.link || passage.equipment.length < 2) continue;
        const coordinates=passage.equipment.map(id=>positions.get(id)).filter(Boolean);
        const path=document.createElementNS(svgNS,"path");
        path.classList.add(passage.excluded?"technology-path-excluded":"technology-path-derived");
        const offset = passage.excluded ? 4 : -4;
        path.setAttribute("d", coordinates.map(([x,y],i)=>(i?"L ":"M ")+(x+width/2)+" "+(y+28+offset)).join(" "));
        wires.append(path);
      }
    }
  }
  function choose(node) {
    state.physicalLink=undefined;
    if (state.draft?.id !== node.id) {
      state.draft = structuredClone(node);
      state.equipmentPane = undefined;
      state.nameEdit = undefined;
    }
    refresh();
  }
  const operationLabel = op => op.name+" · "+formatDuration(op.duration_ms,op.duration_unit,graph.workplace?.clock)+" · "+op.scrap/100+"%";
  function operationButton(operation, node) {
    const control = button(operationLabel({...operation, ...node.operation_settings?.[operation.id],duration_unit:node.time_units?.["cycle:"+operation.id]??operation.duration_unit}), () => openOperation(operation));
    control.className = "operation-properties";
    control.title = "Открыть свойства операции · "+operation.name;
    return control;
  }
  let revealTitle;
  for (const node of graph.nodes) {
    const card = element("div", "", "technology-node");
    card.dataset.kind = node.kind;
    card.style.width = width + "px";
    card.style.left = node.position[0] + "px";
    card.style.top = node.position[1] + "px";
    const assignments = graph.system?.assignments.filter(item=>item.equipment===node.id) ?? [];
    cards.set(node.id,card);
    const title = button("", () => choose(node));
    title.className = "technology-node-title";
    title.append(equipmentIcon(node.kind), element("span", node.name));
    title.title = kinds[node.kind] + " · " + node.name;
    title.setAttribute("aria-pressed", String(state.draft?.id === node.id));
    dragCard(card, node.position, next=>{
      positions.set(node.id,next);
      [card.style.left,card.style.top] = next.map(n=>n+"px");
      draw();
    }, next=>{
      if (state.draft?.id === node.id) state.draft.position = next;
      apply({kind:"move",id:node.id,position:next});
    }, ()=>choose(node));
    card.append(title);
    const ports = element("div", "", "technology-ports");
    if (!graph.system) {
      const count = directions.map(dir=>node.ports.filter(p=>p.direction===dir).length);
      ports.style.height = Math.max(...count)*rowHeight+"px";
    }
    for (const direction of directions) {
      const column = element("div", "", "technology-port-column");
      for (const [index,port] of node.ports.filter(port => port.direction === direction).entries()) {
        if (graph.system && index>0) break;
        const side=direction==="input"?"Вход":"Выход";
        const caption=graph.system ? side : side+" "+(index+1)+" · "+portCaption(port);
        const end = {node: node.id, port: port.id};
        const wire = button("", () => {
          state.physicalLink=undefined;
          if (direction === "output") {
            state.output = samePort(state.output,end) ? undefined : end;
            refresh();
          } else if (state.output) {
            connect(state.output,end);
          } else choose(node);
        });
        wire.className = "technology-port";
        socket(wire,direction,graph.system ? null : rowOffset(index),node.name+" · "+caption,end);
        wire.setAttribute("aria-pressed", String(samePort(state.output,end)));
        column.append(wire);
      }
      ports.append(column);
    }
    card.append(ports);
    for (const assignment of assignments) {
      const operation=graph.system.operations.find(op=>op.id===assignment.operation);
      if (operation) {
        const control = operationButton(operation,node);
        control.classList.add("technology-assignment-row");
        card.append(control);
      }
    }
    for (const record of node.materials??[]) {
      const label=record.name || products[record.product]?.name || record.product;
      const control=button(label,()=>{
        state.hideProperties=false;
        state.materialEditor={node:node.id,id:record.id,name:record.name??"",product:record.product??""};
        choose(node);
      });
      control.className="technology-assignment-row operation-properties";
      control.title=(node.kind==="source"?"Заготовка":"Изделие")+" · "+label;
      card.append(control);
    }
    viewport.append(card);
    if (state.revealNode === node.id) {
      state.revealNode = undefined;
      revealTitle = title;
    }
  }
  fitGraphCards(viewport,cards,0,draw);
  requestAnimationFrame(() => {
    if (!board.isConnected) return;
    board.scrollTo(...(state.scroll ?? [0,0]));
    if (revealTitle) {
      revealTitle.scrollIntoView({block:"nearest",inline:"nearest"});
      revealTitle.focus({preventScroll:true});
    }
  });
  board.addEventListener("scroll", () => { state.scroll = [board.scrollLeft,board.scrollTop]; });

  const node = state.draft;
  const original = node && nodeById(node.id);
  if (!original) return;
  const kind = element("span");
  kind.title = kinds[node.kind];
  kind.setAttribute("role", "img");
  kind.setAttribute("aria-label", kinds[node.kind]);
  kind.append(equipmentIcon(node.kind));
  const nameControl = element("div", "", "equipment-name-control");
  const heading = element("div", "", "equipment-properties-heading");
  heading.append(kind, nameControl);
  const props = form(heading);
  function showName(focus = false) {
    const edit = state.nameEdit?.id === node.id && state.nameEdit;
    if (!edit) {
      const start = () => {
        state.nameEdit = {id: node.id, text: original.name};
        showName(true);
      };
      const title = button(original.name, event => { if (event.detail === 0) start(); });
      title.title = "Двойной щелчок для переименования";
      title.addEventListener("dblclick", start);
      nameControl.replaceChildren(title);
      if (focus) title.focus();
      return;
    }
    const box = input(edit.text);
    box.setAttribute("aria-label", "Название узла");
    const commit = () => {
      const name = edit.text.trim();
      if (!name) return;
      state.nameEdit = undefined;
      if (name === original.name) {
        showName(true);
        return;
      }
      node.name = name;
      if (!apply({kind: "save", node: {...original, name}})) {
        node.name = original.name;
        state.nameEdit = edit;
        box.focus();
      }
    };
    box.addEventListener("input", () => {
      edit.text=box.value;
      box.setCustomValidity(edit.text.trim()?"":"Введите название узла");
    });
    box.addEventListener("blur",()=>{
      if(state.nameEdit===edit && box.isConnected) {
        if(edit.text.trim()) commit();
        else {state.nameEdit=undefined;showName();}
      }
    });
    box.addEventListener("keydown", event => {
      if (event.isComposing) return;
      if (event.key === "Enter") {
        event.preventDefault();
        commit();
      } else if (event.key === "Escape") {
        event.preventDefault();
        state.nameEdit = undefined;
        showName(true);
      }
    });
    nameControl.replaceChildren(box);
    if (focus) {
      box.focus();
      box.select();
    }
  }
  showName();
  const machine = graph.system && ["machine","assembly"].includes(node.kind);
  const selectedPane = state.equipmentPane?.node === node.id ? state.equipmentPane.key : "operations";
  const pane = machine ? selectedPane : "node";
  if (machine) {
    const tabs = element("div", "", "planning-sections");
    tabs.setAttribute("role", "group");
    tabs.setAttribute("aria-label", "Свойства оборудования");
    for (const [key, name] of [["operations","Операции"], ["setup","Наладка"], ["service","Сервис"], ["node","Узел"]]) {
      if (key === "service" && node.kind !== "machine") continue;
      const tab = button(name, () => {
        state.equipmentPane = {node:node.id, key};
        refresh();
      });
      tab.setAttribute("aria-pressed", String(pane === key));
      tabs.append(tab);
    }
    props.append(tabs);
  }
  const standId = node.equipment ?? (node.stand_preset ? node.id : undefined);
  const scenePart = sceneParts.find(part => part.id === standId && (node.equipment || part.name === node.name));
  if (pane === "node" && scenePart) props.append(element("small", "На стенде · " + scenePart.name));
  else if (pane === "node" && node.equipment) props.append(element("small", "Привязанный объект стенда недоступен"));
  const choices = presets.filter(preset => preset.kind === node.kind);
  if (pane === "node" && !node.equipment && choices.length) {
    const preset = select(node.stand_preset ?? "", [["", "Без шаблона"], ...choices.map(preset => [preset.id, preset.name])]);
    preset.addEventListener("change", () => { node.stand_preset = preset.value || null; });
    props.append(row(field("Тип из библиотеки стенда", preset)));
  }
  const value = (label, initial, save, options = {}) => {
    const box = input(initial, options.type ?? "text");
    if (options.min != null) box.min = options.min;
    if (options.max != null) box.max = options.max;
    if (options.step != null) box.step = options.step;
    box.addEventListener("input", () => { save(box.type === "number" ? box.valueAsNumber : box.value); });
    return field(label, box);
  };
  const withStats=(control,field,operation="")=>{
    const target={field,node:node.id,operation};
    const active=graph.random_inputs?.some(r=>r.target.node===node.id && r.target.field===field && r.target.operation===operation);
    if(field==="duration" && graph.observations?.[node.id]?.[operation])return control;
    return statistic(control,target,active);
  };
  const unitOptions=(metric,fallback)=>({
    key:node.time_units?.[metric]??fallback,
    onUnit:key=>{(node.time_units??={})[metric]=key;}
  });
  const duration = (label,object,key,initial=1,min=1) => {
    const metric={interval_ms:"interval",period_ms:"period",mean_delay_ms:"delay",mtbf_ms:"uptime",repair_ms:"repair",setup_ms:"setup",duration_ms:"duration"}[key];
    const opts=metric==="duration"?{key:object.duration_unit,onUnit:key=>{object.duration_unit=key;}}:unitOptions(metric);
    const host=durationField(label,graph.workplace?.clock,object[key],ms=>{object[key]=ms;},initial,min,undefined,opts);
    return withStats(host,metric,object.id && metric==="duration" ? object.id : "");
  };
  const number = (label, object, key, min, max) => value(label,object[key],v => { object[key] = v; },{type:"number",min,max});
  if (!graph.system && node.kind === "source") {
    props.append(row(number("Число выпусков",node,"releases",1,100000),duration("Интервал выпуска",node,"interval_ms",1,0)));
  }
  if (graph.system && node.kind === "source") {
    const mode = select(node.supply ? "lots" : "unlimited", [["unlimited","Неограниченный запас"],["lots","Поставки партиями"]]);
    mode.onchange = () => {
      node.supply = mode.value === "lots" ? {quantity:10, period_ms:1000, delay_probability:0, mean_delay_ms:1000} : null;
    };
    props.append(field("Снабжение заготовками",mode));
    const s = node.supply;
    if (s) props.append(row(withStats(number("Заготовок в поставке, шт.",s,"quantity",1,100000),"quantity"),
      duration("Период поставок",s,"period_ms")),
      element("strong","Задержки поставок"),row(withStats(value("Вероятность задержки, %",s.delay_probability / 100,
        v=>{s.delay_probability=Math.round(v*100);},{type:"number",min:0,max:100,step:0.01}),"chance"),
        duration("Средняя задержка при опоздании",s,"mean_delay_ms")));
  }
  if (node.kind === "machine" && (!machine || pane === "service")) {
    const calendar = node.maintenance ??= [];
    props.append(element("strong", "Плановое обслуживание"), element("small", "Начало сценария · " + calendarStart.replace("T", " ")));
    // Treat the project's local clock as a wall clock, independent of browser time zone and DST.
    const epoch = Date.parse(calendarStart + "Z");
    const dateField = (label, window, key) => {
      const date = new Date(epoch + window[key]);
      if (!Number.isFinite(date.getTime()) || date.getUTCFullYear() > 9999) {
        return number(label + ", мс", window, key, 0, Number.MAX_SAFE_INTEGER);
      }
      const box = input(date.toISOString().slice(0, -1), "datetime-local");
      box.step = "0.001";
      box.min = new Date(epoch).toISOString().slice(0, -1);
      box.addEventListener("input", () => { window[key] = box.valueAsNumber - epoch; });
      return field(label, box);
    };
    for (const [index, window] of calendar.entries()) {
      const end = dateField("Конец ТО", window, "end_ms");
      end.querySelector("input").dataset.maintenanceEnd = "";
      const start = dateField("Начало ТО", window, "start_ms");
      props.append(row(start, end, maintenanceLength(graph.workplace?.clock,window,start.querySelector("input"),end.querySelector("input"),epoch),
        button("Удалить интервал", () => {calendar.splice(index, 1); saveNode();})));
    }
    props.append(button("Добавить интервал", () => {
      const start = Math.min(Number.MAX_SAFE_INTEGER - 1, Math.max(0, ...calendar.map(w => w.end_ms)));
      calendar.push({start_ms: start, end_ms: Math.min(start + 3600000, Number.MAX_SAFE_INTEGER)});
      saveNode();
    }));
    const failures = input("", "checkbox");
    failures.checked = Boolean(node.reliability);
    failures.onchange = () => {
      node.reliability = failures.checked ? {mtbf_ms:3600000, repair_ms:60000} : null;
    };
    props.append(field("Отказы, требующие ремонта", failures));
    if (node.reliability) props.append(element("small", "Наработка учитывает только время обработки. После ремонта операция продолжается."), row(
      duration("Средняя наработка на отказ",node.reliability,"mtbf_ms",3),
      duration("Длительность ремонта",node.reliability,"repair_ms",2)));
  }
  if (pane === "setup") {
    const setup=select(node.work?.setup??"none",[["none","Без переналадки"],["manual","Ручная"],["automatic","Автоматическая"]]);
    const work=()=>node.work??={area:"shop",requires_operator:false,setup:"none",setup_ms:60000,setup_role:"operator",initial_operation:"",maintenance_calendar:""};
    setup.onchange=()=>{work().setup=setup.value;};
    const operator=input("","checkbox");operator.checked=Boolean(node.work?.requires_operator);operator.onchange=()=>{work().requires_operator=operator.checked;};
    props.append(element("strong","Персонал и переналадка"),field("Оператор нужен во время обработки",operator),
      value("Участок",node.work?.area??"shop",v=>{work().area=v;}),field("Переналадка",setup));
    if(setup.value!=="none"){
      const ops=graph.system.assignments.filter(a=>a.equipment===node.id).map(a=>[a.operation,graph.system.operations.find(o=>o.id===a.operation)?.name??a.operation]);
      const initial=select(node.work?.initial_operation??"",[["","Станок не настроен"],...ops]);initial.onchange=()=>{work().initial_operation=initial.value;};
      const samples = node.work?.setup_samples_ms ?? [];
      if (samples.length) {
        const mean = Math.round(samples.reduce((a,b) => a+b, 0) / samples.length);
        const manual = document.createElement("button");
        manual.type = "button";
        manual.textContent = "Задать вручную";
        manual.onclick = () => {
          work().setup_ms = mean;
          delete work().setup_samples_ms;
          refresh();
        };
        props.append(row(field(`Замеры переналадки · ${samples.length} значений · среднее ${mean} мс`, manual),field("Начальная операция",initial)));
      } else {
        props.append(row(duration("Время переналадки",work(),"setup_ms",2),field("Начальная операция",initial)));
      }
    }
    if(setup.value==="manual"){
      const who=select(node.work?.setup_role??"operator",[["operator","Оператор"],["technician","Наладчик"]]);who.onchange=()=>{work().setup_role=who.value;};
      props.append(field("Кто выполняет",who));
    }
    const maintenance=select(node.work?.maintenance_calendar??"",[["","Только разовые окна"],...Object.keys(graph.workplace?.clock?.calendars??{})]);
    maintenance.onchange=()=>{work().maintenance_calendar=maintenance.value;};props.append(field("Календарь повторяющегося ТО",maintenance));
  }
  if (node.kind === "buffer") {
    const mode = select(node.capacity_mode ?? "percent", [["slots","В штуках"],["percent","В процентах"]]);
    mode.addEventListener("change", () => { node.capacity_mode = mode.value; });
    props.append(row(field("Режим вместимости",mode)));
    if (mode.value === "slots") {
      const limit = value("Число мест (пусто — без лимита)",node.slots ?? "",count => {
        node.slots = Number.isFinite(count) ? count : null;
      },{type:"number",min:0});
      props.append(row(limit));
    } else {
      const basis = select(node.basis ?? "space", [["space","По пространству"],["weight","По массе"]]);
      basis.addEventListener("change", () => { node.basis = basis.value; });
      props.append(row(field("Предел вместимости", basis)));
    }
  }
  for (const recipe of graph.system ? [] : node.recipes) {
    const mode = select(recipe.scrap_mode ?? "per_item", [["per_item","По отдельным изделиям"],["per_cycle","По всему раскрою"]]);
    mode.title = scrapHelp;
    mode.addEventListener("change", () => { recipe.scrap_mode = mode.value; });
    props.append(row(value("Операция",recipe.name,v => { recipe.name = v; }),duration("Длительность",recipe,"duration_ms"),
      withStats(value("Вероятность брака, %",(recipe.scrap ?? 0) / 100,v => { recipe.scrap = Math.round(v * 100); },{type:"number",min:0,max:100,step:0.01}),"scrap",recipe.id),
      field("Модель брака",mode),
      button("Удалить операцию", () => {
        node.recipes = node.recipes.filter(item => item !== recipe);
        for (const port of node.ports.filter(port => port.recipe === recipe.id)) port.recipe = node.recipes[0]?.id ?? "";
        saveNode();
      })));
  }
  if (!graph.system && (node.kind === "machine" || node.kind === "assembly")) props.append(row(button("Добавить операцию", () => {
    node.recipes.push({id:nextId("operation",node.recipes),name:"Операция",duration_ms:1000});
    saveNode();
  })));
  for (const port of graph.system ? [] : node.ports) {
    const fields = [element("span", port.direction === "input" ? "Вход" : "Выход"),
      value("Имя порта",port.name,v => {port.name = v;})];
    if (!graph.system) fields.push(value("Код изделия",port.product,v => {port.product = v;}));
    if (!graph.system && ["source","machine","assembly"].includes(node.kind)) fields.push(number("Количество",port,"quantity",1,100000));
    if (!graph.system && node.capacity_mode !== "slots" && port.fill != null) fields.push(value("Доля ёмкости, %",port.fill/100,v => { port.fill = Math.round(v*100); },{type:"number",min:0,max:100,step:0.01}));
    if (!graph.system && node.recipes.length) {
      const recipe = select(port.recipe,[["","Выберите операцию"],...node.recipes.map(recipe => [recipe.id,recipe.name])]);
      recipe.addEventListener("change", () => { port.recipe = recipe.value; });
      fields.push(field("Операция порта",recipe));
    }
    fields.push(button("Удалить порт", () => { node.ports = node.ports.filter(item => item !== port); saveNode(); }));
    props.append(row(...fields));
  }
  const actions = row();
  for (const direction of pane === "node" ? directions : []) {
    if (node.kind === "source" && direction === "input" || node.kind === "sink" && direction === "output") continue;
    if (graph.system && node.ports.some(port=>port.direction===direction)) continue;
    actions.append(button(direction === "input" ? "Добавить вход" : "Добавить выход", () => {
      node.ports.push({id:nextId("port",[...node.ports,...nodeById(node.id).ports]),name:"",direction,product:"part",quantity:1,
        recipe:node.recipes[0]?.id ?? "",...(node.kind === "buffer" && direction === "input" ? {fill:0} : {})});
      saveNode();
    }));
  }
  const saveNode = () => {
    for (const box of props.querySelectorAll("input")) {
      if (!box.reportValidity()) return;
    }
    if (node.kind === "machine") {
      const invalid = (node.maintenance ?? []).findIndex(w => !Number.isSafeInteger(w.start_ms) || !Number.isSafeInteger(w.end_ms) || w.end_ms <= w.start_ms);
      if (invalid !== -1) {
        const end = props.querySelectorAll("[data-maintenance-end]")[invalid];
        if (!end) {
          state.equipmentPane = {node:node.id, key:"service"};
          refresh();
          return;
        }
        end.setCustomValidity("Конец ТО должен быть позже начала.");
        end.reportValidity();
        end.setCustomValidity("");
        return;
      }
    }
    // Material records have separate commands and stable local IDs.
    apply({kind: "save",node:{...node,materials:nodeById(node.id).materials ?? []}});
  };
  props.addEventListener("change",event=>{
    if(event.target.closest(".material-properties,.equipment-name-control"))return;
    if(event.target.matches("input,select"))saveNode();
  });
  if (pane !== "operations") props.append(actions);
  if (graph.system && ["source", "sink"].includes(node.kind)) {
    const section = element("section", "", "route-form");
    section.classList.add("material-properties");
    const source = node.kind === "source";
    const singular = source ? "заготовку" : "изделие";
    section.append(element("strong", source ? "Заготовки" : "Изделия"));
    const materials = nodeById(node.id).materials ?? [];
    const editable = graph.system.routes.length <= 1;
    if (!materials.length) section.append(element("small", `Записей нет. Добавьте ${singular} по названию или выберите изделие из библиотеки.`));
    if (!editable) section.append(element("small", "Документ с несколькими старыми техкартами: изменение записей недоступно."));
    const [route] = graph.system.routes;
    const view = graph.system.route_view;
    const projection = route && view && projectRoute(route, view);
    const command = edit => apply({kind:"material", node:node.id, edit});
    const draft = state.materialEditor?.node === node.id ? state.materialEditor : undefined;
    const begin = record => {
      state.materialEditor = {node:node.id, id:record?.id, name:record?.name ?? "", product:record?.product ?? ""};
      refresh();
    };
    for (const material of materials) {
      const display = material.name || products[material.product]?.name || material.product;
      const item = row(element("span", display + (material.name && material.product ? ` · ${material.product}` : "")));
      if (editable) item.append(button("Редактировать", () => begin(material)), button(`Удалить ${singular}…`, () => {
        section.querySelector(".route-delete-preview")?.remove();
        const preview = form(element("strong", `Удалить «${display}» из ${source ? "источника" : "потребителя"}?`));
        preview.classList.add("route-delete-preview");
        const step = projection?.steps.find(step => step.target.kind === node.kind && step.target.id === node.id &&
          Object.hasOwn(view.materials, step.id) && view.materials[step.id] === material.id);
        if (step) appendDeleteImpact({preview, graph, step:step.id, outputPlan, previewDelete, element, button, row,
          confirm:() => apply({kind:"network", edit:routeViewEdit("delete", {step:step.id})})});
        else preview.append(element("small", "Удаляется локальная запись. Изделие в библиотеке останется."),
          row(button("Подтвердить удаление", () => command({kind:"remove", id:material.id})),
            button("Не удалять", () => preview.remove())));
        item.after(preview);
      }));
      section.append(item);
    }
    if (editable && (!draft || (draft.id && !materials.some(item => item.id === draft.id)))) {
      section.append(button(`Добавить ${singular}`, () => begin()));
    } else if (editable) {
      const label = input(draft.name);
      const choices = [["", "Без изделия из библиотеки"], ...Object.entries(products).map(([id, product]) => [id, product.name || id])];
      if (draft.product && !Object.hasOwn(products, draft.product)) choices.push([draft.product, draft.product]);
      const product = select(draft.product, choices);
      const save = button("Добавить запись", () => {
        const fields = {name:draft.name.trim(), product:draft.product || null};
        const edit = draft.id ? {kind:"edit", id:draft.id, ...fields}
          : {kind:"add", record:{id:nextId(source ? "blank" : "product", materials), ...fields}};
        if (command(edit)) state.materialEditor = undefined;
      }, Boolean(draft.name.trim() || draft.product));
      const enable = () => { save.disabled = !(draft.name.trim() || draft.product); };
      label.addEventListener("input", () => { draft.name = label.value; enable(); });
      product.addEventListener("change", () => { draft.product = product.value; enable(); });
      if(draft.id){
        label.addEventListener("change",()=>save.click());
        product.addEventListener("change",()=>save.click());
      }
      section.append(row(field("Название записи", label), field("Изделие из библиотеки", product), ...(draft.id?[]:[save]),
        button(draft.id?"Закрыть":"Отмена", () => { state.materialEditor = undefined; refresh(); })));
      requestAnimationFrame(() => { if (label.isConnected && document.activeElement === document.body) label.focus({preventScroll:true}); });
    }
    heading.after(section);
  }
  if (pane === "node") for (const link of graph.links.filter(link => link.from.node === node.id || link.to.node === node.id)) {
    const label = end => graph.system ? nodeById(end.node).name : nodeById(end.node).name + " · " + portLabel(portById(nodeById(end.node),end.port));
    const endpoints = label(link.from) + " → " + label(link.to);
    const remove = button("×", () => apply({kind:"disconnect",link}));
    remove.title = "Удалить связь · " + endpoints;
    remove.setAttribute("aria-label", remove.title);
    const connection = element("div", "", "equipment-connection");
    connection.append(remove, element("span", endpoints));
    props.append(connection);
  }
  if (pane === "operations") {
    const menu=element("section","","equipment-operations-menu");
    let assignedCount = 0;
    const choices=element("div");
    const assign=(op,enabled)=>apply({kind:"network",edit:{kind:"assign",assignment:{equipment:node.id,operation:op.id},enabled}});
    for (const op of graph.system.operations.filter(op=>op.assembly===(node.kind==="assembly"))) {
      if (graph.system.assignments.some(a=>a.equipment===node.id && a.operation===op.id)) {
        const remove=button("×",()=>assign(op,false));
        remove.title="Снять назначение · "+op.name;
        remove.setAttribute("aria-label",remove.title);
        const assigned=element("div","","equipment-assignment");
        assigned.append(remove,operationButton(op,node));
        props.append(assigned);
        assignedCount++;
        const local = element("section", "", "route-form");
        local.append(row(element("strong","Этот станок"), button("Общая операция", () => openOperation(op))));
        for (const [key, label, scale] of [["duration_ms","Длительность, мс",1],["scrap","Брак, %",100]]) {
          const current = node.operation_settings?.[op.id]?.[key];
          if (key === "duration_ms") {
            local.append(withStats(durationField("Длительность",graph.workplace?.clock,current,ms=>{
              node.operation_settings ??= {};
              const settings = node.operation_settings[op.id] ??= {};
              if (ms==null) delete settings.duration_ms;
              else settings.duration_ms=ms;
              if (!Object.keys(settings).length) delete node.operation_settings[op.id];
            },1,1,op.duration_ms,unitOptions("cycle:"+op.id,op.duration_unit)),"duration",op.id));
            continue;
          }
          const box = input(current == null ? "" : current/scale, "number");
          box.placeholder = String((op[key] ?? 0)/scale);
          box.min = key === "scrap" ? 0 : 1;
          box.max = key === "scrap" ? 100 : Number.MAX_SAFE_INTEGER;
          box.step = 1/scale;
          box.oninput = () => {
            node.operation_settings ??= {};
            const settings = node.operation_settings[op.id] ??= {};
            if (box.value === "") delete settings[key];
            else settings[key] = Math.round(box.valueAsNumber*scale);
            if (!Object.keys(settings).length) delete node.operation_settings[op.id];
          };
          local.append(withStats(field(label,box),"scrap",op.id));
        }
        local.append(element("small","Пустое поле берёт значение из каталога."));
        props.append(local);
      } else {
        choices.append(button("Назначить · " + operationLabel(op),()=>assign(op,true)));
      }
    }
    if (assignedCount) props.append(actions);
    if (choices.childElementCount) menu.append(element("strong","Доступные операции"), choices);
    else if (!assignedCount) menu.append(element("p","Создайте подходящую операцию в каталоге."));
    menu.append(button("Создать операцию", () => openOperation({...emptyOperation(), assembly:node.kind === "assembly"})));
    props.append(menu);
  }
  if (graph.system && pane === "node") {
    const assigned = graph.system.assignments.filter(item=>item.equipment===node.id).map(item=>item.operation);
    for (const map of graph.system.routes) {
      for (const step of map.steps.filter(step=>step.target.kind==="operation" ? assigned.includes(step.target.id) : step.target.id===node.id)) {
        const op = graph.system.operations.find(op=>op.id===step.target.id);
        props.append(button(map.name+" · "+(op?.name ?? node.name)+" · "+step.id,()=>{
          state.route=map.id;state.step=step.id;state.card=state.link=state.logicalOutput=undefined;state.networkPage="maps";refresh();
        }));
      }
    }
  }
  if (pane === "node" && scenePart && ["machine","assembly"].includes(node.kind)) props.append(button("Эксперимент на стенде",()=>{
    document.dispatchEvent(new CustomEvent("production-experiment-node",{detail:{id:scenePart.id,name:scenePart.name}}));
  }));
  inspector.append(props);
}
