const {renderNetwork, dragCard, socket, wireDrag, drawSelectableWire, fitGraphCards, titleHeight, cardWidth: width} = await import("./network-editor.js" + new URL(import.meta.url).search);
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
const operationLabel = op => op.name+" · "+op.duration_ms+" мс · "+op.scrap/100+"%";
const directions = ["input", "output"];
const portLabel = port => port.name || port.product;
const portCaption = port => portLabel(port) + (port.quantity > 1 ? " ×" + port.quantity : "");
const scrapHelp = "При малом объёме производства и экономии материала чаще учитывают брак отдельных изделий. При высокой серийности чаще оценивают брак всего раскроя за цикл.";
const samePort = (a, b) => a?.node === b.node && a?.port === b.port;
const svgNS = "http://www.w3.org/2000/svg";
function nextId(prefix, values) {
  let i = 1;
  while (values.some(item => item.id === prefix + "-" + i)) i++;
  return prefix + "-" + i;
}

export function renderTechnology({block, graph, stand, state, apply, refresh, passages, presets, calendarStart, sceneParts, materialize, canMaterialize, element, button, row, field, input, select, form}) {
  if (!graph) {
    block.append(element("p", "Постройте путь от источников до потребителей. DES рассчитает поток по соединённым портам."),
      button("Создать технологическую схему", () => apply({kind: "start"})));
    return;
  }
  const layout = element("div", "", "planning-layout");
  const canvas = element("div", "", "planning-graph");
  const inspector = element("aside", "", "graph-inspector");
  inspector.setAttribute("aria-label","Свойства");
  block.append(layout);
  layout.append(canvas, inspector);
  block = canvas;
  function openOperation(operation) {
    if (state.operation?.id !== operation.id) state.operation = structuredClone(operation);
    state.operationFilter = "";
    state.libraryOpen = state.revealOperation = true;
    refresh();
  }
  if (graph.system && renderNetwork({block,graph,state,apply,refresh,openOperation,element,button,row,input,select,field,form,passages})) {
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
    const svg = document.createElementNS(svgNS, "svg");
    svg.setAttribute("viewBox", "0 0 20 20");
    svg.setAttribute("aria-hidden", "true");
    const path = document.createElementNS(svgNS, "path");
    path.setAttribute("d", equipmentIcons[node_kind]);
    svg.append(path);
    add.append(svg);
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
  if (!graph.nodes.some(node => node.stand_preset)) addMissing.title = "Сохраните тип из библиотеки в свойствах узла.";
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
    if (state.draft?.id !== node.id) state.draft = structuredClone(node);
    refresh();
  }
  function operationButton(operation, node) {
    const control = button(operationLabel({...operation, ...node.operation_settings?.[operation.id]}), () => openOperation(operation));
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
    const title = button(node.name, () => choose(node));
    title.className = "technology-node-title";
    title.title = node.name;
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
  if (!node || !nodeById(node.id)) return;
  const props = form(element("strong", kinds[node.kind]));
  const standId = node.equipment ?? (node.stand_preset ? node.id : undefined);
  const scenePart = sceneParts.find(part => part.id === standId && (node.equipment || part.name === node.name));
  if (scenePart) props.append(element("small", "На стенде · " + scenePart.name));
  else if (node.equipment) props.append(element("small", "Привязанный объект стенда недоступен"));
  const choices = presets.filter(preset => preset.kind === node.kind);
  if (!node.equipment && choices.length) {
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
  const number = (label, object, key, min, max) => value(label,object[key],v => { object[key] = v; },{type:"number",min,max});
  const name = value("Название узла",node.name,v => { node.name = v; });
  props.append(!graph.system && node.kind === "source" ? row(name,number("Число выпусков",node,"releases",1,100000),number("Интервал выпуска, мс",node,"interval_ms",0))
    : row(name));
  if (graph.system && node.kind === "source") {
    const mode = select(node.supply ? "lots" : "unlimited", [["unlimited","Неограниченный запас"],["lots","Поставки партиями"]]);
    mode.onchange = () => {
      node.supply = mode.value === "lots" ? {quantity:10, period_ms:1000, delay_probability:0, mean_delay_ms:1000} : null;
      refresh();
    };
    props.append(field("Снабжение заготовками",mode));
    const s = node.supply;
    if (s) props.append(row(number("Заготовок в поставке, шт.",s,"quantity",1,100000),
      number("Период поставок, мс",s,"period_ms",1,Number.MAX_SAFE_INTEGER)),
      element("strong","Задержки поставок"),row(value("Вероятность задержки, %",s.delay_probability / 100,
        v=>{s.delay_probability=Math.round(v*100);},{type:"number",min:0,max:100,step:0.01}),
        number("Средняя задержка при опоздании, мс",s,"mean_delay_ms",1,Number.MAX_SAFE_INTEGER)));
  }
  if (node.kind === "machine") {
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
      props.append(row(dateField("Начало ТО", window, "start_ms"), end,
        button("Удалить интервал", () => {calendar.splice(index, 1); refresh();})));
    }
    props.append(button("Добавить интервал", () => {
      const start = Math.min(Number.MAX_SAFE_INTEGER - 1, Math.max(0, ...calendar.map(w => w.end_ms)));
      calendar.push({start_ms: start, end_ms: Math.min(start + 1000, Number.MAX_SAFE_INTEGER)});
      refresh();
    }));
    const failures = input("", "checkbox");
    failures.checked = Boolean(node.reliability);
    failures.onchange = () => {
      node.reliability = failures.checked ? {mtbf_ms:3600000, repair_ms:60000} : null;
      refresh();
    };
    props.append(field("Отказы, требующие ремонта", failures));
    if (node.reliability) props.append(element("small", "Наработка учитывает только время обработки. После ремонта операция продолжается."), row(
      value("Средняя наработка на отказ, ч",node.reliability.mtbf_ms/3600000,v=>{node.reliability.mtbf_ms=Math.round(v*3600000);},{type:"number",min:1/3600000,step:"any"}),
      value("Длительность ремонта, мин",node.reliability.repair_ms/60000,v=>{node.reliability.repair_ms=Math.round(v*60000);},{type:"number",min:1/60000,step:"any"})));
  }
  if (graph.system && ["machine","assembly"].includes(node.kind)) {
    const setup=select(node.work?.setup??"none",[["none","Без переналадки"],["manual","Ручная"],["automatic","Автоматическая"]]);
    const work=()=>node.work??={area:"shop",requires_operator:false,setup:"none",setup_ms:60000,setup_role:"operator",initial_operation:"",maintenance_calendar:""};
    setup.onchange=()=>{work().setup=setup.value;refresh();};
    const operator=input("","checkbox");operator.checked=Boolean(node.work?.requires_operator);operator.onchange=()=>{work().requires_operator=operator.checked;};
    props.append(element("strong","Персонал и переналадка"),field("Оператор нужен во время обработки",operator),
      value("Участок",node.work?.area??"shop",v=>{work().area=v;}),field("Переналадка",setup));
    if(setup.value!=="none"){
      const ops=graph.system.assignments.filter(a=>a.equipment===node.id).map(a=>[a.operation,graph.system.operations.find(o=>o.id===a.operation)?.name??a.operation]);
      const initial=select(node.work?.initial_operation??"",[["","Станок не настроен"],...ops]);initial.onchange=()=>{work().initial_operation=initial.value;};
      const samples = node.work?.setup_samples_ms ?? [];
      const empirical = input("", "checkbox");
      empirical.checked = samples.length > 0;
      empirical.onchange = () => {
        if (empirical.checked) work().setup_samples_ms = [work().setup_ms];
        else {
          work().setup_ms = Math.round(samples.reduce((a,b) => a+b, 0) / samples.length);
          delete work().setup_samples_ms;
        }
        refresh();
      };
      props.append(field("Эмпирическое распределение", empirical), field("Начальная операция", initial));
      if (samples.length) {
        const list = input(samples.join(", "), "text");
        list.onchange = () => {
          const values = list.value.trim().split(/[,;\s]+/).map(Number);
          if (values.every(v => Number.isSafeInteger(v) && v > 0)) work().setup_samples_ms = values;
          else list.value = work().setup_samples_ms.join(", ");
        };
        props.append(field("Время переналадки, мс через запятую", list));
      } else {
        props.append(value("Время переналадки, мин",(node.work?.setup_ms??60000)/60000,v=>{work().setup_ms=Math.round(v*60000);},{type:"number",min:1/60000,step:"any"}));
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
    mode.addEventListener("change", () => { node.capacity_mode = mode.value; refresh(); });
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
    props.append(row(value("Операция",recipe.name,v => { recipe.name = v; }),number("Длительность, мс",recipe,"duration_ms",1),
      value("Вероятность брака, %",(recipe.scrap ?? 0) / 100,v => { recipe.scrap = Math.round(v * 100); },{type:"number",min:0,max:100,step:0.01}),
      field("Модель брака",mode),
      button("Удалить операцию", () => {
        node.recipes = node.recipes.filter(item => item !== recipe);
        for (const port of node.ports.filter(port => port.recipe === recipe.id)) port.recipe = node.recipes[0]?.id ?? "";
        refresh();
      })));
  }
  if (!graph.system && (node.kind === "machine" || node.kind === "assembly")) props.append(row(button("Добавить операцию", () => {
    node.recipes.push({id:nextId("operation",node.recipes),name:"Операция",duration_ms:1000});
    refresh();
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
    fields.push(button("Удалить порт", () => { node.ports = node.ports.filter(item => item !== port); refresh(); }));
    props.append(row(...fields));
  }
  const actions = row();
  for (const direction of directions) {
    if (node.kind === "source" && direction === "input" || node.kind === "sink" && direction === "output") continue;
    if (graph.system && node.ports.some(port=>port.direction===direction)) continue;
    actions.append(button(direction === "input" ? "Добавить вход" : "Добавить выход", () => {
      node.ports.push({id:nextId("port",[...node.ports,...nodeById(node.id).ports]),name:"",direction,product:"part",quantity:1,
        recipe:node.recipes[0]?.id ?? "",...(node.kind === "buffer" && direction === "input" ? {fill:0} : {})});
      refresh();
    }));
  }
  const saveNode = () => {
    for (const box of props.querySelectorAll("input")) {
      if (!box.reportValidity()) return;
    }
    if (node.kind === "machine") {
      const invalid = node.maintenance.findIndex(w => !Number.isSafeInteger(w.start_ms) || !Number.isSafeInteger(w.end_ms) || w.end_ms <= w.start_ms);
      if (invalid !== -1) {
        const end = props.querySelectorAll("[data-maintenance-end]")[invalid];
        end.setCustomValidity("Конец ТО должен быть позже начала.");
        end.reportValidity();
        end.setCustomValidity("");
        return;
      }
    }
    apply({kind: "save",node});
  };
  actions.append(button("Сохранить узел",saveNode));
  props.append(actions);
  for (const link of graph.links.filter(link => link.from.node === node.id || link.to.node === node.id)) {
    const label = end => graph.system ? nodeById(end.node).name : nodeById(end.node).name + " · " + portLabel(portById(nodeById(end.node),end.port));
    const endpoints = label(link.from) + " → " + label(link.to);
    const remove = button("×", () => apply({kind:"disconnect",link}));
    remove.title = "Удалить связь · " + endpoints;
    remove.setAttribute("aria-label", remove.title);
    const connection = element("div", "", "equipment-connection");
    connection.append(remove, element("span", endpoints));
    props.append(connection);
  }
  if (graph.system && ["machine","assembly"].includes(node.kind)) {
    const menu=element("details","","equipment-operations-menu");
    menu.append(element("summary","Добавить операцию на оборудование"));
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
        const local = element("details");
        local.append(element("summary","Параметры на этом оборудовании"));
        for (const [key, label, scale] of [["duration_ms","Длительность, мс",1],["scrap","Брак, %",100]]) {
          const current = node.operation_settings?.[op.id]?.[key];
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
          local.append(field(label,box));
        }
        local.append(element("small","Пустое поле берёт значение из каталога."),button("Сохранить узел",saveNode));
        props.append(local);
      } else {
        choices.append(button(operationLabel(op),()=>assign(op,true)));
      }
    }
    if (!choices.childElementCount) choices.append(element("small","Нет доступных операций"));
    menu.append(choices);
    props.append(menu);
  }
  if (graph.system) {
    const assigned = graph.system.assignments.filter(item=>item.equipment===node.id).map(item=>item.operation);
    for (const map of graph.system.routes) {
      for (const step of map.steps.filter(step=>step.target.kind==="operation" ? assigned.includes(step.target.id) : step.target.id===node.id)) {
        const op = graph.system.operations.find(op=>op.id===step.target.id);
        props.append(button(map.name+" · "+(op?.name ?? node.name)+" · "+step.id,()=>{
          state.route=map.id;state.step=step.id;state.link=state.logicalOutput=undefined;state.networkPage="maps";refresh();
        }));
      }
    }
  }
  if (scenePart && ["machine","assembly"].includes(node.kind)) props.append(button("Эксперимент на стенде",()=>{
    document.dispatchEvent(new CustomEvent("production-experiment-node",{detail:{id:scenePart.id,name:scenePart.name}}));
  }));
  inspector.append(props);
}
