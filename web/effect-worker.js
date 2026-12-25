import init, {
  SceneViewportEngine, SkeletonClip,
  c010_windows, c198_windows, compile_scene_document, render_capabilities, wasm_panics,
} from "./icexiv_renderer.js";
import {
  applyActionSequenceTiming,
  classifyWebGpuAdapter,
  createActionPoseSampler,
  probeWebGpuAdapter,
} from "./scene-recipes.js";

const MAX_WORKER_LOGS = 250;
const workerLogs = [];
const rawConsole = {
  log: console.log.bind(console),
  warn: console.warn.bind(console),
  error: console.error.bind(console),
};
function formatLogArgs(args) {
  return args.map(a => {
    if (typeof a === "string") return a;
    if (a instanceof Error) return a.stack || a.message || String(a);
    try { return JSON.stringify(a); } catch { return String(a); }
  }).join(" ");
}
function recordWorkerLog(level, message) {
  const entry = {
    t: Number(performance.now().toFixed(1)),
    source: "worker",
    level,
    message: String(message ?? "").slice(0, 2000),
  };
  if (workerLogs.length >= MAX_WORKER_LOGS) workerLogs.shift();
  workerLogs.push(entry);
  try { self.postMessage({ log: entry }); } catch {}
}
console.log = (...args) => { rawConsole.log(...args); recordWorkerLog("info", formatLogArgs(args)); };
console.warn = (...args) => { rawConsole.warn(...args); recordWorkerLog("warn", formatLogArgs(args)); };
console.error = (...args) => { rawConsole.error(...args); recordWorkerLog("error", formatLogArgs(args)); };
self.addEventListener?.("error", e => {
  recordWorkerLog("error", `Unhandled worker error: ${e?.message || e}`);
});
self.addEventListener?.("unhandledrejection", e => {
  const r = e?.reason;
  recordWorkerLog("error", `Unhandled worker rejection: ${r?.message ?? r}`);
});

const wasmSearch = self.location?.search || "";
let wasmInitPromise = null;
let wasmReady = false;
const initWasm = () => {
  if (!wasmInitPromise) {
    const t0 = performance.now();
    wasmInitPromise = init({ module_or_path: new URL("./icexiv_renderer_bg.wasm" + wasmSearch, import.meta.url) }).then(r => {
      wasmReady = true;
      console.log(`[icexiv-worker] init WASM: ${(performance.now() - t0).toFixed(1)}ms`);
      return r;
    });
  }
  return wasmInitPromise;
};

let canvas;
let viewer;
let deviceLoss;
let transport;
let focus;
let inFlightSubmit = null;
let latestApplySceneId = 0;
const sequences = new Map();

async function drainSubmitted({ ignoreErrors = false } = {}) {
  const pending = inFlightSubmit;
  inFlightSubmit = null;
  if (!pending) return;
  if (ignoreErrors) {
    await pending.catch(() => {});
  } else {
    await pending;
  }
}

function trackSubmitted() {
  if (!viewer) return;
  const pending = Promise.resolve(viewer.submitted());
  // Prevent unhandledrejection if device loss occurs before the next command drains it;
  // drainSubmitted() still awaits `pending` so errors surface cleanly.
  pending.catch(() => {});
  inFlightSubmit = pending;
}

function metadata(value) {
  return JSON.stringify(value, (_key, field) => ArrayBuffer.isView(field) ? Array.from(field) : field);
}

async function command(payload, read, sample, bytes) {
  return JSON.parse(await viewer.dispatch(metadata(payload), read, sample, bytes));
}

const ACTION_COMMANDS = new Set([
  "actionController", "controllerStatus", "endActionCommands", "seekAction",
  "setActionOccurrenceEnabled", "actionElements", "directionalGoal", "actionTarget",
]);
const DIRECT_COMMANDS = new Set([
  "setResidentEnabled", "replayResident", "reparent", "setEntityVisible", "setVisor", "setAttributeVisible", "setTerrainPlateEdges", "entityWorld",
  "randomState", "actorClothState", "setActorCloth", "actorPartialRigs", "actorPartialSkeleton", "setActorPartialPose",
  "clearActorPartial", "selectAnimation", "seekMotion", "setRenderSetting", "setAssetCacheBudget", "sceneEnvironment", "setColorLut", "setDepthOfField", "resetTemporalHistory",
]);

