const { durationField, statistic,formatDuration } = await import("./planning-inputs.js" + new URL(import.meta.url).search);
export const cardWidth = 160;

// Lower bound of a card height from the map CSS: the title keeps 34px on one line,
// every port pair adds a 26px row and the card border adds 2px. It is used only
// when a card cannot be measured (no layout to read); placement itself always
// measures the painted card, because a wrapped title is taller than any guess.
const titleMinHeight = 34;
const pairHeight = 26;
const cardBorder = 2;
const mapOrigin = 20;
const mapColumn = 315;
const mapRow = 170;
const mapColumns = 4;

export function cardHeight(card, options = {}) {
  const measured = options.height?.(card);
  if (measured > 0) return measured;
  return titleMinHeight + pairHeight*card.pairs + cardBorder;
}

// Automatic placement fills the map grid slot by slot. A slot is free only when the
// card would overlap no existing card, including cards moved by hand off the grid.
export function freeStepPosition(card, steps, options = {}) {
  const height = cardHeight(card, options);
  const occupied = steps.map(step => [step.position[0], step.position[1], cardWidth,
    cardHeight(step, options)]);
  const free = (x, y) => !occupied.some(([left, top, width, other]) =>
    x < left + width && left < x + cardWidth && y < top + other && top < y + height);
  for (let row = 0; ; row++) {
    for (let column = 0; column < mapColumns; column++) {
      const position = [mapOrigin + column*mapColumn, mapOrigin + row*mapRow];
      if (free(...position)) return position;
    }
  }
}

export function fitGraphCards(space, cards, minHeight, draw) {
  const observer = new ResizeObserver(layout);
  function layout() {
    if (!space.isConnected) { observer.disconnect(); return; }
    let height = minHeight;
    let changed = false;
    for (const card of cards.values()) {
      const header = titleHeight(card)+"px";
      if (card.style.getPropertyValue("--graph-title-height") !== header) {
        card.style.setProperty("--graph-title-height", header);
        changed = true;
      }
      height = Math.max(height,card.offsetTop+card.offsetHeight+25);
    }
    if (space.style.height !== height+"px" || changed) {
      const focused = space.contains(document.activeElement) && document.activeElement.matches(".transfer-hit");
      space.style.height = height+"px";
      draw();
      if (focused) space.querySelector('.transfer-hit[aria-pressed="true"]')?.focus({preventScroll:true});
    }
  }
  space.addEventListener("graph-mounted", () => {
    layout();
    for (const card of cards.values()) observer.observe(card);
  }, {once:true});
}

export function titleHeight(card) {
  return card.firstElementChild.offsetHeight;
}

const clientPoint = event => [event.clientX, event.clientY];

// Body gestures leave the edge sockets available for wiring.
export function dragCard(card, position, preview, commit, select, graphPoint = clientPoint) {
  let gesture;
  let suppressClick = false;
  card.addEventListener("pointerdown", event => {
    if (event.button !== 0 || !event.isPrimary || event.target.closest(".graph-socket")) return;
    suppressClick = false;
    gesture = {pointer:event.pointerId, x:event.clientX, y:event.clientY, anchor:graphPoint(event), start:[...position], moved:false};
    // Capture on the original control so a stationary press still clicks it.
    (event.target.closest("button") ?? card).setPointerCapture(event.pointerId);
  });
  card.addEventListener("pointermove", event => {
    if (gesture?.pointer !== event.pointerId) return;
    const dx = event.clientX - gesture.x, dy = event.clientY - gesture.y;
    if (!gesture.moved && Math.hypot(dx,dy) < 4) return;
    gesture.moved = true;
    gesture.next = graphPoint(event).map((axis, i) => Math.min(20000, Math.max(0, gesture.start[i]+axis-gesture.anchor[i])));
    preview(gesture.next);
  });
  card.addEventListener("pointerup", event => {
    if (gesture?.pointer !== event.pointerId) return;
    const finished = gesture;
    gesture = undefined;
    suppressClick = finished.moved;
    if (finished.moved) commit(finished.next);
  });
  card.addEventListener("lostpointercapture", () => {
    if (gesture?.moved) preview(gesture.start);
    gesture = undefined;
  });
  card.addEventListener("click", event => {
    if (event.target.closest(".graph-socket")) return;
    if (!suppressClick && !event.target.closest("button")) select(event);
    if (suppressClick) event.stopImmediatePropagation();
    suppressClick = false;
  }, true);
}

