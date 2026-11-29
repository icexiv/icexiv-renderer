import test from "node:test";
import assert from "node:assert/strict";
import {compileScene,entityScene,resolveSceneGraph} from "../web/scene-graph.js";

const horse={id:"mount",asset:{kind:"object",model:"mount.mdl",spec:{kind:"chara"}}};
const rider={id:"rider",asset:{kind:"actor",equipment:[]}};
const sword={id:"blade",asset:{kind:"weapon",model:"sword.mdl",main:"123"}};
const seat={parent:"mount",anchor:"named-seat",child:"rider"};
const grip={parent:"rider",anchor:"right-hand",child:"blade"};

test("single instances need no role or attachment",()=>{
  for (const e of [horse,rider,sword]) assert.doesNotThrow(()=>compileScene({entities:[e]},{}));
});
test("bone chains are resolved parent first, independent of entity/edge order",()=>{
  const scene={entities:[sword,rider,horse],attachments:[grip,seat]};
  assert.deepEqual(resolveSceneGraph(scene,{}).ordered.map(e=>e.id),["mount","rider","blade"]);
  const plan=compileScene(scene,{});
  assert.deepEqual(plan.instances.map(n=>n.asset),[horse.asset,rider.asset,sword.asset]);
  assert.deepEqual(plan.instances.map(n=>[n.link.parent,n.link.anchor]),[[undefined,undefined],["mount","named-seat"],["rider","right-hand"]]);
});
test("a wearable occupies its slot without changing the source actor",()=>{
  const piece={modelMain:"1",equipSlotCategory:4};
  const coat={id:"coat",asset:{kind:"equipment",piece}};
  const p=compileScene({entities:[rider,coat],attachments:[{parent:rider.id,child:coat.id,kind:"wear"}]},{});
  assert.deepEqual(p.instances[0].asset.equipment,[piece]);assert.deepEqual(rider.asset.equipment,[]);
});
test("reject dangling IDs, cycles and multiple owners; preserve independent roots",()=>{
  for (const edges of [[{...seat,parent:"missing"}],[seat,{...seat,parent:"rider",child:"mount"}],[seat,seat]])
    assert.throws(()=>compileScene({entities:[horse,rider],attachments:edges},{}));
  assert.ok(compileScene({entities:[horse,rider]},{}).instances.every(n=>!n.link.parent));
});
test("part alternatives do not become simultaneous instances",()=>{
  const scene=entityScene({parts:[{...sword.asset,id:"a"},{...sword.asset,id:"b",main:"42"}]});
  assert.equal(scene.entities.length,1);
  assert.equal(compileScene(scene,{part:"b"}).instances[0].asset.main,"42");
});
test("repeated assets keep per-instance variants and wearer slots",()=>{
  const variants=[{id:"a",asset:sword.asset},{id:"b",asset:{...sword.asset,main:"456"}}];
  const scene={entities:[{id:"left",variants},{id:"right",variants}]};
  assert.deepEqual(compileScene(scene,{variants:{left:"b",right:"a"}}).instances.map(n=>n.asset.main),["456","123"]);
});
