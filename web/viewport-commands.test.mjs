import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

// Minimal browser/DOM harness to exercise IcexivViewport command protocols in Node.
function installDomGlobals() {
  const registered = new Map();
  class FakeEvent extends Event {
    constructor(type, init = {}) {
      super(type, init);
      this.detail = init.detail;
    }
  }
  class FakeCanvas {
    getBoundingClientRect() { return { width: 320, height: 240 }; }
    addEventListener() {}
    transferControlToOffscreen() { return { width: 320, height: 240 }; }
    setPointerCapture() {}
    hasPointerCapture() { return false; }
    cloneNode() { return new FakeCanvas(); }
    replaceWith() {}
  }
  class FakeHTMLElement extends EventTarget {
    style = { setProperty() {}, removeProperty() {} };
    hidden = false;
    attachShadow() {
      const canvas = new FakeCanvas();
      this.shadowRoot = {
        innerHTML: "",
        querySelector: (sel) => (sel === "canvas" ? canvas : null),
      };
      return this.shadowRoot;
    }
    setAttribute() {}
    removeAttribute() {}
  }

  let workerFactory = null;
  class FakeWorker {
    constructor(url, opts) {
      this.url = String(url);
      this.opts = opts;
      this.onmessage = null;
      this.onerror = null;
      this.terminated = false;
      this.handler = workerFactory(this);
    }
    postMessage(msg) {
      queueMicrotask(() => this.handler(msg));
    }
    terminate() { this.terminated = true; }
  }

  globalThis.HTMLElement = FakeHTMLElement;
  globalThis.CustomEvent = FakeEvent;
  globalThis.Worker = FakeWorker;
  globalThis.customElements = {
    get: (name) => registered.get(name),
    define: (name, ctor) => registered.set(name, ctor),
  };
  globalThis.ResizeObserver = class { observe() {} disconnect() {} };
  globalThis.IntersectionObserver = class { observe() {} disconnect() {} };
  globalThis.devicePixelRatio = 1;
  globalThis.window = { addEventListener() {}, removeEventListener() {} };
  globalThis.document = { hidden: false, addEventListener() {}, removeEventListener() {} };
  globalThis.requestAnimationFrame = () => 1;
  globalThis.cancelAnimationFrame = () => {};

  return {
    setWorkerFactory(fn) { workerFactory = fn; },
  };
}

const dom = installDomGlobals();
const { IcexivViewport } = await import("./icexiv-viewport.js");