let nextBatch = 0;
const pendingBatches = new Map();

function remoteResources(commandId, scope) {
  return (group, requests) => new Promise((resolve, reject) => {
    const batch = ++nextBatch;
    pendingBatches.set(batch, {resolve, reject});
    try { self.postMessage({readBatch: {id: commandId, batch, group: scope + "/" + group, requests}}); }
    catch (error) { pendingBatches.delete(batch); reject(error); }
  });
}

async function motionResources(motion, names, entity, read) {
  if (!motion) return undefined;
  const paths = [...new Set([motion.sklb, ...names.flatMap(name => [motion.skeletons?.[name], motion.paps?.[name]])].filter(Boolean))];
  const values = await read(entity, paths.map(path => ({path, optional: false})));
  const files = new Map(paths.map((path, i) => {
    const bytes = values[i];
    if (!(bytes instanceof Uint8Array)) throw Error(bytes?.error ?? `Missing C010 motion resource: ${path}`);
    return [path, bytes];
  }));
  const bytesByName = map => Object.fromEntries(names.filter(name => map?.[name]).map(name => [name, files.get(map[name])]));
  return {...motion, sklb: files.get(motion.sklb), paps: bytesByName(motion.paps), skeletons: bytesByName(motion.skeletons)};
}

function freeSequences() {
  for (const sequence of sequences.values()) sequence.free?.();
  sequences.clear();
  focus = undefined;
  transport = undefined;
}

async function open(m) {
  await initWasm();
  await drainSubmitted({ ignoreErrors: true });
  const hasHint = m.isFallbackAdapter !== undefined || m.softwareFallback !== undefined || m.adapterInfo !== undefined;
  const probed = hasHint
    ? classifyWebGpuAdapter({ isFallbackAdapter: m.isFallbackAdapter }, m.adapterInfo)
    : await probeWebGpuAdapter();
  const isFallbackAdapter = m.isFallbackAdapter ?? probed?.isFallbackAdapter;
  const softwareFallback = m.softwareFallback ?? probed?.softwareFallback;
  const adapterInfo = probed?.info ?? m.adapterInfo;
  const engineOptions = {
    msaaSamples: m.msaaSamples ?? 4,
    ...(Number.isFinite(m.assetCacheBudgetBytes) && m.assetCacheBudgetBytes > 0
      ? { assetCacheBudgetBytes: Math.floor(m.assetCacheBudgetBytes) }
      : {}),
    ...(isFallbackAdapter !== undefined ? { isFallbackAdapter } : {}),
    ...(softwareFallback !== undefined ? { softwareFallback } : {}),
    ...(adapterInfo ? { adapterInfo } : {}),
  };
  const next = await SceneViewportEngine.create_with_options(m.canvas, metadata(engineOptions));
  canvas = m.canvas;
  viewer?.free();
  freeSequences();
  viewer = next;
  deviceLoss = undefined;
  self.postMessage({gpuDiagnostics: JSON.parse(next.diagnostics()).gpu});
  next.device_lost().then(message => {
    if (viewer === next) {
      deviceLoss = message;
      recordWorkerLog("error", message);
    }
  });
}

