import test from "node:test";
import assert from "node:assert/strict";
import { durationUnits } from "../app/planning-inputs.js";

test("work units are only offered for saved nonempty shifts", () => {
  const fixed = [1, 1000, 60000, 3600000, 86400000, 604800000];
  assert.deepEqual(
    durationUnits().map((u) => u.ms),
    fixed
  );
  assert.deepEqual(
    durationUnits({ calendars: { shop: { weekly: [] } } }).map((u) => u.ms),
    fixed
  );
});

test("the working week is a union, including Sunday overnight wrap", () => {
  const shop = {
    weekly: [
      { days: [7], start_minute: 1320, end_minute: 360 },
      { days: [1], start_minute: 300, end_minute: 780 }
    ],
    overrides: { "2026-01-05": [] }
  };
  const units = durationUnits({ calendars: { shop } });
  assert.deepEqual(
    units.slice(6).map((u) => u.ms / 3600000),
    [8, 8, 15]
  );
  assert.match(units[8].label, /shop/);
});

test("breaks are subtracted once, including midnight and overlapping shifts", () => {
  const clock = {calendars:{Цех:{weekly:[
    {days:[7],start_minute:1320,end_minute:360,breaks:[[1410,30]]},
    {days:[1],start_minute:0,end_minute:60}
  ]}}};
  assert.deepEqual(durationUnits(clock).slice(6).map(u=>[u.key,u.ms/3600000]),[
    ["shift:0:Цех",7],["shift:1:Цех",1],["week:Цех",7.5]
  ]);
});

test("operation labels keep the chosen unit even when another unit is shorter", async()=>{
  const {formatDuration}=await import("../app/planning-inputs.js");
  assert.equal(formatDuration(3600000,"min"),"60 мин");
  assert.equal(formatDuration(3600000,"h"),"1 ч");
  assert.equal(formatDuration(3600000,""),"1 ч");
});

test("elapsed time across a weekend does not inflate the displayed shift count", async () => {
  const {formatDuration}=await import("../app/planning-inputs.js");
  const clock={calendars:{Цех:{weekly:[{days:[1,2,3,4,5],start_minute:480,end_minute:960}]}}};
  assert.equal(formatDuration(76*3600000,"",clock,{unit:"shift:0:Цех",amount:1.5}),"1,5 смены");
  assert.equal(formatDuration(160*3600000,"",clock,{unit:"week:Цех",amount:1}),"1 раб. нед.");
});
