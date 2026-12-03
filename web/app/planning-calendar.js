export const el = (tag, text) => {
  const node = document.createElement(tag);
  if (text != null) node.textContent = text;
  return node;
};
export function button(label, fn) {
  const b = el("button", label);
  b.type = "button";
  b.onclick = fn;
  return b;
}
export function field(label, input) {
  const l = el("label", label);
  l.append(input);
  return l;
}
export function box(title) {
  const d = el("details");
  d.append(el("summary", title));
  return d;
}
export function dateValue(epoch, ms) {
  const t = new Date(epoch + ms);
  return Number.isFinite(t.valueOf()) ? t.toISOString().slice(0, -1) : "";
}
export function stamp(epoch, ms) {
  const s = dateValue(epoch, ms);
  return s
    ? s.slice(8, 10) +
        "." +
        s.slice(5, 7) +
        "." +
        s.slice(0, 4) +
        " " +
        s.slice(11).replace(/\.000$/, "")
    : "—";
}
function input(type, value, oninput) {
  const i = el("input");
  i.type = type;
  i.value = value;
  i.oninput = () => oninput(i);
  return i;
}
function choice(options, value, change) {
  const s = el("select");
  for (const [k, v] of options) s.add(new Option(v, k));
  s.value = value;
  s.onchange = () => change(s.value);
  return s;
}
function row(parent, ...children) {
  const r = el("div");
  r.className = "planning-fields";
  r.append(...children);
  parent.append(r);
}
const week = ["Пн", "Вт", "Ср", "Чт", "Пт", "Сб", "Вс"];
const hhmm = (m) => [Math.floor(m / 60), m % 60].map((v) => String(v).padStart(2, "0")).join(":");
function shifts(host, rows, weekly, refresh) {
  rows.forEach((s, index) => {
    const days = el("div");
    days.className = "actions";
    if (weekly)
      week.forEach((label, i) => {
        const c = input("checkbox", "", (b) => {
          const d = new Set(s.days.length ? s.days : [1, 2, 3, 4, 5, 6, 7]);
          if (b.checked) d.add(i + 1);
          else d.delete(i + 1);
          if (!d.size) {
            b.checked = true;
            return;
          }
          s.days = [...d].sort();
        });
        c.checked = !s.days.length || s.days.includes(i + 1);
        days.append(field(label, c));
      });
    const clock = (key) =>
      input("time", hhmm(s[key] % 1440), (b) => {
        const [h, m] = b.value.split(":").map(Number);
        s[key] = key === "end_minute" && h === 0 && m === 0 ? 1440 : h * 60 + m;
      });
    row(
      host,
      days,
      field("Начало", clock("start_minute")),
      field("Конец", clock("end_minute")),
      button("Удалить смену", () => {
        rows.splice(index, 1);
        refresh();
      })
    );
  });
  host.append(
    button("Добавить смену", () => {
      rows.push({ days: weekly ? [1, 2, 3, 4, 5] : [], start_minute: 480, end_minute: 960 });
      refresh();
    })
  );
}
export function calendarEditor({ host, model, epoch, save, importStaff, error }) {
  const graph = model.technology;
  if (!graph) return;
  const p = structuredClone(
    graph.workplace ?? {
      clock: {
        start: dateValue(epoch, 0),
        calendars: {
          "24/7": { weekly: [{ days: [], start_minute: 0, end_minute: 1440 }], overrides: {} }
        }
      },
      crews: ["operator", "technician"].map((role) => ({
        area: "shop",
        role,
        count: 1,
        calendar: "24/7"
      }))
    }
  );
  p.clock.start = dateValue(epoch, 0);
  const windows = Object.fromEntries(
    graph.nodes
      .filter((n) => n.kind === "machine")
      .map((n) => [n.id, structuredClone(n.maintenance ?? [])])
  );
  function draw() {
    const opened = new Set(
      [...host.querySelectorAll("details[open]")].map((d) => d.firstChild.textContent)
    );
    host.replaceChildren(button("Загрузить смены и персонал стенда", importStaff));
    const calendars = p.clock.calendars;
    for (const [name, cal] of Object.entries(calendars)) {
      const group = box(name);
      host.append(group);
      shifts(group, cal.weekly, true, draw);
      cal.overrides ??= {};
      for (const [day, times] of Object.entries(cal.overrides)) {
        const d = box(day + (times.length ? "" : " · выходной"));
        group.append(d);
        shifts(d, times, false, draw);
        d.append(
          button("Снять исключение", () => {
            delete cal.overrides[day];
            draw();
          })
        );
      }
      const day = input("date", "", () => {});
      row(
        group,
        field("Исключение на дату", day),
        button("Добавить исключение", () => {
          if (day.value) {
            cal.overrides[day.value] ??= [];
            draw();
          }
        })
      );
    }
    const name = input("text", "", () => {});
    row(
      host,
      field("Название календаря", name),
      button("Добавить календарь", () => {
        const k = name.value.trim();
        if (k && !Object.hasOwn(calendars, k)) {
          Object.defineProperty(calendars, k, {
            value: { weekly: [], overrides: {} },
            enumerable: true,
            configurable: true
          });
          draw();
        }
      })
    );
    host.append(el("h3", "Персонал участка"));
    p.crews.forEach((c, i) => {
      const count = input("number", c.count, (b) => {
        c.count = b.valueAsNumber;
      });
      count.min = "1";
      row(
        host,
        field(
          "Участок",
          input("text", c.area, (b) => {
            c.area = b.value;
          })
        ),
        field(
          "Роль",
          choice(
            [
              ["operator", "Оператор"],
              ["technician", "Наладчик"]
            ],
            c.role,
            (v) => {
              c.role = v;
            }
          )
        ),
        field("Численность", count),
        field(
          "Календарь",
          choice(
            Object.keys(calendars).map((k) => [k, k]),
            c.calendar,
            (v) => {
              c.calendar = v;
            }
          )
        ),
        button("Удалить", () => {
          p.crews.splice(i, 1);
          draw();
        })
      );
    });
    host.append(
      button("Добавить персонал", () => {
        p.crews.push({
          area: "shop",
          role: "operator",
          count: 1,
          calendar: Object.keys(calendars)[0] ?? ""
        });
        draw();
      }),
      el("h3", "График ТО")
    );
    for (const n of graph.nodes.filter((n) => n.kind === "machine")) {
      const group = box(n.name);
      host.append(group);
      const list = windows[n.id];
      list.forEach((w, i) => {
        const date = (key) => {
          const b = input("datetime-local", dateValue(epoch, w[key]), (b) => {
            w[key] = b.valueAsNumber - epoch;
          });
          b.step = "0.001";
          return b;
        };
        row(
          group,
          field("Начало ТО", date("start_ms")),
          field("Конец ТО", date("end_ms")),
          button("Удалить окно", () => {
            list.splice(i, 1);
            draw();
          })
        );
      });
      group.append(
        button("Добавить окно ТО", () => {
          const t = list.at(-1)?.end_ms ?? 0;
          list.push({ start_ms: t, end_ms: t + 3600000 });
          draw();
        })
      );
    }
    host.append(
      button("Сохранить календарь и график ТО", async () => {
        try {
          await save(p, windows);
        } catch (e) {
          error(String(e));
        }
      })
    );
    for (const d of host.querySelectorAll("details")) d.open = opened.has(d.firstChild.textContent);
  }
  draw();
}
