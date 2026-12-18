// The wire format stays in ms. Changing the display unit never writes a rounded
// number back into a draft. Only an explicit edit changes the canonical value.
const civil = [
  ["мс", 1],
  ["с", 1000],
  ["мин", 60000],
  ["ч", 3600000],
  ["сут", 86400000],
  ["нед", 604800000]
];
function shiftMinutes(s) {
  const a=s.start_minute,b=s.end_minute;
  if(!(a>=0 && a<1440 && b>=0 && b<=1440 && a!==b))return [];
  return Array.from({length:b>a?b-a:1440-a+b},(_,i)=>a+i).filter(minute=>{
    const m=minute%1440;
    return !(s.breaks??[]).some(([start,end])=>start<end ? m>=start && m<end : m>=start || m<end);
  });
}
export function weeklyMinutes(cal) {
  const week=new Uint8Array(10080);
  for (const s of cal.weekly) {
    const work=shiftMinutes(s);
    for(let day=1;day<=7;++day) {
      if(s.days?.length && !s.days.includes(day))continue;
      for(const m of work)week[((day-1)*1440+m)%10080]=1;
    }
  }
  return week;
}
export function durationUnits(clock) {
  const units = civil.map(([label, ms], i) => ({ label, ms, key:["ms","s","min","h","d","wk"][i] }));
  const hours = (n) => Math.floor(n / 60) + ":" + String(n % 60).padStart(2, "0");
  for (const [name, cal] of Object.entries(clock?.calendars ?? {})) {
    const week=weeklyMinutes(cal);
    for (const [i,s] of cal.weekly.entries()) {
      const length=shiftMinutes(s).length;
      if (!length) continue;
      units.push({
        key: "shift:"+i+":"+name,
        label: "Смена " + (i + 1) + " · " + name + " (" + hours(length) + ")",
        ms: length * 60000
      });
    }
    const minutes = week.reduce((x, y) => x + y, 0);
    if (minutes)
      units.push({ key:"week:"+name, label: "Раб. нед. · " + name + " (" + hours(minutes) + ")", ms: minutes * 60000 });
  }
  return units;
}
function element(tag, text) {
  const e = document.createElement(tag);
  if (text != null) e.textContent = text;
  return e;
}
function choices(select, units, index) {
  select.replaceChildren(...units.map((u, i) => new Option(u.label, i)));
  select.selectedIndex = index;
  if (units.length === 6) {
    const option = new Option("Сначала задайте график смен в «Заказах»");
    option.disabled = true;
    select.add(option);
  }
}
let engineForDates;
export function resolveWork(model,work,scope) {
  if (!engineForDates) throw Error("Подождите, пока загрузится расчёт календаря");
  return engineForDates.planning_deadline(JSON.stringify(model),JSON.stringify(work),JSON.stringify(scope));
}
export function formatDuration(ms,key,clock,work) {
  if(work) key = work.unit;
  const units=durationUnits(clock);
  const unit=units.find(u=>u.key===key) ?? units.slice(0,6).reverse().find(u=>u.ms<=ms) ?? units[0];
  const amount = work?.amount ?? ms / unit.ms;
  let name = unit.label;
  if (unit.key.startsWith("week:")) name = "раб. нед.";
  if (unit.key.startsWith("shift:")) {
    const form = new Intl.PluralRules("ru").select(amount);
    name = {one:"смена", few:"смены", many:"смен",other:"смены"}[form];
  }
  return amount.toLocaleString("ru-RU",{maximumSignificantDigits:7})+" "+name;
}
export function statistic(control,target,configured=false) {
  const input=control.querySelector("input") ?? control;
  const icon=element("button");
  icon.type="button";
  icon.className="statistic-button";
  icon.classList.toggle("configured",configured);
  icon.title="Параметры и распределения · Alt+R";
  icon.setAttribute("aria-label","Распределение · "+(input.getAttribute("aria-label") || control.firstChild?.textContent || target.field));
  icon.setAttribute("aria-keyshortcuts","Alt+R");
  icon.innerHTML='<svg viewBox="0 0 20 20" width="18" height="18" aria-hidden="true"><path stroke="currentColor" stroke-width="2.5" d="M3 17v-4M6.5 17V8M10 17V3M13.5 17V6M17 17v-5"/></svg>';
  const open=()=>document.dispatchEvent(new CustomEvent("planning-field",{detail:{target,unit:control.querySelector("select")?.dataset.unit}}));
  icon.onclick=open;
  const shortcut=e=>{
    if(e.altKey && !e.ctrlKey && !e.metaKey && e.code==="KeyR"){e.preventDefault();open();}
  };
  input.onkeydown=shortcut;icon.onkeydown=shortcut;
  const group=control.querySelector(".planning-duration");
  if(group) {group.append(icon);group.classList.add("with-statistic");}
  else {
    const span=element("span");span.className="statistic-number";
    input.replaceWith(span);span.append(input,icon);
  }
  return control;
}
export function bindDuration(box, select, clock, value, onInput, initial = 0, min = 1, fallback, options={}) {
  const items = durationUnits(clock);
  let ms = value, work=options.work;
  const index=items.findIndex(u=>u.key===(work?.unit ?? options.key));
  choices(select, items, index>=0?index:initial);
  function display(v) {
    ms = v;
    const unit = items[select.selectedIndex];
    select.title = unit.label;
    select.dataset.unit=unit.key;
    box.min = min / unit.ms;
    box.max = Number.MAX_SAFE_INTEGER / unit.ms;
    box.step = "any";
    box.value = ms == null ? "" : String(work?.amount ?? ms / unit.ms);
    if (fallback != null) box.placeholder = String(fallback / unit.ms);
  }
  function write(value) {
    const item=items[select.selectedIndex];
    work=options.model && value!=null && select.selectedIndex>=6 ? {unit:item.key,amount:value} : undefined;
    try {
      ms = value==null ? null : work ? resolveWork(options.model,work,options.scope?.()) : Math.round(value*item.ms);
      box.setCustomValidity("");
      onInput(ms,work);
    } catch(e) {
      box.setCustomValidity(String(e));box.reportValidity();
    }
  }
  select.onchange = (e) => {
    if (!options.onUnit && !options.model) e.stopPropagation();
    const item=items[select.selectedIndex];
    options.onUnit?.(item.key);
    if (options.model) {
      // A weekend in the elapsed deadline is not additional work.
      const old = work && select.selectedIndex >= 6 && items.find(u=>u.key===work.unit);
      const amount = old ? work.amount * old.ms : ms;
      write(amount==null ? null : amount / item.ms);
    }
    display(ms);
  };
  box.oninput = () => write(box.value === "" ? null : box.valueAsNumber);
  display(value);
  return { display, read: () => ms, work:()=>work, unit:()=>select.dataset.unit };
}
export function durationField(label, clock, value, onInput, initial = 0, min = 1, fallback, options={}) {
  const host = element("label", label),
    group = element("span"),
    box = element("input"),
    unit = element("select");
  box.type = "number";
  box.setAttribute("aria-label", label);
  box.required = fallback == null;
  unit.setAttribute("aria-label", "Единица · " + label);
  group.className = "planning-duration";
  group.append(box, unit);
  host.append(group);
  const binding = bindDuration(box, unit, clock, value, onInput, initial, min, fallback,options);
  host.setMilliseconds = binding.display;
  return host;
}
export function maintenanceLength(clock, window, start, end, epoch) {
  const length = window.end_ms - window.start_ms;
  const duration = durationField(
    "Длительность ТО",
    clock,
    window.end_ms - window.start_ms,
    (v) => {
      window.end_ms = v == null ? NaN : window.start_ms + v;
      const date = new Date(epoch + window.end_ms);
      end.value = Number.isFinite(date.valueOf()) ? date.toISOString().slice(0, -1) : "";
    },
    length >= 3600000 ? 3 : length >= 60000 ? 2 : length >= 1000 ? 1 : 0,
    1, undefined, {key:window.duration_unit, onUnit:key=>{window.duration_unit=key;}}
  );
  const refresh = () => duration.setMilliseconds(window.end_ms - window.start_ms);
  start.addEventListener("input", refresh);
  end.addEventListener("input", refresh);
  return duration;
}

