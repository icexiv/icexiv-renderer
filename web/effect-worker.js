import init, {
  SceneViewportEngine, SkeletonClip,
  c010_windows, c198_windows, compile_scene_document, probe_scene_dependencies, render_capabilities, wasm_panics,
} from "./icexiv_renderer.js";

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
const sequences = new Map();

function metadata(value) {
  return JSON.stringify(value, (_key, field) => ArrayBuffer.isView(field) ? Array.from(field) : field);
}

function command(payload, read, sample) {
  return JSON.parse(viewer.dispatch(metadata(payload), read, sample));
}

function gamePath(path) {
  return path.replaceAll("\\", "/").toLowerCase();
}

function resources(groups) {
  const indexed = new Map();
  for (const [entity, entries] of Object.entries(groups)) {
    const files = new Map();
    for (const [path, bytes] of entries) files.set(gamePath(path), bytes);
    indexed.set(entity, files);
  }
  return (entity, path, exists) => {
    const files = indexed.get(entity);
    const key = gamePath(path);
    return exists ? Boolean(files?.has(key)) : files?.get(key) ?? null;
  };
}

function freeSequences() {
  for (const sequence of sequences.values()) sequence.free?.();
  sequences.clear();
  focus = undefined;
  transport = undefined;
}

async function open(m) {
  await initWasm();
  const next = await SceneViewportEngine.create_with_options(m.canvas, metadata({msaaSamples: m.msaaSamples ?? 4}));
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
function prepareSequence(clips, preview, motion, entity, loopRange) {
  if (!clips.length) return {warnings: []};
  const [windows, warnings] = JSON.parse(c010_windows(metadata(clips), metadata(preview)));
  if (!windows.length) return {warnings};
  if (!motion) throw Error("Active C010 requires a motion resource mapping");
  const {sklb, paps, bone, gapHand, grip} = motion;
  const actor = motion.target === "actor";
  if (!actor && motion.target !== "hand") throw Error("Unknown C010 pose target");
  const {names, restLocals} = actor ? command({type: "rig", entity}) : {};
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
    const clipTime = (clip, window, time) => {
      const duration = clip.durationSeconds();
      const age = time - window.start;
      const looping = loopRange && window.end > loopRange[0] && window.start < loopRange[1];
      return looping && duration > 0 ? age % duration : Math.min(age, duration);
    };
    function sample(time) {
      const i = windows.findIndex(window => window.start <= time && time < window.end);
      if (i < 0) return gap;
      const window = windows[i], next = windows[i + 1];
      const clip = decoded.get(window.name);
      clip.sample(clipTime(clip, window, time));
      if (next && time >= next.start) {
        const incoming = decoded.get(next.name === window.name ? next.occurrence : next.name);
        incoming.sample(clipTime(incoming, next, time));
        clip.blendCurrent(incoming, (time - next.start) / (window.end - next.start));
      }
      return actor ? clip.currentRetargetedLocalPose(names, restLocals) : clip.currentBoneWorld(bone);
    }
    return {warnings, sample, free, end: windows.at(-1).end, windowAt: time => windows.find(w => w.start <= time && time < w.end) ?? null};
  } catch (error) {
    free();
    throw error;
  }
}

function playAction(m) {
  const preview = Number.isFinite(m.actionEnd)
    ? {...m.preview, actionEnd: m.actionEnd, loopRange: m.loopRange}
    : m.preview;
  const sequence = prepareSequence(m.events.clips ?? [], preview, m.motion, m.entity, m.loopRange);
  const [w, h, yaw, pitch, distance] = m.camera ?? [];
  try {
    command({
      type: "playAction", entity: m.entity, actionId: m.actionId, events: m.events.effects,
      preview, endpoints: m.endpoints ?? [], props: m.props ?? [], loopRange: m.loopRange,
      camera: m.camera && {w, h, yaw, pitch, distance, pan: m.pan, roll: m.roll},
    }, resources({[m.entity]: m.entries}), sequence.sample);
  } catch (error) {
    sequence.free?.();
    throw error;
  }
  sequences.get(m.entity)?.free?.();
  sequence.warned = 0;
  sequences.set(m.entity, sequence);
  focus = m.entity;
  return sequence.warnings;
}