function createMockWorker({ onSetActorClip, onSelectAnimation, onSetAttributeVisible, onFrame } = {}) {
  const sent = [];
  let nextBatchId = 1;
  const batchWaiters = new Map();

  dom.setWorkerFactory((worker) => (msg) => {
    if (msg.resourceBatch !== undefined) {
      const waiter = batchWaiters.get(msg.resourceBatch);
      if (waiter) {
        batchWaiters.delete(msg.resourceBatch);
        if (msg.error) waiter.reject(msg.error);
        else waiter.resolve(msg.values);
      }
      return;
    }
    sent.push(msg);
    const reply = (value) => worker.onmessage?.({ data: { id: msg.id, value } });
    const fail = (error) => worker.onmessage?.({ data: { id: msg.id, error } });
    const readBatch = (group, requests) => new Promise((resolve, reject) => {
      const batch = nextBatchId++;
      batchWaiters.set(batch, { resolve, reject });
      worker.onmessage?.({ data: { readBatch: { id: msg.id, batch, group, requests } } });
    });

    switch (msg.type) {
      case "renderCapabilities":
        reply({ version: 1, settings: [{ id: "msaa", default: 4, type: "enum", runtimeSwitchable: true, getter: "msaaSamples", setter: "setMsaaSamples", values: [{ value: 1, label: "1x" }, { value: 4, label: "4x" }] }] });
        break;
      case "openScene":
        reply(undefined);
        break;
      case "compileScene":
        reply({
          instances: [
            {
              id: "wearer",
              asset: { kind: "actor", sklb: "chara/human/c1401/skeleton/base/b0001/skl_c1401b0001.sklb", customize: new Array(26).fill(0), equipment: [] },
              link: { id: "wearer", rigidAnchor: false, parentClock: false },
            },
            {
              id: "item",
              asset: { kind: "weapon", modelMain: "1", hiddenAttributes: ["atr_arrow"] },
              link: { id: "item", parent: "wearer", anchor: "j_buki_sebo_r", rigidAnchor: false, parentClock: false },
            },
          ],
          variants: {},
          selectedVariants: {},
          aliases: { chest: "wearer" },
        });
        break;
      case "applyScene":
        reply({
          animations: {
            wearer: { record: "cbnm_id0", clips: [{ name: "cbnm_id0", duration: 2.0 }] },
            item: {
              record: "cbnw_id0",
              clips: [
                { name: "cbnw_id0", duration: 0.5 },
                { name: "cbbw_activ", duration: 1.0 },
                { name: "cbbw_id0", duration: 8.0 },
              ],
            },
          },
          residents: [],
          warnings: [],
        });
        break;
      case "setTransport":
        reply(undefined);
        break;
      case "frame":
        reply(onFrame ? onFrame(msg) : { standaloneTime: 0 });
        break;
      case "setAttributeVisible":
        Promise.resolve(onSetAttributeVisible?.(msg)).then(reply, (e) => fail(String(e)));
        break;
      case "selectAnimation":
        Promise.resolve(onSelectAnimation ? onSelectAnimation(msg) : [[msg.entity, msg.introRecord ?? msg.record]])
          .then(reply, (e) => fail(String(e)));
        break;
      case "setActorClip":
        Promise.resolve(onSetActorClip ? onSetActorClip(msg, readBatch) : {
          applied: true,
          playback: { record: msg.intro?.record ?? msg.record ?? "0", clips: [{ name: msg.intro?.record ?? msg.record ?? "0", duration: 1.5 }] },
          loopRecord: msg.record ?? "0",
          loopDuration: 2.5,
          hasIntro: Boolean(msg.intro),
        }).then(reply, (e) => fail(String(e)));
        break;
      default:
        reply(null);
    }
  });

  return { sent };
}

test("effect-worker routes setAttributeVisible and setActorClip commands", () => {
  const workerSource = readFileSync(new URL("./effect-worker.js", import.meta.url), "utf8");
  assert.match(workerSource, /"setAttributeVisible"/);
  assert.match(workerSource, /case\s+"setActorClip"\s*:/);
  assert.match(workerSource, /remoteResources\(m\.id,\s*"actorClip"\)/);
});

test("setVisor routes smooth and immediate toggles to the same actor", async () => {
  const {sent} = createMockWorker();
  const viewport = new IcexivViewport();
  const source = { read: async () => new Uint8Array([1]) };
  await viewport.loadScene({entities: [{id: "wearer", asset: {kind: "actor", customize: [], equipment: [], sklb: "skl"}}]}, {source});
  await viewport.setVisor("chest", true);
  await viewport.setVisor("wearer", false, true);
  assert.deepEqual(sent.filter(m => m.type === "setVisor").map(m => [m.entity,m.enabled,m.immediate]),
    [["wearer",true,false],["wearer",false,true]]);
  assert.match(readFileSync(new URL("./effect-worker.js", import.meta.url), "utf8"), /"setVisor"/);
  viewport.dispose();
});

test("setAttributeVisible validates input, resolves aliases, and dispatches command", async () => {
  const received = [];
  createMockWorker({
    onSetAttributeVisible: (msg) => { received.push(msg); return null; },
  });
  const viewport = new IcexivViewport();
  const source = { read: async () => new Uint8Array([1]) };
  await viewport.loadScene({ entities: [{ id: "wearer", asset: { kind: "actor", customize: [], equipment: [], sklb: "skl" } }] }, { source });

  await assert.rejects(() => viewport.setAttributeVisible("item", "", false), /non-empty attribute name/);
  await viewport.setAttributeVisible("item", "atr_arrow", false);
  await viewport.setAttributeVisible("chest", "atr_arrow", true);

  assert.equal(received.length, 2);
  assert.deepEqual(
    { entity: received[0].entity, attribute: received[0].attribute, visible: received[0].visible },
    { entity: "item", attribute: "atr_arrow", visible: false },
  );
  assert.deepEqual(
    { entity: received[1].entity, attribute: received[1].attribute, visible: received[1].visible },
    { entity: "wearer", attribute: "atr_arrow", visible: true },
  );
  viewport.dispose();
});

