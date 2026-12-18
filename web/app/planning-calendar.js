const { weeklyMinutes, maintenanceLength } = await import("./planning-inputs.js" + new URL(import.meta.url).search);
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
const defaultShift = () => ({days:[1,2,3,4,5], start_minute:480, end_minute:960});
function block(parent, cls, ...children) {
  const d = el("div");
  d.className = cls;
  d.append(...children);
  parent.append(d);
  return d;
}
function remove(label, fn) {
  const b=button("×",fn);
  b.className="calendar-remove";
  b.title=label;
  b.setAttribute("aria-label",label);
  return b;
}
function clock(range, key, end) {
  const box=input("time",hhmm(range[key]%1440),b=>{
    if(!b.value)return;
    const min=b.valueAsNumber/60000;
    range[key]=end && !min ? 1440 : min;
  });
  box.required=true;
  box.setAttribute("aria-label",end?"Конец":"Начало");
  return box;
}
function shifts(host, rows, weekly, update) {
  rows.forEach((s,index)=>{
    const line=block(host,"shift-line");
    const controls=block(line,"actions",el("strong","Смена "+(index+1)));
    if(weekly) {
      const days=block(controls,"calendar-days");
      week.forEach((label,i)=>{
        const on=!s.days?.length || s.days.includes(i+1);
        const day=button(label,()=>{
          const selected=new Set(s.days?.length?s.days:[1,2,3,4,5,6,7]);
          if(on)selected.delete(i+1);else selected.add(i+1);
          if(!selected.size)return;
          s.days=[...selected].sort();
          update();
        });
        day.setAttribute("aria-pressed",String(on));
        days.append(day);
      });
    }
    controls.append(clock(s,"start_minute",false),el("span","–"),clock(s,"end_minute",true));
    if(s.end_minute<s.start_minute)controls.append(el("small","+1 день"));
    controls.append(remove("Удалить смену",()=>{rows.splice(index,1); update();}));
    for(const [i,period] of (s.breaks??[]).entries()){
      block(line,"actions shift-pause",el("span","Перерыв"),clock(period,0,false),el("span","–"),clock(period,1,true),
        remove("Удалить перерыв",()=>{s.breaks.splice(i,1);update();}));
    }
    line.append(button("+ Перерыв",()=>{
      const length=(s.end_minute-s.start_minute+1440)%1440 || 1440;
      let best=0, gap=0, start=0;
      for (let i=0; i<length; i++) {
        const m=(s.start_minute+i)%1440;
        const paused=(s.breaks??[]).some(([a,b])=>a<b ? a<=m && m<b : m>=a || m<b);
        gap=paused ? 0 : gap+1;
        if(gap>best) {best=gap; start=s.start_minute+i+1-gap;}
      }
      if (best<2) return;
      const span=Math.min(60,Math.floor(best/2)), a=start+Math.floor((best-span)/2);
      (s.breaks??=[]).push([a%1440,(a+span)%1440]);
      update();
    }));
  });
  host.append(button("+ Добавить смену",()=>{
    rows.push({...defaultShift(),...(!weekly?{days:[]}: {})});
    update();
  }));
}
function weekStrip(parent,cal) {
  const minutes=weeklyMinutes(cal);
  const total=minutes.reduce((a,b)=>a+b,0);
  block(parent,"actions calendar-total",el("strong","Рабочая неделя"),el("span",Math.floor(total/60)+" ч "+total%60+" мин"));
  const strip=block(parent,"calendar-strip");
  week.forEach((name,i)=>{
    const day=minutes.slice(i*1440,(i+1)*1440);
    const n=day.reduce((x,y)=>x+y,0);
    const column=block(strip,"",el("span",name));
    const track=block(column,"day-track");
    for(let m=0;m<1440;) {
      if(!day[m]){m++;continue;}
      const start=m;
      while(m<1440 && day[m])m++;
      const interval=el("span");
      interval.style.left=start/14.4+"%";
      interval.style.width=(m-start)/14.4+"%";
      interval.title=hhmm(start)+" – "+hhmm(m);
      track.append(interval);
    }
    column.append(el("small",n?hhmm(n):"—"));
  });
}
export function calendarEditor({host, model, epoch, save, importStaff, error}) {
  const graph=model.technology;
  if(!graph)return;
  const p=structuredClone(graph.workplace??{
    clock:{calendars:{"24/7":{weekly:[{days:[],start_minute:0,end_minute:1440}],overrides:{}}}},
    crews:["operator","technician"].map(role=>({area:"shop",role,count:1,calendar:"24/7"}))
  });
  p.clock.start=dateValue(epoch,0);
  const calendars=p.clock.calendars;
  const machines=graph.nodes.filter(n=>["machine","assembly"].includes(n.kind));
  const windows=Object.fromEntries(machines.map(n=>[n.id,structuredClone(n.maintenance??[])]));
  const recurring=Object.fromEntries(machines.map(n=>[n.id,n.work?.maintenance_calendar??""]));
  const state=host.calendarView??={page:0};
  async function update() {
    try {
      if([...host.querySelectorAll("input:invalid")].some(i=>!i.reportValidity()))return;
      if(Object.values(windows).flat().some(w=>!Number.isSafeInteger(w.start_ms)||!Number.isSafeInteger(w.end_ms)||w.start_ms<0||w.end_ms<=w.start_ms))
        throw Error("Проверьте начало и окончание ТО");
      await save(p,windows,recurring);
    } catch(e) {error(String(e));draw();}
  }
  function draw(){
    host.replaceChildren();
    const top=block(host,"actions calendar-nav");
    for(const [i,label] of ["Графики смен","Персонал","Обслуживание"].entries()){
      const item=button(label,()=>{state.page=i;draw();});
      item.setAttribute("aria-pressed",String(state.page===i));
      top.append(item);
    }
    top.append(button("Загрузить со стенда",importStaff));
    const body=block(host,"calendar-content");
    body.addEventListener("change",e=>{
      if(!e.target.closest(".calendar-local"))update();
    });
    const names=Object.keys(calendars);
    if(!names.includes(state.name))state.name=names[0];
    if(state.page===0){
      const title=input("text","",()=>{});
      title.placeholder="Название графика";
      title.setAttribute("aria-label","Название календаря");
      const create=button("+ Создать",()=>{
        const key=title.value.trim();
        if(!key || Object.hasOwn(calendars,key))return;
        Object.defineProperty(calendars,key,{value:{weekly:[defaultShift()],overrides:{}},enumerable:true,configurable:true});
        state.name=key;update();
      });
      const pick=choice(names.map(n=>[n,n]),state.name,n=>{state.name=n;draw();});
      pick.setAttribute("aria-label","Календарь");
      block(body,"actions calendar-local",el("span","Календарь"),pick,title,create);
      const cal=calendars[state.name];
      if(!cal)return;
      const cols=block(body,"calendar-columns");
      const main=block(cols,"calendar-panel");
      weekStrip(main,cal);
      shifts(main,cal.weekly,true,update);
      const dates=block(cols,"calendar-panel",el("strong","Исключения по датам"),
        el("p","В выходной смен нет. Для особого графика добавьте смену."));
      const date=input("date","",()=>{});
      date.setAttribute("aria-label","Дата исключения");
      cal.overrides??={};
      block(dates,"actions calendar-local",date,button("+ Исключение",()=>{
        if(date.value){cal.overrides[date.value]??=[];update();}
      }));
      for(const [d,times] of Object.entries(cal.overrides)){
        block(dates,"actions exception-heading",el("strong",d.split("-").reverse().join(".")),el("span",times.length?"Особые смены":"Выходной"),
          remove("Вернуть обычный график",()=>{delete cal.overrides[d];update();}));
        shifts(dates,times,false,update);
      }
    } else if(state.page===1) {
      const staff=block(body,"calendar-panel",el("strong","Персонал по участкам"));
      p.crews.forEach((c,i)=>{
        const count=input("number",c.count,b=>{c.count=b.valueAsNumber;});
        count.min=1;count.max=1000;count.required=true;
        row(staff,field("Участок",input("text",c.area,b=>{c.area=b.value;})),
          field("Роль",choice([["operator","Оператор"],["technician","Наладчик"]],c.role,v=>{c.role=v;})),
          field("Численность",count),field("График",choice(names.map(k=>[k,k]),c.calendar,v=>{c.calendar=v;})),
          remove("Удалить",()=>{p.crews.splice(i,1);update();}));
      });
      staff.append(button("+ Добавить персонал",()=>{p.crews.push({area:"shop",role:"operator",count:1,calendar:state.name});update();}));
    } else {
      const section=block(body,"calendar-panel",el("strong","Окна ТО"));
      if(!machines.length){section.append(el("p","Добавьте оборудование на схему."));return;}
      const node=machines.find(n=>n.id===state.machine)??machines[0];
      const list=windows[node.id];
      const machine=choice(machines.map(n=>[n.id,n.name+" · "+windows[n.id].length]),node.id,id=>{state.machine=id;draw();});
      machine.className="calendar-local";
      row(section,field("Оборудование",machine),field("Повторяющееся ТО",choice([["","Нет"],...names.map(k=>[k,k])],recurring[node.id],v=>{recurring[node.id]=v;})));
      if(!list.length)section.append(el("p","Разовых окон нет"));
      list.forEach((w,i)=>{
        const date=key=>{
          const b=input("datetime-local",dateValue(epoch,w[key]),b=>{w[key]=b.valueAsNumber-epoch;});
          b.step="0.001";b.required=true;
          return b;
        };
        const start=date("start_ms"),end=date("end_ms");
        row(section,field("Начало ТО",start),field("Конец ТО",end),maintenanceLength(p.clock,w,start,end,epoch),
          remove("Удалить окно",()=>{list.splice(i,1);update();}));
      });
      section.append(button("+ Добавить окно ТО",()=>{
        const from=Math.max(0,...list.map(w=>w.end_ms));
        list.push({start_ms:from,end_ms:from+3600000});update();
      }));
    }
  }
  draw();
}