const endpoints = new WeakMap();

export function socket(control, direction, y, description, endpoint) {
  endpoints.set(control, endpoint);
  control.classList.add("graph-socket");
  control.dataset.direction = direction;
  control.style.top = y === null ? "calc(var(--graph-title-height, 34px) / 2)"
    : "calc(var(--graph-title-height, 34px) + " + y + "px)";
  control.title = description;
  control.setAttribute("aria-label", description);
}

const svgNS = "http://www.w3.org/2000/svg";
export function wireDrag(space, connect, graphPoint = ({clientX, clientY}) => {
  const bounds = space.getBoundingClientRect();
  return [clientX-bounds.left, clientY-bounds.top];
}) {
  let gesture;
  let suppressClick = false;
  const findInput = (event) => {
    const el = document.elementFromPoint(event.clientX,event.clientY)?.closest('.graph-socket[data-direction="input"]');
    return el && space.contains(el) ? el : null;
  };
  function clear() {
    gesture?.target?.classList.remove("wire-target");
    gesture?.overlay?.remove();
    gesture = undefined;
  }
  space.addEventListener("pointerdown", event => {
    if (!event.isPrimary || event.button !== 0) return;
    suppressClick = false;
    const source = event.target.closest('.graph-socket[data-direction="output"]');
    if (!source) return;
    gesture = {source, pointer:event.pointerId, x:event.clientX, y:event.clientY};
    source.setPointerCapture(event.pointerId);
  });
  space.addEventListener("pointermove", event => {
    if (gesture?.pointer !== event.pointerId) return;
    if (!gesture.overlay) {
      if (Math.hypot(event.clientX-gesture.x,event.clientY-gesture.y)<4) return;
      gesture.overlay = document.createElementNS(svgNS,"svg");
      gesture.overlay.classList.add("wire-preview");
      gesture.overlay.setAttribute("aria-hidden","true");
      gesture.line = document.createElementNS(svgNS,"path");
      gesture.overlay.append(gesture.line);
      space.append(gesture.overlay);
      suppressClick = true;
    }
    const target = findInput(event);
    gesture.target?.classList.remove("wire-target");
    gesture.target = target;
    target?.classList.add("wire-target");
    const center = control => {
      const rect = control.getBoundingClientRect();
      return graphPoint({clientX:rect.left+rect.width/2, clientY:rect.top+rect.height/2});
    };
    const [x,y] = center(gesture.source);
    const [tx,ty] = target ? center(target) : graphPoint(event);
    const bend = Math.max(24,Math.abs(tx-x)/2);
    gesture.line.setAttribute("d",`M ${x} ${y} C ${x+bend} ${y}, ${tx-bend} ${ty}, ${tx} ${ty}`);
  });
  space.addEventListener("pointerup", event => {
    if (gesture?.pointer !== event.pointerId) return;
    const from = endpoints.get(gesture.source);
    const target = gesture.overlay && findInput(event);
    clear();
    if (target) connect(from,endpoints.get(target));
  });
  for (const type of ["pointercancel","lostpointercapture"]) {
    space.addEventListener(type,event=>{ if (gesture?.pointer===event.pointerId) clear(); });
  }
  space.addEventListener("keydown",event=>{
    if (event.key==="Escape" && gesture) { suppressClick=true; clear(); }
  });
  space.addEventListener("click",event=>{
    if (suppressClick && event.detail) {
      suppressClick=false;
      event.stopImmediatePropagation();
    }
  },true);
}

// The visible stroke stays narrow while the transparent stroke is easier to pick.
export function drawSelectableWire(wires, path, arrow, caption, name, selected, select, remove) {
  const hit = path.cloneNode();
  hit.classList.add("transfer-hit");
  hit.setAttribute("aria-label", name);
  hit.setAttribute("aria-keyshortcuts", "Delete");
  hit.setAttribute("role", "button");
  hit.setAttribute("tabindex", "0");
  hit.setAttribute("aria-pressed", String(selected));
  const choose = () => {
    hit.focus({preventScroll:true});
    select();
  };
  hit.addEventListener("click", choose);
  hit.addEventListener("keydown", event => {
    if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey || event.repeat) return;
    if (event.key === "Delete" && hit.getAttribute("aria-pressed") === "true") {
      event.preventDefault();
      remove();
    } else if (event.key === "Enter" || event.key === " ") {
      event.preventDefault();
      choose();
    }
  });
  path.classList.toggle("selected-transfer", selected);
  arrow.classList.toggle("selected-transfer", selected);
  wires.append(path, arrow, hit);
  if (caption) {
    caption.style.pointerEvents = "auto";
    caption.style.cursor = "pointer";
    caption.addEventListener("click", choose);
    wires.append(caption);
  }
}

