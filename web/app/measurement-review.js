const format = new Intl.NumberFormat("ru", { maximumFractionDigits: 2 });
const ms = (n) => format.format(n) + " мс";
function element(tag, text) {
  const node = document.createElement(tag);
  if (text !== undefined) node.textContent = text;
  return node;
}
export function mountMeasurementReview({ byId, loadEngine, scenario, observations, busy }) {
  const rows = byId("measurement-rows");
  let snapshot,
    source,
    review,
    selected = [],
    epoch = 0;
  function choices() {
    if (!review || snapshot !== scenario.value || source !== observations()) return [];
    return selected.flatMap(({ index, mode }, i) => {
      const target = review.targets[index];
      return target && review.machines[i].completed
        ? [
            {
              physical: review.machines[i].physical,
              node: target.node,
              operation: target.operation,
              mode
            }
          ]
        : [];
    });
  }
  function update() {
    const active = choices();
    const conflict =
      new Set(active.map((c) => JSON.stringify([c.node, c.operation]))).size !== active.length;
    byId("apply").disabled = busy() || !active.length || conflict;
    byId("apply").textContent =
      !byId("measurement-destination").hidden && byId("measurement-line").value === "variant"
        ? "Создать вариант с выбранными замерами"
        : "Принять выбранные нормативы";
    byId("measurement-count").textContent = conflict
      ? "Одна операция выбрана для нескольких станков. Уточните привязку."
      : active.length
        ? "Операций к переносу · " + active.length
        : "";
  }
  function draw() {
    rows.replaceChildren();
    const stand = byId("stand-observed-times");
    stand.replaceChildren();
    if (review) {
      stand.append(element("h3", review.scene + " · длительности оборудования"));
      if (review.failed_runs) stand.append(element("p", "Неуспешных прогонов: " + review.failed_runs));
      for (const m of review.machines) {
        const t = review.targets[m.suggested];
        stand.append(
          element(
            "p",
            m.name +
              " · завершено " +
              m.completed +
              ", из них брак " +
              m.scrap +
              " · не завершено " +
              m.unfinished +
              (m.completed ? " · среднее " + ms(m.mean_ms) : "") +
              (t
                ? " · норматив " +
                  t.current +
                  (t.norm_ms > 0
                    ? " · отклонение " + format.format(100 * (m.mean_ms / t.norm_ms - 1)) + "%"
                    : "")
                : " · операция выбирается при переносе")
          )
        );
      }
      if (!review.machines.length)
        stand.append(
          element("p", "Замеров нет. Проверьте подачу деталей и длительность эксперимента.")
        );
    }
    byId("review-project").hidden = !review;
    if (!review) {
      update();
      return;
    }
    rows.append(element("p", review.scene + " · прогонов " + review.runs));
    if (review.failed_runs) rows.append(element("p", "Неуспешных прогонов: " + review.failed_runs));
    if (!review.targets.length)
      rows.append(
        element(
          "p",
          "Чтобы перенести замеры, назначьте операцию станку в технологической системе. Результаты останутся в проектной вкладке."
        )
      );
    if (!review.machines.length)
      rows.append(
        element(
          "p",
          "Стенд не зарегистрировал обработку. Проверьте подачу деталей и горизонт эксперимента."
        )
      );
    review.machines.forEach((m, i) => {
      const group = element("fieldset");
      group.className = "measurement-machine";
      group.append(element("legend", m.name));
      group.append(
        element(
          "p",
          "Завершено " +
            m.completed +
            ", из них брак " +
            m.scrap +
            " · не завершено " +
            m.unfinished +
            (m.completed
              ? " · среднее " + ms(m.mean_ms) + " · диапазон " + ms(m.min_ms) + " – " + ms(m.max_ms)
              : " · для переноса длительности нужен завершённый замер")
        )
      );
      if (m.completed && review.targets.length) {
        const fields = element("div");
        fields.className = "planning-fields";
        const target = element("select"),
          mode = element("select"),
          detail = element("p");
        target.add(new Option("Не переносить", ""));
        review.targets.forEach((t, k) => {
          if ((!t.operation) === !!m.setup) target.add(new Option(t.label, String(k)));
        });
        target.value = selected[i].index ?? "";
        mode.add(new Option("Среднее завершённых замеров", "mean"));
        mode.add(new Option("Эмпирическое распределение", "sample"));
        mode.value = selected[i].mode;
        const sync = () => {
          const t = review.targets[target.value];
          selected[i] = { index: target.value, mode: mode.value };
          mode.disabled = !t;
          detail.textContent = t
            ? "Норматив в плане · " +
              t.current +
              (t.formula ? " | Замеры для действующей формулы · " : " | После переноса · ") +
              (mode.value === "mean"
                ? ms(m.mean_ms)
                : "выбор из " + m.completed + " замеров при каждом запуске") +
              (t.norm_ms > 0
                ? " | Отклонение среднего · " +
                  format.format(100 * (m.mean_ms / t.norm_ms - 1)) +
                  "%"
                : "")
            : "";
          update();
        };
        for (const [title, control] of [
          ["Станок и операция в плане", target],
          ["Как использовать длительность", mode]
        ]) {
          const label = element("label", title);
          label.append(control);
          fields.append(label);
          control.onchange = sync;
        }
        group.append(fields, detail);
        sync();
      }
      rows.append(group);
    });
    update();
  }
  async function refresh(force = false) {
    const draft = scenario.value,
      data = observations();
    if (!force && snapshot === draft && source === data) {
      update();
      return;
    }
    let model;
    try {
      model = JSON.parse(draft);
    } catch {}
    byId("measurement-destination").hidden = !model?.technology?.system || !data;
    const selection = byId("measurement-line"),
      name = byId("measurement-name");
    selection.options[1].text = "Обновить норматив · " + (model?.line_name || "исходная линия");
    selection.onchange = () => {
      name.parentElement.hidden = selection.value !== "variant";
      name.required = selection.value === "variant" && !byId("measurement-destination").hidden;
      update();
    };
    selection.onchange();
    const ticket = ++epoch;
    snapshot = draft;
    source = data;
    review = undefined;
    selected = [];
    draw();
    if (!data) {
      rows.textContent = "Запустите эксперимент на стенде или откройте сохранённые наблюдения.";
      return;
    }
    try {
      const engine = await loadEngine();
      if (ticket !== epoch) return;
      review = JSON.parse(engine.review_equipment_durations(draft, data));
      selected = review.machines.map((m) => ({
        index: m.suggested == null ? "" : String(m.suggested),
        mode: m.setup ? "sample" : "mean"
      }));
      draw();
    } catch (e) {
      if (ticket === epoch) rows.textContent = String(e);
    }
  }
  return { choices, refresh, update };
}
