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
    #attrs = new Map();
    parentNode = null;
    attachShadow() {
      const canvas = new FakeCanvas();
      this.shadowRoot = {
        innerHTML: "",
        querySelector: (sel) => (sel === "canvas" ? canvas : null),
      };
      return this.shadowRoot;
    }
    setAttribute(name, value = "") { this.#attrs.set(String(name), String(value)); }
    removeAttribute(name) { this.#attrs.delete(String(name)); }
    hasAttribute(name) { return this.#attrs.has(String(name)); }
    remove() {
      if (this.parentNode) {
        this.parentNode = null;
        this.disconnectedCallback?.();
      }
    }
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
const {
  IcexivViewport,
  ResourceCache,
  classifyWebGpuAdapter,
  computeCanvasPixelSize,
  isSoftwareRendererText,
  probeWebGpuAdapter,
} = await import("./icexiv-viewport.js");

function createMockWorker({
  onSetActorClip,
  onSelectAnimation,
  onSetAttributeVisible,
  onSetEquipmentStain,
  onSetActorEquipmentSlot,
  onPark,
  onResume,
  onFrame,
} = {}) {
  const sent = [];
  const workers = [];
  let nextBatchId = 1;
  const batchWaiters = new Map();

  dom.setWorkerFactory((worker) => {
    workers.push(worker);
    return (msg) => {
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
          aliases: { chest: "wearer", "gear:body": "wearer", "gear:ringLeft": "wearer", "gear:facewear": "wearer" },
          wearSlots: { chest: 4, "gear:body": 4, "gear:ringLeft": 24, "gear:facewear": 100 },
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
      case "setEquipmentStain":
        Promise.resolve(onSetEquipmentStain ? onSetEquipmentStain(msg, readBatch) : {
          updated: true,
          entity: msg.entity,
          slot: msg.slot ?? null,
          stainIds: msg.stainIds,
        }).then(reply, (e) => fail(String(e)));
        break;
      case "setActorEquipmentSlot":
        Promise.resolve(onSetActorEquipmentSlot ? onSetActorEquipmentSlot(msg, readBatch) : {
          entity: msg.entity,
          slot: msg.slot,
          visorSupported: msg.slot === 3 && msg.piece !== null,
          residents: [],
        }).then(reply, (e) => fail(String(e)));
        break;
      case "park":
        Promise.resolve(onPark ? onPark(msg) : {
          parked: true,
          releasedTransientBytes: 32 * 1024 * 1024,
          offscreenPeakBytes: 0,
        }).then(reply, (e) => fail(String(e)));
        break;
      case "resume":
        Promise.resolve(onResume ? onResume(msg) : { parked: false }).then(reply, (e) => fail(String(e)));
        break;
      case "collectDiagnostics":
        reply({
          deviceLoss: null,
          gpu: {
            assetCacheHits: 5,
            assetCacheMisses: 2,
            assetCacheEvictions: 1,
            assetCacheBudgetBytes: 256 * 1024 * 1024,
            cachedGpuBytes: 12 * 1024 * 1024,
            offscreenPeakBytes: 0,
          },
          events: [],
          panics: [],
          logs: [],
        });
        break;
      default:
        reply(null);
    }
  };
  });

  return { sent, workers };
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

async function loadRealWorkerHarness(mockEngine) {
  const posted = [];
  const listeners = new Map();
  const prevSelf = globalThis.self;
  const mockKey = `__icexivWorkerMock_${Date.now()}_${Math.random().toString(36).slice(2)}`;
  globalThis[mockKey] = mockEngine;
  globalThis.self = {
    location: { search: "" },
    postMessage: (msg) => posted.push(msg),
    addEventListener: (type, fn) => listeners.set(type, fn),
    onmessage: null,
  };
  const workerPath = new URL("./effect-worker.js", import.meta.url);
  const recipesUrl = new URL("./scene-recipes.js", import.meta.url).href;
  const mockModuleUrl = `data:text/javascript;base64,${Buffer.from(`
    const m = globalThis[${JSON.stringify(mockKey)}];
    export default async function init() { return {}; }
    export const SceneViewportEngine = m.SceneViewportEngine;
    export const SkeletonClip = m.SkeletonClip ?? {};
    export const c010_windows = m.c010_windows ?? (() => "[[],[]]");
    export const c198_windows = m.c198_windows ?? (() => "[]");
    export const compile_scene_document = m.compile_scene_document ?? (() => "{}");
    export const render_capabilities = m.render_capabilities ?? (() => "{}");
    export const wasm_panics = m.wasm_panics ?? (() => []);
  `).toString("base64")}`;
  const rewritten = readFileSync(workerPath, "utf8")
    .replace(/from\s+"\.\/icexiv_renderer\.js";/, `from ${JSON.stringify(mockModuleUrl)};`)
    .replace(/from\s+"\.\/scene-recipes\.js";/, `from ${JSON.stringify(recipesUrl)};`)
    .replaceAll("import.meta.url", JSON.stringify(workerPath.href));
  const workerDataUrl = `data:text/javascript;base64,${Buffer.from(rewritten).toString("base64")}`;
  await import(workerDataUrl);
  const onmessage = globalThis.self.onmessage;
  return {
    posted,
    send(data) {
      onmessage({ data });
    },
    async waitReply(id) {
      for (let i = 0; i < 200; i++) {
        const hit = posted.find((m) => m.id === id);
        if (hit) return hit;
        await new Promise((r) => setTimeout(r, 2));
      }
      throw new Error(`Timed out waiting for worker reply id=${id}`);
    },
    cleanup() {
      delete globalThis[mockKey];
      globalThis.self = prevSelf;
    },
  };
}

test("effect-worker allows 1-in-flight frame overlap and drains before next frame and captureScreenshot", async () => {
  const events = [];
  const submitResolvers = [];
  let freeCount = 0;
  const harness = await loadRealWorkerHarness({
    SceneViewportEngine: {
      async create_with_options() {
        return {
          diagnostics: () => JSON.stringify({ gpu: { adapter: "mock" }, events: [] }),
          device_lost: () => new Promise(() => {}),
          step_and_render(json) {
            const input = JSON.parse(json);
            events.push(input.background !== undefined ? "draw:screenshot" : `draw:dt=${input.dt}`);
            return JSON.stringify({ standaloneTime: input.dt });
          },
          submitted() {
            const idx = submitResolvers.length;
            events.push(`submitted:start:${idx}`);
            return new Promise((resolve) => {
              submitResolvers.push(() => {
                events.push(`submitted:done:${idx}`);
                resolve();
              });
            });
          },
          async apply_scene() {
            events.push("apply_scene");
            return JSON.stringify({ animations: {}, residents: [] });
          },
          free() { freeCount++; },
        };
      },
    },
  });

  try {
    const fakeCanvas = {
      async convertToBlob() {
        events.push("convertToBlob");
        return { size: 42 };
      },
    };
    harness.send({ id: 1, type: "openScene", canvas: fakeCanvas, msaaSamples: 4 });
    const openReply = await harness.waitReply(1);
    assert.equal(openReply.error, undefined);

    // Frame 1 resolves immediately while submitted #0 is still in flight.
    harness.send({ id: 2, type: "frame", w: 320, h: 240, yaw: 0, pitch: 0, roll: 0, distance: 2, pan: [0, 0], dt: 0.016 });
    const frame1Reply = await harness.waitReply(2);
    assert.equal(frame1Reply.error, undefined);
    assert.deepEqual(events, ["draw:dt=0.016", "submitted:start:0"]);

    // Frame 2 must NOT draw until submitted #0 finishes.
    harness.send({ id: 3, type: "frame", w: 320, h: 240, yaw: 0, pitch: 0, roll: 0, distance: 2, pan: [0, 0], dt: 0.032 });
    await new Promise((r) => setTimeout(r, 10));
    assert.equal(harness.posted.find((m) => m.id === 3), undefined);
    assert.deepEqual(events, ["draw:dt=0.016", "submitted:start:0"]);

    // Complete submitted #0 -> Frame 2 draws and returns while submitted #1 is in flight.
    submitResolvers[0]();
    const frame2Reply = await harness.waitReply(3);
    assert.equal(frame2Reply.error, undefined);
    assert.deepEqual(events, [
      "draw:dt=0.016",
      "submitted:start:0",
      "submitted:done:0",
      "draw:dt=0.032",
      "submitted:start:1",
    ]);

    // captureScreenshot must drain submitted #1 before drawing screenshot, and wait for its own submitted #2.
    harness.send({ id: 4, type: "captureScreenshot", w: 320, h: 240, yaw: 0, pitch: 0, roll: 0, distance: 2, pan: [0, 0], overrideBackground: [0, 0, 0, 0] });
    await new Promise((r) => setTimeout(r, 10));
    assert.equal(harness.posted.find((m) => m.id === 4), undefined);
    assert.equal(events.includes("draw:screenshot"), false);

    submitResolvers[1]();
    await new Promise((r) => setTimeout(r, 10));
    assert.equal(events.includes("draw:screenshot"), true);
    assert.equal(events.includes("convertToBlob"), true);
    assert.equal(harness.posted.find((m) => m.id === 4), undefined);

    // Finish screenshot submitted #2 and restore-background submitted #3.
    submitResolvers[2]();
    await new Promise((r) => setTimeout(r, 10));
    submitResolvers[3]();
    const shotReply = await harness.waitReply(4);
    assert.equal(shotReply.error, undefined);
    assert.deepEqual(shotReply.value, { size: 42 });
    assert.equal(freeCount, 0);
  } finally {
    harness.cleanup();
  }
});

test("effect-worker supersedes stale queued applyScene commands and viewport swallows superseded errors cleanly", async () => {
  const executedScenes = [];
  let releaseFirstScene;
  const firstSceneGate = new Promise((r) => { releaseFirstScene = r; });

  const harness = await loadRealWorkerHarness({
    SceneViewportEngine: {
      async create_with_options() {
        return {
          diagnostics: () => JSON.stringify({ gpu: { adapter: "mock" }, events: [] }),
          device_lost: () => new Promise(() => {}),
          submitted: () => Promise.resolve(),
          async apply_scene(metaJson) {
            const meta = JSON.parse(metaJson);
            const tag = meta.instances?.[0]?.id ?? "unknown";
            executedScenes.push(tag);
            if (tag === "scene-1") await firstSceneGate;
            return JSON.stringify({ animations: {}, residents: [] });
          },
          free() {},
        };
      },
    },
  });

  try {
    harness.send({ id: 10, type: "openScene", canvas: {}, msaaSamples: 4 });
    await harness.waitReply(10);

    // Enqueue 4 applyScene commands while scene-1 is running; scene-2 and scene-3 must be skipped.
    harness.send({ id: 11, type: "applyScene", instances: [{ id: "scene-1" }] });
    await new Promise((r) => setTimeout(r, 10));
    harness.send({ id: 12, type: "applyScene", instances: [{ id: "scene-2" }] });
    harness.send({ id: 13, type: "applyScene", instances: [{ id: "scene-3" }] });
    harness.send({ id: 14, type: "applyScene", instances: [{ id: "scene-4" }] });

    releaseFirstScene();
    const [r1, r2, r3, r4] = await Promise.all([
      harness.waitReply(11),
      harness.waitReply(12),
      harness.waitReply(13),
      harness.waitReply(14),
    ]);
    assert.equal(r1.error, undefined);
    assert.equal(r2.superseded, true);
    assert.equal(r3.superseded, true);
    assert.equal(r4.error, undefined);
    assert.deepEqual(executedScenes, ["scene-1", "scene-4"]);
    assert.equal(
      harness.posted.filter((m) => m.log?.level === "error").length,
      0,
      "superseded applyScene must not emit worker error logs",
    );
  } finally {
    harness.cleanup();
  }

  // Viewport-level rapid loadScene switching must swallow superseded cancellations with 0 errors.
  const consoleErrors = [];
  const origError = console.error;
  console.error = (...args) => consoleErrors.push(args.join(" "));
  try {
    let applyCount = 0;
    let releaseFirstApply;
    const firstApplyGate = new Promise((r) => { releaseFirstApply = r; });
    dom.setWorkerFactory((worker) => (msg) => {
      const reply = (value) => worker.onmessage?.({ data: { id: msg.id, value } });
      switch (msg.type) {
        case "renderCapabilities":
          reply({ version: 1, settings: [{ id: "msaa", default: 4, type: "enum", runtimeSwitchable: true, getter: "msaaSamples", setter: "setMsaaSamples", values: [{ value: 1 }, { value: 4 }] }] });
          break;
        case "openScene":
        case "setTransport":
          reply(undefined);
          break;
        case "compileScene":
          reply({
            instances: [{ id: "wearer", asset: { kind: "actor", sklb: "skl", customize: [], equipment: [] }, link: { id: "wearer", rigidAnchor: false, parentClock: false } }],
            variants: {},
            selectedVariants: {},
            aliases: {},
          });
          break;
        case "applyScene":
          applyCount++;
          if (applyCount === 1) {
            firstApplyGate.then(() => worker.onmessage?.({ data: { id: msg.id, superseded: true, error: "applyScene: superseded" } }));
          } else {
            reply({ animations: {}, residents: [], warnings: [] });
          }
          break;
        case "frame":
          reply({ standaloneTime: 0 });
          break;
        default:
          reply(null);
      }
    });

    const viewport = new IcexivViewport();
    const source = { read: async () => new Uint8Array([1]) };
    const scene = { entities: [{ id: "wearer", asset: { kind: "actor", customize: [], equipment: [], sklb: "skl" } }] };
    const p1 = viewport.loadScene(scene, { source });
    await new Promise((r) => setTimeout(r, 10));
    const p2 = viewport.loadScene(scene, { source });
    const p3 = viewport.loadScene(scene, { source });
    const p4 = viewport.loadScene(scene, { source });
    releaseFirstApply();
    const results = await Promise.all([p1, p2, p3, p4]);
    assert.equal(results[0], null);
    assert.equal(results[1], null);
    assert.equal(results[2], null);
    assert.notEqual(results[3], null);
    assert.equal(applyCount, 2, "intermediate loads #2 and #3 must be skipped before applyScene");
    assert.equal(consoleErrors.length, 0, "superseded loadScene must not log console.error");
    viewport.dispose();
  } finally {
    console.error = origError;
  }
});

test("WebGPU adapter classifier detects isFallbackAdapter and software renderer keywords without false positives", async () => {
  // Exact Chromium 156 / Linux Vivaldi SwiftShader fallback shape with discrete-GPU-like limits.
  const swiftshader = classifyWebGpuAdapter({
    isFallbackAdapter: true,
    info: { vendor: "google", architecture: "swiftshader", device: "", description: "" },
    limits: { maxBufferSize: 1073741824, maxTextureDimension2D: 8192 },
  });
  assert.deepEqual(swiftshader, {
    isFallbackAdapter: true,
    softwareFallback: true,
    info: { vendor: "google", architecture: "swiftshader", device: "", description: "" },
  });

  // Newer WebGPU spec exposes isFallbackAdapter on adapter.info.
  const infoFallback = classifyWebGpuAdapter({
    info: { vendor: "", architecture: "", device: "", description: "", isFallbackAdapter: true },
  });
  assert.equal(infoFallback.isFallbackAdapter, true);
  assert.equal(infoFallback.softwareFallback, true);

  // Known software renderers are detected even when isFallbackAdapter is false.
  for (const info of [
    { vendor: "google", architecture: "swiftshader", device: "", description: "" },
    { vendor: "mesa", architecture: "", device: "llvmpipe", description: "llvmpipe (LLVM 19.1.0, 256 bits)" },
    { vendor: "mesa", architecture: "", device: "lavapipe", description: "" },
    { vendor: "", architecture: "", device: "", description: "Software Rasterizer" },
    { vendor: "microsoft", architecture: "", device: "", description: "Microsoft Basic Render Driver" },
    { vendor: "microsoft", architecture: "", device: "WARP", description: "D3D12 WARP" },
    { vendor: "", architecture: "d3d12_warp", device: "", description: "" },
  ]) {
    const res = classifyWebGpuAdapter({ isFallbackAdapter: false, info });
    assert.equal(res.isFallbackAdapter, false);
    assert.equal(res.softwareFallback, true, `expected softwareFallback for ${JSON.stringify(info)}`);
  }

  // Real discrete/integrated GPUs and unrelated substrings must not match.
  const nvidia = classifyWebGpuAdapter({
    isFallbackAdapter: false,
    info: { vendor: "nvidia", architecture: "ada", device: "", description: "NVIDIA GeForce RTX 4070 Ti SUPER" },
  });
  assert.equal(nvidia.isFallbackAdapter, false);
  assert.equal(nvidia.softwareFallback, false);
  assert.equal(isSoftwareRendererText("Dwarf GPU"), false);
  assert.equal(isSoftwareRendererText("Apple M3 Max"), false);

  // probeWebGpuAdapter supports both adapter.info and legacy requestAdapterInfo().
  const legacyProbe = await probeWebGpuAdapter({
    async requestAdapter() {
      return {
        isFallbackAdapter: false,
        async requestAdapterInfo() {
          return { vendor: "mesa", architecture: "", device: "llvmpipe", description: "" };
        },
      };
    },
  });
  assert.equal(legacyProbe.softwareFallback, true);
  assert.equal(legacyProbe.info.device, "llvmpipe");
});

test("computeCanvasPixelSize caps auto-tier DPR to <= 1.0 on software fallback and preserves manual overrides", () => {
  // Diagnostic report canvas (854x496 @ dpr=1.06667): auto software fallback clamps to <= 1.0.
  assert.deepEqual(
    computeCanvasPixelSize(854, 496, 1.0666667222976685, { softwareFallback: true, qualityTier: "auto" }),
    [854, 496],
  );
  assert.deepEqual(
    computeCanvasPixelSize(854, 496, 2.0, { softwareFallback: true }),
    [854, 496],
  );
  // Sub-1.0 browser zoom stays <= 1.0.
  assert.deepEqual(
    computeCanvasPixelSize(800, 600, 0.75, { softwareFallback: true, qualityTier: "auto" }),
    [600, 450],
  );
  // Manual qualityTier overrides restore full DPR scaling even on software fallback.
  assert.deepEqual(
    computeCanvasPixelSize(854, 496, 1.0666667222976685, { softwareFallback: true, qualityTier: "high" }),
    [911, 529],
  );
  assert.deepEqual(
    computeCanvasPixelSize(320, 240, 2.0, { softwareFallback: true, qualityTier: "medium" }),
    [640, 480],
  );
  // Hardware GPU keeps standard up-to-2.5x DPR scaling in auto mode.
  assert.deepEqual(
    computeCanvasPixelSize(320, 240, 2.0, { softwareFallback: false, qualityTier: "auto" }),
    [640, 480],
  );
});

test("IcexivViewport forwards fallback adapter probe, clamps auto DPR, exposes diagnostics, and honors manual tier override", async () => {
  const prevDpr = globalThis.devicePixelRatio;
  const prevNavigatorDesc = Object.getOwnPropertyDescriptor(globalThis, "navigator");
  const setNavigator = (value) => Object.defineProperty(globalThis, "navigator", {
    value,
    configurable: true,
    writable: true,
  });

  try {
    globalThis.devicePixelRatio = 2;
    setNavigator({
      gpu: {
        async requestAdapter() {
          return {
            isFallbackAdapter: true,
            info: { vendor: "google", architecture: "swiftshader", device: "", description: "" },
          };
        },
      },
    });

    const frames = [];
    const { sent } = createMockWorker({
      onFrame: (msg) => {
        frames.push({ w: msg.w, h: msg.h, frameOptions: msg.frameOptions });
        return { standaloneTime: 0 };
      },
    });

    const viewport = new IcexivViewport();
    const source = { read: async () => new Uint8Array([1]) };
    await viewport.loadScene(
      { entities: [{ id: "wearer", asset: { kind: "actor", customize: [], equipment: [], sklb: "skl" } }] },
      { source },
    );

    const openMsg = sent.find((m) => m.type === "openScene");
    assert.equal(openMsg.isFallbackAdapter, true);
    assert.equal(openMsg.softwareFallback, true);
    assert.deepEqual(openMsg.adapterInfo, {
      vendor: "google",
      architecture: "swiftshader",
      device: "",
      description: "",
    });
    assert.equal(viewport.isFallbackAdapter, true);
    assert.equal(viewport.softwareFallback, true);
    // FakeCanvas is 320x240 and devicePixelRatio=2; auto mode must clamp DPR to 1.0 -> 320x240.
    assert.deepEqual(frames[0], { w: 320, h: 240, frameOptions: {} });

    const diag = await viewport.getDiagnostics();
    assert.equal(diag.isFallbackAdapter, true);
    assert.equal(diag.softwareFallback, true);
    assert.equal(diag.gpu.isFallbackAdapter, true);
    assert.equal(diag.gpu.softwareFallback, true);

    // User manually switches qualityTier to "high" -> DPR override restores 640x480.
    viewport.frameOptions = { qualityTier: "high" };
    await viewport.stepScene(1);
    assert.deepEqual(frames.at(-1), { w: 640, h: 480, frameOptions: { qualityTier: "high" } });

    // Switching back to "auto" re-clamps DPR to 320x240.
    viewport.frameOptions = { qualityTier: "auto" };
    await viewport.stepScene(1);
    assert.deepEqual(frames.at(-1), { w: 320, h: 240, frameOptions: { qualityTier: "auto" } });

    viewport.dispose();

    // When main thread has no navigator.gpu, worker-reported gpuDiagnostics (e.g. wgpu Cpu) also engages fallback.
    setNavigator({});
    const cpuFrames = [];
    dom.setWorkerFactory((worker) => (msg) => {
      const reply = (value) => worker.onmessage?.({ data: { id: msg.id, value } });
      switch (msg.type) {
        case "renderCapabilities":
          reply({ version: 1, settings: [{ id: "msaa", default: 4, type: "enum", runtimeSwitchable: true, getter: "msaaSamples", setter: "setMsaaSamples", values: [{ value: 1 }, { value: 4 }] }] });
          break;
        case "openScene":
          worker.onmessage?.({
            data: {
              gpuDiagnostics: {
                adapter: { deviceType: "Cpu", isFallbackAdapter: true, softwareFallback: true },
                isFallbackAdapter: true,
                softwareFallback: true,
                effectiveTier: "low",
                effectiveSamples: 1,
              },
            },
          });
          reply(undefined);
          break;
        case "compileScene":
          reply({
            instances: [{ id: "wearer", asset: { kind: "actor", sklb: "skl", customize: [], equipment: [] }, link: { id: "wearer", rigidAnchor: false, parentClock: false } }],
            variants: {},
            selectedVariants: {},
            aliases: {},
          });
          break;
        case "applyScene":
          reply({ animations: {}, residents: [], warnings: [] });
          break;
        case "frame":
          cpuFrames.push({ w: msg.w, h: msg.h });
          reply({ standaloneTime: 0 });
          break;
        case "collectDiagnostics":
          reply({
            deviceLoss: null,
            gpu: { isFallbackAdapter: true, softwareFallback: true, effectiveTier: "low", effectiveSamples: 1 },
            events: [],
            panics: [],
            logs: [],
          });
          break;
        default:
          reply(null);
      }
    });

    const cpuViewport = new IcexivViewport();
    await cpuViewport.loadScene(
      { entities: [{ id: "wearer", asset: { kind: "actor", customize: [], equipment: [], sklb: "skl" } }] },
      { source },
    );
    assert.equal(cpuViewport.isFallbackAdapter, true);
    assert.equal(cpuViewport.softwareFallback, true);
    assert.deepEqual(cpuFrames[0], { w: 320, h: 240 });
    const cpuDiag = await cpuViewport.getDiagnostics();
    assert.equal(cpuDiag.gpu.effectiveTier, "low");
    assert.equal(cpuDiag.gpu.effectiveSamples, 1);
    assert.equal(cpuDiag.gpu.softwareFallback, true);
    cpuViewport.dispose();
  } finally {
    globalThis.devicePixelRatio = prevDpr;
    if (prevNavigatorDesc) Object.defineProperty(globalThis, "navigator", prevNavigatorDesc);
    else delete globalThis.navigator;
  }
});

test("effect-worker probes navigator.gpu fallback metadata and forwards adapter hints to WASM engine", async () => {
  const prevNavigatorDesc = Object.getOwnPropertyDescriptor(globalThis, "navigator");
  let requestAdapterCalls = 0;
  const receivedOptions = [];
  Object.defineProperty(globalThis, "navigator", {
    value: {
      gpu: {
        async requestAdapter() {
          requestAdapterCalls++;
          return {
            isFallbackAdapter: true,
            info: { vendor: "google", architecture: "swiftshader", device: "", description: "" },
          };
        },
      },
    },
    configurable: true,
    writable: true,
  });

  const harness = await loadRealWorkerHarness({
    SceneViewportEngine: {
      async create_with_options(_canvas, optionsJson) {
        const parsed = JSON.parse(optionsJson);
        receivedOptions.push(parsed);
        return {
          diagnostics: () => JSON.stringify({
            gpu: {
              isFallbackAdapter: Boolean(parsed.isFallbackAdapter),
              softwareFallback: Boolean(parsed.softwareFallback),
              effectiveTier: parsed.softwareFallback ? "low" : "high",
              effectiveSamples: parsed.softwareFallback ? 1 : 4,
            },
            events: [],
          }),
          device_lost: () => new Promise(() => {}),
          submitted: () => Promise.resolve(),
          free() {},
        };
      },
    },
  });

  try {
    // Without hints from viewport, worker probes navigator.gpu directly.
    harness.send({ id: 21, type: "openScene", canvas: {}, msaaSamples: 4 });
    const r1 = await harness.waitReply(21);
    assert.equal(r1.error, undefined);
    assert.equal(requestAdapterCalls, 1);
    assert.deepEqual(receivedOptions[0], {
      msaaSamples: 4,
      isFallbackAdapter: true,
      softwareFallback: true,
      adapterInfo: { vendor: "google", architecture: "swiftshader", device: "", description: "" },
    });

    // With explicit adapterInfo hint (e.g. llvmpipe), worker classifies without re-probing navigator.gpu.
    harness.send({
      id: 22,
      type: "openScene",
      canvas: {},
      msaaSamples: 4,
      adapterInfo: { vendor: "mesa", architecture: "", device: "llvmpipe", description: "" },
    });
    const r2 = await harness.waitReply(22);
    assert.equal(r2.error, undefined);
    assert.equal(requestAdapterCalls, 1);
    assert.deepEqual(receivedOptions[1], {
      msaaSamples: 4,
      isFallbackAdapter: false,
      softwareFallback: true,
      adapterInfo: { vendor: "mesa", architecture: "", device: "llvmpipe", description: "" },
    });
  } finally {
    harness.cleanup();
    if (prevNavigatorDesc) Object.defineProperty(globalThis, "navigator", prevNavigatorDesc);
    else delete globalThis.navigator;
  }
});

test("effect-worker routes setEquipmentStain and setActorEquipmentSlot commands", () => {
  const workerSource = readFileSync(new URL("./effect-worker.js", import.meta.url), "utf8");
  assert.match(workerSource, /case\s+"setEquipmentStain"\s*:/);
  assert.match(workerSource, /case\s+"setActorEquipmentSlot"\s*:/);
  assert.match(workerSource, /remoteResources\(m\.id,\s*"staining"\)/);
  assert.match(workerSource, /remoteResources\(m\.id,\s*"actorEquipment"\)/);
});

test("setEquipmentStain supports 2-arg wear alias, 2-arg standalone entity, and 3-arg actor slot with 0 repeated fetches", async () => {
  const stainCalls = [];
  let stmFetchCount = 0;
  let stmCachedInWorker = false;
  createMockWorker({
    onSetEquipmentStain: async (msg, readBatch) => {
      stainCalls.push(msg);
      if (!stmCachedInWorker) {
        await readBatch("staining/staining", [
          { path: "chara/base_material/stainingtemplate.stm", optional: true },
        ]);
        stmCachedInWorker = true;
      }
      return {
        updated: true,
        entity: msg.entity,
        slot: msg.slot ?? null,
        stainIds: msg.stainIds,
      };
    },
  });

  const viewport = new IcexivViewport();
  const source = {
    identityFor: (root) => root,
    read: async () => {
      stmFetchCount++;
      return new Uint8Array([1, 2, 3]);
    },
  };
  await viewport.loadScene(
    { entities: [{ id: "wearer", asset: { kind: "actor", customize: [], equipment: [], sklb: "skl" } }] },
    { source },
  );

  // 2-arg wear alias (`gear:body` -> wearer slot 4)
  const r1 = await viewport.setEquipmentStain("gear:body", [10, 20]);
  // 2-arg wear alias for left ring (`gear:ringLeft` -> wearer slot 24)
  const r2 = await viewport.setEquipmentStain("gear:ringLeft", [33, 0]);
  // 2-arg standalone weapon/equipment (`item` -> slot omitted)
  const r3 = await viewport.setEquipmentStain("item", [5, 7]);
  // 3-arg actor + canonical slot name (`facewear` -> 100)
  const r4 = await viewport.setEquipmentStain("wearer", "facewear", [12, 14]);
  // 3-arg actor + numeric slot (`3` -> met)
  const r5 = await viewport.setEquipmentStain("wearer", 3, [0, 0]);

  assert.deepEqual(
    stainCalls.map(({ entity, slot, stainIds }) => ({ entity, slot: slot ?? null, stainIds })),
    [
      { entity: "wearer", slot: 4, stainIds: [10, 20] },
      { entity: "wearer", slot: 24, stainIds: [33, 0] },
      { entity: "item", slot: null, stainIds: [5, 7] },
      { entity: "wearer", slot: 100, stainIds: [12, 14] },
      { entity: "wearer", slot: 3, stainIds: [0, 0] },
    ],
  );
  assert.equal(r1.updated, true);
  assert.equal(r2.slot, 24);
  assert.equal(r3.slot, null);
  assert.equal(r4.slot, 100);
  assert.deepEqual(r5.stainIds, [0, 0]);
  assert.equal(stmFetchCount, 1, "STM template fetched at most once across repeated stain edits");

  await assert.rejects(() => viewport.setEquipmentStain("wearer", [256, 0]), /Invalid stainIds/);
  await assert.rejects(() => viewport.setEquipmentStain("wearer", "top", [1]), /2-element/);
  viewport.dispose();
});

test("setActorEquipmentSlot equips, replaces, and unequips slots while preserving animation phase", async () => {
  const slotCalls = [];
  const readRoots = [];
  createMockWorker({
    onSetActorEquipmentSlot: async (msg, readBatch) => {
      slotCalls.push(msg);
      if (msg.piece) {
        await readBatch("actorEquipment/" + msg.entity, [
          { path: "chara/equipment/e0001/model/c1401e0001_top.mdl", optional: false },
        ]);
      }
      return {
        entity: msg.entity,
        slot: msg.slot,
        visorSupported: msg.slot === 3 && msg.piece !== null,
        residents: msg.piece ? [{ entity: msg.entity, count: 2, enabled: true }] : [],
      };
    },
    onFrame: () => ({ standaloneTime: 1.25 }),
  });

  const viewport = new IcexivViewport();
  const source = {
    identityFor: (root) => root,
    read: async (path, { root }) => {
      readRoots.push({ path, root });
      return new Uint8Array([1, 2, 3]);
    },
  };
  await viewport.loadScene(
    { entities: [{ id: "wearer", asset: { kind: "actor", customize: [], equipment: [], sklb: "skl" } }] },
    { source },
  );
  await viewport.stepScene(1);
  assert.equal(viewport.currentTime, 1.25);

  const equipRes = await viewport.setActorEquipmentSlot("wearer", "facewear", {
    modelMain: "6014, 1, 0, 0",
    equipSlotCategory: 100,
    stainIds: [1, 2],
  });
  assert.equal(equipRes.slot, 100);
  assert.equal(viewport.currentTime, 1.25, "animation timeline phase must be preserved");
  assert.equal(viewport.sceneControls.residents.length, 1);
  assert.equal(readRoots.at(-1).root, "chara/human/c1401/skeleton/base/b0001/skl_c1401b0001.sklb");

  const ringRes = await viewport.setActorEquipmentSlot("wearer", "ril", {
    modelMain: "98, 1, 0, 0",
    equipSlotCategory: 12,
    slotVariant: "ril",
  });
  assert.equal(ringRes.slot, 24);
  assert.equal(slotCalls[1].piece.equipSlotCategory, 24);

  const unequipRes = await viewport.setActorEquipmentSlot("wearer", "facewear", null);
  assert.equal(unequipRes.slot, 100);
  assert.equal(slotCalls[2].piece, null);
  assert.equal(viewport.currentTime, 1.25);

  await assert.rejects(() => viewport.setActorEquipmentSlot("item", "top", null), /Unknown actor entity/);
  viewport.dispose();
});

test("park/resume drains in-flight work in worker and keepAlive protects DOM remount while default disconnectedCallback disposes", async () => {
  // 1) Worker-level park drains submitted frame before releasing transient targets.
  const events = [];
  let releaseSubmit;
  const harness = await loadRealWorkerHarness({
    SceneViewportEngine: {
      async create_with_options() {
        return {
          diagnostics: () => JSON.stringify({ gpu: { parked: false }, events: [] }),
          device_lost: () => new Promise(() => {}),
          step_and_render: () => {
            events.push("draw");
            return JSON.stringify({ standaloneTime: 0 });
          },
          submitted: () => {
            events.push("submitted:start");
            return new Promise((r) => {
              releaseSubmit = () => {
                events.push("submitted:done");
                r();
              };
            });
          },
          park: () => {
            events.push("park");
            return JSON.stringify({ parked: true, releasedTransientBytes: 64 << 20, offscreenPeakBytes: 0 });
          },
          resume: () => {
            events.push("resume");
            return JSON.stringify({ parked: false });
          },
          free() {},
        };
      },
    },
  });
  try {
    harness.send({ id: 30, type: "openScene", canvas: {}, msaaSamples: 4 });
    await harness.waitReply(30);
    harness.send({ id: 31, type: "frame", w: 320, h: 240, yaw: 0, pitch: 0, roll: 0, distance: 2, pan: [0, 0], dt: 0 });
    await harness.waitReply(31);
    harness.send({ id: 32, type: "park" });
    await new Promise((r) => setTimeout(r, 10));
    assert.deepEqual(events, ["draw", "submitted:start"], "park must wait for in-flight submit");
    releaseSubmit();
    const parkReply = await harness.waitReply(32);
    assert.equal(parkReply.value.parked, true);
    assert.equal(parkReply.value.releasedTransientBytes, 64 << 20);
    harness.send({ id: 33, type: "resume" });
    const resumeReply = await harness.waitReply(33);
    assert.equal(resumeReply.value.parked, false);
    assert.deepEqual(events, ["draw", "submitted:start", "submitted:done", "park", "resume"]);
  } finally {
    harness.cleanup();
  }

  // 2) Default mode (keepAlive === false): disconnectedCallback disposes worker (100% backward compatible).
  {
    const { workers } = createMockWorker();
    const vp = new IcexivViewport();
    assert.equal(vp.keepAlive, false);
    await vp.loadScene(
      { entities: [{ id: "wearer", asset: { kind: "actor", customize: [], equipment: [], sklb: "skl" } }] },
      { source: { read: async () => new Uint8Array([1]) } },
    );
    const worker = workers.at(-1);
    assert.equal(worker.terminated, false);
    vp.disconnectedCallback();
    assert.equal(worker.terminated, true, "default disconnectedCallback must destroy worker");
  }

  // 3) keepAlive === true (or keep-alive attribute): DOM move / detach+attach preserves worker & GPUDevice.
  {
    const { sent, workers } = createMockWorker();
    const vp = new IcexivViewport();
    vp.keepAlive = true;
    assert.equal(vp.hasAttribute("keep-alive"), true);
    await vp.loadScene(
      { entities: [{ id: "wearer", asset: { kind: "actor", customize: [], equipment: [], sklb: "skl" } }] },
      { source: { read: async () => new Uint8Array([1]) } },
    );
    const worker = workers.at(-1);
    const frameCountBefore = sent.filter((m) => m.type === "frame").length;

    // Simulate Astro transition:persist move from .stage -> #icexiv-viewport-park -> .stage
    vp.disconnectedCallback();
    assert.equal(worker.terminated, false, "keepAlive disconnect must NOT terminate worker");
    assert.equal(vp.parked, true);
    await new Promise((r) => setTimeout(r, 10));
    assert.equal(sent.filter((m) => m.type === "park").length, 1);

    vp.connectedCallback();
    await new Promise((r) => setTimeout(r, 15));
    assert.equal(vp.parked, false);
    assert.equal(sent.filter((m) => m.type === "resume").length, 1);
    assert.ok(sent.filter((m) => m.type === "frame").length > frameCountBefore, "resume renders clean first frame");

    // Explicit detach() + attach(container) + setCacheBudgets + diagnostics
    const container = {
      children: [],
      appendChild(el) {
        this.children.push(el);
        el.parentNode = this;
        el.connectedCallback?.();
      },
    };
    vp.parentNode = container;
    await vp.detach();
    assert.equal(vp.parked, true);
    assert.equal(worker.terminated, false);
    await vp.attach(container);
    assert.equal(vp.parked, false);
    assert.equal(container.children.includes(vp), true);

    await vp.setCacheBudgets({ assetCacheBudgetBytes: 64 << 20, resourceCacheBudgetBytes: 8 << 20 });
    assert.equal(sent.filter((m) => m.type === "setAssetCacheBudget").at(-1).bytes, 64 << 20);
    const diag = await vp.getDiagnostics();
    assert.equal(diag.keepAlive, true);
    assert.equal(diag.parked, false);
    assert.equal(diag.resourceCache.maxBytes, 8 << 20);
    assert.equal(diag.gpu.assetCacheEvictions, 1);

    // Explicit dispose() ALWAYS terminates even when keepAlive is true.
    vp.dispose();
    assert.equal(worker.terminated, true);
  }
});

test("ResourceCache enforces per-file LRU eviction inside a single active VFS scope", () => {
  const cache = new ResourceCache(100);
  const scope = cache.scope("site-vfs", "v1");
  cache.put(scope, "a.tex", new Uint8Array(40));
  cache.put(scope, "b.tex", new Uint8Array(40));
  // Promote a.tex so b.tex becomes least-recently-used.
  assert.equal(cache.get(scope, "a.tex")?.byteLength, 40);
  // Adding c.tex (40B -> total 120B > 100B) must evict b.tex, keeping a.tex and c.tex.
  cache.put(scope, "c.tex", new Uint8Array(40));
  assert.equal(cache.bytes, 80);
  assert.equal(cache.get(scope, "b.tex"), undefined, "LRU file b.tex must be evicted");
  assert.equal(cache.get(scope, "a.tex")?.byteLength, 40, "promoted a.tex must survive");
  assert.equal(cache.get(scope, "c.tex")?.byteLength, 40, "newly inserted c.tex must survive");
  const stats = cache.stats();
  assert.equal(stats.scopes, 1);
  assert.equal(stats.entries, 2);
  assert.equal(stats.evictions, 1);
  assert.equal(stats.evictedBytes, 40);
  assert.ok(stats.bytes <= stats.maxBytes);

  // Lowering maxBytes immediately evicts down to the new cap.
  cache.setMaxBytes(50);
  assert.ok(cache.bytes <= 50);
  assert.equal(cache.stats().evictions, 2);
});