const format = (number) => number.toLocaleString("ru-RU", { maximumSignificantDigits: 6 });
const labels = {
  constant: "Постоянная",
  normal: "Нормальное",
  uniform: "Равномерное",
  empirical: "Ряд данных",
  geometric: "Геометрическое"
};
function chart(host, p, scale, unit) {
  host.replaceChildren();
  const caption = element("div"),
    bars = element("div"),
    axis = element("div"),
    stats = element("div");
  caption.className = axis.className = "distribution-caption";
  bars.className = "distribution-bars";
  stats.className = "distribution-stats";
  caption.append(element("strong", "Распределение" + (unit ? " · " + unit : "")));
  if (p.approximate) caption.append(element("span", "Оценка по 4 096 выборкам"));
  if (p.law.kind === "empirical") {
    caption.append(element("span", "Строк · " + format(p.n) + "   Значений · " + p.law.points.length));
    if (p.recommended)
      caption.append(
        element(
          "span",
          "Исходных значений · " + p.distinct + "   /   рекомендовано групп · " + p.recommended
        )
      );
  }
  const max = Math.max(...p.bars);
  bars.setAttribute("role", "img");
  bars.setAttribute("aria-label", "Частоты от " + format(p.min / scale) + " до " + format(p.max / scale));
  p.bars.forEach((n, i) => {
    const bar = element("span");
    bar.style.height = (100 * n) / max + "%";
    const at = (j) => format((p.min + (j * (p.max - p.min)) / p.bars.length) / scale);
    bar.title = at(i) + " – " + at(i + 1) + " · " + format((100 * n) / p.n) + " %";
    bars.append(bar);
  });
  axis.append(element("span", format(p.min / scale)), element("span", format(p.max / scale)));
  for (const [key, name] of [
    ["mean", "Среднее"],
    ["sigma", "Отклонение σ"],
    ["p50", "Медиана"],
    ["p90", "P90"]
  ]) {
    const col = element("div");
    col.append(element("span", name), element("strong", format(p[key] / scale)));
    stats.append(col);
  }
  host.append(caption, bars, axis, stats);
}