// C010 PAP samplers are callbacks invoked by the Scene at its fixed-step action time.
async function prepareSequence(action, preview, read, rig) {
  const {entity, loopRange} = action;
  const clips = action.events.clips ?? [];
  let motion = action.motion;
  if (!clips.length) return {warnings: []};
  const [windows, warnings] = JSON.parse(c010_windows(metadata(clips), metadata(preview)));
  if (!windows.length) return {warnings};
  if (!motion) throw Error("Active C010 requires a motion resource mapping");
  motion = await motionResources(motion, [...new Set(windows.map(w => w.name))], entity, read);
  const {sklb, paps, bone, gapHand, grip} = motion;
  const actor = motion.target === "actor";
  if (!actor && motion.target !== "hand") throw Error("Unknown C010 pose target");
  const {names, restLocals} = actor ? (rig === undefined ? await command({type: "rig", entity}) : rig ?? {}) : {};
  const gapLocals = motion.gap === "rest" || motion.gapLocals === undefined ? restLocals : motion.gapLocals;
  const matrix = value => value?.length === 16 && Array.from(value).every(Number.isFinite);
  if (actor && (!names?.length || restLocals?.length !== names.length * 10 || gapLocals?.length !== names.length * 10)) {
    throw Error("Actor C010 requires a rig and a complete gap pose");
  }
  if (!actor && (!bone || (gapHand !== undefined && !matrix(gapHand)) || !matrix(grip))) {
    throw Error("Invalid C010 bone, gapHand or grip");
  }

  const decoded = new Map();
  let bytes = 0;
  const free = () => {
    for (const clip of decoded.values()) clip.free();
    decoded.clear();
  };
  try {
    const load = (name, key) => {
      if (decoded.has(key)) return;
      if (!paps || !Object.hasOwn(paps, name)) throw Error(`Missing C010 PAP: ${name}`);
      bytes += paps[name].byteLength;
      if (decoded.size >= 64 || bytes > 128 * 1024 * 1024) throw Error("C010 clip resource budget exceeded");
      const clip = SkeletonClip.loadNamed(motion.skeletons?.[name] ?? sklb, paps[name], name);
      decoded.set(key, clip);
      if (actor) clip.retargetedLocalPose(names, restLocals, 0);
      else clip.boneWorld(bone, 0);
    };

    for (const [i, window] of windows.entries()) {
      load(window.name, window.name);
      const previous = windows[i - 1];
      // Overlapping occurrences of one PAP require independent sampled poses for blending.
      if (previous?.end > window.start && previous.name === window.name) load(window.name, window.occurrence);
    }
    const gap = actor ? Float32Array.from(gapLocals) : gapHand === undefined
      ? decoded.values().next().value.restBoneWorld(bone) : Float32Array.from(gapHand);
    // A mixed action repeats its authored windows on the face layer's action clock.
    const authoredWindows = Boolean(action.faceClips?.length);
    const sampler = createActionPoseSampler({
      windows,
      decoded,
      loopRange,
      authoredWindows,
      actor,
      gap,
      readPose: clip => actor ? clip.currentRetargetedLocalPose(names, restLocals) : clip.currentBoneWorld(bone),
    });
    return {warnings, free, ...sampler};
  } catch (error) {
    free();
    throw error;
  }
}

function actionCommand(m) {
  const preview = Number.isFinite(m.actionEnd) ? {...m.preview, actionEnd: m.actionEnd, loopRange:m.loopRange} : m.preview;
  const [w,h,yaw,pitch,distance] = m.camera ?? [];
  return {type:"playAction", entity:m.entity, actionId:m.actionId, events:m.events.effects, preview,
    endpoints:m.endpoints ?? [], props:m.props ?? [], faceClips:m.faceClips ?? [], loopRange:m.loopRange,
    camera:m.camera && {w,h,yaw,pitch,distance,pan:m.pan,roll:m.roll}};
}

async function applyScene(m) {
  await drainSubmitted();
  if (m.id !== latestApplySceneId) return { __superseded: true };
  const read = remoteResources(m.id, "scene"), actionRead = remoteResources(m.id, "action");
  const actions = m.actions ?? [];
  const requests = new Map(actions.map(a => [a.entity, a]));
  const candidate = new Map();
  const prepare = async (entity, rig) => {
    const a = requests.get(entity);
    const sequence = await prepareSequence(a, actionCommand(a).preview, actionRead, rig === null ? null : JSON.parse(rig));
    candidate.set(entity, sequence);
    if (!sequence.sample) return null;
    return sequence.timing && !sequence.timing.authoredWindows && sequence.timing.loopRange
      ? {sample: sequence.sample, timing: metadata(sequence.timing)}
      : sequence.sample;
  };
  try {
    const snapshot = JSON.parse(await viewer.apply_scene(metadata({instances:m.instances,territory:m.territory,
      environment:m.environment,actions:actions.map(actionCommand)}), read, actionRead, prepare));
    freeSequences();
    const warnings = [];
    const actionTiming = {};
    for (const [entity, sequence] of candidate) {
      sequence.warned = 0;
      sequences.set(entity, sequence);
      focus = entity;
      warnings.push(...sequence.warnings);
      if (sequence.timing) actionTiming[entity] = sequence.timing;
    }
    return {...snapshot, warnings, actionTiming};
  } catch (error) {
    for (const sequence of candidate.values()) sequence.free?.();
    throw error;
  }
}