function draw(m, background) {
  const {w, h, yaw, pitch, roll, distance, pan, dt, enabled} = m;
  if (canvas.width !== w) canvas.width = w;
  if (canvas.height !== h) canvas.height = h;
  const entity = m.entity ?? focus;
  const sequence = sequences.get(entity);
  return JSON.parse(viewer.step_and_render(metadata({
    w, h, yaw, pitch, roll, distance, pan, dt, enabled, background, entity, transport: m.transport ?? transport, since: sequence?.warned, playing: m.playing ?? false,
  })));
}

function captureColor(srgb) {
  if (srgb == null) return srgb;
  return srgb.map((value, i) => i === 3 ? value : value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4);
}

const dependencyBytes = new Map();
const absentDependencies = new Set();
// Minimal valid 1x1 B8G8R8A8_UNORM .tex stubs returned during dependency probing
// for already-fetched leaf textures so probe rounds never re-copy or decode MBs
// of texture data just to discard the pixels.
function makeTexStub(isArray) {
  const layers = isArray ? 2 : 1;
  const out = new Uint8Array(80 + layers * 4);
  const dv = new DataView(out.buffer);
  dv.setUint32(0, isArray ? 0x10000000 : 0x00800000, true);
  dv.setUint32(4, 0x1450, true);
  dv.setUint16(8, 1, true);
  dv.setUint16(10, 1, true);
  dv.setUint16(12, 1, true);
  out[14] = 1;
  out[15] = isArray ? 2 : 0;
  dv.setUint32(28, 80, true);
  return out;
}
const PROBE_TEX_STUB_2D = makeTexStub(false);
const PROBE_TEX_STUB_ARRAY = makeTexStub(true);
function probeTexBytes(path, bytes) {
  if (!bytes || bytes.byteLength < 80) return bytes;
  if (!path.endsWith(".tex") && !path.endsWith(".atex")) return bytes;
  const attr = new DataView(bytes.buffer, bytes.byteOffset, 4).getUint32(0, true);
  return (attr & 0x10000000) !== 0 ? PROBE_TEX_STUB_ARRAY : PROBE_TEX_STUB_2D;
}

let queue = Promise.resolve();
self.onmessage = ({data}) => { queue = queue.then(() => dispatch(data)); };

