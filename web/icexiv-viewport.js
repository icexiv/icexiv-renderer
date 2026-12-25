import {
  actionClipLayers,
  computeCanvasPixelSize,
  probeWebGpuAdapter,
  resolveEquipmentSlot,
} from "./scene-recipes.js";
import {projectFfxivTimeline} from "./icexiv-timeline.js";
export {
  EQUIP_SLOT_CATEGORY,
  classifyWebGpuAdapter,
  computeCanvasPixelSize,
  heldAttachment,
  isSoftwareRendererText,
  mountedScene,
  probeWebGpuAdapter,
  resolveEquipmentSlot,
} from "./scene-recipes.js";
const STUDIO_RGB=[37,44,49];
const STUDIO_HEX="#252c31";

const HOME = { yaw: 0.35, pitch: 0.1, roll: 0, zoom: 1, pan: [0, 0] };
const PRESETS = {
  full: { yaw: 0.35, pitch: 0.1, roll: 0, zoom: 1.0, pan: [0, 0] },
  upper: { yaw: 0.25, pitch: 0.08, roll: 0, zoom: 1.45, pan: [0, 0.26] },
  head: { yaw: 0.18, pitch: 0.04, roll: 0, zoom: 2.1, pan: [0, 0.56] },
};
const DEFAULT_LIGHTING = { yaw: 0, key: 1, ambient: 1 };

function parseHexRgb(raw, fallback = STUDIO_HEX) {
  const s = String(raw || "").trim();
  const m6 = /^#?([0-9a-f]{6})$/i.exec(s);
  if (m6) {
    const n = parseInt(m6[1], 16);
    return {
      hex: `#${m6[1].toLowerCase()}`,
      rgb: [((n >> 16) & 255) / 255, ((n >> 8) & 255) / 255, (n & 255) / 255],
    };
  }
  const m3 = /^#?([0-9a-f]{3})$/i.exec(s);
  if (m3) {
    const [r, g, b] = m3[1].toLowerCase().split("").map(c => c + c);
    return {
      hex: `#${r}${g}${b}`,
      rgb: [parseInt(r, 16) / 255, parseInt(g, 16) / 255, parseInt(b, 16) / 255],
    };
  }
  if (raw !== fallback) return parseHexRgb(fallback, STUDIO_HEX);
  return { hex: STUDIO_HEX, rgb: STUDIO_RGB.map(v => v / 255) };
}
const IDENTITY = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1];
const MAX_PITCH = 1.35;
const MIN_ORBIT_COS_PITCH = 0.1;
const orbitDistance = (zoom, w, h) => 2.8 / zoom / Math.min(1, w / h);

/**
 * Map a screen-aligned orbit step `(screenRight, screenUp)` into `(dYaw, dPitch)`
 * for a camera at `(pitch, roll)` so drags and arrow keys move along the rolled
 * screen axes with zero off-axis drift, stay bounded near pitch = ±π/2, and
 * remain bit-identical to `[screenRight, screenUp]` when `roll === 0`.
 */
export function mapScreenOrbitDelta(screenRight, screenUp, pitch = 0, roll = 0) {
  if (!Number.isFinite(roll) || roll === 0) return [screenRight, screenUp];
  const cosRoll = Math.cos(roll);
  const sinRoll = Math.sin(roll);
  const cos2 = cosRoll * cosRoll;
  const sin2 = sinRoll * sinRoll;
  const cosPitch = Number.isFinite(pitch) ? Math.max(MIN_ORBIT_COS_PITCH, Math.cos(pitch)) : 1;
  const rx = screenRight * (cosPitch * cos2 + sin2);
  const ry = screenUp * (cos2 + cosPitch * sin2);
  return [
    (rx * cosRoll - ry * sinRoll) / cosPitch,
    rx * sinRoll + ry * cosRoll,
  ];
}
function actionOwner(action, instances) {
  const available = instances.filter(n => n.asset.kind === "actor" || n.asset.kind === "weapon");
  if (action.target != null) return available.find(n => n.id === action.target);
  const actors = available.filter(n => n.asset.kind === "actor");
  return actors.length === 1 ? actors[0] : available.length === 1 ? available[0] : undefined;
}

function applyActionTiming(timeline, timing) {
  if (!timing?.loopRange || timing.authoredWindows) return timeline;
  const [start, end] = timing.loopRange;
  const duration = start === 0 ? end : (timing.actionEnd ?? timeline.duration);
  const roots = (timeline.roots ?? []).map(root => {
    if (root.kind !== "children" || !String(root.name).includes("骨骼动画")) return root;
    const children = (root.children ?? []).map(child => child.kind === "anim"
      ? {...child, range: [0, duration], contentDuration: duration}
      : child);
    return {...root, range: [0, duration], contentDuration: duration, children};
  });
  return {...timeline, duration, loopRange: timing.loopRange, roots};
}

function actionEndpoints(action,instance) {
  const explicit=action?.endpoints??[];
  if(!action)return [];
  const generated=[];
  for(const {target} of action.preview?.bindings??[]){
    if(target.origin!==1)continue;
    const owned=instance.asset.kind==="actor"?target.kind===0:target.kind===1;
    if(owned&&!explicit.some(e=>e.target.origin===target.origin&&e.target.kind===target.kind&&e.target.id===target.id)){
      generated.push({target,entity:instance.id});
    }
  }
  return [...explicit,...generated];
}

const sdkSearch = new URL(import.meta.url).search;
let renderCapabilitiesPromise = null;
function readRenderCapabilities() {
  if (!renderCapabilitiesPromise) {
    renderCapabilitiesPromise = new Promise((resolve, reject) => {
      const worker = new Worker(new URL("./effect-worker.js" + sdkSearch, import.meta.url), {type:"module"});
      worker.onmessage = ({data}) => {
        if (data.id !== 0) return;
        worker.terminate();
        if (data.error) reject(Error(data.error)); else resolve(data.value);
      };
      worker.onerror = event => { worker.terminate(); reject(Error(event.message || "渲染能力查询失败")); };
      worker.postMessage({type:"renderCapabilities", id:0});
    }).catch(error => { renderCapabilitiesPromise = null; throw error; });
  }
  return renderCapabilitiesPromise;
}
function shortAssetName(path) {
  return String(path || "").split("/").at(-1) || path;
}

const MAX_VIEWPORT_LOGS = 400;
const MAX_DEP_RUNS = 24;
const MAX_RECORDED_ABSENT_PATHS = 64;

// Persist completed source bytes only while the host's resource identity is stable,
// enforcing bounded per-file + per-scope LRU eviction so single-instance sessions
// cannot grow JS heap memory without bound.
const DEFAULT_RESOURCE_CACHE_MAX_BYTES = 192 * 1024 * 1024;
const MAX_RESOURCE_CACHE_GROUPS = 32;
const MAX_RESOURCE_CACHE_FILES_PER_SCOPE = 16384;

export class ResourceCache {
  groups = [];
  bytes = 0;
  maxBytes;
  hits = 0;
  misses = 0;
  evictions = 0;
  evictedBytes = 0;

  constructor(maxBytes = DEFAULT_RESOURCE_CACHE_MAX_BYTES) {
    this.maxBytes = maxBytes;
  }

  setMaxBytes(maxBytes) {
    if (!Number.isFinite(maxBytes) || maxBytes <= 0) {
      throw Error("Expected positive resourceCacheBudgetBytes");
    }
    this.maxBytes = Math.floor(maxBytes);
    this.trim();
  }

  scope(root, identity) {
    if (identity == null) return undefined;
    const index = this.groups.findIndex(scope => scope.root === root && Object.is(scope.identity, identity));
    const scope = index < 0 ? {root, identity, files:new Map(), bytes:0} : this.groups.splice(index, 1)[0];
    this.groups.push(scope);
    this.trim(scope);
    return scope;
  }

  get(scope, path) {
    if (!scope || !scope.files.has(path)) {
      this.misses++;
      return undefined;
    }
    const value = scope.files.get(path);
    // Promote both file and scope recency for true LRU behavior.
    scope.files.delete(path);
    scope.files.set(path, value);
    const scopeIdx = this.groups.indexOf(scope);
    if (scopeIdx >= 0 && scopeIdx !== this.groups.length - 1) {
      this.groups.splice(scopeIdx, 1);
      this.groups.push(scope);
    }
    this.hits++;
    return value;
  }

  put(scope, path, value) {
    if (!scope || !this.groups.includes(scope)) return;
    const prev = scope.files.get(path);
    const prevSize = prev?.byteLength ?? 0;
    const nextSize = value?.byteLength ?? 0;
    if (scope.files.has(path)) {
      scope.files.delete(path);
    } else if (scope.files.size >= MAX_RESOURCE_CACHE_FILES_PER_SCOPE) {
      const [oldPath, oldValue] = scope.files.entries().next().value;
      scope.files.delete(oldPath);
      const size = oldValue?.byteLength ?? 0;
      scope.bytes -= size;
      this.bytes -= size;
      this.evictions++;
      this.evictedBytes += size;
    }
    scope.files.set(path, value);
    scope.bytes += nextSize - prevSize;
    this.bytes += nextSize - prevSize;
    this.trim(scope, path);
  }

  trim(protectedScope = null, protectedPath = null) {
    while (this.groups.length > MAX_RESOURCE_CACHE_GROUPS) {
      const dropped = this.groups.shift();
      this.bytes -= dropped.bytes;
      this.evictions += dropped.files.size;
      this.evictedBytes += dropped.bytes;
    }
    while (this.bytes > this.maxBytes && this.groups.length > 0) {
      if (this.groups.length > 1) {
        const oldest = this.groups.shift();
        this.bytes -= oldest.bytes;
        this.evictions += oldest.files.size;
        this.evictedBytes += oldest.bytes;
        continue;
      }
      // Single active scope (e.g. site-wide single-instance VFS): evict oldest individual files.
      const only = this.groups[0];
      let evictedOne = false;
      for (const [candidatePath, candidateValue] of only.files) {
        if (only === protectedScope && candidatePath === protectedPath && only.files.size > 1) {
          continue;
        }
        only.files.delete(candidatePath);
        const size = candidateValue?.byteLength ?? 0;
        only.bytes -= size;
        this.bytes -= size;
        this.evictions++;
        this.evictedBytes += size;
        evictedOne = true;
        break;
      }
      if (!evictedOne || (only === protectedScope && only.files.size <= 1)) {
        break;
      }
    }
  }

  stats() {
    let entries = 0;
    for (const scope of this.groups) entries += scope.files.size;
    return {
      bytes: this.bytes,
      maxBytes: this.maxBytes,
      entries,
      scopes: this.groups.length,
      hits: this.hits,
      misses: this.misses,
      evictions: this.evictions,
      evictedBytes: this.evictedBytes,
    };
  }
}

