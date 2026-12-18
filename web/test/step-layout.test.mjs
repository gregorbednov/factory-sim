import test from "node:test";
import assert from "node:assert/strict";

import {cardWidth, cardHeight, newStep, importSteps} from "../app/network-editor.js";

// Placement works on measured card heights: the caller hands over the height the
// browser reported for the painted card, and renderNetwork measures it through a
// hidden probe of the very same element. These tests therefore feed heights
// explicitly and never derive them from the title text. The values below are the
// heights web/test/route-import.html reports for web/app/production.css.
const plainHeight = 62;
const longTitleHeight = 230;
const eightPairSourceHeight = 244;

const heights = {height: step => step.height};
// The height is a property of the painted card, so a card that was never in the
// map still has one; it is looked up by content instead of by id.
const byContent = map => ({height: step =>
  map.get(step.target.kind + ":" + step.target.id) ?? plainHeight});

const slot = (column, row) => [20 + column*315, 20 + row*170];
const card = (id, kind, target, position, height = plainHeight, extra = {}) =>
  ({id, target:{kind, id:target}, pairs:1, position, height, ...extra});

const rectangle = item => {
  const [left, top] = item.position;
  return {left, top, right:left + cardWidth, bottom:top + item.height};
};

const clash = (a, b) => {
  const [one, other] = [rectangle(a), rectangle(b)];
  return one.left < other.right && other.left < one.right
    && one.top < other.bottom && other.top < one.bottom;
};

function assertNoClash(cards, added) {
  for (const other of cards) {
    assert.ok(!clash(added, other),
      `card ${added.id} ${JSON.stringify(added.position)} overlaps ${other.id} ${JSON.stringify(other.position)}`);
  }
}

test("a source with eight port pairs keeps the row below it free", () => {
  const source = card("step-1", "source", "in-1", slot(0, 0), eightPairSourceHeight, {pairs:8});
  const steps = [source,
    card("step-2", "operation", "op-1", slot(1, 0)),
    card("step-3", "operation", "op-2", slot(2, 0)),
    card("step-4", "operation", "op-3", slot(3, 0))];
  // A 62px card would leave the slot below the source free; 244px must not.
  assert.ok(clash(card("naive", "operation", "op-4", slot(0, 1), plainHeight), source),
    "counting slots would place the next card on top of the tall source");
  const added = newStep("operation", "op-4", steps, heights);
  assertNoClash(steps, {...added, height:plainHeight});
  assert.notDeepEqual(added.position, slot(0, 1));
  assert.deepEqual(added.position, slot(1, 1));
});

test("a long title measured by the browser reserves room for the cards after it", () => {
  const targets = [1, 2, 3, 4, 5, 6, 7, 8].map(index => ({kind:"operation", id:`op-${index}`}));
  const imported = importSteps([], targets, byContent(new Map([["operation:op-4", longTitleHeight]])));
  assert.equal(imported.length, 8);
  assert.deepEqual(imported[3].position, slot(3, 0), "the long title lands in column 3 of the first row");
  const height = step => step.target.id === "op-4" ? longTitleHeight : plainHeight;
  for (const [index, added] of imported.entries()) {
    assertNoClash(imported.slice(0, index).map(item => ({id:item.id, position:item.position, height:height(item)})),
      {...added, height:height(added)});
  }
  // The card under the long title must not be pushed into its own footprint.
  const below = imported.find(item => item.position[0] === slot(3, 0)[0] && item.position[1] > 20);
  assert.equal(below, undefined, "no card is stacked inside the tall column-3 card");
  assert.deepEqual(imported[7].position, slot(0, 2), "the blocked slot sends the last card to the next free row");
});

test("a deleted card frees its slot for the next added card", () => {
  const row = [0, 1, 2, 3].map(column =>
    card(`step-${column + 1}`, "operation", `op-${column + 1}`, slot(column, 0)));
  const remaining = row.filter(item => item.id !== "step-1");
  // Counting the remaining cards points at column 3, which is still occupied.
  const counted = card("naive", "operation", "op-9",
    [20 + remaining.length%4*315, 20 + Math.floor(remaining.length/4)*170]);
  assert.ok(clash(counted, remaining[2]), "the counting formula is expected to collide");
  const added = newStep("operation", "op-9", remaining, heights);
  assertNoClash(remaining, {...added, height:plainHeight});
  assert.deepEqual(added.position, slot(0, 0));
});