async function dispatch(m) {
  try {
    if (m.type === "collectDiagnostics") {
      let diagnostics = {};
      let panics = [];
      try { if (viewer) diagnostics = JSON.parse(viewer.diagnostics()); } catch {}
      try { if (wasmReady) panics = wasm_panics(); } catch {}
      self.postMessage({id: m.id, value: {
        deviceLoss: deviceLoss ?? null, gpu: diagnostics.gpu ?? null, events: diagnostics.events ?? [],
        panics, cachedDependencyFiles: dependencyBytes.size,
        absentProbeCount: absentDependencies.size, logs: [...workerLogs],
      }});
      return;
    }
    if (deviceLoss) throw Error(deviceLoss);
    let value;
    switch (m.type) {
      case "renderCapabilities":
        await initWasm();
        value = JSON.parse(render_capabilities());
        break;
      case "compileScene":
        await initWasm();
        value = JSON.parse(compile_scene_document(metadata(m.scene), m.selection ? metadata(m.selection) : undefined));
        break;
      case "propWindows":
        await initWasm();
        value = JSON.parse(c198_windows(metadata(m.chains), metadata(m.preview)));
        break;
      case "probeReset":
        dependencyBytes.clear();
        absentDependencies.clear();
        break;
      case "probe": {
        await initWasm();
        const t0 = performance.now();
        if (m.reset) {
          dependencyBytes.clear();
          absentDependencies.clear();
        }
        for (const [path,bytes] of m.added) dependencyBytes.set(gamePath(path),bytes);
        for (const path of m.absent) absentDependencies.add(gamePath(path));
        const missing = new Set();
        const read = (name, exists) => {
          const path = gamePath(name);
          const bytes = dependencyBytes.get(path);
          if (exists) {
            if (!bytes && !absentDependencies.has(path)) missing.add(path);
            return Boolean(bytes);
          }
          if (bytes) return probeTexBytes(path, bytes);
          if (absentDependencies.has(path)) return null;
          missing.add(path);
          return false;
        };
        try {probe_scene_dependencies(m.plan,read);}
        catch (e) {if (!missing.size) throw e;}
        value = [...missing];
        console.log(`[icexiv-worker] probe: added=${m.added.length} absent=${m.absent.length} cached=${dependencyBytes.size} -> missing=${value.length} (${(performance.now() - t0).toFixed(1)}ms)`);
        break;
      }

      case "openScene":
        await open(m);
        break;
      case "applyScene":
        value = JSON.parse(viewer.apply_scene(metadata({
          instances: m.instances, territory: m.territory, environment: m.environment,
        }), resources(m.entriesByEntity)));
        freeSequences();
        break;
      case "graphTransport":
        transport = m.entity;
        break;
      case "actionFocus":
        focus = m.entity;
        break;
      case "play-action":
        value = playAction(m);
        break;
      case "stopEntityAction":
        command({type: m.type, entity: m.entity});
        sequences.get(m.entity)?.free?.();
        sequences.delete(m.entity);
        if (focus === m.entity) focus = undefined;
        break;
      case "entityState": {
        value = command({type: m.type, entity: m.entity});
        const sequence = sequences.get(m.entity);
        value.actionClip = sequence?.windowAt?.(value.actionTime) ?? null;
        if (value.finished && sequence?.end) value.finished = value.actionTime >= sequence.end;
        break;
      }
      case "reset":
        command({type: m.type, seed: m.seed});
        for (const sequence of sequences.values()) sequence.warned = 0;
        break;
      case "setActorPartialClip":
        value = command({type: m.type, entity: m.entity, path: m.path, pap: "clip.pap", name: m.name, looping: m.looping ?? true},
          resources({[m.entity]: [["clip.pap", m.pap]]}));
        break;
      case "action-controller":
      case "controller-status":
      case "end-action-commands":
      case "action-trigger":
      case "action-fade":
      case "seekAction":
      case "setActionOccurrenceEnabled":
      case "action-elements":
      case "directional-goal":
      case "action-target": {
        const {id, ...payload} = m;
        value = command({...payload, entity: m.entity ?? focus});
        break;
      }
      case "graphResidents":
      case "graphResidentEnabled":
      case "graphResidentReplay":
      case "graphReparent":
      case "graphEnabled":
      case "entityWorld":
      case "random-state":
      case "actorPartialRigs":
      case "actorPartialSkeleton":
      case "setActorPartialPose":
      case "clearActorPartial":
      case "selectAnimation":
      case "seekMotion":
      case "setRenderSetting":
      case "sceneEnvironment": {
        const {id, ...payload} = m;
        value = command(payload);
        break;
      }
      case "frame": {
        value = draw(m);
        const sequence = sequences.get(m.entity ?? focus);
        if (sequence && Number.isInteger(value?.count)) sequence.warned = value.count;
        if (sequence?.end && value?.finished) value.finished = value.age >= sequence.end;
        if (m.report && sequence?.windowAt) value.clip = sequence.windowAt(value.age);
        await viewer.submitted();
        break;
      }
      case "captureScreenshot": {
        if (!viewer || !canvas?.convertToBlob) throw Error("当前没有可截图的渲染画面");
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