function resourceReads(source, groups, signal, cache, progress, onRecord) {
  const states = new Map();
  function stateFor(group) {
    if (!groups.has(group)) throw Error(`Unknown resource scope: ${group}`);
    if (!states.has(group)) {
      const {root, kind} = groups.get(group);
      states.set(group, {root,kind, started: performance.now(), scope:cache.scope(root, source.identityFor?.(root)),
        files:new Map(), exists:new Map(), absent:new Set(), batches:0, count:0, bytes:0, fetchMs:0});
    }
    return states.get(group);
  }

  async function getFile(state, path) {
    if (state.files.has(path)) return state.files.get(path);
    if (state.files.size >= 16384) throw Error("Resource path budget exceeded");
    const promise = (async () => {
      let value = state.scope ? cache.get(state.scope, path) : undefined;
      if (value === undefined) {
        try {
          value = await source.read(path, {root:state.root, signal});
          if (!(value instanceof Uint8Array)) throw Error(`Expected Uint8Array: ${path}`);
        }
        catch (error) {
          if (error?.name !== "NotFoundError") throw error;
          value = null;
        }
        signal.throwIfAborted();
        cache.put(state.scope, path, value);
      }
      if (value === null) state.absent.add(path);
      else {
        const territory = state.kind === "territory";
        state.count++;
        state.bytes += value.byteLength;
        if (value.byteLength > 64 << 20 || state.count > (territory ? 16384 : 1024)
          || state.bytes > (territory ? 256 << 20 : 128 << 20)) throw Error(`Resource budget exceeded: ${path}`);
      }
      return value;
    })();
    state.files.set(path, promise);
    return promise;
  }

  async function get(state, request) {
    const path = request.path.replaceAll("\\", "/").toLowerCase();
    signal.throwIfAborted();
    if (request.exists && source.exists && !state.files.has(path)) {
      if (!state.exists.has(path)) {
        state.exists.set(path, Promise.resolve().then(() => source.exists(path, {root:state.root,signal})).then(found => {
          if (typeof found !== "boolean") throw Error(`Expected boolean: ${path}`);
          if (!found) { state.absent.add(path); state.files.set(path, Promise.resolve(null)); }
          return Boolean(found);
        }));
      }
      return state.exists.get(path);
    }
    const bytes = await getFile(state, path);
    return request.exists ? bytes !== null : bytes;
  }

  return {
    async readBatch(group, requests) {
      signal.throwIfAborted();
      if (!requests.length) return [];
      const state = stateFor(group);
      state.batches++;
      const started = performance.now();
      const results = new Array(requests.length), indices = requests.keys();
      let remaining = requests.length;
      await Promise.all(Array.from({length:Math.min(8, requests.length)}, async () => {
        for (const index of indices) {
          try {
            results[index] = await get(state, requests[index]);
            signal.throwIfAborted();
          } catch (error) {
            results[index] = {error: String(error?.message ?? error), cancelled: signal.aborted || error?.name === "AbortError"};
          }
          remaining--;
          progress(state.kind, state.count, state.count + remaining, shortAssetName(requests[index].path));
        }
      }));
      state.fetchMs += performance.now() - started;
      return results;
    },
    finish(error) {
      for (const state of states.values()) onRecord({
        t: performance.now(), kind: state.kind, root: state.root, status:signal.aborted ? "cancelled" : error ? "error" : "ok",
        batches: state.batches, fileCount: state.count, bytes: state.bytes, fetchMs: state.fetchMs,
        totalMs: performance.now() - state.started, absentCount: state.absent.size,
        absentPaths: [...state.absent].slice(0, MAX_RECORDED_ABSENT_PATHS),
        ...(error && {error:String(error?.message ?? error)}),
      });
    },
  };
}

export class IcexivViewport extends HTMLElement {
  #worker; #observer; #visibility; #raf = 0; #epoch = 0; #drag = null;
  #onScreen = true; #canvasUsed = false; #loaded = false;
  #pending = new Map(); #seq = 0; #busy = false; #dirty = false;
  #yaw = HOME.yaw; #pitch = HOME.pitch; #roll = HOME.roll; #zoom = HOME.zoom; #pan = [...HOME.pan];
  #bgMode = "studio"; #bgColor = STUDIO_HEX;
  #lighting = { ...DEFAULT_LIGHTING };
  #probe = {mode: "procedural"};
  #msaaSamples = null;
  #frameOptions = {};
  #modelLod = "auto";
  #colorLut = null;
  #lens = null;
  #accumulationFrames = 0;
  #lightingEffects = {shadowsEnabled: false, ssaoEnabled: false, dofEnabled: false, taaEnabled: false, colorGradeStrength: 0};
  #msaaTail = Promise.resolve();
  #renderCapabilities = null;
  #visorAnimating = false;
  #paused = true; #lastTime; #currentTime = 0; #duration = 0; #loopRange = null;
  #timeline = null; #actionActive = false; #actorPlaying = false; #residentPlaying = false; #reported = false;
  #pendingSeek = null;
  #scene; #source; #selection;
  #loadAbort; #loadTail = Promise.resolve();
  #playback; #warnings = []; #hasResidents = false; #residents = [];
  #variantGroups; #transport;
  #compiled; #animations = new Map();
  #actorClipGen = new Map(); #actorClipAbort = new Map();
  #assembling = false;
  #actionTimelines=new Map(); #focus; #actionTimeline = null;
  #resourceCache = new ResourceCache();
  #assetCacheBudgetBytes = null;
  #keepAlive = false;
  #parked = false;
  #explicitlyParked = false;
  #autoParked = false;
  #observing = false;
  #logs=[]; #depRuns=[]; #lastGpuDiagnostics=null; #adapterProbe=null; #lastError=null; #deviceLoss=null;
  #pushLog(entry) {
    if (!entry) return;
    if (this.#logs.length >= MAX_VIEWPORT_LOGS) this.#logs.shift();
    this.#logs.push(entry);
  }

