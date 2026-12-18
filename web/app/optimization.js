const { dateOffset,resolveWork } = await import("./planning-inputs.js" + new URL(import.meta.url).search);
const {dateValue,stamp}=await import("./planning-calendar.js"+new URL(import.meta.url).search);
const rules = {queue:"По длине очереди",finish:"По времени завершения",yield:"По времени на годное изделие",quality:"По наименьшей вероятности брака"};
export const dispatchLabel = rule => rules[rule];
const modeLabel = mode => mode === "fixed" ? "Партия с резервом" : "Восполнение потерь";
const fmt = n => n.toLocaleString("ru",{maximumFractionDigits:2});
const text = (tag,value) => {
  const el = document.createElement(tag);
  el.textContent = value;
  return el;
};

export function mountOptimizer({byId,scenario,spawnWorker,setScenario,download}) {
  let worker, snapshot, submitted, result, routeList = [], orders = [], currentModel;
  const form = byId("optimization-form");
  const val = id => byId("opt-"+id).value;
  const config = () => ({
    orders: val("objective")==="portfolio" ? (orders.length ? orders : draftOrder() ? [draftOrder()] : []) : [], search_budget:+val("budget-count"),
    horizon_work:closeOffset.work(), route:val("route"), target:+val("target"), horizon_ms:+val("horizon"), max_cycles:+val("limit"),
    objective:val("objective"), reliability_pct:+val("threshold"), exhaustive:val("search")==="full",
    training:+val("training"), validation:+val("validation")
  });
  const epoch=()=>Date.parse((currentModel?.planning_origin??currentModel?.technology?.workplace?.clock?.start??"2026-01-05T08:00:00")+"Z");
  const closeOffset=dateOffset(byId("opt-due"),()=>currentModel,epoch,1,()=>{
    const route=val("route");
    if (val("objective")!=="portfolio" || !val("output")) return {kind:"route",route};
    const [sink,product]=JSON.parse(val("output"));
    return {kind:"output",route,sink,product};
  });
  const dateField=()=>{byId("opt-due").value=dateValue(epoch(),+val("horizon"));byId("opt-due").min=dateValue(epoch(),1);};
  byId("opt-due").oninput=()=>{byId("opt-horizon").value=byId("opt-due").valueAsNumber-epoch();};
  function draftOrder() {
    if(!val("output")) return null;
    const [sink,product]=JSON.parse(val("output"));
    return {route:val("route"),sink,product,quantity:+val("target"),deadline_work:closeOffset.work(),deadline_ms:+val("horizon")};
  }
  function refreshOutputs() {
    const route=routeList.find(r=>r.id===val("route")), previous=val("output");
    const outputs=new Map();
    for(const link of route?.links??[]) {
      const target=route.steps.find(s=>s.id===link.to.step)?.target;
      if(target?.kind!=="sink") continue;
      const name=currentModel?.technology?.nodes.find(n=>n.id===target.id)?.name??target.id;
      outputs.set(JSON.stringify([target.id,link.product]),name+" · "+(currentModel?.material_types?.[link.product]??link.product));
    }
    byId("opt-output").replaceChildren(...[...outputs].map(([id,name])=>new Option(name,id)));
    if(outputs.has(previous)) byId("opt-output").value=previous;
  }
  function drawOrders() {
    byId("opt-orders").replaceChildren(...orders.map((o,i)=>{
      const row=text("p",""), remove=text("button","×");
      remove.type="button";remove.setAttribute("aria-label","Удалить заказ");remove.onclick=()=>{orders.splice(i,1);drawOrders();canApply();};
      const route=routeList.find(r=>r.id===o.route)?.name??o.route;
      const sink=currentModel?.technology?.nodes.find(n=>n.id===o.sink)?.name??o.sink;
      row.append(remove,document.createTextNode(" "+route+" · "+sink+" · "+o.product+" · "+fmt(o.quantity)+" шт. · "+stamp(epoch(),o.deadline_ms)));
      return row;
    }));
  }
  byId("opt-route").addEventListener("change",refreshOutputs);
  for (const id of ["opt-route","opt-output","opt-objective"])
    byId(id).addEventListener("change",()=>closeOffset.refresh());
  byId("opt-add-order").onclick=()=>{const o=draftOrder();if(o && form.reportValidity()){orders.push(o);drawOrders();canApply();}};
  function budget() {
    const cfg = config(), route = routeList.find(r=>r.id === cfg.route);
    const joint=cfg.objective==="portfolio";
    const sinks = new Set(route?.steps.filter(s=>s.target.kind==="sink").map(s=>s.id));
    const units = route?.links.reduce((n,l)=>n+(sinks.has(l.to.step) ? l.quantity : 0),0) ?? 0;
    byId("opt-run").disabled = byId("optimization-inputs").disabled || !units;
    byId("opt-portfolio").hidden=!joint;
    byId("opt-budget-count").disabled=!joint;
    const automatic = joint || cfg.objective === "minimum_reserve";
    byId("opt-limit-field").hidden = byId("opt-limit").disabled = automatic;
    byId("opt-search-field").hidden = byId("opt-search").disabled = automatic;
    byId("opt-run").textContent = automatic ? "Подобрать резерв" : "Сравнить варианты";
    if(joint){byId("opt-run").textContent="Подобрать расписание";byId("opt-budget").textContent="Для одного заказа достаточно выбрать выход, количество и срок. Для портфеля добавьте строки заказов.";return;}
    if (automatic) {
      byId("opt-budget").textContent = "Размер партии увеличивается по одному циклу до независимого подтверждения надёжности.";
      return;
    }
    if (!route) return;
    if (!units) { byId("opt-budget").textContent = "Подключите изделие к маршруту."; return; }
    const span = cfg.max_cycles-Math.ceil(cfg.target/units)+1;
    byId("opt-budget").textContent = span>0
      ? "До "+fmt(3*(1+(cfg.exhaustive ? span : Math.min(22,span)))*cfg.training+cfg.validation)+" прогонов."
      : "Проверьте выход техкарты и лимит циклов.";
  }
  function busy(value) {
    byId("optimization-inputs").disabled = value;
    budget();
    byId("opt-cancel").hidden = !value;
  }
  function finish() {
    worker?.terminate();
    worker = undefined;
    busy(false);
  }
  function canApply() {
    byId("opt-apply").disabled = !result || snapshot !== scenario.value || submitted !== JSON.stringify(config());
    byId("opt-apply").title = byId("opt-apply").disabled && result ? "Изменились условия. Пересчитайте варианты." : "";
  }
  function showPortfolio(r){
    const a=r.portfolio, plan=r.replay.portfolio, s=r.validation;
    const system=r.replay.technology.system, name=id=>r.replay.technology.nodes.find(n=>n.id===id)?.name??id;
    const route=id=>system.routes.find(x=>x.id===id)?.name??id;
    const summary=byId("opt-summary"), resources=byId("opt-resources");
    summary.replaceChildren(text("h3","Резерв +"+a.upper_kits+" компл."),
      text("p",a.exact_pct!=null ? "Доказанный минимум · Точная вероятность "+fmt(a.exact_pct)+"%" : "Подтверждённый план · Нижняя граница резерва "+a.lower_kits+" · Разрыв "+(a.upper_kits-a.lower_kits)),
      text("p",(a.exact_pct!=null?"Контрольная серия DES":"Весь портфель в срок")+" · "+s.hits+"/"+s.trials+" ("+fmt(100*s.hits/s.trials)+"%) · Нижняя 95%-я граница "+fmt(s.lower_pct)+"% · Порог "+fmt(r.config.reliability_pct)+"%"),
      text("p",a.exact_pct!=null ? "Распределение по станкам рассчитано точно." : dispatchLabel(plan.policy.dispatch)+" · Проверено вариантов "+a.candidates));
    if(a.exact_pct!=null) {
      for(const [id,n] of Object.entries(plan.policy.quotas)) summary.append(text("p",name(id)+" · "+fmt(n)+" заготовок"));
    } else {
      summary.append(text("p",plan.policy.urgency?"Приоритет по срокам":"В порядке выпуска"));
      for(const [op,weights] of Object.entries(plan.policy.shares??{})) {
        const total=Object.values(weights).reduce((sum,n)=>sum+n,0);
        for(const [id,n] of Object.entries(weights)) summary.append(text("p",(system.operations.find(o=>o.id===op)?.name??op)+" · "+name(id)+" · Целевая доля назначений "+fmt(100*n/total)+"%"));
      }
    }
    for(const [id,k] of Object.entries(plan.kits)) summary.append(text("p",route(id)+" · "+k+" компл. · Резерв +"+(k-a.nominal[id])));
    plan.orders.forEach((o,i)=>summary.append(text("p",route(o.route)+" · "+name(o.sink)+" · "+o.product+" · "+o.quantity+" шт. к "+stamp(epoch(),o.deadline_ms)+" · Принято в срок в среднем "+fmt(a.orders[i].mean)+" ("+a.orders[i].min+"–"+a.orders[i].max+")")));
    resources.replaceChildren();
    for(const [p,[total,extra]] of Object.entries(a.materials)) resources.append(text("p",(r.replay.material_types?.[p]??p)+" · Подготовить "+total+" · Резерв +"+extra));
    for(const [m,load] of Object.entries(a.machines)) resources.append(text("p",name(m)+" · Запусков в среднем "+fmt(load.mean)+" ("+load.min+"–"+load.max+")"));
    byId("opt-results").hidden=false;canApply();
  }
  function show(report) {
    const cfg=report.config, s=report.validation, w=report.winner;
    byId("opt-candidates").parentElement.hidden=Boolean(report.portfolio);
    if(report.portfolio){showPortfolio(report);return;}
    const name=report.replay.technology.system.routes.find(r=>r.id===cfg.route).name;
    const summary=byId("opt-summary");
    summary.replaceChildren(text("h3",name+" · "+modeLabel(w.mode)),text("p",dispatchLabel(w.dispatch)+" · Лимит циклов "+w.cycles),
      text("p","Независимая проверка · "+s.hits+"/"+s.trials+" ("+fmt(100*s.hits/s.trials)+"%) · Нижняя 95%-я граница "+fmt(s.lower_pct)+"% · Порог "+fmt(cfg.reliability_pct)+"%"),
      text("strong",report.confirmed ? "Требуемая надёжность подтверждена" : "Требуемая надёжность не подтверждена"),
      text("p","В среднем по техкарте · Заготовок "+fmt(s.mean_blanks)+" · Годных "+fmt(s.mean_good)+" · Брак "+fmt(s.mean_scrap)+" · Циклов "+fmt(s.mean_cycles)));
    summary.prepend(text("p","План годных изделий "+cfg.target+" · Срок "+stamp(epoch(),cfg.horizon_ms)));
    if(report.reserve_plan) {
      const plan=report.reserve_plan;
      summary.prepend(text("h3","Заготовок для партии "+fmt(plan.required_blanks)+" · Резерв +"+fmt(plan.reserve_blanks)));
      summary.append(text("p","Это наименьшая партия, подтвердившая порог среди проверенных вариантов. Нижняя граница учитывает повторные проверки."));
    }
    if(cfg.objective==="material" && report.tested[0].stats.lower_pct < cfg.reliability_pct)
      summary.append(text("p","При подборе ни один вариант не достиг требуемой нижней границы. Проверен вариант с наибольшей вероятностью."));
    if(s.p90_target_ms!=null) summary.append(text("p","P90 времени достижения плана в успешных испытаниях · "+fmt(s.p90_target_ms)+" мс"));
    const resources=byId("opt-resources");
    resources.replaceChildren();
    for (const [id,m] of Object.entries(report.reserve_plan?.by_product ?? {})) {
      const product=report.replay.material_types?.[id] ?? id;
      resources.append(text("p",product+" · Подготовить "+fmt(m.required)+" · Резерв +"+fmt(m.reserve)));
    }
    for(const [p,n] of Object.entries(s.blanks_by_product)) resources.append(text("p",p+" · Заготовок в среднем "+fmt(n/s.trials)));
    for(const [id,stock] of Object.entries(s.final_stock_by_source)) {
      const node=report.replay.technology.nodes.find(n=>n.id===id);
      resources.append(text("p",(node?.name??id)+" · Остаток у источника в среднем "+fmt(stock/s.trials)));
    }
    resources.append(text("small","Загрузка учитывает все техкарты за весь заданный срок."));
    for(const node of report.replay.technology.nodes) {
      const m=s.machines[node.id];
      if(!m) continue;
      resources.append(text("p",node.name+" · Загрузка "+fmt(100*m.processing_ms/s.trials/cfg.horizon_ms)+"% · Завершено операций "+fmt(m.completions/s.trials)+" · Брак "+fmt(m.scrap/s.trials)+" · Отказы "+fmt(m.failures/s.trials)));
      resources.append(text("p","Без обработки "+fmt(100-100*m.processing_ms/s.trials/cfg.horizon_ms)+"% · Ремонт "+fmt(m.repair_ms/s.trials)+" мс · ТО "+fmt(m.maintenance_ms/s.trials)+" мс"));
      for(const [id,n] of Object.entries(m.operations)) {
        const op=report.replay.technology.system.operations.find(o=>o.id===id);
        resources.append(text("small",(op?.name??id)+" · Запусков в среднем "+fmt(n/s.trials)+" "));
      }
    }
    const table=document.createElement("table");
    const header=table.createTHead().insertRow();
    for(const col of ["Стратегия","Диспетчеризация","Лимит циклов","План выполнен","Нижняя граница","Заготовок в среднем"]) header.append(text("th",col));
    const body=table.createTBody();
    const candidates=byId("opt-candidates");
    candidates.replaceChildren(table);
    let shown=0;
    function nextPage() {
      const end=Math.min(shown+100,report.tested.length);
      while(shown<end) {
        const {candidate:c,stats:t}=report.tested[shown++];
        const row=body.insertRow();
        for(const value of [modeLabel(c.mode),dispatchLabel(c.dispatch),c.cycles,t.hits+"/"+t.trials,fmt(t.lower_pct)+"%",fmt(t.mean_blanks)]) row.append(text("td",value));
      }
      more.hidden=shown===report.tested.length;
    }
    const more=text("button","Ещё варианты");
    more.type="button"; more.onclick=nextPage; candidates.append(more); nextPage();
    byId("opt-results").hidden=false;
    canApply();
  }
  form.addEventListener("input",()=>{budget();canApply();});
  byId("opt-objective").addEventListener("change",budget);
  form.onsubmit=event=>{
    event.preventDefault();
    if(worker || byId("opt-run").disabled || !form.reportValidity()) return;
    snapshot=scenario.value; submitted=JSON.stringify(config()); result=undefined;
    byId("opt-results").hidden=true;
    byId("opt-status").textContent="Подготовка вариантов…";
    busy(true);
    const error=message=>{finish(); byId("opt-status").textContent=message;};
    try {
      worker=spawnWorker({kind:"optimize",scenario:snapshot,config:config()},{
        progress:(n,t)=>byId("opt-status").textContent="Выполнено прогонов "+fmt(n)+(t ? " из максимум "+fmt(t) : ""),
        error, result:data=>{
          finish(); result=data;
          const report=JSON.parse(data.report);
          byId("opt-status").textContent="Сравнение завершено · Вариантов "+(report.portfolio?.candidates??report.tested.length);
          show(report);
        }
      });
    } catch(e) { error(e.message); }
  };
  byId("opt-cancel").onclick=()=>{finish(); byId("opt-status").textContent="Расчёт отменён";};
  byId("opt-apply").onclick=()=>{if(result && snapshot===scenario.value && submitted===JSON.stringify(config())) {setScenario(result.replay); byId("opt-status").textContent="Параметры проверочной серии перенесены в обычный расчёт";}};
  byId("opt-save").onclick=()=>{if(result) download(result.report,"optimization.json");};
  return {
    running: () => Boolean(worker),
    capture: () => ({savedOrders:orders.map(o=>({...o})),output:val("output"),config:config(), snapshot, submitted, result,
      status:byId("opt-status").textContent}),
    restore(state) {
      form.reset();
      orders=(state?.savedOrders??state?.config?.orders??[]).map(o=>({...o}));drawOrders();
      if (state?.config) {
        const cfg = state.config;
        byId("opt-budget-count").value=cfg.search_budget??128;
        const fields = {route:cfg.route, target:cfg.target, horizon:cfg.horizon_ms, limit:cfg.max_cycles,
          objective:cfg.objective, threshold:cfg.reliability_pct, training:cfg.training,
          validation:cfg.validation, search:cfg.exhaustive ? "full" : "quick"};
        for (const [key,value] of Object.entries(fields)) byId("opt-"+key).value=value;
      }
      refreshOutputs();if(state?.output && [...byId("opt-output").options].some(o=>o.value===state.output))byId("opt-output").value=state.output;
      closeOffset(state?.config?.horizon_work);dateField();if(currentModel)closeOffset.refresh();
      snapshot=state?.snapshot; submitted=state?.submitted;
      result=state?.result;
      byId("opt-results").hidden=!result;
      if (result) show(JSON.parse(result.report));
      byId("opt-status").textContent=state?.status ?? "";
      budget();
      canApply();
    },
    refresh(model) {
    currentModel=model; dateField();
    for (const order of orders) if(order.deadline_work) {
      try {order.deadline_ms=resolveWork(model,order.deadline_work,{kind:"output",route:order.route,sink:order.sink,product:order.product});}
      catch(e){order.deadline_ms=0;byId("opt-status").textContent=String(e);}
    }
    routeList=model.technology?.system?.routes??[];
    const previous=val("route");
    byId("opt-route").replaceChildren(...routeList.map(r=>new Option(r.name,r.id)));
    if(routeList.some(r=>r.id===previous)) byId("opt-route").value=previous;
    refreshOutputs();closeOffset.refresh();drawOrders();
    budget(); canApply();
  }};
}