async function playAction(m) {
  const read = remoteResources(m.id, "action");
  const payload = actionCommand(m);
  const sequence = await prepareSequence(m, payload.preview, read);
  applyActionSequenceTiming(payload, sequence.timing);
  try {
    await command(payload, read, sequence.sample);
  } catch (error) {
    sequence.free?.();
    throw error;
  }
  sequences.get(m.entity)?.free?.();
  sequence.warned = 0;
  sequences.set(m.entity, sequence);
  focus = m.entity;
  return {warnings: sequence.warnings, timing: sequence.timing};
}

function draw(m, background) {
  const {w, h, yaw, pitch, roll, distance, pan, dt, enabled} = m;
  const entity = m.entity ?? focus;
  const sequence = sequences.get(entity);
  const result = JSON.parse(viewer.step_and_render(metadata({
    ...m.frameOptions, visorDt: m.visorDt ?? 0,
    w, h, yaw, pitch, roll, distance, pan, dt, enabled, background, entity, transport: m.transport ?? transport, since: sequence?.warned, playing: m.playing ?? false,
  })));
  if (sequence?.timing?.loopRange && Number.isFinite(result.age)) {
    const [start, end] = sequence.timing.loopRange;
    if (end > start && result.age >= end) result.age = start + (result.age - start) % (end - start);
  }
  return result;
}

function captureColor(srgb) {
  if (srgb == null) return srgb;
  return srgb.map((value, i) => i === 3 ? value : value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4);
}

let queue = Promise.resolve();
self.onmessage = ({data}) => {
  // Resource replies must resolve promises while the corresponding engine command is still running.
  if (data.resourceBatch !== undefined) {
    const pending = pendingBatches.get(data.resourceBatch);
    if (pending) {
      pendingBatches.delete(data.resourceBatch);
      if (data.error) pending.reject(data.error);
      else pending.resolve(data.values);
    }
    return;
  }
  if (data.type === "applyScene") {
    latestApplySceneId = data.id;
  }
  queue = queue.then(() => dispatch(data));
};