test("setActorClip updates playback, handles rapid switch races via generation + abort, and syncs intro->loop transition", async () => {
  let frameTransition = null;
  const clipCalls = [];
  let releaseFirstFetch;
  const firstFetchBlocked = new Promise((resolve) => { releaseFirstFetch = resolve; });
  const abortedPaths = [];
  const readRoots = [];

  createMockWorker({
    onSetActorClip: async (msg, readBatch) => {
      clipCalls.push(msg);
      let values;
      try {
        values = await readBatch("actorClip/" + msg.entity, [{ path: msg.pap, optional: false }]);
      } catch (err) {
        if (err?.cancelled) return { applied: false };
        throw err;
      }
      if (values[0]?.cancelled) return { applied: false };
      const activeName = msg.intro ? msg.intro.record : msg.record;
      const activeDur = msg.intro ? 1.2 : 2.8;
      return {
        applied: true,
        playback: { record: activeName, clips: [{ name: activeName, duration: activeDur }] },
        loopRecord: msg.record,
        loopDuration: 2.8,
        hasIntro: Boolean(msg.intro),
      };
    },
    onFrame: () => {
      const tr = frameTransition;
      frameTransition = null;
      return tr ? { standaloneTime: 0.02, transitions: tr } : { standaloneTime: 0 };
    },
  });

  const viewport = new IcexivViewport();
  const source = {
    identityFor: (root) => root,
    read: async (path, { root, signal }) => {
      readRoots.push({ path, root });
      if (path.includes("slow_pose")) {
        return await new Promise((resolve, reject) => {
          const onAbort = () => {
            abortedPaths.push(path);
            const err = new Error("aborted");
            err.name = "AbortError";
            reject(err);
          };
          signal.addEventListener("abort", onAbort, { once: true });
          firstFetchBlocked.then(() => {
            signal.removeEventListener("abort", onAbort);
            resolve(new Uint8Array([9]));
          });
        });
      }
      return new Uint8Array([1, 2, 3]);
    },
  };

  await viewport.loadScene({ entities: [{ id: "wearer", asset: { kind: "actor", customize: [], equipment: [], sklb: "skl" } }] }, { source });

  // Fire two rapid clip switches: slow_pose (#1) then b_pose01 (#2 with intro).
  const p1 = viewport.setActorClip("wearer", {
    pap: "chara/human/c0101/animation/a0001/bt_common/emote/slow_pose.pap",
    record: "cbem_pose01_2lp",
  });
  // Allow p1 to reach source.read before superseding with p2.
  await new Promise((r) => setTimeout(r, 10));
  const p2 = viewport.setActorClip("wearer", {
    pap: "chara/human/c0801/animation/a0001/bt_2ff_emp/emote/b_pose01_loop.pap",
    poseSklb: "chara/human/c0801/skeleton/base/b0001/skl_c0801b0001.sklb",
    record: "cbbm_pose01_2lp",
    intro: {
      pap: "chara/human/c0801/animation/a0001/bt_2ff_emp/emote/b_pose01_start.pap",
      poseSklb: "chara/human/c0801/skeleton/base/b0001/skl_c0801b0001.sklb",
      record: "cbbm_pose01_1",
    },
  });
  releaseFirstFetch();

  const [res1, res2] = await Promise.all([p1, p2]);
  assert.equal(res1.applied, false);
  assert.equal(res2.applied, true);
  assert.deepEqual(abortedPaths, ["chara/human/c0101/animation/a0001/bt_common/emote/slow_pose.pap"]);
  assert.equal(clipCalls[0].generation, 1);
  assert.equal(clipCalls[1].generation, 2);
  // Actor clip reads reuse the actor's base SKLB cache scope root.
  assert.equal(readRoots.at(-1).root, "chara/human/c1401/skeleton/base/b0001/skl_c1401b0001.sklb");

  // During intro, viewport playback reflects the intro clip (1.2s) and time=0.
  assert.equal(viewport.sceneControls.animations.wearer.record, "cbbm_pose01_1");
  assert.equal(viewport.duration, 1.2);
  assert.equal(viewport.currentTime, 0);

  // When a rendered frame reports intro -> loop transition, viewport updates record and duration.
  const sceneChanges = [];
  viewport.addEventListener("scenechange", (e) => sceneChanges.push(e.detail));
  frameTransition = [{
    entity: "wearer",
    playback: { record: "cbbm_pose01_2lp", clips: [{ name: "cbbm_pose01_2lp", duration: 2.8 }] },
  }];
  await viewport.stepScene(1);

  assert.equal(viewport.sceneControls.animations.wearer.record, "cbbm_pose01_2lp");
  assert.equal(viewport.duration, 2.8);
  assert.equal(viewport.currentTime, 0.02);
  assert.equal(sceneChanges.length, 1);
  viewport.dispose();
});