const scrapGuidance = "При малом объёме производства и экономии материала чаще учитывают брак отдельных изделий. При высокой серийности чаще оценивают брак всего раскроя за цикл.";
function nextId(prefix, values) {
  let i = 1;
  while (values.some(value => value.id === prefix + "-" + i)) i++;
  return prefix + "-" + i;
}
export const emptyOperation = () => ({id:"",name:"",assembly:false,duration_ms:1000,scrap:0,scrap_mode:"per_item"});

export function newStep(kind,id,steps,options) {
  const step = {id:nextId("step",steps), target:{kind,id}, pairs:1, position:[0,0]};
  step.position = freeStepPosition(step, steps, options);
  return step;
}

// Importing keeps every existing card as it is and adds only missing targets.
export function importSteps(steps,targets,options) {
  const result=[...steps];
  for(const {kind,id} of targets){
    if(result.some(step=>step.target.kind===kind&&step.target.id===id))continue;
    result.push(newStep(kind,id,result,options));
  }
  return result;
}

export function renderNetwork({block,graph,state,apply,refresh,openOperation,element,button,row,input,select,field,form,passages,renderRoutes,suppressLibrary = false}) {
  const system = graph.system;
  if (state.route === undefined) state.route = system.routes[0]?.id;
  const commit = edit => apply({kind:"network",edit});
  const text = (label, value, change) => {
    const control = input(value);
    control.addEventListener("input",()=>change(control.value));
    return field(label,control);
  };
  const number = (label, value, change, min=0, max, step=1) => {
    const control = input(value ?? "", "number");
    control.min = min;
    control.step = step;
    if (max != null) control.max=max;
    control.addEventListener("input",()=>change(control.valueAsNumber));
    return field(label,control);
  };
  const choices = (label, value, entries, change) => {
    const control=select(value,entries);
    control.addEventListener("change",()=>change(control.value));
    return field(label,control);
  };
  if (state.libraryOpen && !suppressLibrary) {
    const draft = state.operation ??= structuredClone(system.operations[0] ?? emptyOperation());
    const selector = element("div", "", "operation-list");
    const filter = input(state.operationFilter ?? "", "search");
    function listOperations() {
      const query = filter.value.trim().toLocaleLowerCase();
      state.operationFilter = filter.value;
      selector.replaceChildren();
      for (const op of system.operations.filter(op => op.name.toLocaleLowerCase().includes(query))) {
        const item = button(op.name, () => openOperation(op));
        item.setAttribute("aria-pressed", String(draft.id === op.id));
        selector.append(item);
      }
      if (!selector.childElementCount && query) selector.append(element("small", "Совпадений нет"));
    }
    filter.addEventListener("input", listOperations);
    listOperations();
    const save = button("Создать операцию", () => {
      const op = {...draft, id:draft.id || nextId("operation",system.operations)};
      if (commit({kind:"save_operation",operation:op})) state.operation = op;
    }, Boolean(draft.name.trim()));
    const name = text("Название операции",draft.name,value => {
      draft.name = value;
      save.disabled = !value.trim();
    });
    if (state.revealOperation) requestAnimationFrame(() => {
      if (!name.isConnected) return;
      state.revealOperation = false;
      name.querySelector("input").focus();
    });
    const mode=choices("Модель брака",draft.scrap_mode,[["per_item","По отдельным изделиям"],["per_cycle","По всему раскрою"]],value=>{draft.scrap_mode=value;});
    mode.title=scrapGuidance;
    mode.querySelector("select").title=scrapGuidance;
    const type = choices("Тип",draft.assembly?"assembly":"cut",[["cut","Раскрой и обработка"],["assembly","Сборка"]],kind=>{draft.assembly=kind==="assembly";});
    type.querySelector("select").disabled = Boolean(draft.id);
    const stat=(el,field)=>draft.id ? statistic(el,{field,node:"",operation:draft.id},graph.random_inputs?.some(r=>!r.target.node && r.target.operation===draft.id && r.target.field===field)):el;
    const editor = form(element("strong","Библиотека операций"), field("Поиск операции",filter),
      button("Новая операция", () => openOperation(emptyOperation())), selector,
      element("strong","Общая операция"), element("small","Значения по умолчанию для всех назначенных станков."),
      row(name,type),
      row(stat(durationField("Длительность",graph.workplace?.clock,draft.duration_ms,value=>{draft.duration_ms=value;},1,1,undefined,
            {key:draft.duration_unit,onUnit:key=>{draft.duration_unit=key;}}),"duration"),
        stat(number("Вероятность брака, %",draft.scrap/100,value=>{draft.scrap=Math.round(value*100);},0,100,.01),"scrap"),mode,...(draft.id?[]:[save])));
    if(draft.id){
      editor.addEventListener("change",event=>{
        if(event.target===filter || !event.target.matches("input,select"))return;
        if([...editor.querySelectorAll("input")].every(i=>i.reportValidity())) save.click();
      });
      const used = system.routes.filter(map => map.steps.some(step => step.target.kind === "operation" && step.target.id === draft.id));
      editor.append(element("small", "Используется в картах · " + (used.map(map => map.name).join(", ") || "ни одной")));
      if (!renderRoutes && state.networkPage === "maps" && system.routes.some(map => map.id === state.route)) {
        editor.append(button("Добавить шаг операции", () => addStep("operation", draft.id)));
      }
      const nodes=graph.nodes.filter(node=>node.kind===(draft.assembly?"assembly":"machine"));
      editor.append(element("strong","Назначения на оборудование"));
      if (!nodes.length) editor.append(element("small","Нет совместимого оборудования"));
      for(const node of nodes){
        const enabled=system.assignments.some(item=>item.operation===draft.id&&item.equipment===node.id);
        editor.append(row(element("span",node.name),button(enabled?"Снять назначение":"Назначить на оборудование",()=>
          commit({kind:"assign",assignment:{equipment:node.id,operation:draft.id},enabled:!enabled}))));
      }
    }
    editor.classList.add("operation-library");
    block.parentElement.prepend(editor);
  }

  const active=system.routes.find(route=>route.id===state.route) ?? (renderRoutes && system.routes.length === 1 ? system.routes[0] : undefined);
  const inspector = block.parentElement.querySelector(".graph-inspector");
  const showMap = () => { state.networkPage = "maps"; refresh(); };
  function pathControls(container, link) {
    const options = passages.filter(path => path.route === active.id && path.link === link.id);
    container.append(element("strong", active.name + " · " + link.product + " ×" + link.quantity),
      element("small", "Доступно путей: " + options.filter(path => !path.excluded).length + " из " + options.length));
    for (const {excluded, ...path} of options) {
      const names = path.equipment.map(id => {
        const node = graph.nodes.find(node => node.id === id);
        return node ? node.name + " (" + id + ")" : id;
      });
      container.append(row(element("span", names.join(" → ")), button(excluded ? "Восстановить путь" : "Исключить путь",
        () => commit({kind:"exclude", path, excluded:!excluded}))));
    }
  }
  if (state.networkPage !== "maps") {
    const focused = active?.links.find(link => link.id === state.link);
    if (focused) {
      pathControls(inspector, focused);
      inspector.append(button("Вернуться к передаче", showMap),
        button("Снять выделение передачи", () => {state.link = undefined; refresh();}));
    }
    return false;
  }
  if (renderRoutes) {
    renderRoutes({inspector, commit, text, number, choices, pathControls});
    return true;
  }
  function addStep(kind,id) {
    const step = newStep(kind,id,active.steps,geometry);
    if (commit({kind:"save_route",route:{...active,steps:[...active.steps,step]}})) {state.step=step.id;state.link=undefined;}
  }
  const title=input();
  block.append(row(choices("Технологическая карта",active?.id ?? "",[["","Выберите карту"],...system.routes.map(route=>[route.id,route.name])],value=>{
    state.route=value;state.link=state.step=undefined;state.logicalOutput=undefined;state.capacityAfter=undefined;refresh();
  }),field("Название новой карты",title),button("Создать карту",()=>{
    const id=nextId("map",system.routes);
    const route={id,name:title.value.trim(),releases:1,interval_ms:0,steps:[],links:[]};
    if (commit({kind:"save_route",route})) {state.route=id;state.link=state.step=state.logicalOutput=state.capacityAfter=undefined;}
  })));
  if (!active) return true;
  const save=route=>commit({kind:"save_route",route});
  function removeLink(link) {
    if (save({...active, links:active.links.filter(item=>item.id!==link.id)})) state.link=undefined;
  }
  const schedule=structuredClone(active);
  const settings=element("details");
  settings.append(element("summary","Параметры карты"));
  inspector.append(settings);
  const routeName=text("Название карты",schedule.name,value=>{schedule.name=value;});
  routeName.onchange=()=>{if(schedule.name.trim())save(schedule);};
  settings.append(form(row(routeName)));
  const importTargets=[
    ...graph.nodes.filter(node=>node.kind==="source"||node.kind==="sink").map(node=>({kind:node.kind,id:node.id})),
    ...system.operations.map(op=>({kind:"operation",id:op.id}))
  ];
  function importAll() {
    const steps=importSteps(active.steps,importTargets,geometry);
    if(steps.length===active.steps.length)return;
    if(commit({kind:"save_route",route:{...active,steps}}))state.link=undefined;
  }
  block.append(row(button("Импортировать всё",importAll)));
  inspector.append(row(text("Изделие на новой стрелке",state.material ?? "part",value=>{state.material=value;}),
    number("Количество на стрелке",state.amount ?? 1,value=>{state.amount=value;},1,100000)));
  const label=step=>step.target.kind==="operation"?
    system.operations.find(op=>op.id===step.target.id)?.name ?? step.target.id:
    graph.nodes.find(node=>node.id===step.target.id)?.name ?? step.target.id;
  const board=element("div","","technology-canvas");
  const space=element("div","","technology-diagram");
  space.style.width=Math.max(660,...active.steps.map(step=>step.position[0]+225))+"px";
  const cards = new Map();
  // The map paints cards through this factory, and placement measures a card by
  // painting the very same element in a hidden probe inside the map, so wrapped
  // titles and port rows give the real height before a position is chosen.
  function cardElement(step, select, wire) {
    const card=element("div","","technology-node");
    card.dataset.step=step.id;
    card.style.width=cardWidth+"px";
    const header=button(label(step),select);
    header.className="technology-node-title";
    header.setAttribute("aria-pressed",String(state.step===step.id && !state.link));
    card.append(header);
    for(let pair=0;pair<step.pairs;pair++){
      const ports=element("div","","technology-ports");
      const end={step:step.id,pair};
      const incoming=active.links.filter(link=>link.to.step===step.id&&link.to.pair===pair);
      const outgoing=active.links.filter(link=>link.from.step===step.id&&link.from.pair===pair);
      const inputPort=step.target.kind==="source"?element("span"):button("",()=>{
        if(!state.logicalOutput)return;
        wire(state.logicalOutput,end);
      });
      const outputPort=step.target.kind==="sink"?element("span"):button("",()=>{
        if(state.logicalOutput?.step===step.id&&state.logicalOutput?.pair===pair)state.logicalOutput=undefined;
        else state.logicalOutput=end;
        refresh();
      });
      if(inputPort.tagName==="BUTTON") socket(inputPort,"input",13+26*pair,
        label(step)+" · Вход "+(pair+1)+" · передач: "+incoming.length,end);
      if(outputPort.tagName==="BUTTON") socket(outputPort,"output",13+26*pair,
        label(step)+" · Выход "+(pair+1)+" · передач: "+outgoing.length,end);
      if(step.pairs>1) ports.append(element("small","Пара "+(pair+1),"pair-caption"));
      if(outputPort.tagName==="BUTTON")outputPort.setAttribute("aria-pressed",String(state.logicalOutput?.step===step.id&&state.logicalOutput?.pair===pair));
      ports.append(inputPort,outputPort);
      card.append(ports);
    }
    return card;
  }
  // The probe is hidden but keeps layout, so getBoundingClientRect reports the
  // height the map will paint. It is removed before the model is touched.
  function measureCard(step) {
    const host=element("div","","technology-measure");
    host.style.cssText="position:absolute;left:0;top:0;width:"+cardWidth+"px;"
      +"visibility:hidden;pointer-events:none;";
    host.append(cardElement(step,()=>{},()=>{}));
    space.append(host);
    try {
      return host.firstElementChild.getBoundingClientRect().height;
    } finally {
      host.remove();
    }
  }
  // A card is measured once per map rendering: importing several targets, or
  // importing twice, reuses the height already read for that card.
  const heights = new Map();
  const geometry = {height: step => {
    let height=heights.get(step.id);
    if (height === undefined) {
      height = cards.has(step.id)
        ? cards.get(step.id).getBoundingClientRect().height
        : measureCard(step);
      heights.set(step.id,height);
    }
    return height;
  }};
  function connect(from,to) {
    const link={id:nextId("flow",active.links),from,to,product:state.material ?? "part",quantity:state.amount ?? 1};
    if(save({...active,links:[...active.links,link]}))state.logicalOutput=undefined;
  }
  space.addEventListener("click",event=>{
    if (event.target===space && state.link) { state.link=undefined; refresh(); }
  });
  wireDrag(space,connect);
  const wires=document.createElementNS(svgNS,"svg");
  space.append(wires);
  board.append(space);
  block.append(board);
  const scroll = state.mapScroll?.get(active.id) ?? [0,0];
  requestAnimationFrame(() => {if (board.isConnected) board.scrollTo(...scroll);});
  board.addEventListener("scroll", () => {
    state.mapScroll ??= new Map();
    state.mapScroll.set(active.id,[board.scrollLeft,board.scrollTop]);
  });
  const draw=()=>{
    wires.replaceChildren();
    for(const link of active.links){
      const parallel=active.links.filter(item=>item.from.step===link.from.step&&item.to.step===link.to.step&&item.from.pair===link.from.pair&&item.to.pair===link.to.pair);
      const bend=(parallel.indexOf(link)-(parallel.length-1)/2)*26;
      const from=active.steps.find(step=>step.id===link.from.step),to=active.steps.find(step=>step.id===link.to.step);
      if(!from||!to)continue;
      const [ax,ay]=[from.position[0]+cardWidth,from.position[1]+titleHeight(cards.get(from.id))+13+26*link.from.pair];
      const [bx,by]=[to.position[0],to.position[1]+titleHeight(cards.get(to.id))+13+26*link.to.pair];
      const path=document.createElementNS(svgNS,"path");
      path.setAttribute("d",`M ${ax} ${ay} C ${ax+30} ${ay+bend}, ${bx-30} ${by+bend}, ${bx} ${by}`);
      const arrow=document.createElementNS(svgNS,"path");
      arrow.setAttribute("d",`M ${bx-9} ${by-4} L ${bx} ${by} ${bx-9} ${by+4}`);
      const label=document.createElementNS(svgNS,"text");
      label.setAttribute("x",(ax+bx)/2);
      const cramped = bx >= ax && bx-ax < (link.product.length + 5)*7;
      const below = Math.max(from.position[1]+cards.get(from.id).offsetHeight,to.position[1]+cards.get(to.id).offsetHeight)+20;
      label.setAttribute("y",cramped ? below+16*parallel.indexOf(link) : (ay+by)/2+bend*.75-4);
      label.setAttribute("text-anchor","middle");
      label.textContent=link.product+" ×"+link.quantity;
      drawSelectableWire(wires,path,arrow,label,label.textContent,state.link===link.id,()=>{
        state.link=link.id;
        state.step=state.logicalOutput=undefined;
        refresh();
      },()=>removeLink(link));
    }
  };
  for(const step of active.steps){
    const selectStep = event => {
      const hadLink = Boolean(state.link);
      state.step = step.id;
      state.link = undefined;
      if (event.detail === 2 && step.target.kind === "operation") {
        const operation = system.operations.find(op=>op.id===step.target.id);
        if (operation) { openOperation(operation); return; }
      }
      // Keep the card mounted between clicks so the browser recognizes a double-click.
      for (const [id, node] of cards) {
        node.firstElementChild.setAttribute("aria-pressed", String(id===state.step));
      }
      if (hadLink) draw();
      renderSelection();
    };
    const card=cardElement(step,selectStep,connect);
    card.style.left=step.position[0]+"px";card.style.top=step.position[1]+"px";
    cards.set(step.id,card);
    dragCard(card, step.position, pos=>{
      step.position=pos;
      [card.style.left,card.style.top]=pos.map(n=>n+"px");
      draw();
    }, ()=>save(active), selectStep);
    space.append(card);
  }
  fitGraphCards(space,cards,240,draw);
  const selection = element("div");
  inspector.prepend(selection);
  function renderSelection() {
    selection.replaceChildren();
    const focused = active.links.find(link=>link.id===state.link);
    const selected=active.steps.find(step=>step.id===state.step);
    if(selected && !focused){
      const op=selected.target.kind==="operation" && system.operations.find(op=>op.id===selected.target.id);
      const actions=row(element("strong",label(selected)));
      if(op) {
        actions.append(element("span",formatDuration(op.duration_ms,op.duration_unit,graph.workplace?.clock)+" · брак "+op.scrap/100+"%"));
        const machines=system.assignments.filter(a=>a.operation===op.id).map(a=>graph.nodes.find(n=>n.id===a.equipment)?.name);
        actions.append(element("small","Исполнители · "+(machines.join(", ") || "не назначены")));
      }
      if(selected.target.kind==="source"||op&&!op.assembly){
        actions.append(button(selected.target.kind==="source"?"Добавить выход источника":"Добавить пару портов",()=>
          save({...active,steps:active.steps.map(step=>step!==selected?step:{...selected,pairs:selected.pairs+1})})));
      }
      actions.append(button("Удалить узел карты",()=>save({...active,
        steps:active.steps.filter(step=>step!==selected),
        links:active.links.filter(link=>link.from.step!==selected.id&&link.to.step!==selected.id)})));
      selection.prepend(actions);
    }
    const linkLabel = link => {
      const source = active.steps.find(step=>step.id===link.from.step);
      const target = active.steps.find(step=>step.id===link.to.step);
      return label(source)+" → "+label(target)+" · "+link.product+" ×"+link.quantity;
    };
    if (active.links.length) selection.prepend(choices("Передача", focused?.id ?? "",
      [["","Выберите передачу"],...active.links.map(link=>[link.id,linkLabel(link)])],
      id=>{state.link=id;state.step=undefined;refresh();}));
    if (focused) {
      const link = focused;
      const group=form();
      const draft=structuredClone(link);
      group.append(row(text("Изделие",draft.product,value=>{draft.product=value;}),
        number("Количество",draft.quantity,value=>{draft.quantity=value;},1,100000),
        button("Удалить стрелку",()=>removeLink(link))));
      group.onchange=e=>{if(e.target.matches("input") && e.target.reportValidity())save({...active,links:active.links.map(item=>item===link?draft:item)});};
      pathControls(group,link);
      group.append(button("Показать на оборудовании",()=>{state.networkPage="equipment";refresh();}));
      selection.prepend(group);
    }
  }
  renderSelection();
  const after=state.capacityAfter || null;
  const limit=system.capacities.find(norm=>norm.route===active.id&&norm.after===after);
  settings.addEventListener("change",e=>{if(e.target.type==="number" && e.target.reportValidity())commit({kind:"capacity",capacity});});
  const capacity={route:active.id,after,slots:limit?.slots??null,share:limit?.share??null};
  settings.append(form(element("strong","Нормы накопления для карты"),row(
    choices("Последняя операция",after??"",[["","После источника"],...system.operations.filter(op=>active.steps.some(step=>step.target.kind==="operation"&&step.target.id===op.id)).map(op=>[op.id,op.name])],value=>{state.capacityAfter=value;refresh();}),
    number("Число мест (пусто — без лимита)",capacity.slots,value=>{capacity.slots=Number.isFinite(value)?value:null;}),
    number("Доля на деталь, % (пусто — 0)",capacity.share==null?"":capacity.share/100,value=>{capacity.share=Number.isFinite(value)?Math.round(value*100):null;},0,100,.01)),
    element("small","Если доля неизвестна, поток занимает 0%. Для таких потоков удобнее режим в штуках.")));
  return true;
}
