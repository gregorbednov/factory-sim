const { dateOffset } = await import("./planning-inputs.js" + new URL(import.meta.url).search);
const { el, button, box, dateValue, stamp, calendarEditor } = await import(
  "./planning-calendar.js" + new URL(import.meta.url).search
);
const fmt = (n) => n.toLocaleString("ru", { maximumFractionDigits: 1 });
const pct = (n, t) => fmt((100 * n) / t) + "% (" + n + "/" + t + ")";
const fields = ["output", "quantity", "deadline", "at", "threshold", "trials", "budget", "limit"];
function table(head, rows) {
  const wrapper = el("div");
  wrapper.className = "table-wrap";
  const t = el("table");
  wrapper.append(t);
  const h = t.createTHead().insertRow();
  head.forEach((k) => h.append(el("th", k)));
  const body = t.createTBody();
  for (const r of rows) {
    const tr = body.insertRow();
    for (const v of r) tr.insertCell().textContent = v;
  }
  return wrapper;
}
export function mountAdmission({ byId, scenario, spawnWorker, setScenario, loadEngine, scene }) {
  const f = (k) => byId("admission-" + k);
  let model,
    epoch,
    worker,
    result = [],
    source,
    key,
    lastInput,
    calendarSource;
  const message = (s) => {
    f("status").textContent = s;
  };
  const request = () => {
    const [route, sink, product] = JSON.parse(f("output").value);
    return {
      order: {
        route,
        sink,
        product,
        quantity: f("quantity").valueAsNumber,
        deadline_work:offsets[0].work(),
        deadline_ms: f("deadline").valueAsNumber - epoch
      },
      at_ms: f("at").valueAsNumber - epoch,
      reliability_pct: f("threshold").valueAsNumber,
      trials: f("trials").valueAsNumber,
      budget: f("budget").valueAsNumber,
      capacity_limit: f("limit").valueAsNumber
    };
  };
  const current = () =>
    Boolean(source === scenario.value && f("output").value && key === JSON.stringify(request()));
  const outputScope = () => {
    const [route,sink,product] = JSON.parse(f("output").value || "[]");
    return route ? {kind:"output",route,sink,product} : {kind:"calendar"};
  };
  const offsets = [
    dateOffset(f("deadline"),()=>model,()=>epoch,1,outputScope),
    dateOffset(f("at"),()=>model,()=>epoch,0,()=>({kind:"calendar"}))
  ];
  f("output").addEventListener("change",()=>offsets[0].refresh());
  const resetInputs = () => {
    offsets.forEach(close=>close());
    if (!model) return;
    const planned = model.output_plan?.route;
    if (planned) {
      const option = [...f("output").options].find(o=>JSON.parse(o.value)[0]===planned);
      if (option) f("output").value = option.value;
    }
    f("quantity").value = model.target_good ?? 1;
    f("deadline").value = dateValue(epoch, model.horizon_ms || 28800000);
    if (model.horizon_work && f("output").value) {
      offsets[0](model.horizon_work);
      offsets[0].refresh();
    }
    f("at").value = dateValue(epoch, model.plan_history?.at(-1)?.until_ms ?? 0);
    f("threshold").value = 90;
    f("trials").value = 200;
    f("budget").value = 64;
    f("limit").value = Math.min(10000, 2 * Number(f("quantity").value));
  };
  const describe = (o) => {
    const graph = model.technology;
    return [
      graph.system.routes.find((r) => r.id === o.route)?.name ?? o.route,
      graph.nodes.find((n) => n.id === o.sink)?.name ?? o.sink,
      model.material_types?.[o.product] ?? o.product,
      o.quantity,
      stamp(epoch, o.deadline_ms)
    ];
  };
  function validity() {
    const valid = current();
    for (const b of f("results").querySelectorAll("[data-accept]")) b.disabled = !valid || !!worker;
    if (result.length && !valid) message("Условия изменились. Пересчитайте предложение.");
  }
  function chart(host, intervals, deadlines, resources) {
    if (!intervals.length) return;
    const controls = el("div");
    controls.className = "actions";
    const zoom = el("select");
    for (const [v, l] of [
      [0, "Весь период"],
      [86400000, "Сутки"],
      [28800000, "8 часов"]
    ])
      zoom.add(new Option(l, v));
    zoom.setAttribute("aria-label", "Масштаб расписания");
    let from = 0;
    const left = button("Раньше", () => {
      from = Math.max(0, from - Number(zoom.value));
      paint();
    });
    const right = button("Позже", () => {
      from += Number(zoom.value);
      paint();
    });
    controls.append(zoom, left, right);
    host.append(controls);
    const board = el("div");
    board.className = "schedule-board";
    host.append(board);
    const finish = Math.max(
      1,
      intervals.reduce((m, r) => Math.max(m, r.end), 0),
      ...deadlines.map((o) => o.deadline_ms)
    );
    function paint() {
      const width = Number(zoom.value) || finish;
      const until = from + width;
      left.disabled = !from;
      right.disabled = until >= finish;
      board.replaceChildren(el("small", stamp(epoch, from) + " — " + stamp(epoch, until)));
      const names = new Map(resources.map((n) => [n.id, n.name]));
      const lanes = new Map();
      for (const v of intervals)
        if (v.end > from && v.start < until) {
          if (!lanes.has(v.node)) lanes.set(v.node, []);
          lanes.get(v.node).push(v);
        }
      for (const [id, items] of lanes) {
        const lane = el("div");
        lane.className = "schedule-lane";
        const track = el("div");
        track.className = "schedule-track";
        lane.append(el("span", names.get(id) ?? id), track);
        board.append(lane);
        // At screen resolution adjacent sub-pixel segments are represented by the interval table.
        let edge = -1;
        for (const v of items) {
          const a = Math.max(0, (v.start - from) / width),
            b = Math.min(1, (v.end - from) / width);
          if (Math.floor(b * 1500) <= edge) continue;
          edge = Math.floor(b * 1500);
          const bar = el("span");
          bar.className = "schedule-bar";
          bar.dataset.kind = v.kind;
          bar.style.left = a * 100 + "%";
          bar.style.width = (b - a) * 100 + "%";
          bar.title = [
            v.kind,
            v.operation,
            stamp(epoch, v.start) + " — " + stamp(epoch, v.end)
          ].join(" · ");
          if (b - a > 0.13) bar.textContent = v.kind;
          track.append(bar);
        }
        deadlines.forEach((o) => {
          if (o.deadline_ms >= from && o.deadline_ms <= until) {
            const mark = el("i");
            mark.className = "schedule-deadline";
            mark.style.left = (100 * (o.deadline_ms - from)) / width + "%";
            mark.title = "Срок · " + stamp(epoch, o.deadline_ms);
            track.append(mark);
          }
        });
      }
    }
    zoom.onchange = () => {
      from = 0;
      paint();
    };
    paint();
  }
  function render() {
    const host = f("results");
    host.replaceChildren();
    const commitments = (model?.accepted_plan ?? model?.portfolio)?.orders ?? [];
    for (const r of result) {
      const section = el("section");
      host.append(section);
      section.append(el("h3", r.name));
      if (r.error) {
        section.append(el("p", r.error));
        continue;
      }
      section.append(el("p", r.evidence));
      const a = r.after,
        b = r.before;
      if (!r.confirmed && a)
        section.append(
          el(
            "small",
            "Диагностический прогон предложенной партии. Надёжность заказа не подтверждена."
          )
        );
      const before = b ? pct(b.all, b.trials) : "—";
      section.append(
        table(
          [
            "Прежние заказы до",
            "Прежние заказы после",
            "Весь портфель в срок",
            "Подтверждённый дополнительный выпуск"
          ],
          [
            [
              before,
              b && a ? pct(a.existing, a.trials) : "—",
              a ? pct(a.all, a.trials) : "—",
              (r.additional ? "≥ " + r.additional + " шт." : "Нет подтверждения") +
                (r.limit ? " · поиск до " + r.limit : " · проверен заказ")
            ]
          ]
        )
      );
      if (a) {
        const meanHours = (ms) => fmt(ms / a.trials / 3600000);
        section.append(
          el(
            "p",
            "В среднем за испытание · Переналадок " +
              fmt(a.setups / a.trials) +
              " · Переналадка " +
              meanHours(a.setup_ms) +
              " ч · Ожидание персонала " +
              meanHours(a.staff_wait_ms) +
              " ч · Ремонт " +
              meanHours(a.repair_ms) +
              " ч · ТО " +
              meanHours(a.maintenance_ms) +
              " ч"
          )
        );
        const detail = box("Выполнение по заказам");
        section.append(detail);
        detail.append(
          table(
            ["Заказ", "До", "После"],
            a.each.map((n, i) => [
              commitments[i] ? describe(commitments[i]).join(" · ") : "Предложенный заказ",
              b && i < b.each.length ? pct(b.each[i], b.trials) : "—",
              pct(n, a.trials)
            ])
          )
        );
        const trace = box("Расписание первого испытания");
        section.append(trace);
        trace.addEventListener("toggle", () => {
          if (!trace.open || trace.childElementCount > 1) return;
          const nodes = (model.line_variants?.[r.name] ?? model.technology).nodes;
          const requested = JSON.parse(key).order;
          chart(trace, a.timeline, [...commitments, requested], nodes);
          const resource = el("select");
          resource.add(new Option("Все станки", ""));
          const ids = [...new Set(a.timeline.map((v) => v.node))];
          for (const id of ids)
            resource.add(new Option(nodes.find((n) => n.id === id)?.name ?? id, id));
          trace.append(resource);
          const page = el("div");
          trace.append(page);
          const draw = () => {
            const rows = a.timeline.filter((v) => !resource.value || v.node === resource.value);
            page.replaceChildren();
            let shown = 0;
            const more = button("Ещё интервалы", () => append());
            function append() {
              const part = rows.slice(shown, shown + 100);
              shown += part.length;
              more.remove();
              page.append(
                table(
                  ["Начало", "Окончание", "Станок", "Состояние", "Операция", "Задание"],
                  part.map((v) => [
                    stamp(epoch, v.start),
                    stamp(epoch, v.end),
                    nodes.find((n) => n.id === v.node)?.name ?? v.node,
                    v.kind,
                    v.operation,
                    v.order
                  ])
                )
              );
              if (shown < rows.length) page.append(more);
            }
            append();
          };
          resource.onchange = draw;
          draw();
        });
      }
      if (r.confirmed) {
        const accept = button("Принять заказ на этой линии", async () => {
          const checked = source;
          try {
            const engine = await loadEngine();
            if (current() && checked === scenario.value) {
              const next = engine.accept_admission(scenario.value, r.replay);
              result = [];
              setScenario(next);
              render();
              message("Заказ принят · " + r.name);
            }
          } catch (e) {
            message(String(e));
          }
        });
        accept.dataset.accept = "";
        section.append(accept);
      }
    }
    validity();
  }
  function finish() {
    worker?.terminate();
    worker = undefined;
    f("check").disabled = !f("output").options.length;
    f("cancel").hidden = true;
  }
  f("form").onsubmit = (e) => {
    e.preventDefault();
    if (worker || !f("form").reportValidity()) return;
    const q = request();
    source = scenario.value;
    key = JSON.stringify(q);
    result = [];
    render();
    message("Проверяются обязательства и предложение…");
    f("check").disabled = true;
    f("cancel").hidden = false;
    try {
      worker = spawnWorker(
        { kind: "admission", scenario: source, request: q },
        {
          result: (rows) => {
            finish();
            result = rows;
            message("Проверка завершена");
            render();
          },
          error: (e) => {
            finish();
            message(e);
          }
        }
      );
    } catch (e) {
      finish();
      message(String(e));
    }
  };
  f("cancel").onclick = () => {
    finish();
    message("Проверка отменена");
  };
  f("form").oninput = validity;
  for (const [id, create] of [
    ["line-copy", true],
    ["line-open", false]
  ])
    byId(id).onclick = async () => {
      try {
        const engine = await loadEngine();
        const name = byId(create ? "line-name" : "line-selection").value;
        setScenario(engine.planning_variant(scenario.value, name, create));
        message("Открыта линия · " + name);
      } catch (e) {
        message(String(e));
      }
    };
  function calendars() {
    if (!model?.technology || byId("planning-calendar").hidden) return;
    const snapshot = scenario.value;
    if (calendarSource === snapshot) return;
    calendarSource = snapshot;
    calendarEditor({
      host: byId("calendar-editor"),
      model,
      epoch,
      error: message,
      save: async (p, w, recurring) => {
        const engine = await loadEngine();
        if (scenario.value !== snapshot)
          throw Error("Модель изменилась. Откройте календарь повторно.");
        const next=JSON.parse(snapshot);
        for (const n of next.technology.nodes) {
          if(Object.hasOwn(recurring,n.id) && recurring[n.id] !== (n.work?.maintenance_calendar??""))
            (n.work??={}).maintenance_calendar=recurring[n.id];
        }
        const json=engine.save_planning_calendar(JSON.stringify(next),JSON.stringify(p),JSON.stringify(w));
        calendarSource=undefined;
        setScenario(json);
        message("");
      },
      importStaff: async () => {
        try {
          const engine = await loadEngine();
          const project = await scene();
          if (!project) throw Error("Откройте проект стенда");
          if (scenario.value === snapshot) setScenario(engine.planning_staff(snapshot, project));
        } catch (e) {
          message(String(e));
        }
      }
    });
  }
  function selectSection(key) {
    for (const tab of byId("admission").querySelectorAll("[data-order-section]")) {
      tab.setAttribute("aria-pressed", String(tab.dataset.orderSection === key));
    }
    for (const panel of byId("admission").querySelectorAll("[data-order-page]")) {
      panel.hidden = panel.dataset.orderPage !== key;
    }
    calendars();
  }
  for (const tab of byId("admission").querySelectorAll("[data-order-section]")) {
    tab.onclick = () => selectSection(tab.dataset.orderSection);
  }
  return {
    running: () => !!worker,
    capture: () => ({
      section: byId("admission").querySelector('[data-order-section][aria-pressed="true"]').dataset.orderSection,
      working:offsets.map(o=>o.work()),
      values: Object.fromEntries(fields.map((k) => [k, f(k).value])),
      source,
      key,
      result
    }),
    restore(state) {
      finish();
      selectSection(state?.section ?? "new");
      source = state?.source;
      key = state?.key;
      result = state?.result ?? [];
      resetInputs();
      if(state?.working)offsets.forEach((o,i)=>o(state.working[i]));
      if (state?.values) for (const k of fields) f(k).value = state.values[k];
      if (model && state?.working) offsets.forEach(o=>o.refresh());
      message("");
      render();
    },
    refresh(s) {
      model = s;
      const graph = s.technology;
      const routes = graph?.system?.routes ?? [];
      byId("admission").hidden = byId("orders-view").hidden = byId("optimization-view").hidden = !routes.length;
      byId("planning-output-hint").hidden = true;
      if (!routes.length) {
        if (!byId("admission").parentElement.hidden || !byId("optimization-panel").hidden)
          document.dispatchEvent(new CustomEvent("production-panel", { detail: "calculation" }));
        return;
      }
      let origin = s.planning_origin ?? graph.workplace?.clock?.start;
      epoch = Date.parse((origin ?? "2026-01-05T08:00:00") + "Z");
      const choice = f("output").value;
      f("output").replaceChildren();
      for (const route of routes) {
        const seen = new Set();
        for (const link of route.links) {
          const target = route.steps.find((v) => v.id === link.to.step)?.target;
          if (target?.kind !== "sink") continue;
          const id = JSON.stringify([route.id, target.id, link.product]);
          if (seen.has(id)) continue;
          seen.add(id);
          f("output").add(
            new Option(
              [
                route.name,
                graph.nodes.find((n) => n.id === target.id)?.name ?? target.id,
                s.material_types?.[link.product] ?? link.product
              ].join(" · "),
              id
            )
          );
        }
      }
      byId("planning-output-hint").hidden = Boolean(f("output").options.length);
      f("check").disabled = Boolean(worker) || !f("output").options.length;
      if ([...f("output").options].some((o) => o.value === choice)) f("output").value = choice;
      if (!lastInput) resetInputs();else offsets.forEach(o=>o.refresh());
      lastInput = scenario.value;
      const accepted = (s.accepted_plan ?? s.portfolio)?.orders ?? [];
      byId("commitments-title").textContent = "Действующие заказы (" + accepted.length + ")";
      byId("commitments").replaceChildren(
        accepted.length
          ? table(["Техкарта", "Приёмка", "Изделие", "Шт.", "Срок"], accepted.map(describe))
          : el("p", "Пока нет принятых заказов.")
      );
      byId("line-title").textContent = "Варианты линии · " + (s.line_name || "Исходная линия");
      byId("line-selection").replaceChildren(
        ...Object.keys(s.line_variants ?? {}).map((k) => new Option(k, k))
      );
      byId("line-open").disabled = !byId("line-selection").length;
      calendars();
      validity();
    }
  };
}