test("selectEntityAnimation supports optional introRecord and syncs loop transition", async () => {
  let frameTransition = null;
  const selectCalls = [];
  createMockWorker({
    onSelectAnimation: (msg) => {
      selectCalls.push(msg);
      return [[msg.entity, msg.introRecord ?? msg.record]];
    },
    onFrame: () => {
      const tr = frameTransition;
      frameTransition = null;
      return tr ? { standaloneTime: 0.01, transitions: tr } : { standaloneTime: 0 };
    },
  });

  const viewport = new IcexivViewport();
  const source = { read: async () => new Uint8Array([1]) };
  await viewport.loadScene({ entities: [{ id: "wearer", asset: { kind: "actor", customize: [], equipment: [], sklb: "skl" } }] }, { source });
  await viewport.setTransportEntity("item");

  await assert.rejects(
    () => viewport.selectEntityAnimation("item", "cbbw_id0", { introRecord: "missing_intro" }),
    /Unknown intro clip/,
  );

  await viewport.selectEntityAnimation("item", "cbbw_id0", { introRecord: "cbbw_activ" });
  assert.equal(selectCalls.length, 1);
  assert.deepEqual(
    { entity: selectCalls[0].entity, record: selectCalls[0].record, introRecord: selectCalls[0].introRecord },
    { entity: "item", record: "cbbw_id0", introRecord: "cbbw_activ" },
  );
  assert.equal(viewport.sceneControls.animations.item.record, "cbbw_activ");
  assert.equal(viewport.duration, 1.0);

  frameTransition = [{ entity: "item", record: "cbbw_id0" }];
  await viewport.stepScene(1);
  assert.equal(viewport.sceneControls.animations.item.record, "cbbw_id0");
  assert.equal(viewport.duration, 8.0);
  viewport.dispose();
});

test("probe calibration survives lighting edits and resets with the scene environment", async () => {
  const {sent} = createMockWorker();
  const viewport = new IcexivViewport();
  await viewport.loadScene({entities:[{id:"wearer",asset:{kind:"actor", customize:[],equipment:[],sklb:"skl"}}]},
    {source:{read:async () => new Uint8Array([1])}});
  const probe = {mode:"retailStudio",probeSpecularIntensity:2,probeRotationY:0.3,probeMipBias:1};
  const localLights = [{type:"point", position:[1,2,3], color:[1,0,0], radius:5, shadowSlot:3}];
  await viewport.setSceneEnvironment({probe, lighting:{localLights}});
  localLights[0].position[0] = 9;
  viewport.getSceneEnvironment().lighting.localLights[0].radius = 0;
  await viewport.setSceneEnvironment({lighting:{ambient:0.5},probe:{probeBlend:null}});
  assert.deepEqual(sent.filter(m=>m.type==="sceneEnvironment").at(-1).environment.probe, {...probe,probeBlend:null});
  assert.deepEqual(viewport.getSceneEnvironment().probe, {...probe,probeBlend:null});
  const {lighting} = sent.filter(m=>m.type==="sceneEnvironment").at(-1).environment;
  assert.equal(lighting.localLights[0].position[0], 1);
  assert.equal(lighting.localLights[0].radius, 5);
  await viewport.resetSceneEnvironment();
  assert.equal(viewport.getSceneEnvironment().lighting.localLights, undefined);
  assert.equal(viewport.getSceneEnvironment().probe.mode, "procedural");
  viewport.dispose();
});