  #log(level, message, echo = true) {
    const text = String(message ?? "");
    if (echo) {
      if (level === "error") console.error(text);
      else if (level === "warn") console.warn(text);
      else console.log(text);
    }
    this.#pushLog({
      t: Number(performance.now().toFixed(1)),
      source: "viewport",
      level,
      message: text.slice(0, 2000),
    });
  }

  #recordDepRun = (rec) => {
    if (this.#depRuns.length >= MAX_DEP_RUNS) this.#depRuns.shift();
    this.#depRuns.push(rec);
    if (rec.status === "ok") {
      this.#log("info", `[icexiv-viewport] readBatch(${rec.kind}, ${shortAssetName(rec.root)}): batches=${rec.batches} files=${rec.fileCount} absent=${rec.absentCount} (${(rec.bytes / (1024 * 1024)).toFixed(2)}MB) fetch=${rec.fetchMs}ms total=${rec.totalMs}ms`);
    } else {
      this.#log(rec.status === "cancelled" ? "info" : "error", `[icexiv-viewport] readBatch(${rec.kind}, ${shortAssetName(rec.root)}) ${rec.status} after ${rec.batches} batches: ${rec.error}`);
    }
  };

  constructor() {
    super();
    const root = this.attachShadow({ mode: "open" });
    root.innerHTML = `<style>
      :host { display: block; min-width: 0; position: relative; background: var(--viewport-bg, rgb(${STUDIO_RGB.join(" ")})); }
      :host([data-bg-mode="transparent"]) {
        background-color: #1e2227;
        background-image:
          linear-gradient(45deg, #2a3038 25%, transparent 25%),
          linear-gradient(-45deg, #2a3038 25%, transparent 25%),
          linear-gradient(45deg, transparent 75%, #2a3038 75%),
          linear-gradient(-45deg, transparent 75%, #2a3038 75%);
        background-size: 16px 16px;
        background-position: 0 0, 0 8px, 8px -8px, -8px 0;
      }
      :host([hidden]) { display: none; }
      canvas { display: block; width: 100%; height: var(--viewport-height, clamp(16rem, 45vw, 29rem)); touch-action: none; user-select: none; -webkit-user-select: none; -webkit-touch-callout: none; cursor: grab; background: transparent; }
      canvas:active { cursor: grabbing; }
      canvas:focus-visible { outline: 2px solid var(--accent, #17665d); outline-offset: -3px; }
    </style><canvas tabindex="0" aria-label="3D 预览画布，左键或单指拖动旋转，右键、Shift 或双指拖动平移，滚轮或双指捏合缩放，方向键微调，Home 复位"></canvas>`;
    this.#bindCanvas(root.querySelector("canvas"));
  }

  get paused() { return this.#paused; }
  get parked() { return this.#parked; }
  /**
   * When `true` (or when `keep-alive` / `persist` attribute is present), DOM
   * disconnects park the viewport without destroying the Worker or GPUDevice.
   * Defaults to `false` (preserving legacy `disconnectedCallback -> dispose()`).
   */
  get keepAlive() {
    return this.#keepAlive
      || Boolean(this.hasAttribute?.("keep-alive"))
      || Boolean(this.hasAttribute?.("persist"));
  }
  set keepAlive(value) {
    const next = Boolean(value);
    this.#keepAlive = next;
    if (next) this.setAttribute?.("keep-alive", "");
    else {
      this.removeAttribute?.("keep-alive");
      this.removeAttribute?.("persist");
    }
  }
  get currentTime() { return this.#currentTime; }
  get duration() { return this.#duration; }
  get timeline() { return this.#timeline; }
  get zoom() { return this.#zoom; }
  get residentEnabled() { return this.#residentPlaying; }
  get isFallbackAdapter() {
    return Boolean(
      this.#lastGpuDiagnostics?.isFallbackAdapter
      || this.#lastGpuDiagnostics?.adapter?.isFallbackAdapter
      || this.#adapterProbe?.isFallbackAdapter
    );
  }
  get softwareFallback() {
    return Boolean(
      this.#lastGpuDiagnostics?.softwareFallback
      || this.#lastGpuDiagnostics?.adapter?.softwareFallback
      || this.#lastGpuDiagnostics?.deviceCapabilities?.softwareFallback
      || this.#adapterProbe?.softwareFallback
      || this.isFallbackAdapter
    );
  }
  get shadowsEnabled() { return this.#lightingEffects.shadowsEnabled; }
  get ssaoEnabled() { return this.#lightingEffects.ssaoEnabled; }
  setShadowsEnabled(value) { return this.#setVisibility("shadowsEnabled", value); }
  setSsaoEnabled(value) { return this.#setVisibility("ssaoEnabled", value); }
  get dofEnabled() { return this.#lightingEffects.dofEnabled; }
  get taaEnabled() { return this.#lightingEffects.taaEnabled; }
  get colorGradeStrength() { return this.#lightingEffects.colorGradeStrength; }
  async setDepthOfField(lens) {
    const fields = ["focusDistance", "focusRange", "nearRadius", "farRadius"];
    if (!fields.every(k => Number.isFinite(lens?.[k]) && lens[k] >= 0)) throw Error("Expected finite nonnegative lens parameters");
    const settings = Object.fromEntries(fields.map(k => [k, lens[k]]));
    if (this.#worker) {
      await this.#loadTail;
      await this.#send("setDepthOfField", {lens: settings});
    }
    this.#lens = settings;
    this.frame();
  }
  async setColorLut(lut) {
    if (lut !== null && (!Number.isInteger(lut.side) || lut.side < 2 || lut.side > 64 ||
        !Array.isArray(lut.rgb) || lut.rgb.length !== lut.side ** 3 ||
        !lut.rgb.every(c => Array.isArray(c) && c.length === 3 && c.every(v => Number.isInteger(v) && v >= 0 && v <= 255)))) {
      throw Error("Expected a 2..64 RGB cube with red varying fastest");
    }
    const cube = structuredClone(lut);
    if (this.#worker) {
      await this.#loadTail;
      await this.#send("setColorLut", cube ?? {side: 0, rgb: null});
    }
    this.#colorLut = cube;
    this.frame();
  }
  setDofEnabled(value) { return this.#setVisibility("dofEnabled", value); }
  setTaaEnabled(value) { return this.#setVisibility("taaEnabled", value); }
  setColorGradeStrength(value) {
    if (!Number.isFinite(value) || value < 0 || value > 1) throw Error("Expected LUT strength in [0,1]");
    return this.#applyEffect("colorGradeStrength", value);
  }
  async #setVisibility(setting, value) {
    if (typeof value !== "boolean") throw Error(`Expected a boolean for ${setting}`);
    return this.#applyEffect(setting,value);
  }
  async #applyEffect(setting,value) {
    if (this.#worker) {
      await this.#loadTail;
      await this.#send("setRenderSetting", {setting, value});
    }
    this.#lightingEffects[setting] = value;
    this.frame();
  }
  /** Automatic camera-distance selection or the requested model detail level. */
  get modelLod() { return this.#modelLod; }
  async setModelLod(value) {
    if (!["auto", 0, 1, 2].includes(value)) throw Error("Invalid model LOD");
    if (this.#worker) {
      await this.#loadTail;
      await this.#send("setRenderSetting", {setting: "modelLod", value});
    }
    this.#modelLod = value;
    this.frame();
  }

  get frameOptions() { return {...this.#frameOptions}; }
  set frameOptions(options) {
    this.#frameOptions = {...options};
    this.frame();
  }

  /** Scene MSAA sample count; null until the renderer has supplied its default. */
  get msaaSamples() { return this.#msaaSamples; }
  set msaaSamples(value) {
    if (value !== 1 && value !== 4) throw Error("MSAA 采样数必须为 1 或 4");
    if (value === this.#msaaSamples) return;
    if (this.#worker || this.#assembling) {
      this.setMsaaSamples(value).catch(error => this.#emit("error", error));
    } else {
      this.#msaaSamples = value;
    }
  }

  /** Renderer-owned settings schema; safe to call before opening a scene. */
  async getRenderCapabilities() {
    if (!this.#renderCapabilities) {
      this.#renderCapabilities = this.#worker
        ? await this.#send("renderCapabilities")
        : await readRenderCapabilities();
    }
    return structuredClone(this.#renderCapabilities);
  }

  /** Read a setting advertised by getRenderCapabilities(); null means renderer default not resolved yet. */
  async getRenderSetting(id) {
    const capabilities = await this.getRenderCapabilities();
    const setting = capabilities.settings.find(item => item.id === id);
    if (!setting) throw Error(`Unknown render setting: ${id}`);
    if (!(setting.getter in this)) throw Error(`Renderer cannot read setting: ${id}`);
    const read = this[setting.getter];
    return typeof read === "function" ? read.call(this) : read;
  }

  /** Validate and apply a setting advertised by getRenderCapabilities(). */
  async setRenderSetting(id, value) {
    const capabilities = await this.getRenderCapabilities();
    const setting = capabilities.settings.find(item => item.id === id);
    if (!setting) throw Error(`Unknown render setting: ${id}`);
    if (!setting.runtimeSwitchable) throw Error(`Render setting is not runtime switchable: ${id}`);
    if (setting.type === "enum" && !setting.values.some(item => Object.is(item.value, value))) {
      throw Error(`Invalid value for render setting ${id}: ${value}`);
    }
    if (setting.type === "boolean" && typeof value !== "boolean") {
      throw Error(`Render setting ${id} requires a boolean`);
    }
    if (setting.type === "number") {
      if (typeof value !== "number" || !Number.isFinite(value)
        || setting.min !== undefined && value < setting.min
        || setting.max !== undefined && value > setting.max
        || setting.step !== undefined && setting.step > 0 && Math.abs(value / setting.step - Math.round(value / setting.step)) > 1e-7) {
        throw Error(`Invalid value for render setting ${id}: ${value}`);
      }
    }
    const apply = this[setting.setter];
    if (typeof apply !== "function") throw Error(`Renderer cannot apply setting: ${id}`);
    await apply.call(this, value);
    this.dispatchEvent(new CustomEvent("rendersettingchange", {bubbles:true, detail:{id, value}}));
  }

  /** Recreate GPU pipelines at runtime, preserving scene selection, camera and playback time. */
  async setMsaaSamples(value) {
    if (value !== 1 && value !== 4) throw Error("MSAA 采样数必须为 1 或 4");
    const change = this.#msaaTail.then(() => this.#changeMsaaSamples(value));
    this.#msaaTail = change.catch(() => {});
    return change;
  }

  async #changeMsaaSamples(value) {
    if (value === this.#msaaSamples) return;
    if (this.#worker) {
      await this.#loadTail;
      await this.#send("setRenderSetting", {setting: "msaa", value});
    }
    this.#msaaSamples = value;
    this.frame();
    this.dispatchEvent(new CustomEvent("msaachange", {bubbles:true, detail:{msaaSamples:value}}));
  }

  #emit(name, detail) {
    if (name === "error") {
      const msg = detail?.message ?? String(detail);
      this.#lastError = { t: Number(performance.now().toFixed(1)), message: msg };
      this.#log("error", `[icexiv-viewport] error: ${msg}`, false);
    } else if (name === "renderwarning" && Array.isArray(detail) && detail.length) {
      this.#log("warn", `[icexiv-viewport] renderwarning: ${detail.join("; ")}`, false);
    }
    this.dispatchEvent(new CustomEvent(name, { bubbles: true, detail }));
  }

  #pointers = new Map();
  #pinch = null;
  #pinchEnded = false;
  #windowWheel = null;

  #panScale(c) {
    const h = Math.max(1, c.clientHeight || c.getBoundingClientRect?.().height || 0);
    const w = Math.max(1, c.clientWidth || c.getBoundingClientRect?.().width || 0);
    const aspectScale = Math.min(1, w / h);
    // 2 * orbitDistance(zoom, w, h) * tan(fovY / 2) / cssHeight
    return (2 * 2.8 * Math.tan(Math.PI / 8)) / (Math.max(0.35, this.#zoom) * aspectScale * h);
  }

  #bindCanvas(c) {
    c.oncontextmenu = (e) => e.preventDefault();
    const MIN_PINCH_DIST = 16;
    const handleWheel = (e) => {
      e.preventDefault();
      if (e.ctrlKey) {
        this.#scale(Math.exp(-Math.max(-80, Math.min(80, e.deltaY)) * 0.01));
      } else {
        const dy = e.deltaMode === 1 ? e.deltaY * 18 : e.deltaMode === 2 ? e.deltaY * 120 : e.deltaY;
        this.#scale(Math.exp(-Math.max(-140, Math.min(140, dy)) * 0.0018));
      }
    };
    const stopDrag = () => {
      this.#drag = null;
      if (this.#windowWheel) {
        window.removeEventListener("wheel", this.#windowWheel, { passive: false });
        this.#windowWheel = null;
      }
    };
    const updatePinch = () => {
      if (this.#pointers.size < 2) { this.#pinch = null; return; }
      const [a, b] = [...this.#pointers.values()];
      this.#pinch = {
        dist: Math.hypot(b.x - a.x, b.y - a.y),
        cx: (a.x + b.x) * 0.5,
        cy: (a.y + b.y) * 0.5,
      };
    };
    c.onpointerdown = (e) => {
      if (e.pointerType === "touch") {
        e.preventDefault();
        try { c.setPointerCapture(e.pointerId); } catch {}
        this.#pointers.set(e.pointerId, { x: e.clientX, y: e.clientY });
        if (this.#pointers.size >= 2) {
          this.#pinchEnded = true;
          stopDrag();
          updatePinch();
        } else if (!this.#pinchEnded) {
          this.#drag = { id: e.pointerId, x: e.clientX, y: e.clientY, mode: "orbit" };
        }
        return;
      }
      if (!e.isPrimary) return;
      const pan = e.button === 2 || e.button === 1 || (e.button === 0 && e.shiftKey);
      if (e.button !== 0 && !pan) return;
      e.preventDefault();
      try { c.setPointerCapture(e.pointerId); } catch {}
      this.#drag = { id: e.pointerId, x: e.clientX, y: e.clientY, mode: pan ? "pan" : "orbit" };
      if (!this.#windowWheel) {
        this.#windowWheel = (we) => {
          if (we.target === c) return;
          handleWheel(we);
        };
        window.addEventListener("wheel", this.#windowWheel, { passive: false });
      }
    };
    const releasePointer = (e) => {
      if (this.#pointers.delete(e.pointerId)) {
        if (this.#pointers.size >= 2) {
          updatePinch();
        } else {
          this.#pinch = null;
          if (this.#pointers.size === 0) {
            this.#pinchEnded = false;
            stopDrag();
          } else if (!this.#pinchEnded) {
            const [id, pt] = this.#pointers.entries().next().value;
            this.#drag = { id, x: pt.x, y: pt.y, mode: "orbit" };
          } else {
            stopDrag();
          }
        }
        return;
      }
      if (this.#drag?.id === e.pointerId) stopDrag();
    };
    c.onpointerup = releasePointer;
    c.onpointercancel = releasePointer;
    c.onlostpointercapture = releasePointer;
    c.onpointermove = (e) => {
      if (e.pointerType === "touch" && this.#pointers.has(e.pointerId)) {
        this.#pointers.set(e.pointerId, { x: e.clientX, y: e.clientY });
        if (this.#pointers.size >= 2 && this.#pinch) {
          const [a, b] = [...this.#pointers.values()];
          const dist = Math.hypot(b.x - a.x, b.y - a.y);
          const cx = (a.x + b.x) * 0.5;
          const cy = (a.y + b.y) * 0.5;
          const dcx = cx - this.#pinch.cx;
          const dcy = cy - this.#pinch.cy;
          let changed = false;
          if (dist >= MIN_PINCH_DIST && this.#pinch.dist >= MIN_PINCH_DIST) {
            const ratio = Math.max(0.5, Math.min(2.0, dist / this.#pinch.dist));
            const nextZoom = Math.min(4.5, Math.max(0.35, this.#zoom * ratio));
            if (nextZoom !== this.#zoom) {
              this.#zoom = nextZoom;
              changed = true;
            }
          }
          if (this.#applyPanScreenDelta(c, dcx, dcy)) changed = true;
          this.#pinch = { dist, cx, cy };
          if (changed) {
            this.#emitCamera();
            this.frame();
          }
          return;
        }
      }
      if (!this.#drag || this.#drag.id !== e.pointerId || !c.hasPointerCapture(e.pointerId)) return;
      const dx = e.clientX - this.#drag.x;
      const dy = e.clientY - this.#drag.y;
      if (this.#drag.mode === "pan") {
        if (this.#applyPanScreenDelta(c, dx, dy)) {
          this.#emitCamera();
          this.frame();
        }
      } else {
        this.#orbit(-dx * 0.01, dy * 0.01);
      }
      this.#drag.x = e.clientX;
      this.#drag.y = e.clientY;
    };
    c.addEventListener("wheel", handleWheel, { passive: false });
    c.onkeydown = (e) => {
      const move = { ArrowLeft: [-0.14, 0], ArrowRight: [0.14, 0], ArrowUp: [0, 0.12], ArrowDown: [0, -0.12] }[e.key];
      if (move) this.#orbit(...move);
      else if (e.key === "Home") this.resetCamera();
      else if (["+", "=", "-"].includes(e.key)) this.#scale(e.key === "-" ? 1 / 1.12 : 1.12);
      else return;
      e.preventDefault();
    };
  }

  #emitCamera() {
    this.dispatchEvent(new CustomEvent("camerachange", { bubbles: true, detail: this.getCamera() }));
  }

  #orbit(screenRight, screenUp) {
    const [dYaw, dPitch] = mapScreenOrbitDelta(screenRight, screenUp, this.#pitch, this.#roll);
    this.#yaw += dYaw;
    this.#pitch = Math.max(-MAX_PITCH, Math.min(MAX_PITCH, this.#pitch + dPitch));
    this.#emitCamera();
    this.frame();
  }
  #scale(f) { this.#zoom = Math.min(4.5, Math.max(0.35, this.#zoom * f)); this.#emitCamera(); this.frame(); }
  #applyPanScreenDelta(c, dx, dy) {
    const scale = this.#panScale(c);
    const nextPanX = Math.max(-1.5, Math.min(1.5, this.#pan[0] - dx * scale));
    const nextPanY = Math.max(-1.5, Math.min(1.5, this.#pan[1] + dy * scale));
    if (nextPanX === this.#pan[0] && nextPanY === this.#pan[1]) return false;
    this.#pan[0] = nextPanX;
    this.#pan[1] = nextPanY;
    return true;
  }

  setZoom(zoom) { this.#zoom = Math.min(4.5, Math.max(0.35, Number(zoom) || 1)); this.#emitCamera(); this.frame(); }

  getCamera() {
    return { yaw: this.#yaw, pitch: this.#pitch, roll: this.#roll, zoom: this.#zoom, pan: [...this.#pan] };
  }

  async setCamera({ yaw, pitch, roll, zoom, pan } = {}) {
    if (Number.isFinite(yaw)) this.#yaw = yaw;
    if (Number.isFinite(pitch)) this.#pitch = Math.max(-MAX_PITCH, Math.min(MAX_PITCH, pitch));
    if (Number.isFinite(roll)) this.#roll = Math.max(-Math.PI, Math.min(Math.PI, roll));
    if (Number.isFinite(zoom)) this.#zoom = Math.min(4.5, Math.max(0.35, zoom));
    if (Array.isArray(pan) && pan.length >= 2) {
      this.#pan = [
        Math.max(-1.5, Math.min(1.5, Number(pan[0]) || 0)),
        Math.max(-1.5, Math.min(1.5, Number(pan[1]) || 0)),
      ];
    }
    this.#emitCamera();
    this.frame();
  }

  async setCameraPreset(name) {
    if (this.#worker && this.taaEnabled) await this.#send("resetTemporalHistory");
    const p = PRESETS[name] || HOME;
    this.#yaw = p.yaw; this.#pitch = p.pitch; this.#roll = p.roll ?? 0; this.#zoom = p.zoom; this.#pan = [...p.pan];
    this.#emitCamera();
    this.frame();
  }

  resetCamera() { return this.setCameraPreset("full"); }

  #applyHostBackgroundStyle() {
    if (this.#bgMode === "transparent") {
      this.setAttribute("data-bg-mode", "transparent");
      this.style.removeProperty("--viewport-bg");
    } else if (this.#bgMode === "solid") {
      this.removeAttribute("data-bg-mode");
      this.style.setProperty("--viewport-bg", this.#bgColor);
    } else {
      this.removeAttribute("data-bg-mode");
      this.style.removeProperty("--viewport-bg");
    }
  }

  getSceneEnvironment() {
    return {
      background: { mode: this.#bgMode, color: this.#bgColor },
      lighting: structuredClone(this.#lighting),
      probe: structuredClone(this.#probe),
    };
  }

  async setSceneEnvironment({ background, lighting, probe } = {}) {
    if (background) {
      if (background.color !== undefined) {
        this.#bgColor = parseHexRgb(background.color, this.#bgColor).hex;
      }
      if (background.mode === "studio" || background.mode === "solid" || background.mode === "transparent") {
        this.#bgMode = background.mode;
      } else if (background.color !== undefined) {
        this.#bgMode = "solid";
      }
      this.#applyHostBackgroundStyle();
    }
    if (lighting) {
      if (Number.isFinite(lighting.yaw)) this.#lighting.yaw = Math.max(-Math.PI, Math.min(Math.PI, lighting.yaw));
      if (Number.isFinite(lighting.key)) this.#lighting.key = Math.max(0, Math.min(4, lighting.key));
      if (Number.isFinite(lighting.ambient)) this.#lighting.ambient = Math.max(0, Math.min(4, lighting.ambient));
    }
    const environment = this.getSceneEnvironment();
    if (lighting?.localLights !== undefined) {
      if (Array.isArray(lighting.localLights) && !lighting.localLights.length) delete environment.lighting.localLights;
      else environment.lighting.localLights = structuredClone(lighting.localLights);
    }
    if (probe === null) environment.probe = {mode: "procedural"};
    else if (probe) Object.assign(environment.probe, structuredClone(probe));
    if (this.#worker) {
      if (this.#source) {
        const groups = new Map([["scene/", {root: "exd/territorytype.exh", kind: "environment"}]]);
        await this.#withResources("sceneEnvironment", {environment}, groups, this.#source, this.#loadAbort.signal);
      } else {
        await this.#send("sceneEnvironment", {environment});
      }
    }
    this.#lighting = environment.lighting;
    this.#probe = environment.probe;
    this.dispatchEvent(new CustomEvent("environmentchange", { bubbles: true, detail: this.getSceneEnvironment() }));
    this.frame();
  }

  async resetSceneEnvironment() {
    return this.setSceneEnvironment({
      background: { mode: "studio", color: STUDIO_HEX },
      lighting: { ...DEFAULT_LIGHTING, localLights: [] },
      probe: null,
    });
  }

  #resize() {
    const c = this.shadowRoot.querySelector("canvas"), box = c.getBoundingClientRect();
    return computeCanvasPixelSize(box.width, box.height, globalThis.devicePixelRatio || 1, {
      softwareFallback: this.softwareFallback,
      qualityTier: this.#frameOptions?.qualityTier,
    });
  }

  async #withResources(type, args, groups, source, signal) {
    const reader = resourceReads(source, groups, signal, this.#resourceCache,
      (kind, done, total, detail) => this.#progress(kind, done, total, detail), this.#recordDepRun);
    try {
      const result = await this.#send(type, args, [], reader.readBatch);
      reader.finish();
      return result;
    } catch (error) {
      reader.finish(error);
      signal.throwIfAborted();
      throw error;
    }
  }

  #send(type, args = {}, transfer = [], readBatch) {
    if (!this.#worker) return Promise.reject(Error("场景尚未打开"));
    return new Promise((resolve, reject) => {
      const id = ++this.#seq;
      this.#pending.set(id, { resolve, reject, readBatch });
      this.#worker.postMessage({ ...args, type, id }, transfer);
    });
  }

  #progress(phase, done = 0, total = 0, detail = "") {
    this.#emit("loadprogress", { phase, done, total, detail });
  }

  async #startScene() {
    const epoch = this.#epoch;
    this.#emit("loading");
    this.#progress("engine");
    const canvas = this.shadowRoot.querySelector("canvas").transferControlToOffscreen();
    this.#canvasUsed = true;
    const worker = this.#worker = new Worker(new URL("./effect-worker.js" + sdkSearch, import.meta.url), { type: "module" });
    this.#deviceLoss = null;
    this.#lastGpuDiagnostics = null;
    this.#adapterProbe = null;
    worker.onmessage = ({ data }) => {
      if (data.readBatch) {
        const {id, batch, group, requests} = data.readBatch;
        const call = this.#pending.get(id);
        (async () => {
          if (!call?.readBatch) throw Error("Resource operation is no longer active");
          const values = await call.readBatch(group, requests);
          worker.postMessage({resourceBatch: batch, values});
        })().catch(error => worker.postMessage({resourceBatch:batch, error:{error:String(error?.message ?? error), cancelled:error?.name === "AbortError"}}));
        return;
      }
      if (data.log) { this.#pushLog(data.log); return; }
      if (data.gpuDiagnostics) { this.#lastGpuDiagnostics = data.gpuDiagnostics; return; }
      const { id, value, error, deviceLost, superseded } = data;
      const call = this.#pending.get(id); this.#pending.delete(id);
      if (deviceLost) {
        this.#deviceLoss = error || "WebGPU device lost";
        this.pause();
      }
      if (superseded) {
        const abortError = new Error(error || "Scene load superseded");
        abortError.name = "AbortError";
        abortError.superseded = true;
        call?.reject(abortError);
      } else if (error) {
        call?.reject(Error(error));
      } else {
        call?.resolve(value);
      }
    };
    worker.onerror = (e) => {
      const error = Error(e.message || "渲染 Worker 加载失败");
      for (const call of this.#pending.values()) call.reject(error);
      this.#pending.clear();
      this.#emit("error", error);
    };
    const [capabilities, adapterProbe] = await Promise.all([
      this.getRenderCapabilities(),
      probeWebGpuAdapter(),
    ]);
    this.#adapterProbe = adapterProbe;
    if (this.#msaaSamples === null) {
      const msaa = capabilities.settings.find(setting => setting.id === "msaa");
      if (!msaa) throw Error("Renderer did not advertise MSAA settings");
      this.#msaaSamples = msaa.default;
    }
    await this.#send("openScene", {
      canvas,
      msaaSamples: this.#msaaSamples,
      ...(this.#assetCacheBudgetBytes !== null ? { assetCacheBudgetBytes: this.#assetCacheBudgetBytes } : {}),
      ...(adapterProbe ? {
        isFallbackAdapter: adapterProbe.isFallbackAdapter,
        softwareFallback: adapterProbe.softwareFallback,
        adapterInfo: adapterProbe.info,
      } : {}),
    }, [canvas]);
    if (this.#lens) await this.#send("setDepthOfField", {lens: this.#lens});
    if (this.#colorLut) await this.#send("setColorLut", this.#colorLut);
    for (const [setting, value] of Object.entries(this.#lightingEffects)) {
      if (value) await this.#send("setRenderSetting", {setting, value});
    }
    if (this.#modelLod !== "auto") await this.#send("setRenderSetting", {setting: "modelLod", value: this.#modelLod});
    if (epoch !== this.#epoch) return;
    this.#observeCanvas();
    this.frame();
  }
  #observeCanvas() {
    if (this.#observing) return;
    this.#observing = true;
    this.#observer = new ResizeObserver(() => this.frame());
    this.#observer.observe(this.shadowRoot.querySelector("canvas"));
    window.addEventListener("resize", this.frame);
    this.#visibility = new IntersectionObserver(([e]) => { this.#onScreen = e.isIntersecting; this.#wake(); });
    this.#visibility.observe(this);
    document.addEventListener("visibilitychange", this.#wake);
    this.#loaded = true;
  }

  #unobserveCanvas() {
    if (!this.#observing) return;
    this.#observing = false;
    window.removeEventListener("resize", this.frame);
    this.#observer?.disconnect();
    this.#observer = undefined;
    this.#visibility?.disconnect();
    this.#visibility = undefined;
    document.removeEventListener("visibilitychange", this.#wake);
  }

  /**
   * Configure bounded LRU memory limits for GPU assets and JS VFS byte cache.
   */
  async setCacheBudgets({ assetCacheBudgetBytes, resourceCacheBudgetBytes } = {}) {
    if (resourceCacheBudgetBytes !== undefined) {
      this.#resourceCache.setMaxBytes(resourceCacheBudgetBytes);
    }
    if (assetCacheBudgetBytes !== undefined) {
      if (!Number.isFinite(assetCacheBudgetBytes) || assetCacheBudgetBytes <= 0) {
        throw Error("Expected positive assetCacheBudgetBytes");
      }
      const bytes = Math.floor(assetCacheBudgetBytes);
      this.#assetCacheBudgetBytes = bytes;
      if (this.#worker) {
        await this.#loadTail;
        await this.#send("setAssetCacheBudget", { bytes });
      }
    }
  }

  /**
   * Park an idle viewport for site-wide single-instance reuse: stops RAF,
   * drains in-flight GPU work, and releases regenerable transient offscreen
   * RenderTargets (MSAA, history, shadow/AO, post-process) while preserving
   * compiled pipelines, WASM instance, and bounded asset caches.
   */
  async park() {
    this.#explicitlyParked = true;
    this.#autoParked = false;
    this.#parked = true;
    cancelAnimationFrame(this.#raf);
    this.#raf = 0;
    this.#lastTime = undefined;
    this.#dirty = false;
    this.#unobserveCanvas();
    let result = { parked: true, releasedTransientBytes: 0, offscreenPeakBytes: 0 };
    if (this.#worker) {
      await this.#loadTail;
      if (this.#worker) {
        result = await this.#send("park");
      }
    }
    this.#emit("park", result);
    return result;
  }

  /**
   * Resume a parked viewport: re-activates canvas observers and renders a clean
   * first frame with transient targets rebuilt on demand (0 black frames / 0 errors).
   */
  async resume() {
    const wasParked = this.#parked;
    this.#explicitlyParked = false;
    this.#autoParked = false;
    this.#parked = false;
    this.#lastTime = undefined;
    this.#onScreen = true;
    let result = { parked: false };
    if (this.#worker) {
      this.#observeCanvas();
      await this.#loadTail;
      if (this.#worker) {
        result = await this.#send("resume");
        if (this.#loaded && !this.#assembling && this.#scene) {
          await this.#renderFrame(0);
        }
      }
      this.#wake();
    }
    if (wasParked) this.#emit("resume", result);
    return result;
  }

  /**
   * Detach the element from its current DOM container without tearing down the
   * Worker or GPUDevice. Automatically enables `keepAlive` and parks transient VRAM.
   */
  async detach() {
    this.keepAlive = true;
    const result = await this.park();
    this.remove?.();
    return result;
  }

  /**
   * Mount into `container` (if provided) and resume rendering cleanly.
   */
  async attach(container) {
    if (container && typeof container.appendChild === "function" && this.parentNode !== container) {
      container.appendChild(this);
    }
    return this.resume();
  }

  get sceneControls() {
    const choices = xs => (xs ?? []).map(({id, label}) => ({id, label: label ?? id}));
    const actions = (this.#scene?.actions ?? []).map(action => ({
      id: action.id, label: action.label ?? action.id, target: actionOwner(action, this.#compiled.instances)?.id,
    }));
    return { actions,
      selected: {...this.#selection}, resident: this.#hasResidents,
      residents: this.#residents.map(r => ({...r})),
      variants:Object.fromEntries(Array.from(this.#variantGroups??[],([k,v])=>[k,choices(v)])),
      animations:Object.fromEntries(this.#animations),transport:this.#transport,
      entityActions:Object.fromEntries([...this.#actionTimelines].map(([id,p])=>[id,p.id])),actionEntity:this.#focus,
      timeline: Boolean(this.#timeline?.roots?.length), playback:this.#playback ?? null, warnings:[...this.#warnings] };
  }
  selectVariant(entity, id, options) {
    return this.#select({variants: {...this.#selection?.variants, [entity]: id}}, options);
  }
  #entityId(id) {
    const aliases = this.#compiled?.aliases;
    return aliases && Object.hasOwn(aliases, id) ? aliases[id] : id;
  }
  async entityWorld(entity, bone) {
    return Float32Array.from(await this.#send("entityWorld", {entity: this.#entityId(entity), bone}));
  }
  async entityState(entity) {
    const state = await this.#send("entityState", {entity: this.#entityId(entity)});
    return {...state, world: Float32Array.from(state.world)};
  }
  /** Change a rigid relationship in place. A detached root keeps its world pose. */
  async setAttachment(child,relation,rootTransform){
    const scene=this.#scene;
    if(!scene||!this.#compiled.instances.some(n=>n.id===child))throw Error(`Unknown rigid entity: ${child}`);
    if(relation?.kind==="wear")throw Error("Wear changes require reassembling the actor");
    const transform=relation?undefined:rootTransform??await this.entityWorld(child);
    const entities=scene.entities.map(e=>e.id===child?{...e,transform,
      motion:!relation && e.motion?.clock==="parent"?{...e.motion,clock:"scene"}:e.motion}:e);
    const attachments=(scene.attachments??[]).filter(e=>e.child!==child);
    if(relation)attachments.push({...relation,child});
    const next={...scene,entities,attachments};
    const plan = await this.#send("compileScene", {scene: next, selection: this.#selection});
    const {link}=plan.instances.find(n=>n.id===child);
    await this.#send("reparent",{entity:child,parent:link.parent,anchor:link.anchor,offset:link.transform,rigid:link.rigidAnchor});
    if(this.#scene===scene){this.#scene=next;this.#compiled=plan;this.frame();}
  }
  #select(change, options) {
    if (!this.#scene) throw Error("No scene loaded");
    return this.loadScene(this.#scene, {...options, source:this.#source, selection:{...this.#selection,...change}});
  }

  #rebuildTimeline() {
    const roots = [];
    const actionTl = this.#actionActive ? this.#actionTimeline : null;
    let duration = 0;
    let loopRange = null;

    const hasRider = Boolean(this.#compiled?.instances.some(n => n.id.startsWith("rider:")));
    const animLabel = id => {
      if (id === "item") return hasRider ? "坐骑动作" : "模型动作";
      if (id.startsWith("rider:")) return "骑手动作";
      if (id === "wearer" || id === "actor") return "角色动作";
      return `骨骼动画 (${id})`;
    };
    const residentLabel = id => {
      if (this.#residents.length <= 1) return "常驻特效";
      if (id === "item") return hasRider ? "坐骑特效" : "物品特效";
      if (id === "wearer" || id === "actor") return "角色特效";
      return `常驻特效 (${id})`;
    };

    if (actionTl?.roots?.length) {
      roots.push(...actionTl.roots);
      duration = Math.max(duration, actionTl.duration ?? 0);
      loopRange = actionTl.loopRange ?? null;
    }

    for (const [entityId, pb] of this.#animations) {
      if (this.#actionTimelines.has(entityId)) continue;
      const active = pb.clips.find(c => c.name === pb.record) ?? pb.clips[0];
      const dur = active?.duration ?? 0;
      if (dur <= 0) continue;
      duration = Math.max(duration, dur);
      const inst = this.#compiled?.instances.find(n => n.id === entityId);
      const synced = Boolean(inst?.motion?.clock === "parent" && inst?.motion?.followRecords && this.#animations.has(inst.link?.parent));
      const label = animLabel(entityId);
      roots.push({
        name: `${label} · ${active.name}`,
        label,
        kind: "anim",
        range: [0, dur],
        contentDuration: dur,
        enabled: true,
        toggleable: false,
        synced,
        clips: synced ? [] : pb.clips,
        activeClip: pb.record,
        meta: { type: "entity-anim", entity: entityId },
        children: [],
      });
    }

    const hasFiniteDuration = duration > 0;
    const residentSpan = hasFiniteDuration ? duration : 1;
    for (const res of this.#residents) {
      const label = residentLabel(res.entity);
      roots.push({
        name: `${label} · ${res.count} 组粒子`,
        label,
        kind: "resident",
        continuous: true,
        range: [0, residentSpan],
        contentDuration: residentSpan,
        enabled: res.enabled,
        toggleable: true,
        replayable: true,
        meta: { type: "resident", entity: res.entity, count: res.count },
        children: [],
      });
    }

    this.#timeline = roots.length ? {
      duration: hasFiniteDuration ? duration : 0,
      loopRange,
      hasFiniteDuration,
      hasContinuous: this.#residents.length > 0,
      roots,
    } : null;
  }

  /** Parts are alternatives; the actor, bone attachment and selected action
   * coexist. Only the resource source knows storage locations. */
  async loadScene(scene, {source, signal, selection = scene.initial ?? {}} = {}) {
    this.#loadAbort?.abort();
    for (const controller of this.#actorClipAbort.values()) controller.abort();
    this.#actorClipAbort.clear();
    this.#actorClipGen.clear();
    const cancel = this.#loadAbort = new AbortController();
    const active = signal ? AbortSignal.any([signal, cancel.signal]) : cancel.signal;
    const run = async () => {
      if (cancel.signal.aborted && !signal?.aborted) return null;
      active.throwIfAborted();
      const startedFresh = !this.#worker;
      try {
        if (startedFresh) {
          this.#assembling = true;
          await this.#startScene();
        }
        const compiled = await this.#send("compileScene", {scene, selection});
        active.throwIfAborted();
        const {instances, variants} = compiled;
        const actions = scene.actions ?? [];
        if (new Set(actions.map(a => a.id)).size !== actions.length || actions.some(a => !a.id)) {
          throw Error("Invalid action IDs");
        }
        const action = actions.find(a => a.id === selection.action);
        if (selection.action != null && !action) throw Error(`Unknown action: ${selection.action}`);
        const owner = action && actionOwner(action, instances);
        if (action && !owner) throw Error("Action needs an unambiguous actor or weapon target ID");

        const groups = new Map(instances.map(({id, asset}) => ["scene/" + id, {
          root: asset.kind === "actor" ? asset.sklb : (asset.model ?? asset.modelMain ?? asset.kind), kind:asset.kind,
        }]));
        if (scene.territory != null) groups.set("scene/", {root:"exd/territorytype.exh",kind:"territory"});
        const selectedActions = new Map();
        if (owner) selectedActions.set(owner.id, action.id);
        for (const [entity, id] of Object.entries(selection.entityActions ?? {})) {
          if (id == null) selectedActions.delete(entity);
          else selectedActions.set(entity, id);
        }
        const programs = [];
        for (const [entity, id] of selectedActions) {
          const instance = instances.find(n => n.id === entity);
          const action = actions.find(a => a.id === id && (!a.target || a.target === entity));
          if (!instance || !action) throw Error(`No action ${id} for ${entity}`);
          const plan = await this.#prepareAction(action, instance, compiled);
          groups.set("action/" + entity, {root:action.program.entry,kind:"action"});
          programs.push(plan);
        }

        active.throwIfAborted();
        this.#assembling = true;
        const environment = compiled.environment ?? this.getSceneEnvironment();
        if (environment.probe && !groups.has("scene/")) {
          groups.set("scene/", {root:"exd/territorytype.exh", kind:"environment"});
        }
        const snapshot = await this.#withResources("applyScene", {instances, territory:scene.territory, environment, actions:programs.map(p => p.payload)}, groups, source, active);
        this.#compiled = compiled;
        this.#animations = new Map(Object.entries(snapshot.animations));
        this.#actionTimelines.clear();
        this.#actionTimeline = this.#focus = undefined;
        this.#actionActive = false;
        this.#warnings = snapshot.warnings;
        this.#pendingSeek = this.#loopRange = null;
        this.#currentTime = 0;
        this.#residents = snapshot.residents;
        this.#hasResidents = this.#residents.length > 0;
        this.#residentPlaying = this.#residents.some(r => r.enabled);
        this.#actorPlaying = instances.some(n => (n.asset.pap || n.asset.animation || n.motion?.clip) && !n.motion?.paused);
        this.#transport = this.#animations.keys().next().value;
        this.#playback = this.#animations.get(this.#transport);
        this.#duration = this.#playback?.clips.find(c => c.name === this.#playback.record)?.duration ?? 0;
        if (this.#transport) await this.#send("setTransport", {entity: this.#transport});
        this.#scene = scene;
        this.#source = source;
        if (scene.environment) {
          this.#bgMode = environment.background.mode;
          this.#bgColor = environment.background.color;
          this.#lighting = structuredClone(environment.lighting);
          this.#probe = structuredClone(environment.probe ?? {mode:"procedural"});
          this.#applyHostBackgroundStyle();
        }
        this.#variantGroups = new Map(Object.entries(variants));
        this.#selection = {variants: compiled.selectedVariants, action: action?.id ?? null};
        for (const program of programs) {
          program.timeline = applyActionTiming(program.timeline, snapshot.actionTiming?.[program.payload.entity]);
          this.#adoptAction(program.payload, program.timeline);
        }
        this.#selection.entityActions = Object.fromEntries(selectedActions);
        this.#selection.action = this.#actionTimelines.get(this.#focus)?.id ?? null;
        this.#paused = !(this.#actorPlaying || this.#residentPlaying || this.#actionActive || this.#playback);
        this.#rebuildTimeline();
        this.#progress("first-frame");
        await this.#renderFrame(0);
        active.throwIfAborted();
        this.#assembling = false;
        this.#wake();
        this.#emit("timeupdate", {currentTime: this.#currentTime, duration: this.#duration});
        this.#emit("scenechange", this.sceneControls);
        return this.sceneControls;
      } catch (error) {
        const isSuperseded = Boolean(error?.superseded)
          || (cancel.signal.aborted && !signal?.aborted);
        const isAborted = active.aborted || error?.name === "AbortError" || isSuperseded;
        if (!isAborted) {
          const message = error?.message ?? String(error);
          this.#lastError = {t: Number(performance.now().toFixed(1)), message};
          this.#log("error", `[icexiv-viewport] loadScene failed: ${message}`);
        }
        this.#assembling = false;
        if (startedFresh && !this.#scene) this.#release();
        if (isSuperseded && !signal?.aborted) return null;
        throw error;
      }
    };
    const pending = this.#loadTail.then(run);
    this.#loadTail = pending.catch(() => {});
    return pending;
  }

  async setTerrainPlateEdges(entity, edges) {
    await this.#loadTail;
    await this.#send("setTerrainPlateEdges", {entity, edges});
    this.frame();
  }

  async setEntityResidentEnabled(entity, enabled) {
    const entry = this.#residents.find(r => r.entity === entity);
    if (!entry) throw Error(`No resident effect on ${entity}`);
    await this.#send("setResidentEnabled", {entity, enabled: Boolean(enabled)});
    entry.enabled = Boolean(enabled);
    this.#residentPlaying = this.#residents.some(r => r.enabled);
    if (this.#residentPlaying && this.#paused && !this.#actionActive && !this.#actorPlaying && !this.#playback) {
      this.#paused = false;
    }
    this.#rebuildTimeline();
    this.#wake();
    this.#emit("scenechange", this.sceneControls);
  }

  async replayEntityResident(entity = null) {
    if (!this.#hasResidents) throw Error("No resident effect loaded");
    await this.#send("replayResident", {entity: entity ?? undefined});
    const targets = entity ? this.#residents.filter(r => r.entity === entity) : this.#residents;
    for (const entry of targets) {
      if (!entry.enabled) {
        await this.#send("setResidentEnabled", {entity: entry.entity, enabled: true});
        entry.enabled = true;
      }
    }
    this.#residentPlaying = this.#residents.some(r => r.enabled);
    if (this.#paused && !this.#actionActive && !this.#actorPlaying && !this.#playback) this.#paused = false;
    this.#rebuildTimeline();
    this.#wake();
    this.#emit("scenechange", this.sceneControls);
  }

  async setVisor(entity, enabled, immediate = false) {
    await this.#loadTail;
    await this.#send("setVisor", {entity: this.#entityId(entity), enabled: Boolean(enabled), immediate: Boolean(immediate)});
    this.frame();
  }

  async setAttributeVisible(entity, attribute, visible) {
    if (typeof attribute !== "string" || !attribute) throw Error("Expected a non-empty attribute name");
    await this.#loadTail;
    await this.#send("setAttributeVisible", {
      entity: this.#entityId(entity),
      attribute,
      visible: Boolean(visible),
    });
    this.frame();
  }

  /**
   * Update dye stains in place (`<16 ms`, zero scene/skeleton/mesh/texture rebuild).
   *
   * Supports both:
   * - `setEquipmentStain(entityId, [s1, s2])` for standalone equipment/weapon entities
   *   (`"item"`, `"item:sub"`, `"item:off"`) or worn-attachment alias IDs (`"gear:body"`).
   * - `setEquipmentStain(actorId, slot, [s1, s2])` for a specific slot on a dressed actor.
   */
  async setEquipmentStain(entity, slotOrStains, maybeStains) {
    const isTwoArg = maybeStains === undefined
      && (Array.isArray(slotOrStains) || ArrayBuffer.isView(slotOrStains));
    const rawStains = isTwoArg ? slotOrStains : maybeStains;
    if (!rawStains || rawStains.length !== 2) {
      throw Error("Expected stainIds as a 2-element [stain1, stain2] array");
    }
    const stainIds = [Number(rawStains[0]), Number(rawStains[1])];
    if (!stainIds.every(v => Number.isInteger(v) && v >= 0 && v <= 255)) {
      throw Error(`Invalid stainIds: expected integers in 0..255, got ${JSON.stringify(rawStains)}`);
    }
    await this.#loadTail;
    if (!this.#scene || !this.#compiled) throw Error("No scene loaded");
    const target = this.#entityId(entity);
    const inst = this.#compiled.instances.find(n => n.id === target);
    if (!inst) throw Error(`Unknown entity: ${entity}`);

    let slot;
    if (isTwoArg) {
      const wearSlots = this.#compiled.wearSlots;
      if (wearSlots && Object.hasOwn(wearSlots, entity)) {
        slot = wearSlots[entity];
      }
    } else {
      slot = resolveEquipmentSlot(slotOrStains);
    }

    const payload = {
      entity: target,
      ...(slot !== undefined ? { slot } : {}),
      stainIds,
    };
    const result = this.#source
      ? await this.#withResources(
          "setEquipmentStain",
          payload,
          new Map([["staining/staining", { root: "chara/base_material/stainingtemplate.stm", kind: "staining" }]]),
          this.#source,
          this.#loadAbort.signal,
        )
      : await this.#send("setEquipmentStain", payload);

    if (inst.asset.kind === "actor" && slot !== undefined && Array.isArray(inst.asset.equipment)) {
      const piece = inst.asset.equipment.find(p => {
        const cat = p.slotVariant ? resolveEquipmentSlot(p.slotVariant) : p.equipSlotCategory;
        return cat === slot;
      });
      if (piece) piece.stainIds = [...stainIds];
    } else if (inst.asset.kind === "equipment" || inst.asset.kind === "weapon") {
      inst.asset.stainIds = [...stainIds];
    }
    this.frame();
    return result;
  }

  /**
   * Equip, replace, or unequip (`null`) a single equipment slot on a live dressed
   * actor in place, reusing the loaded base skeleton, body/face/hair, unchanged
   * equipment slots, and current animation timeline phase.
   */
  async setActorEquipmentSlot(entity, slot, piece, { signal } = {}) {
    signal?.throwIfAborted();
    await this.#loadTail;
    signal?.throwIfAborted();
    if (!this.#scene || !this.#compiled || !this.#source) throw Error("No scene loaded");
    const target = this.#entityId(entity);
    const inst = this.#compiled.instances.find(n => n.id === target);
    if (!inst || inst.asset.kind !== "actor") throw Error(`Unknown actor entity: ${entity}`);

    const resolvedSlot = resolveEquipmentSlot(slot);
    let normalizedPiece = null;
    if (piece !== null && piece !== undefined) {
      if (typeof piece !== "object" || typeof piece.modelMain !== "string" || !piece.modelMain) {
        throw Error("Expected an EquipmentPiece with non-empty modelMain, or null to unequip");
      }
      normalizedPiece = {
        ...(piece.itemId !== undefined ? { itemId: piece.itemId } : {}),
        modelMain: piece.modelMain,
        ...(piece.modelSub !== undefined ? { modelSub: piece.modelSub } : {}),
        equipSlotCategory: resolvedSlot,
        ...(piece.slotVariant !== undefined ? { slotVariant: piece.slotVariant } : {}),
        ...(piece.stainIds !== undefined ? { stainIds: [Number(piece.stainIds[0]), Number(piece.stainIds[1])] } : {}),
      };
    }

    const signals = [];
    if (this.#loadAbort) signals.push(this.#loadAbort.signal);
    if (signal) signals.push(signal);
    const active = signals.length > 1 ? AbortSignal.any(signals) : (signals[0] ?? new AbortController().signal);
    const groups = new Map([["actorEquipment/" + target, { root: inst.asset.sklb, kind: "actor" }]]);
    const result = await this.#withResources(
      "setActorEquipmentSlot",
      { entity: target, slot: resolvedSlot, piece: normalizedPiece },
      groups,
      this.#source,
      active,
    );

    if (Array.isArray(inst.asset.equipment)) {
      inst.asset.equipment = inst.asset.equipment.filter(p => {
        const cat = p.slotVariant ? resolveEquipmentSlot(p.slotVariant) : p.equipSlotCategory;
        return cat !== resolvedSlot;
      });
      if (normalizedPiece) inst.asset.equipment.push(normalizedPiece);
    }
    if (Array.isArray(result?.residents)) {
      this.#residents = result.residents;
      this.#hasResidents = this.#residents.length > 0;
      this.#residentPlaying = this.#residents.some(r => r.enabled);
      this.#rebuildTimeline();
    }
    this.frame();
    this.#emit("scenechange", this.sceneControls);
    return result;
  }

  async setActorClip(entity, options) {
    if (!options || typeof options.pap !== "string" || !options.pap) {
      throw Error("Expected a non-empty PAP path");
    }
    if (options.intro != null && (typeof options.intro.pap !== "string" || !options.intro.pap)) {
      throw Error("Expected a non-empty intro PAP path");
    }
    options.signal?.throwIfAborted();
    await this.#loadTail;
    options.signal?.throwIfAborted();
    if (!this.#scene || !this.#compiled || !this.#source) throw Error("No scene loaded");
    const target = this.#entityId(entity);
    const inst = this.#compiled.instances.find(n => n.id === target);
    if (!inst || inst.asset.kind !== "actor") throw Error(`Unknown actor entity: ${entity}`);

    const epoch = this.#epoch;
    const gen = (this.#actorClipGen.get(target) ?? 0) + 1;
    this.#actorClipGen.set(target, gen);
    this.#actorClipAbort.get(target)?.abort();
    const controller = new AbortController();
    this.#actorClipAbort.set(target, controller);
    const signals = [controller.signal];
    if (this.#loadAbort) signals.push(this.#loadAbort.signal);
    if (options.signal) signals.push(options.signal);
    const active = AbortSignal.any(signals);

    const intro = options.intro ? {
      pap: options.intro.pap,
      ...(options.intro.poseSklb ? {poseSklb: options.intro.poseSklb} : {}),
      ...(options.intro.record !== undefined ? {record: options.intro.record} : {}),
    } : undefined;
    const payload = {
      entity: target,
      pap: options.pap,
      ...(options.poseSklb ? {poseSklb: options.poseSklb} : {}),
      ...(options.record !== undefined ? {record: options.record} : {}),
      ...(intro ? {intro} : {}),
      generation: gen,
    };
    const groups = new Map([["actorClip/" + target, {root: inst.asset.sklb, kind: "actor"}]]);
    let result;
    try {
      result = await this.#withResources("setActorClip", payload, groups, this.#source, active);
    } catch (error) {
      if (this.#actorClipAbort.get(target) === controller) this.#actorClipAbort.delete(target);
      if (options.signal?.aborted) throw options.signal.reason ?? error;
      if (epoch !== this.#epoch || gen !== this.#actorClipGen.get(target)) return {applied: false};
      throw error;
    }
    if (this.#actorClipAbort.get(target) === controller) this.#actorClipAbort.delete(target);
    if (epoch !== this.#epoch || gen !== this.#actorClipGen.get(target) || !result?.applied) {
      return {applied: false};
    }

    const wasPlayable = this.#actionActive || Boolean(this.#playback) || this.#residentPlaying || this.#actorPlaying;
    const playback = result.playback;
    this.#animations.set(target, playback);
    this.#actorPlaying = true;
    if (!this.#transport) {
      this.#transport = target;
      await this.#send("setTransport", {entity: target});
      if (epoch !== this.#epoch || gen !== this.#actorClipGen.get(target)) return {applied: false};
    }
    if (target === this.#transport) {
      this.#playback = playback;
      if (!this.#actionActive) {
        const activeClip = playback.clips.find(c => c.name === playback.record) ?? playback.clips[0];
        this.#duration = activeClip?.duration ?? 0;
        this.#currentTime = 0;
        this.#pendingSeek = null;
        this.#emit("timeupdate", {currentTime: 0, duration: this.#duration});
      }
    }
    if (!wasPlayable && this.#paused) {
      this.#paused = false;
      this.#lastTime = undefined;
      this.#emit("play");
    }
    this.#rebuildTimeline();
    this.#emit("scenechange", this.sceneControls);
    this.#wake();
    return result;
  }

  async selectEntityAnimation(entity, record, {introRecord} = {}) {
    const playback = this.#animations.get(entity);
    const clip = playback?.clips.find(c => c.name === record);
    if (!clip) throw Error(`Unknown clip for ${entity}: ${record}`);
    const introClip = introRecord != null ? playback.clips.find(c => c.name === introRecord) : undefined;
    if (introRecord != null && !introClip) throw Error(`Unknown intro clip for ${entity}: ${introRecord}`);
    const payload = introRecord != null ? {entity, record, introRecord} : {entity, record};
    for (const [id, name] of await this.#send("selectAnimation", payload)) {
      const entry = this.#animations.get(id);
      if (entry) entry.record = name;
    }
    const activeClip = introClip ?? clip;
    playback.record = activeClip.name;
    if (entity === this.#transport && !this.#actionActive) {
      this.#duration = activeClip.duration;
      this.#currentTime = 0;
      this.#pendingSeek = null;
      this.#emit("timeupdate", {currentTime: 0, duration: this.#duration});
    }
    this.#rebuildTimeline();
    this.#emit("scenechange", this.sceneControls);
    this.#wake();
  }
  async setTransportEntity(entity){
    const playback=this.#animations.get(entity);
    if(!playback)throw Error(`Entity has no motion: ${entity}`);
    await this.#send("setTransport",{entity});
    this.#transport=entity;this.#playback=playback;
    if(!this.#actionActive){
      this.#duration=playback.clips.find(c=>c.name===playback.record)?.duration ?? 0;
      this.#emit("timeupdate", {currentTime: this.#currentTime, duration: this.#duration});
    }
    this.#rebuildTimeline();
    this.#emit("scenechange",this.sceneControls);this.frame();
  }

  /** Rewind scene clocks, actions and resident effects with an optional deterministic seed. */
  async replayScene(seed) {
    if (seed !== undefined && (seed.length !== 4 || !Array.from(seed).every(
      word => Number.isInteger(word) && word >= 0 && word <= 0xffffffff,
    ))) throw Error("Expected four unsigned 32-bit random seed words");
    await this.#send("reset", {seed});
    this.#currentTime = 0;
    this.#lastTime = undefined;
    this.#emit("timeupdate", {currentTime: 0, duration: this.#duration});
    this.frame();
  }
  async randomState() {
    return Array.from(await this.#send("randomState"));
  }
  async entityActionControllerStatus(entity, occurrence) {
    return this.#send("controllerStatus", {entity, occurrence});
  }
  async setEntityActionController(entity, input) {
    await this.#send("actionController", {entity, input});
    this.frame();
  }
  async endEntityActionCommands(entity) {
    await this.#send("endActionCommands", {entity});
    this.frame();
  }
  async actorPartialRigs(entity) {
    return this.#send("actorPartialRigs", {entity});
  }
  async actorPartialSkeleton(entity, path) {
    const {names, rest} = await this.#send("actorPartialSkeleton", {entity, path});
    return {names, rest: Float32Array.from(rest)};
  }
  async actorClothState(entity) {
    return this.#send("actorClothState", {entity});
  }
  async setActorCloth(entity, wind) {
    await this.#send("setActorCloth", {entity, wind});
    this.frame();
  }
  async setActorPartialPose(entity, path, locals) {
    await this.#send("setActorPartialPose", {entity, path, locals});
    this.frame();
  }
  async setActorPartialClip(entity, path, pap, name, looping = true) {
    const duration = await this.#send("setActorPartialClip", {entity, path, pap, name, looping});
    this.frame();
    return duration;
  }
  async clearActorPartial(entity, path) {
    await this.#send("clearActorPartial", {entity, path});
    this.frame();
  }

  async setActionTarget(binding, entity) {
    await this.#send("actionTarget", {binding, entity});
    this.frame();
  }
  async setActionElements(selector, elements, entity) {
    await this.#send("actionElements", {selector, elements, entity});
    this.frame();
  }
  async setDirectionalGoal(frame, entity) {
    await this.#send("directionalGoal", {frame, entity});
    this.frame();
  }

  async #prepareAction(action, instance, compiled) {
    const {program: bundle, preview} = action;
    const {id: entity, asset} = instance;
    const target = asset.kind === "actor" ? "actor" : "hand";
    // Mount any C198 3D props onto their target actor bones.
    const windows=bundle.props?.length?await this.#send("propWindows",{chains:bundle.props.map(p=>p.chain),preview:preview??{units_per_second:30,bindings:[]}}):[];
    const props = [];
    const displayedProps = [];
    for (const [index, prop] of (bundle.props ?? []).entries()) {
      const range = windows[index];
      const binding = prop.attachmentBySkeleton?.[asset.sklb] ?? prop.attachment;
      const anchor = binding?.anchor ?? prop.bone;
      displayedProps.push({...prop, bone: anchor, window: range});
      if (!range) continue;
      if (!anchor) throw Error(`No attachment for ${entity}: ${prop.modelMain}`);
      props.push({main: prop.modelMain, link: {id: `@timeline/${encodeURIComponent(entity)}/c198-${index}`,
        parent: entity, anchor, transform: binding?.offset, window: range, summonId: prop.summonId}});
    }

    const {bodyClips, faceClips} = actionClipLayers(bundle);
    const motion = bodyClips.length ? {
      target, entity, gap: "rest", bone: "n_buki_r", grip: IDENTITY,
      sklb: bundle.sklb, skeletons: bundle.papSkeletons, paps: bundle.paps,
    } : undefined;
    const endpoints = actionEndpoints(action, instance).map(e => ({...e, entity: Object.hasOwn(compiled.aliases, e.entity) ? compiled.aliases[e.entity] : e.entity}));
    const selectors = new Set();
    for (const endpoint of endpoints) {
      const t = endpoint.target;
      const key = t && JSON.stringify([t.origin, t.kind, t.id]);
      if (!key || selectors.has(key) || !compiled.instances.some(n => n.id === endpoint.entity)) {
        throw Error(`Invalid action endpoint: ${endpoint.entity}`);
      }
      selectors.add(key);
    }
    const clipWindows = faceClips.length ? await this.#send("clipWindows", {
      clips: bundle.clips, preview: preview ?? {units_per_second: 30, bindings: []},
    }) : undefined;
    const tl = projectFfxivTimeline({...bundle, props: displayedProps}, preview, clipWindows);
    const [w,h]=this.#resize();
    return {timeline:tl, payload:{
      events: { effects: bundle.effects ?? [], clips: bodyClips }, faceClips,
      preview: {...(preview ?? { units_per_second: 30, bindings: [], enabled_tracks: [] }), visualCommands: bundle.visualCommands ?? []},
      motion, entity, actionId: action.id, props, endpoints,
      loopRange:tl.loopRange,actionEnd:tl.duration,pan:this.#pan,roll:this.#roll,camera:[w,h,this.#yaw,this.#pitch,orbitDistance(this.#zoom,w,h)],
    }};
  }

  #adoptAction({entity,actionId}, tl) {
    this.#actionTimelines.set(entity, {id: actionId, timeline: tl});
    this.#focus = entity;
    this.#actionTimeline = tl;
    this.#duration = tl.duration;
    this.#loopRange = tl.loopRange;
    this.#currentTime = 0;
    this.#actionActive = true;
    this.#paused = false;
    this.#reported = false;
  }

  async #playPreparedAction(action, instance, source, signal) {
    const epoch = this.#epoch;
    const {payload, timeline} = await this.#prepareAction(action, instance, this.#compiled);
    const groups = new Map([["action/" + payload.entity, {root:action.program.entry,kind:"action"}]]);
    const result = await this.#withResources("playAction", payload, groups, source, signal);
    if (epoch !== this.#epoch) return result?.warnings ?? [];
    const warnings = result?.warnings ?? [];
    this.#adoptAction(payload, applyActionTiming(timeline, result?.timing));
    this.#rebuildTimeline();
    this.#warnings = warnings;
    if (this.#warnings.length) this.#emit("renderwarning", this.#warnings);
    this.#emit("ready");
    this.#emit("play");
    this.#emit("timeupdate", { currentTime: 0, duration: this.#duration });
    this.#wake();
    return warnings;
  }
  async selectEntityAction(entity,id,{signal}={}){
    const scene=this.#scene, inst=this.#compiled?.instances.find(n=>n.id===entity);
    if(!scene||!inst)throw Error(`Unknown action entity ${entity}`);
    const action=id==null?null:scene.actions?.find(a=>a.id===id&&(!a.target||a.target===entity));
    if(id!=null && !action)throw Error(`No action ${id} for ${entity}`);
    const active = signal ? AbortSignal.any([this.#loadAbort.signal, signal]) : this.#loadAbort.signal;
    active.throwIfAborted();
    if(!action && this.#actionTimelines.has(entity)){
      await this.#send("stopEntityAction",{entity});this.#actionTimelines.delete(entity);
    }
    if(action){
      await this.#playPreparedAction(action, inst, this.#source, active);
    }else if(this.#focus===entity){
      this.#focus=this.#actionTimelines.keys().next().value;this.#actionTimeline=this.#actionTimelines.get(this.#focus)?.timeline??null;
      this.#duration=this.#actionTimeline?.duration??(this.#playback?.clips.find(c=>c.name===this.#playback.record)?.duration ?? 0);
      this.#loopRange=this.#actionTimeline?.loopRange??null;
      await this.#send("actionFocus",{entity:this.#focus});
    }
    this.#actionActive=this.#actionTimelines.size>0;
    this.#rebuildTimeline();
    this.#selection={...this.#selection,action:this.#actionTimelines.get(this.#focus)?.id??null,entityActions:Object.fromEntries([...this.#actionTimelines].map(([k,p])=>[k,p.id]))};
    this.#wake();this.#emit("scenechange",this.sceneControls);return this.sceneControls;
  }
  async seekEntityAction(entity,seconds){
    if(!this.#actionTimelines.has(entity))throw Error(`No action on ${entity}`);
    await this.#send("seekAction",{entity,seconds});this.frame();
  }
  async setActionTransport(entity){
    const p=this.#actionTimelines.get(entity);
    if(!p)throw Error(`No action on ${entity}`);
    await this.#send("actionFocus",{entity});
    this.#focus=entity;this.#actionTimeline=p.timeline;this.#duration=p.timeline.duration;this.#loopRange=p.timeline.loopRange;
    this.#rebuildTimeline();
    this.#selection={...this.#selection,action:p.id};
    this.#emit("scenechange",this.sceneControls);this.frame();
  }

  play() {
    if ((!this.#actionActive && !this.#playback && !this.#residentPlaying && !this.#actorPlaying) || !this.#paused) return;
    this.#paused = false;
    this.#lastTime = undefined;
    this.#emit("play");
    this.#wake();
  }

  pause() {
    if (this.#paused) return;
    this.#paused = true;
    this.#lastTime = undefined;
    this.#emit("pause");
  }

  seek(seconds) {
    if (!this.#actionActive && !this.#playback) return;
    const clamped = Math.max(0, Math.min(this.#duration, Number(seconds) || 0));
    this.#currentTime = clamped;
    this.#pendingSeek = clamped;
    this.#emit("timeupdate", { currentTime: clamped, duration: this.#duration });
    this.frame();
  }

  async stepScene(ticks = 1) {
    if (!Number.isInteger(ticks) || ticks < 1 || ticks > 60) throw Error("Invalid step count");
    this.pause();
    if (!this.#worker) return;
    for (let tick = 0; tick < ticks; tick++) await this.#renderFrame(1 / 60);
  }

  async setTrackEnabled(node, enabled) {
    const meta = node?.meta;
    if (!meta || !this.#worker) return;
    if (meta.type === "resident") {
      await this.setEntityResidentEnabled(meta.entity, enabled);
      return;
    }
    if (meta.type === "vfx") {
      await this.#send("setActionOccurrenceEnabled", { occurrence: meta.occurrence, enabled });
    } else if (meta.type === "prop") {
      await this.#send("setEntityVisible", {entity: `@timeline/${encodeURIComponent(this.#focus)}/${meta.propId}`, enabled});
    }
    this.frame();
  }

  #wake = () => { this.#lastTime = undefined; this.frame(); };

  async #renderFrame(dt, visorDt = 0) {
    const epoch = this.#epoch;
    if (this.#pendingSeek !== null) {
      const seconds = this.#pendingSeek;
      this.#pendingSeek = null;
      await this.#send(this.#actionActive ? "seekAction" : "seekMotion", {seconds});
    }
    const [w, h] = this.#resize();
    const result = await this.#send("frame", {
      w, h, yaw: this.#yaw, pitch: this.#pitch, roll: this.#roll,
      distance: orbitDistance(this.#zoom, w, h), pan: this.#pan, dt, visorDt,
      frameOptions: this.#frameOptions,
      entity: this.#focus, transport: this.#transport, playing: !this.#paused,
      enabled: this.#actionActive || this.#residentPlaying, report: this.#actionActive && !this.#reported,
    });
    if (epoch !== this.#epoch) return;
    this.#visorAnimating = Boolean(result.visorAnimating);
    const time = this.#actionActive ? result.age : result.standaloneTime;
    if (Array.isArray(result.transitions) && result.transitions.length) {
      let transportChanged = false;
      for (const tr of result.transitions) {
        if (tr.playback) {
          this.#animations.set(tr.entity, tr.playback);
        } else if (tr.record) {
          const entry = this.#animations.get(tr.entity);
          if (entry) entry.record = tr.record;
        }
        if (tr.entity === this.#transport) {
          const entry = this.#animations.get(tr.entity);
          this.#playback = entry;
          if (!this.#actionActive && entry) {
            this.#duration = entry.clips.find(c => c.name === entry.record)?.duration ?? 0;
            transportChanged = true;
          }
        }
      }
      this.#rebuildTimeline();
      this.#emit("scenechange", this.sceneControls);
      if (transportChanged && !Number.isFinite(time)) {
        this.#emit("timeupdate", {currentTime: this.#currentTime, duration: this.#duration});
      }
    }
    if (Number.isFinite(time)) {
      this.#currentTime = time;
      this.#emit("timeupdate", {currentTime: time, duration: this.#duration});
      if (!this.#actionActive) this.#emit("standalonetimeupdate", {currentTime: time});
    }
    if (result.warnings) {
      this.#reported = true;
      if (result.warnings.length) this.#emit("renderwarning", result.warnings);
    }
  }

  frame = () => {
    this.#accumulationFrames = this.taaEnabled ? 15 : 0;
    this.#scheduleFrame();
  };

  #scheduleFrame() {
    if (this.#parked) return;
    if (this.#busy) { this.#dirty = true; return; }
    if (this.#assembling || !this.#worker || !this.#loaded || this.#raf) return;
    this.#raf = requestAnimationFrame(async (now) => {
      const epoch = this.#epoch;
      this.#raf = 0;
      if (this.#parked || this.hidden || document.hidden || !this.#onScreen) { this.#lastTime = undefined; return; }
      this.#busy = true;
      this.#dirty = false;
      try {
        const elapsed = this.#lastTime === undefined ? 0 : (now - this.#lastTime) / 1000;
        await this.#renderFrame(this.#paused ? 0 : elapsed, this.#paused && this.#visorAnimating ? elapsed : 0);
        this.#lastTime = this.#paused && !this.#visorAnimating ? undefined : now;
      } catch (error) {
        if (epoch === this.#epoch) this.#emit("error", error);
      } finally {
        if (epoch === this.#epoch) {
          this.#busy = false;
          if (this.#accumulationFrames > 0) {
            this.#accumulationFrames--;
            this.#scheduleFrame();
          } else if (this.#dirty || this.#visorAnimating || this.#pendingSeek !== null || (!this.#paused && (this.#actionActive || this.#actorPlaying || this.#residentPlaying || this.#playback))) {
            this.frame();
          }
        }
      }
    });
  }

  clearDiagnosticsLog() {
    this.#logs = [];
    this.#depRuns = [];
    this.#lastError = null;
  }

  async getDiagnostics({ timeoutMs = 1500 } = {}) {
    let workerSnap = null;
    if (this.#worker) {
      const id = ++this.#seq;
      workerSnap = await new Promise((resolve) => {
        const timer = setTimeout(() => {
          this.#pending.delete(id);
          resolve(null);
        }, timeoutMs);
        this.#pending.set(id, {
          resolve: (v) => { clearTimeout(timer); resolve(v); },
          reject: () => { clearTimeout(timer); resolve(null); },
        });
        try {
          this.#worker.postMessage({ type: "collectDiagnostics", id });
        } catch {
          clearTimeout(timer);
          this.#pending.delete(id);
          resolve(null);
        }
      });
      if (workerSnap?.gpu) this.#lastGpuDiagnostics = workerSnap.gpu;
      if (workerSnap?.deviceLoss) this.#deviceLoss = workerSnap.deviceLoss;
    }
    const isFallbackAdapter = this.isFallbackAdapter;
    const softwareFallback = this.softwareFallback;
    const gpu = this.#lastGpuDiagnostics
      ? {
          ...this.#lastGpuDiagnostics,
          isFallbackAdapter,
          softwareFallback,
          panics: workerSnap?.panics?.length ? workerSnap.panics : (this.#lastGpuDiagnostics.panics ?? []),
        }
      : (workerSnap?.panics?.length || this.#adapterProbe
          ? {
              isFallbackAdapter,
              softwareFallback,
              ...(this.#adapterProbe?.info ? {
                adapter: {
                  webgpuInfo: { ...this.#adapterProbe.info },
                  isFallbackAdapter,
                  softwareFallback,
                },
              } : {}),
              panics: workerSnap?.panics ?? [],
            }
          : null);
    return {
      loaded: this.#loaded,
      workerActive: Boolean(this.#worker),
      parked: this.#parked,
      keepAlive: this.keepAlive,
      isFallbackAdapter,
      softwareFallback,
      deviceLoss: this.#deviceLoss ?? null,
      lastError: this.#lastError ? { ...this.#lastError } : null,
      gpu,
      resourceCache: this.#resourceCache.stats(),
      warnings: [...this.#warnings],
      events: workerSnap?.events ?? [],
      playback: {
        paused: this.#paused,
        currentTime: this.#currentTime,
        duration: this.#duration,
        loopRange: this.#loopRange ? [...this.#loopRange] : null,
        camera: this.getCamera(),
      },
      dependencyRuns: this.#depRuns.map(r => ({ ...r, absentPaths: [...r.absentPaths] })),
      logs: this.#logs.map(l => ({ ...l })),
    };
  }

  async captureScreenshot({ type = "image/webp", quality = 0.86, background } = {}) {
    if (!this.#worker || !this.#loaded) throw Error("当前没有已加载的 3D 画面");
    const [w, h] = this.#resize();
    let overrideBackground;
    if (background !== undefined) {
      if (background === "transparent") overrideBackground = [0, 0, 0, 0];
      else if (background === "studio") overrideBackground = null;
      else if (typeof background === "string") {
        const { rgb } = parseHexRgb(background);
        overrideBackground = [rgb[0], rgb[1], rgb[2], 1];
      }
    }
    return this.#send("captureScreenshot", {
      w, h,
      yaw: this.#yaw,
      pitch: this.#pitch,
      roll: this.#roll,
      distance: orbitDistance(this.#zoom, w, h),
      pan: this.#pan,
      enabled: this.#actionActive || this.#residentPlaying,
      frameOptions: this.#frameOptions, playing: !this.#paused,
      mime: type,
      quality,
      ...(overrideBackground !== undefined ? { overrideBackground } : {}),
    });
  }

  dispose() {
    this.#loadAbort?.abort();
    this.#release();
  }

  #release() {
    this.#resourceCache = new ResourceCache(this.#resourceCache.maxBytes);
    this.#parked = false;
    this.#explicitlyParked = false;
    this.#autoParked = false;
    this.#actionTimelines.clear();this.#focus=undefined;this.#actionTimeline=null;
    this.#assembling=false;
    this.#compiled=undefined;this.#animations.clear();
    for (const controller of this.#actorClipAbort.values()) controller.abort();
    this.#actorClipAbort.clear();
    this.#actorClipGen.clear();
    this.#playback=this.#transport=this.#variantGroups=undefined;
    this.#warnings = [];
    this.#hasResidents = false;this.#residents = [];
    this.#duration = this.#currentTime = 0;
    this.#loopRange = null;
    this.#scene = this.#source = this.#selection = undefined;
    this.#epoch++;
    this.#loaded = false;
    this.#actionActive = false;
    this.#actorPlaying = false;
    this.#residentPlaying = false;
    this.#paused = true;
    this.#timeline = null;
    this.#pendingSeek = null;
    cancelAnimationFrame(this.#raf);
    this.#raf = 0;
    if (this.#windowWheel) {
      window.removeEventListener("wheel", this.#windowWheel, { passive: false });
      this.#windowWheel = null;
    }
    this.#pointers.clear();
    this.#pinch = null;
    this.#pinchEnded = false;
    this.#unobserveCanvas();
    this.#worker?.terminate();
    this.#worker = undefined;
    if (this.#canvasUsed) {
      const prev = this.shadowRoot.querySelector("canvas"), next = prev.cloneNode(false);
      prev.replaceWith(next);
      this.#bindCanvas(next);
      this.#canvasUsed = false;
      this.#drag = null;
    }
    for (const call of this.#pending.values()) call.reject(Error("场景已关闭"));
    this.#pending.clear();
    this.#busy = this.#dirty = this.#reported = false;
    this.#lastTime = undefined;
    this.#onScreen = true;
    this.#emit("emptied");
  }

  connectedCallback() {
    if (this.#worker && this.#autoParked && !this.#explicitlyParked) {
      this.resume().catch(error => this.#emit("error", error));
    }
  }

  disconnectedCallback() {
    if (this.keepAlive) {
      if (!this.#parked) {
        this.#autoParked = true;
        this.#parked = true;
        cancelAnimationFrame(this.#raf);
        this.#raf = 0;
        this.#lastTime = undefined;
        this.#dirty = false;
        this.#unobserveCanvas();
        if (this.#worker) {
          this.#send("park").catch(() => {});
        }
      }
      return;
    }
    this.dispose();
  }
}

if (!customElements.get("icexiv-viewport")) customElements.define("icexiv-viewport", IcexivViewport);