test("a card moved by hand keeps its place and the next card goes to a free slot", () => {
  const moved = card("step-2", "operation", "op-2", [990, 30]);
  const steps = [card("step-1", "operation", "op-1", slot(0, 0)),
    card("step-3", "operation", "op-3", slot(1, 0)), moved];
  const added = newStep("operation", "op-4", steps, heights);
  assertNoClash(steps, {...added, height:plainHeight});
  assert.deepEqual(added.position, slot(2, 0));
  assert.deepEqual(moved.position, [990, 30], "existing positions must stay untouched");
  assert.deepEqual(steps[0].position, slot(0, 0));
});

test("a partially covering off-grid card pushes the new card away", () => {
  const offGrid = card("step-1", "operation", "op-1", [300, 30], 62, {pairs:3});
  const added = newStep("operation", "op-2", [offGrid], heights);
  assertNoClash([offGrid], {...added, height:plainHeight});
  assert.deepEqual(added.position, slot(0, 0));
  const second = newStep("operation", "op-3", [offGrid, added], heights);
  assertNoClash([offGrid, {...added, height:plainHeight}], {...second, height:plainHeight});
  assert.notDeepEqual(second.position, slot(1, 0));
});

test("a measured card height wins over any estimate", () => {
  const steps = [card("step-1", "operation", "op-1", slot(0, 0), 400),
    card("step-2", "operation", "op-2", slot(1, 0)),
    card("step-3", "operation", "op-3", slot(2, 0)),
    card("step-4", "operation", "op-4", slot(3, 0))];
  const added = newStep("operation", "op-5", steps, heights);
  assertNoClash(steps, {...added, height:plainHeight});
  assert.notDeepEqual(added.position, slot(0, 1));
  assert.deepEqual(added.position, slot(1, 1));
});

test("without any layout a card reports its lower bound", () => {
  // The map always measures; this branch only keeps placement sane when no layout
  // is available at all. It is a lower bound, never the height used for layout.
  assert.equal(cardHeight({pairs:1}, {}), 62);
  assert.equal(cardHeight({pairs:8}, {}), 244);
  assert.equal(cardHeight({pairs:8}, {height:() => 0}), 244);
  assert.equal(cardHeight({pairs:1}, {height:() => 120}), 120);
});

test("successive additions never reuse an occupied slot", () => {
  const steps = [];
  for (let index = 1; index <= 9; index++) {
    const added = {...newStep("operation", `op-${index}`, steps, heights), height:plainHeight};
    assertNoClash(steps, added);
    steps.push(added);
  }
  assert.equal(new Set(steps.map(item => item.position.join(","))).size, steps.length);
});

test("import keeps existing cards and links and adds only missing targets", () => {
  const steps = [
    card("step-1", "source", "in-1", slot(0, 0), 88, {pairs:2}),
    card("step-2", "operation", "op-1", slot(3, 0)),
  ];
  const links = [{id:"flow-1", from:{step:"step-1", pair:0}, to:{step:"step-2", pair:0}, product:"part", quantity:1}];
  const route = {id:"map-1", name:"Карта", releases:1, interval_ms:0, steps, links};
  const targets = [
    {kind:"source", id:"in-1"},
    {kind:"operation", id:"op-1"},
    {kind:"operation", id:"op-2"},
    {kind:"sink", id:"out-1"},
  ];
  const imported = importSteps(route.steps, targets, heights);
  assert.equal(imported.length, 4);
  assert.deepEqual(imported.slice(0, 2), steps, "existing cards keep identity, positions and pairs");
  assert.deepEqual(imported.map(item => item.target.kind + ":" + item.target.id),
    ["source:in-1", "operation:op-1", "operation:op-2", "sink:out-1"]);
  assert.equal(new Set(imported.map(item => item.id)).size, imported.length);
  assert.equal(new Set(imported.map(item => item.target.kind + ":" + item.target.id)).size, imported.length);
  for (const [index, added] of imported.entries()) {
    assertNoClash(imported.slice(0, index).map(item => ({id:item.id, position:item.position, height:item.height ?? plainHeight})),
      {...added, height:added.height ?? plainHeight});
  }
  assert.deepEqual(route.links, links, "import must not touch transfers");
  const repeated = importSteps(imported, targets, heights);
  assert.equal(repeated.length, imported.length, "a repeated import adds nothing");
  assert.deepEqual(repeated.map(item => item.id), imported.map(item => item.id),
    "a repeated import renumbers nothing");
  assert.deepEqual(imported.map(item => item.id), ["step-1", "step-2", "step-3", "step-4"]);
});
