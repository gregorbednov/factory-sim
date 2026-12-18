const { bindDuration, statistic, formatDuration } = await import("./planning-inputs.js" + new URL(import.meta.url).search);
const f = (n) => (n == null ? "—" : n.toLocaleString("ru", { maximumFractionDigits: 2 }) + " мс");
function el(tag, text) {
  const e = document.createElement(tag);
  e.textContent = text ?? "";
  return e;
}
export function showTravelTimes(host, times, options = []) {
  host.replaceChildren();
  for (const t of times) {
    const group = el("section");
    group.append(
      el("h3", t.source + " → " + t.receiver + " · " + t.product),
      el(
        "p",
        "Принято " +
          t.accepted +
          " · не завершено " +
          t.incomplete +
          " · перенаправлено " +
          t.diverted
      ),
      el(
        "p",
        "Готовность → приём · " +
          f(t.total_ms) +
          " | Ожидание выдачи · " +
          f(t.wait_ms) +
          " | Движение · " +
          f(t.movement_ms)
      )
    );
    const matches = options.filter(
      (p) => p.source === t.source && p.receiver === t.receiver && p.product === t.product
    );
    if (matches.length === 1 && matches[0].norm != null && t.total_ms != null)
      group.append(
        el(
          "p",
          "Норматив · " + f(matches[0].norm) + " | Отклонение · " + f(t.total_ms - matches[0].norm)
        )
      );
    if (t.splits < t.accepted)
      group.append(el("small", "Разбивка по этапам · " + t.splits + " из " + t.accepted));
    host.append(group);
  }
}
export function mountTravelReview({ byId, loadEngine, scenario, times, setScenario }) {
  const group = byId("planned-transfers"),
    target = byId("travel-target"),
    source = byId("travel-source"),
    input = byId("travel-norm");
  let measurement, duration;
  let draft, measuredTransfers, options = [];
  function compare() {
    const t = options[target.value],
      r = times()[source.value];

    byId("travel-compare").textContent = t
      ? "Действующий норматив · " +
        (t.norm == null ? "не задан" : formatDuration(t.norm,t.duration_unit,JSON.parse(draft).technology?.workplace?.clock)) +
        (t.measurement ? " · по "+t.measurement.accepted+" замерам, сцена "+t.measurement.scene_sha256.slice(0,12) : "") +
        (r
          ? " | Готовность → приём · " +
            f(r.total_ms) +
            " | Ожидание выдачи · " +
            f(r.wait_ms) +
            " | Движение · " +
            f(r.movement_ms) +
            (t.norm != null && r.total_ms != null
              ? " | Отклонение · " + f(r.total_ms - t.norm)
              : "")
          : "")
      : "Задайте связанные узлы в технологической системе или соседние операции маршрута.";
    byId("travel-use").hidden = !times().length;
    byId("travel-use").disabled = r?.total_ms == null;
    byId("travel-unit").disabled = input.disabled = !t;
    target.disabled = !t;
    byId("travel-save").disabled = !t;
  }
  function choose() {
    measurement=undefined;
    const t = options[target.value];
    duration=bindDuration(input,byId("travel-unit"),JSON.parse(draft).technology?.workplace?.clock,
      t?.norm,()=>{measurement=undefined;},t?.norm < 1000 ? 0 : 1,0,undefined,{key:t?.duration_unit});
    const group = input.parentElement;
    group.querySelector(".statistic-button")?.remove();
    group.classList.remove("with-statistic");
    input.onkeydown = null;
    if (t?.manual)
      statistic(input.closest("label"),{field:"transfer",node:t.from,operation:t.to,product:t.product});
    const matches = times()
      .map((v, i) => ({ v, i }))
      .filter(
        ({ v }) => v.source === t?.source && v.receiver === t?.receiver && v.product === t?.product
      );
    source.value = matches.length === 1 ? matches[0].i : "";
    compare();
  }
  async function refresh() {
    if (group.hidden) return;
    const s = scenario.value, transfers = times();
    if (draft === s && measuredTransfers === transfers) return;
    const old = options[target.value];
    try {
      const engine = await loadEngine();
      if (scenario.value !== s || times() !== transfers) return;
      options = JSON.parse(engine.planned_transfer_norms(s));
      draft = s;
      measuredTransfers = transfers;
      target.replaceChildren(...options.map((t, i) => new Option(t.label, String(i))));
      if (old) {
        const i = options.findIndex(
          (t) => t.product === old.product && t.from === old.from && t.to === old.to
        );
        if (i >= 0) target.value = i;
      }
      source.replaceChildren(
        new Option("Выберите результат", ""),
        ...times().map((t, i) => new Option(t.from + " → " + t.to + " · " + t.product, String(i)))
      );
      source.parentElement.hidden = !times().length;
      choose();
    } catch (e) {
      byId("travel-status").textContent = String(e);
    }
  }
  target.onchange = () => {
    byId("travel-status").textContent = "";
    choose();
  };
  source.onchange = () => {
    if (measurement) duration.display(options[target.value]?.norm);
    measurement = undefined;
    compare();
  };
  byId("travel-use").onclick = () => {
    const r = times()[source.value];
    if (r?.total_ms != null) {duration.display(Math.round(r.total_ms));measurement=r;}
  };
  byId("travel-form").onsubmit = async (e) => {
    e.preventDefault();
    const t = options[target.value],
      s = draft,
      value = String(duration.read());
    try {
      const engine = await loadEngine();
      if (!t || s !== scenario.value) throw Error("План изменился. Сверьте норматив повторно.");
      setScenario(engine.set_planned_transfer_norm(s, t.from, t.to, t.product, value, measurement ? JSON.stringify(measurement) : undefined, duration.unit()));
      byId("travel-status").textContent = "Норматив перемещения сохранён.";
    } catch (e) {
      byId("travel-status").textContent = String(e);
    }
  };
  return { refresh };
}