export function mountInputs({ byId, scenario, loadEngine, setScenario, report }) {
  const dialog = byId("planning-inputs"),
    target = byId("random-target"),
    unit = byId("random-unit");
  const mode = byId("random-kind"),
    params = byId("random-params"),
    plot = byId("random-plot");
  const apply = byId("random-apply"),
    message = byId("random-error"),
    text = byId("series-data");
  const a = byId("random-a"),
    b = byId("random-b"),
    groups = byId("series-groups"),
    grouping = byId("series-grouping");
  let source, engine, catalog, item, law, kind, scale, timer, horizon;
  function error(e) {
    message.textContent = String(e);
    plot.replaceChildren();
    apply.disabled = true;
  }
  function preview() {
    clearTimeout(timer);
    const req = {};
    if (kind === "empirical") {
      if (!text.value && item.law.kind === "empirical") req.law = item.law;
      else {
        if (!text.value.trim()) return error("Вставьте столбец чисел или откройте файл.");
        if (!byId("series-column").checkValidity() || !groups.checkValidity())
          return error("Проверьте номер столбца и число групп.");
        Object.assign(req, {
          series: text.value,
          header: byId("series-header").checked,
          column: byId("series-column").valueAsNumber - 1,
          factor: scale,
          delimiter: byId("series-delimiter").value || null,
          groups: grouping.value === "exact" ? 0 : grouping.value === "custom" ? groups.valueAsNumber : null
        });
      }
    } else {
      const x = a.valueAsNumber * scale,
        y = b.valueAsNumber * scale;
      if (!Number.isFinite(x) || (!b.disabled && !Number.isFinite(y)))
        return error("Введите числовые параметры.");
      req.law = {
        kind,
        ...(kind === "normal"
          ? { mean: x, sigma: y }
          : kind === "uniform"
            ? { low: x, high: y }
            : kind === "geometric"
              ? { mean: x }
              : { value: x })
      };
    }
    try {
      const result = JSON.parse(
        engine.production_planning(source, JSON.stringify({ target: item.target, request: req }))
      );
      law = result.law;
      if (grouping.value === "auto" && result.recommended) groups.value = result.recommended;
      chart(plot, result, scale, item.unit === "мс" ? unit.selectedOptions[0].text : item.unit);
      message.textContent = "";
      apply.disabled = false;
    } catch (e) {
      error(e);
    }
  }
  function changeKind(next) {
    kind = next;
    for (const button of mode.children) button.setAttribute("aria-pressed", button.value === kind);
    const saved = item.law.kind === kind ? item.law : {};
    const v = item.value,
      d = Math.max(item.target.field === "parameter" ? 0.01 : 1, Math.abs(v) / 10);
    const low =
      item.unit === "%" || ["interval", "transfer"].includes(item.target.field)
        ? 0
        : item.unit === ""
          ? -Number.MAX_SAFE_INTEGER
          : 1;
    const high = item.unit === "%" ? 100 : item.unit === "шт." ? 100000 : Number.MAX_SAFE_INTEGER;
    params.hidden = kind === "empirical";
    byId("series-options").hidden = !params.hidden;
    byId("random-label-a").textContent =
      kind === "constant" ? "Значение" : kind === "uniform" ? "От" : "Среднее";
    byId("random-label-b").textContent = kind === "uniform" ? "До" : "Стандартное отклонение σ";
    b.parentElement.hidden = b.disabled = !["normal", "uniform"].includes(kind);
    a.value =
      (saved.mean ?? saved.low ?? saved.value ?? (kind === "uniform" ? Math.max(low, v - d) : v)) / scale;
    b.value = (saved.sigma ?? saved.high ?? (kind === "uniform" ? Math.min(high, v + d) : d)) / scale;
    byId("normal-note").hidden = kind !== "normal";
    preview();
  }
  function selectTarget(initialUnit) {
    item = catalog.inputs[target.selectedIndex];
    const idx=Math.max(0,catalog.units.findIndex(u=>u.key===(initialUnit??item.display_unit)));
    scale = catalog.units[idx].ms;
    choices(unit, catalog.units, idx);
    unit.parentElement.hidden = item.unit !== "мс";
    const f = item.target.field;
    byId("random-scope").textContent =
      (item.unit !== "мс" && item.unit ? item.unit + " · " : "") +
      (f === "parameter"
        ? "Один раз на испытание"
        : f === "uptime" || f === "repair"
          ? "Для каждого отказа"
          : f === "setup"
            ? "Для каждой переналадки"
            : f === "transfer"
              ? "Для каждой передачи"
              : ["quantity", "period", "delay", "chance"].includes(f)
                ? "Для каждой поставки"
                : "Для каждого цикла на выбранном станке");
    mode.replaceChildren();
    for (const [key, label] of Object.entries(labels)) {
      if (key === "geometric" && !["uptime", "delay"].includes(f)) continue;
      const btn = element("button", label);
      btn.type = "button";
      btn.value = key;
      btn.onclick = () => changeKind(key);
      mode.append(btn);
    }
    text.value = "";
    byId("series-file").value = "";
    byId("series-header").checked = false;
    byId("series-column").value = 1;
    byId("series-delimiter").value = "";
    grouping.value = "auto";
    groups.parentElement.hidden = groups.disabled = true;
    byId("series-saved").hidden = item.law.kind !== "empirical";
    changeKind(item.law.kind);
  }
  loadEngine().then(module=>{engineForDates=module;}).catch(()=>{});
  byId("open-inputs").onclick = () => open();
  document.addEventListener("planning-field",e=>open(e.detail));
  async function open(request) {
    try {
      engine = await loadEngine();
      source = scenario.value;
      catalog = JSON.parse(engine.production_planning(source));
      if (!catalog.inputs.length)
        return report("Назначьте операции или настройте ремонт и поставки на технологической схеме.");
      target.replaceChildren(
        ...catalog.inputs.map((i, k) => new Option((i.configured ? "●  " : "") + i.label, k))
      );
      const index=catalog.inputs.findIndex(i=>request ?
        ["field","node","operation","product"].every(k=>(i.target[k]??"")===(request.target[k]??"")) : i.configured);
      if (request && index<0) return report("Параметр недоступен. Для замеров сначала задайте значение вручную.");
      target.selectedIndex=Math.max(0,index);
      selectTarget(request?.unit);
      dialog.showModal();
    } catch (e) {
      report(String(e));
    }
  };
  target.onchange = () => selectTarget();
  unit.onchange = () => {
    const next = catalog.units[unit.selectedIndex].ms;
    for (const box of [a, b]) if (box.value !== "") box.value = (box.valueAsNumber * scale) / next;
    scale = next;
    preview();
  };
  for (const el of [a, b]) el.oninput = preview;
  byId("series-options").oninput = (e) => {
    if (e.target.type === "file") {
      apply.disabled = true;
      return;
    }
    groups.parentElement.hidden = groups.disabled = grouping.value !== "custom";
    apply.disabled = true;
    clearTimeout(timer);
    timer = setTimeout(preview, 140);
  };
  byId("series-file").onchange = async (e) => {
    const file = e.target.files[0];
    if (!file) return;
    try {
      if (file.size > 4194304) throw Error("Файл больше 4 МБ");
      const content = await file.text();
      if (e.target.files[0] !== file) return;
      text.value = content;
      preview();
    } catch (e) {
      error(e);
    }
  };
  apply.onclick = () => {
    if (scenario.value !== source) return error("Модель изменилась. Откройте параметры заново.");
    try {
      setScenario(
        engine.production_editor_edit(
          source,
          JSON.stringify({ kind: "planning_value", target: item.target, law, unit:item.unit==="мс"?catalog.units[unit.selectedIndex].key:undefined })
        )
      );
      dialog.close();
      report("Параметр сохранён в модели. Запустите новый расчёт.");
    } catch (e) {
      error(e);
    }
  };
  byId("random-cancel").onclick = () => dialog.close();
  dialog.onclose = () => clearTimeout(timer);
  return {
    refresh(model, ms) {
      const count = (model.technology ?? model).random_inputs?.length ?? 0;
      byId("open-inputs").textContent = "Параметры и распределения" + (count ? " · " + count : "");
      const select = byId("horizon-unit"),
        clock = model.technology?.workplace?.clock;
      horizon = bindDuration(byId("plan-horizon"), select, clock, ms, () => {},2,0,undefined,
        {model,work:model.horizon_work,key:model.horizon_unit,
          scope:()=>byId("output-route").value ? {kind:"route",route:byId("output-route").value} : undefined});
    },
    work:()=>horizon?.work(),
    unit:()=>horizon?.unit(),
    read: () => horizon?.read() ?? null,
    display: (ms) => horizon?.display(ms)
  };
}


