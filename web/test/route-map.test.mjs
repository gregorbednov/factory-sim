import test from "node:test";
import assert from "node:assert/strict";
import {arrowProduct, cardEndpoint, projectRoute, routeMapDiagnostic, routeViewEdit} from "../app/route-map.js";

const route = {
  id:"routes", steps:[{id:"source"}, {id:"consumer"}],
  links:[{id:"link", from:{step:"source", pair:0}, to:{step:"consumer", pair:0}}],
};

test("presentation combines executable steps and drafts without changing the executable route", () => {
  const view = {drafts:{operation:{id:"operation"}, source:{id:"source", conflicting:true}}};
  const projection = projectRoute(route, view);
  assert.deepEqual(projection.steps, [{id:"source"}, {id:"consumer"}, {id:"operation"}]);
  assert.deepEqual(route.steps.map(step => step.id), ["source", "consumer"]);
  assert.deepEqual(projection.links, route.links);
  assert.deepEqual(projectRoute(route, {}).steps, route.steps);
});

test("links draw only the explicitly attached visible instances of the matching step", () => {
  const link = route.links[0];
  const cards = new Map([
    ["a", {id:"a", step:"source"}], ["clone", {id:"clone", step:"source"}],
    ["b", {id:"b", step:"consumer"}],
  ]);
  const view = {attachments:{link:{from:"clone", to:"b"}}};
  assert.equal(cardEndpoint(link,"from",view,cards).id,"clone");
  assert.equal(cardEndpoint(link,"to",view,cards).id,"b");
  cards.delete("clone");
  assert.equal(cardEndpoint(link,"from",view,cards),undefined, "must not fall back to a visible clone");
  assert.equal(cardEndpoint(link,"from",{attachments:{link:{from:"b"}}},cards),undefined, "wrong logical step");
  assert.equal(cardEndpoint(link,"from",{},cards),undefined, "missing attachment");
});

test("many legacy routes are diagnostic-only and commands have a nested discriminator", () => {
  assert.equal(routeMapDiagnostic({routes:[]}), null);
  assert.equal(routeMapDiagnostic({routes:[route]}), null);
  assert.match(routeMapDiagnostic({routes:[route,route]}), /Редактирование маршрутов недоступно/);
  assert.deepEqual(routeViewEdit("sync"), {kind:"route_view", edit:{kind:"sync"}});
  assert.deepEqual(routeViewEdit("connect", {link:route.links[0], from_card:"clone", to_card:"b"}),
    {kind:"route_view", edit:{kind:"connect", link:route.links[0], from_card:"clone", to_card:"b"}});
});

test("each arrow uses its own blank or finished product, never the preceding operation input", () => {
  const details = new Map([
    ["lid", {material:{id:"stock", product:"machined-lid"}}],
    ["base", {material:{id:"stock", product:"machined-base"}}],
    ["turn", {operation:{}}], ["assemble", {operation:{assembly:true}}],
    ["exit", {material:{id:"out", product:"assembled-product"}}],
  ]);
  const links = [{id:"one", from:{step:"lid"}, to:{step:"turn"}, product:"machined-lid"}];
  const resolve = (from, to) => arrowProduct(details, links, {id:"new", from:{step:from}, to:{step:to}});
  assert.equal(resolve("base", "assemble").code, "machined-base");
  assert.equal(resolve("assemble", "exit").code, "assembled-product");
  assert.equal(resolve("turn", "assemble").code, undefined);
  assert.deepEqual(resolve("lid", "exit").conflict, ["machined-lid", "assembled-product"]);
});

test("other visits and pairs bind the local material, excluding the arrow being edited", () => {
  const blank = {id:"blank", name:"Крышка"};
  const details = new Map([
    ["source", {material:blank}], ["visit", {material:blank}],
    ["differentNode", {material:{...blank}}], ["turn", {operation:{}}],
  ]);
  const link = {id:"first", from:{step:"source", pair:0}, to:{step:"turn"}, product:"lid"};
  const resolve = step => arrowProduct(details, [link], {...link, id:"second", from:{step, pair:1}});
  assert.equal(resolve("visit").code, "lid");
  assert.equal(resolve("source").code, "lid");
  assert.equal(resolve("differentNode").code, undefined);
  assert.equal(arrowProduct(details, [link], link).code, undefined);
});