async function dispatch(m) {
  try {
    if (m.type === "collectDiagnostics") {
      let diagnostics = {};
      let panics = [];
      try { if (viewer) diagnostics = JSON.parse(viewer.diagnostics()); } catch {}
      try { if (wasmReady) panics = wasm_panics(); } catch {}
      self.postMessage({id: m.id, value: {
        deviceLoss: deviceLoss ?? null, gpu: diagnostics.gpu ?? null, events: diagnostics.events ?? [],
        panics, logs: [...workerLogs],
      }});
      return;
    }
    if (deviceLoss) throw Error(deviceLoss);
    let value;
    if (ACTION_COMMANDS.has(m.type)) {
      const {id, ...payload} = m;
      value = await command({...payload, entity: m.entity ?? focus});
    } else if (DIRECT_COMMANDS.has(m.type)) {
      if (m.type === "setRenderSetting") await drainSubmitted();
      const {id, ...payload} = m;
      value = await command(payload, m.type === "sceneEnvironment" ? remoteResources(m.id, "scene") : undefined);
    } else switch (m.type) {
      case "renderCapabilities":
        await initWasm();
        value = JSON.parse(render_capabilities());
        break;
      case "compileScene":
        await initWasm();
        value = JSON.parse(compile_scene_document(metadata(m.scene), m.selection ? metadata(m.selection) : undefined));
        break;
      case "clipWindows":
        await initWasm();
        [value] = JSON.parse(c010_windows(metadata(m.clips), metadata(m.preview), true));
        break;
      case "propWindows":
        await initWasm();
        value = JSON.parse(c198_windows(metadata(m.chains), metadata(m.preview)));
        break;
      case "openScene":
        await open(m);
        break;
      case "park":
        await drainSubmitted();
        value = viewer
          ? JSON.parse(viewer.park())
          : { parked: true, releasedTransientBytes: 0, offscreenPeakBytes: 0 };
        break;
      case "resume":
        value = viewer ? JSON.parse(viewer.resume()) : { parked: false };
        break;
      case "applyScene":
        if (m.id !== latestApplySceneId) {
          self.postMessage({id: m.id, superseded: true, error: "applyScene: superseded by newer applyScene"});
          return;
        }
        value = await applyScene(m);
        if (value?.__superseded) {
          self.postMessage({id: m.id, superseded: true, error: "applyScene: superseded by newer applyScene"});
          return;
        }
        break;
      case "setTransport":
        transport = m.entity;
        break;
      case "actionFocus":
        focus = m.entity;
        break;
      case "playAction":
        value = await playAction(m);
        break;
      case "stopEntityAction":
        await command({type: m.type, entity: m.entity});
        sequences.get(m.entity)?.free?.();
        sequences.delete(m.entity);
        if (focus === m.entity) focus = undefined;
        break;
      case "entityState": {
        value = await command({type: m.type, entity: m.entity});
        const sequence = sequences.get(m.entity);
        value.actionClip = sequence?.windowAt?.(value.actionTime) ?? null;
        if (value.finished && sequence?.end) value.finished = value.actionTime >= sequence.end;
        break;
      }
      case "reset":
        await command({type: m.type, seed: m.seed});
        for (const sequence of sequences.values()) sequence.warned = 0;
        break;
      case "setActorPartialClip":
        value = await command(
          {type: m.type, entity: m.entity, path: m.path, name: m.name, looping: m.looping ?? true},
          undefined, undefined, m.pap,
        );
        break;
      case "setActorClip": {
        const read = remoteResources(m.id, "actorClip");
        const {id, ...payload} = m;
        value = await command(payload, read);
        break;
      }
      case "setEquipmentStain": {
        const read = remoteResources(m.id, "staining");
        const {id, ...payload} = m;
        value = await command(payload, read);
        break;
      }
      case "setActorEquipmentSlot": {
        const read = remoteResources(m.id, "actorEquipment");
        const {id, ...payload} = m;
        value = await command(payload, read);
        break;
      }
      case "frame": {
        await drainSubmitted();
        value = draw(m);
        const sequence = sequences.get(m.entity ?? focus);
        if (sequence && Number.isInteger(value?.count)) sequence.warned = value.count;
        if (sequence?.end && value?.finished) value.finished = value.age >= sequence.end;
        if (m.report && sequence?.windowAt) value.clip = sequence.windowAt(value.age);
        trackSubmitted();
        break;
      }
      case "captureScreenshot": {
        if (!viewer || !canvas?.convertToBlob) throw Error("当前没有可截图的渲染画面");
        await drainSubmitted();
        try {
          draw({...m, dt: 0}, captureColor(m.overrideBackground));
          const capture = canvas.convertToBlob({type: m.mime || "image/webp", quality: m.quality ?? 0.86});
          await viewer.submitted();
          value = await capture;
        } finally {
          if (m.overrideBackground !== undefined) {
            draw({...m, dt: 0});
            await viewer.submitted();
          }
        }
        break;
      }
      default: throw Error(`Unknown viewport command: ${m.type}`);
    }
    if (deviceLoss) throw Error(deviceLoss);
    self.postMessage({id: m.id, value});
  } catch (error) {
    const message = `${m.type}: ${deviceLoss ?? error.message ?? error}`;
    recordWorkerLog("error", message);
    self.postMessage({id: m.id, deviceLost: Boolean(deviceLoss), error: message});
  }
}
