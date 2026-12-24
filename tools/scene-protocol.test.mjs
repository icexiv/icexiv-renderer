import test from "node:test";
import assert from "node:assert/strict";
import {readFile} from "node:fs/promises";
import init, {compile_scene_document} from "../pkg/icexiv_renderer.js";

await init({module_or_path: await readFile(new URL("../pkg/icexiv_renderer_bg.wasm", import.meta.url))});
const compile = (scene, selection) => JSON.parse(compile_scene_document(JSON.stringify(scene), JSON.stringify(selection)));

const horse={id:"mount",asset:{kind:"chara",model:"mount.mdl",modelId:1,baseId:1}};
const rider={id:"rider",asset:{kind:"actor",equipment:[],customize:Array(26).fill(0),sklb:"actor.sklb"}};
const sword={id:"blade",asset:{kind:"weapon",model:"sword.mdl",modelMain:"123",resident:true}};
const seat={parent:"mount",anchor:"named-seat",child:"rider"};
const grip={parent:"rider",anchor:"right-hand",child:"blade"};

test("single instances need no role or attachment",()=>{
  for (const e of [horse,rider,sword]) assert.doesNotThrow(()=>compile({entities:[e]},{}));
});
test("bone chains are resolved parent first, independent of entity/edge order",()=>{
  const scene={entities:[sword,rider,horse],attachments:[grip,seat]};
  const plan=compile(scene,{});
  assert.deepEqual(plan.instances.map(n=>n.asset),[horse.asset,rider.asset,sword.asset]);
  assert.deepEqual(plan.instances.map(n=>[n.link.parent,n.link.anchor]),[[undefined,undefined],["mount","named-seat"],["rider","right-hand"]]);
});
test("a wearable occupies its slot without changing the source actor",()=>{
  const piece={modelMain:"1",equipSlotCategory:4};
  const coat={id:"coat",asset:{kind:"equipment",...piece}};
  const p=compile({entities:[rider,coat],attachments:[{parent:rider.id,child:coat.id,kind:"wear"}]},{});
  assert.deepEqual(p.instances[0].asset.equipment,[piece]);assert.deepEqual(rider.asset.equipment,[]);
});
test("reject dangling IDs, cycles and multiple owners; preserve independent roots",()=>{
  for (const edges of [[{...seat,parent:"missing"}],[seat,{...seat,parent:"rider",child:"mount"}],[seat,seat]])
    assert.throws(()=>compile({entities:[horse,rider],attachments:edges},{}));
  assert.ok(compile({entities:[horse,rider]},{}).instances.every(n=>!n.link.parent));
});
test("a variant group defaults to its first asset and instantiates the selected asset",()=>{
  const scene={entities:[{id:"item",variants:[{id:"a",asset:sword.asset},{id:"b",asset:{...sword.asset,modelMain:"42"}}]}]};
  assert.equal(scene.entities.length,1);
  assert.deepEqual(compile(scene,{}).selectedVariants,{item:"a"});
  const selected=compile(scene,{variants:{item:"b"}});
  assert.deepEqual(selected.selectedVariants,{item:"b"});
  assert.equal(selected.instances.length,1);
  assert.equal(selected.instances[0].asset.modelMain,"42");
});
test("repeated assets keep per-instance variants and wearer slots",()=>{
  const variants=[{id:"a",asset:sword.asset},{id:"b",asset:{...sword.asset,modelMain:"456"}}];
  const scene={entities:[{id:"left",variants},{id:"right",variants}]};
  assert.deepEqual(compile(scene,{variants:{left:"b",right:"a"}}).instances.map(n=>n.asset.modelMain),["456","123"]);
});

test("the WASM wire format preserves flattened asset recipes, actor rigs, and default weapon residents", () => {
  const actor = {...rider, asset: {...rider.asset, poseSklb: "retarget.sklb"}};
  const chocobo = {id: "chocobo", asset: {kind: "chocobo", model: "bird.mdl",
    headId: 2, bodyVariant: 7, feetId: 42}};
  const {resident, ...asset} = sword.asset;
  const result = compile({entities: [actor, chocobo, {...sword, asset}]});
  assert.equal(result.instances[0].asset.poseSklb, "retarget.sklb");
  assert.deepEqual(result.instances[1].asset, chocobo.asset);
  assert.equal(result.instances[2].asset.resident, true);
});

test("visor targets and raw emissive channels round trip per entity", () => {
  const optics = {visorEnabled: true, dynamicEmissiveMultiplier: [0.5, 1, 2, 0.25]};
  const [head, other] = compile({entities: [{...rider, optics}, sword]}, {}).instances;
  assert.equal(head.optics.visorEnabled, true);
  assert.deepEqual(head.optics.dynamicEmissiveMultiplier, optics.dynamicEmissiveMultiplier);
  assert.equal(other.optics, undefined);
});

test("instance optics survive compilation without changing default entities", () => {
  const optics = {
    rainWetness: 0.5, visorEnabled: true, probeMode: "world",
    raceId: 3, waterlineEnabled: true, waterlineHeight: -0.25,
    waterWetness: 1, overrideWetness: true, wetnessScale: 2, modelScale: 0.5,
    cameraLight: [0.25, 0.5, 0.75, 1], cameraLightOffset: [0, 0.125, 0],
    combatStatus: {kind:"hitFlash",strength:0.75,color:[1,0.5,0]}, irisSphereGain: 0.25, irisSphereInverseRotation: true, furCompositeAlpha: 0.5,
  };
  const [actor, weapon] = compile({entities: [{...rider, optics}, sword]}, {}).instances;
  for (const [key, value] of Object.entries(optics)) {
    assert.deepEqual(actor.optics[key], value, key);
  }
  assert.deepEqual(actor.optics.dynamicEmissiveMultiplier, [1, 1, 1, 1]);
  assert.equal(weapon.optics, undefined);
  for (const kind of ["frozen", "petrified", "stealth", "metallize"]) {
    const combatStatus = {kind, strength: 0.5};
    const [instance] = compile({entities:[{...rider, optics:{combatStatus}}]}, {}).instances;
    assert.deepEqual(instance.optics.combatStatus, combatStatus);
  }
});

test("scene environment retains independent probe calibration through WASM", () => {
  for (const mode of ["procedural", "retailStudio", "worldProbe", "custom"]) {
    const probe = {mode, probeSpecularIntensity: 2, probeExposureScale: 0.75, probeRotationY: -0.5,
      probeMipBias: 1.25, probeAmbientBias: 0, probeReplaceBlend: 1, probeBlend: null,
      position: [1,2,3], lvb:null, paths:["a.tex", "b.tex"]};
    const environment = {probe, background:{mode:"studio", color:"#252c31"}, lighting:{yaw:0,key:1,ambient:1}};
    assert.deepEqual(compile({entities:[horse], environment}, {}).environment, environment);
    const point = {type:"point", position:[1,2,3], color:[4,1,0], radius:6};
    const spot = {...point, type:"spot", direction:[0,-1,0], innerCone:0.25, outerCone:0.5, shadowSlot:3};
    const scene = {entities:[horse], environment};
    environment.lighting.localLights = [...Array(15).fill(point),spot];
    assert.deepEqual(compile(scene, {}).environment, environment);
    for (const invalid of [Array(17).fill(point), [spot,spot], [{...spot,outerCone:0.125}],
                            [{...spot,direction:[0,0,0]}], [{...point,shadowSlot:4}]]) {
      environment.lighting.localLights = invalid;
      assert.throws(() => compile(scene, {}));
    }
  }
});