// Use the same Rust calendar resolver as the order checker and the simulator.
export function dateOffset(input, getModel, getOrigin, minimum, scope) {
  const host = element("details");
  host.className = "date-offset";
  const summary=element("summary","От начала сценария");
  host.append(summary);
  input.closest("label").after(host);
  let relative,work,programmatic=false;
  function set(ms) {
    const date=new Date(getOrigin()+ms);
    input.value=ms!=null && Number.isFinite(date.valueOf())?date.toISOString().slice(0,-1):"";
    programmatic=true;
    input.dispatchEvent(new Event("input",{bubbles:true}));
    programmatic=false;
  }
  function draw() {
    relative?.remove();
    const model=getModel();
    const clock=model?.technology?.workplace?.clock;
    const u=durationUnits(clock).find(item=>item.key===work?.unit);
    summary.textContent=work && u ? work.amount.toLocaleString("ru",{maximumFractionDigits:5})+" × "+u.label : "От начала сценария";
    if(!host.open)return;
    relative=durationField("Интервал",clock,input.value?input.valueAsNumber-getOrigin():null,(ms,w)=>{
      work=w;set(ms);
    },3,minimum,undefined,{model,work,scope});
    host.append(relative);
  }
  host.ontoggle=draw;
  input.addEventListener("input",()=>{
    if(!programmatic){work=undefined;input.setCustomValidity("");draw();}
  });
  const reset=(value)=>{work=value;host.open=false;draw();};
  reset.work=()=>work;
  reset.refresh=()=>{
    input.setCustomValidity("");
    if(work) {
      try {set(resolveWork(getModel(),work,scope?.()));}
      catch(e) {input.setCustomValidity(String(e));input.value="";}
    }
    draw();
  };
  return reset;
}
