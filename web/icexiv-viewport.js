import {projectFfxivTimeline} from "./icexiv-timeline.js";
import {compileScene, entityScene, sceneCustomize} from "./scene-graph.js";
export {entityScene,heldAttachment,mountedScene} from "./scene-graph.js";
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
const orbitDistance = (zoom, w, h) => 2.8 / zoom / Math.min(1, w / h);
const hasEffectFiles = files => Object.keys(files ?? {}).some(path => /(?:^|\/)vfx\/|\.avfx$/i.test(path));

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

/** Adapter for existing model exports; also used by the render lab. */
export function modelPartScene(manifest, part, basic = false) {
  const id = part.model;
  const bundle = part.effect ?? part.standalonePreview;
  const rep = !basic && bundle
    ? bundle.standalone
      ? {kind:"object", spec:bundle.standalone, animation:bundle.animation}
      : {kind:"weapon", main:bundle.main}
    : {kind:"mesh", materials:part.materials, animation:manifest.animation};
  const scene = !basic && part.scene || {parts:[{id, model:id, resident:Boolean(bundle?.mounts?.length), ...rep}]};
  const groups = new Map([[id, !basic && bundle ? bundle.files : manifest.files]]);
  for (const p of manifest.parts ?? []) {
    const b = p.effect ?? p.standalonePreview;
    if (b && p.model !== id) groups.set(p.model,b.files);
  }
  for (const [root,files] of Object.entries(manifest.resourceGroups ?? {})) groups.set(root,files);
  return {scene:entityScene(scene), groups};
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

// CPU-only discovery via the viewport's shared worker (one 4.5MB WASM instance total).
// A missing candidate is not an I/O failure. The source does not enumerate a manifest:
// it only answers actual loader reads.
async function readDependencies(plan, root, required, source, signal, progress, probeRpc, onRecord) {
  signal.throwIfAborted();
  const tStart = performance.now();
  let fetchMs = 0, probeMs = 0, rounds = 0;
  const entries = new Map(), absent = new Set(), request = JSON.stringify(plan);
  const maxFiles = plan.kind === "territory" ? 16384 : 1024;
  const maxBytes = plan.kind === "territory" ? 256 << 20 : 128 << 20;
  let size = 0, count = 0;
  let pending = [...new Set(required.filter(Boolean))];
  const finishRecord = (status, error) => {
    const totalMs = performance.now() - tStart;
    onRecord?.({
      t: Number(performance.now().toFixed(1)),
      kind: String(plan.kind ?? "unknown"),
      root: String(root ?? ""),
      status,
      rounds,
      fileCount: entries.size,
      bytes: size,
      fetchMs: Number(fetchMs.toFixed(1)),
      probeMs: Number(probeMs.toFixed(1)),
      totalMs: Number(totalMs.toFixed(1)),
      absentCount: absent.size,
      absentPaths: [...absent].slice(0, MAX_RECORDED_ABSENT_PATHS),
      ...(error ? { error: String(error?.message ?? error) } : {}),
    });
  };
  try {
    for (let n = 0; n < 256; n++) {
      rounds = n + 1;
      signal.throwIfAborted();
      if ((count += pending.length) > 16384) throw Error("Scene dependency probe budget exceeded");
      const added = [], notFound = [], paths = pending.values();
      let remaining = pending.length;
      const roundTotal = entries.size + remaining;
      if (remaining > 0) progress(entries.size, roundTotal, shortAssetName(pending[0]));
      const tf0 = performance.now();
      await Promise.all(Array.from({ length: Math.min(8, pending.length) }, async () => {
        for (const path of paths) {
          signal.throwIfAborted();
          try {
            const bytes = await source.read(path, { root, signal });
            if (!(bytes instanceof Uint8Array) || bytes.byteLength > 64 << 20 ||
              (size += bytes.byteLength) > maxBytes || entries.size >= maxFiles) throw Error(`Invalid or oversized resource: ${path}`);
            entries.set(path, bytes);
            added.push([path, bytes]);
          } catch (e) {
            if (e.name !== "NotFoundError" || required.includes(path)) throw e;
            absent.add(path);
            notFound.push(path);
          } finally {
            remaining--;
            progress(entries.size, entries.size + remaining, shortAssetName(path));
          }
        }
      }));
      fetchMs += performance.now() - tf0;
      signal.throwIfAborted();
      const tp0 = performance.now();
      pending = await probeRpc({ plan: request, added, absent: notFound, reset: n === 0 });
      probeMs += performance.now() - tp0;
      signal.throwIfAborted();
      if (!pending.length) {
        finishRecord("ok");
        return [...entries];
      }
      if (pending.some(p => absent.has(p) || entries.has(p))) throw Error("Dependency discovery made no progress");
    }
    throw Error("Scene dependency depth exceeded");
  } catch (err) {
    if (!signal.aborted) finishRecord("error", err);
    throw err;
  }
}

/** Unified PBR + VFX + Actor WebGPU scene viewport. Pair with <icexiv-controls>. */
export class IcexivViewport extends HTMLElement {
  #worker; #observer; #visibility; #raf = 0; #epoch = 0; #drag = null;
  #onScreen = true; #canvasUsed = false; #loaded = false;
  #pending = new Map(); #seq = 0; #busy = false; #dirty = false;
  #yaw = HOME.yaw; #pitch = HOME.pitch; #roll = HOME.roll; #zoom = HOME.zoom; #pan = [...HOME.pan];
  #bgMode = "studio"; #bgColor = STUDIO_HEX;
  #lighting = { ...DEFAULT_LIGHTING };
  #msaaSamples = null;
  #msaaTail = Promise.resolve();
  #renderCapabilities = null;
  #paused = true; #lastTime; #currentTime = 0; #duration = 0; #loopRange = null;
  #timeline = null; #actionActive = false; #actorPlaying = false; #residentPlaying = false; #reported = false;
  #standaloneMotion = false;
  #props = []; #disabledProps = new Set(); #pendingSeek = null;
  #scene; #source; #selection;
  #loadAbort; #loadTail = Promise.resolve();
  #playback; #warnings = []; #hasResidents = false; #residents = [];
  #graphParts; #variantGroups; #transport;
  #instances; #animations=new Map(); #entitySignatures=new Map();
  #aliases; #assembling=false;
  #programs=new Map(); #focus; #actionTimeline = null;
  #prepared=[]; #preparedBytes=0;
  #logs=[]; #depRuns=[]; #lastGpuDiagnostics=null; #lastError=null; #deviceLoss=null;
  #warnedDeprecated = new Set();

  #warnDeprecated(method, replacement) {
    if (this.#warnedDeprecated.has(method)) return;
    this.#warnedDeprecated.add(method);
    const msg = `[icexiv-viewport] \`${method}()\` is deprecated since 0.1.0-alpha.1 and will be removed before 0.1.0; use \`${replacement}\` instead.`;
    console.warn(msg);
    this.#log("warn", msg);
  }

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
      this.#log("info", `[icexiv-viewport] readDependencies(${rec.kind}, ${shortAssetName(rec.root)}): rounds=${rec.rounds} files=${rec.fileCount} absent=${rec.absentCount} (${(rec.bytes / (1024 * 1024)).toFixed(2)}MB) fetch=${rec.fetchMs}ms probe=${rec.probeMs}ms total=${rec.totalMs}ms`);
    } else {
      this.#log("error", `[icexiv-viewport] readDependencies(${rec.kind}, ${shortAssetName(rec.root)}) failed after ${rec.rounds} rounds: ${rec.error}`);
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
      canvas { display: block; width: 100%; height: var(--viewport-height, clamp(16rem, 45vw, 29rem)); touch-action: none; cursor: grab; background: transparent; }
      canvas:active { cursor: grabbing; }
      canvas:focus-visible { outline: 2px solid var(--accent, #17665d); outline-offset: -3px; }
    </style><canvas tabindex="0" aria-label="3D 预览画布，左键拖动旋转，右键或 Shift 拖动平移，滚轮缩放，方向键微调，Home 复位"></canvas>`;
    this.#bindCanvas(root.querySelector("canvas"));
  }

  get paused() { return this.#paused; }
  get currentTime() { return this.#currentTime; }
  get duration() { return this.#duration; }
  get timeline() { return this.#timeline; }
  get zoom() { return this.#zoom; }
  get residentEnabled() { return this.#residentPlaying; }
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
    return JSON.parse(JSON.stringify(this.#renderCapabilities));
  }

  /** Read a setting advertised by getRenderCapabilities(); null means renderer default not resolved yet. */
  async getRenderSetting(id) {
    const capabilities = await this.getRenderCapabilities();
    const setting = capabilities.settings.find(item => item.id === id);
    if (!setting) throw Error(`Unknown render setting: ${id}`);
    const read = this[setting.getter];
    if (typeof read !== "function") throw Error(`Renderer cannot read setting: ${id}`);
    return read.call(this);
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
    if (!this.#worker) { this.#msaaSamples = value; return; }
    await this.#loadTail;
    if (!this.#scene) {
      this.#msaaSamples = value;
      await this.openScene();
      this.dispatchEvent(new CustomEvent("msaachange", {bubbles:true, detail:{msaaSamples:value}}));
      return;
    }
    const scene = this.#scene, source = this.#source, selection = this.#selection;
    const time = this.#currentTime, duration = this.#duration, paused = this.#paused;
    const residents = this.#residents.map(r => [r.entity, r.enabled]);
    this.#loadAbort?.abort();
    this.#release(true);
    this.#msaaSamples = value;
    await this.loadScene(scene, {source, selection, reusePrepared:true});
    for (const [entity, enabled] of residents) {
      if (!enabled) await this.setEntityResidentEnabled(entity, false);
    }
    if (duration > 0 && time > 0) this.seek(time);
    if (paused) this.pause(); else this.play();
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
  #windowWheel = null;

  #bindCanvas(c) {
    c.oncontextmenu = (e) => e.preventDefault();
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
        dist: Math.hypot(b.x - a.x, b.y - a.y) || 1,
        cx: (a.x + b.x) * 0.5,
        cy: (a.y + b.y) * 0.5,
      };
    };
    c.onpointerdown = (e) => {
      if (e.pointerType === "touch") {
        e.preventDefault();
        c.setPointerCapture(e.pointerId);
        this.#pointers.set(e.pointerId, { x: e.clientX, y: e.clientY });
        if (this.#pointers.size >= 2) {
          stopDrag();
          updatePinch();
        } else {
          this.#drag = { id: e.pointerId, x: e.clientX, y: e.clientY, mode: "orbit" };
        }
        return;
      }
      if (!e.isPrimary) return;
      const pan = e.button === 2 || e.button === 1 || (e.button === 0 && e.shiftKey);
      if (e.button !== 0 && !pan) return;
      e.preventDefault();
      c.setPointerCapture(e.pointerId);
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
      this.#pointers.delete(e.pointerId);
      if (this.#pointers.size < 2) this.#pinch = null;
      if (this.#pointers.size === 1) {
        const [id, pt] = this.#pointers.entries().next().value;
        this.#drag = { id, x: pt.x, y: pt.y, mode: "orbit" };
      } else if (this.#drag?.id === e.pointerId) {
        stopDrag();
      }
    };
    c.onpointerup = releasePointer;
    c.onpointercancel = releasePointer;
    c.onlostpointercapture = releasePointer;
    c.onpointermove = (e) => {
      if (e.pointerType === "touch" && this.#pointers.has(e.pointerId)) {
        this.#pointers.set(e.pointerId, { x: e.clientX, y: e.clientY });
        if (this.#pointers.size >= 2 && this.#pinch) {
          const [a, b] = [...this.#pointers.values()];
          const dist = Math.hypot(b.x - a.x, b.y - a.y) || 1;
          const cx = (a.x + b.x) * 0.5;
          const cy = (a.y + b.y) * 0.5;
          this.#scale(dist / this.#pinch.dist);
          this.#orbit(-(cx - this.#pinch.cx) * 0.008, (cy - this.#pinch.cy) * 0.008);
          this.#pinch = { dist, cx, cy };
          return;
        }
      }
      if (!this.#drag || this.#drag.id !== e.pointerId || !c.hasPointerCapture(e.pointerId)) return;
      const dx = e.clientX - this.#drag.x;
      const dy = e.clientY - this.#drag.y;
      if (this.#drag.mode === "pan") {
        const scale = 0.004 / Math.max(0.35, this.#zoom);
        this.#panBy(-dx * scale, dy * scale);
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

  #orbit(y, p) { this.#yaw += y; this.#pitch = Math.max(-1.35, Math.min(1.35, this.#pitch + p)); this.#emitCamera(); this.frame(); }
  #scale(f) { this.#zoom = Math.min(4.5, Math.max(0.35, this.#zoom * f)); this.#emitCamera(); this.frame(); }
  #panBy(dx, dy) {
    this.#pan[0] = Math.max(-1.5, Math.min(1.5, this.#pan[0] + dx));
    this.#pan[1] = Math.max(-1.5, Math.min(1.5, this.#pan[1] + dy));
    this.#emitCamera();
    this.frame();
  }

  setZoom(zoom) { this.#zoom = Math.min(4.5, Math.max(0.35, Number(zoom) || 1)); this.#emitCamera(); this.frame(); }

  getCamera() {
    return { yaw: this.#yaw, pitch: this.#pitch, roll: this.#roll, zoom: this.#zoom, pan: [...this.#pan] };
  }

  async setCamera({ yaw, pitch, roll, zoom, pan } = {}) {
    if (Number.isFinite(yaw)) this.#yaw = yaw;
    if (Number.isFinite(pitch)) this.#pitch = Math.max(-1.35, Math.min(1.35, pitch));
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
    const p = PRESETS[name] || HOME;
    this.#yaw = p.yaw; this.#pitch = p.pitch; this.#roll = p.roll ?? 0; this.#zoom = p.zoom; this.#pan = [...p.pan];
    this.#emitCamera();
    this.frame();
  }

  resetCamera() { return this.setCameraPreset("full"); }

  #workerBackgroundPayload(mode = this.#bgMode, color = this.#bgColor) {
    if (mode === "transparent") return [0, 0, 0, 0];
    if (mode === "solid") {
      const { rgb } = parseHexRgb(color);
      return [rgb[0], rgb[1], rgb[2], 1];
    }
    return null;
  }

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

  async #syncWorkerEnvironment() {
    if (!this.#worker) return;
    if (this.#pan[0] || this.#pan[1]) {
      await this.#send("setPan", { x: this.#pan[0], y: this.#pan[1] });
    }
    const hasCustomBg = this.#bgMode !== "studio";
    const hasCustomLight = this.#lighting.yaw !== DEFAULT_LIGHTING.yaw
      || this.#lighting.key !== DEFAULT_LIGHTING.key
      || this.#lighting.ambient !== DEFAULT_LIGHTING.ambient;
    if (hasCustomBg || hasCustomLight) {
      await this.#send("sceneEnvironment", {
        background: this.#workerBackgroundPayload(),
        lighting: { ...this.#lighting },
      });
    }
  }

  getSceneEnvironment() {
    return {
      background: { mode: this.#bgMode, color: this.#bgColor },
      lighting: { ...this.#lighting },
    };
  }

  async setSceneEnvironment({ background, lighting } = {}) {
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
    if (this.#worker) {
      await this.#send("sceneEnvironment", {
        ...(background ? { background: this.#workerBackgroundPayload() } : {}),
        ...(lighting ? { lighting: { ...this.#lighting } } : {}),
      });
    }
    this.dispatchEvent(new CustomEvent("environmentchange", { bubbles: true, detail: this.getSceneEnvironment() }));
    this.frame();
  }

  async resetSceneEnvironment() {
    return this.setSceneEnvironment({
      background: { mode: "studio", color: STUDIO_HEX },
      lighting: { ...DEFAULT_LIGHTING },
    });
  }

  #resize() {
    const c = this.shadowRoot.querySelector("canvas"), box = c.getBoundingClientRect();
    const ratio = Math.min(devicePixelRatio || 1, 2.5, 2560 / Math.max(1, box.width, box.height));
    return [Math.max(1, Math.round(box.width * ratio)), Math.max(1, Math.round(box.height * ratio))];
  }

  #send(type, args = {}, transfer = []) {
    if (!this.#worker) return Promise.reject(Error("场景尚未打开"));
    return new Promise((resolve, reject) => {
      const id = ++this.#seq;
      this.#pending.set(id, { resolve, reject });
      this.#worker.postMessage({ ...args, type, id }, transfer);
    });
  }

  #progress(phase, done = 0, total = 0, detail = "") {
    this.#emit("loadprogress", { phase, done, total, detail });
  }

  async #entries(entries, epoch, phase, read) {
    if (entries.length > 1024) throw Error("Too many resources in bundle");
    const it = entries.values(), result = [];
    let active = true, total = 0;
    this.#progress(phase, 0, entries.length);
    const run = async () => {
      for (const [path, hash] of it) {
        if (!active || epoch !== this.#epoch) throw Error("场景已关闭");
        const bytes = await read(path, hash);
        if (!(bytes instanceof Uint8Array) || bytes.byteLength > (64 << 20) || (total += bytes.byteLength) > (128 << 20)) {
          throw Error(`Invalid or oversized resource at ${path}`);
        }
        result.push([path, bytes]);
        if (active && epoch === this.#epoch) this.#progress(phase, result.length, entries.length);
      }
    };
    try { await Promise.all(Array.from({ length: 4 }, run)); } finally { active = false; }
    if (epoch !== this.#epoch) throw Error("场景已关闭");
    return result;
  }

  /** @deprecated Open a unified empty PBR + VFX WebGPU scene. Prefer `loadScene()`. */
  async openScene() {
    this.#warnDeprecated("openScene", "loadScene(scene, { source })");
    this.dispose();
    await this.#startScene();
    await this.#syncWorkerEnvironment();
  }

  async #startScene(owner) {
    const epoch = this.#epoch;
    this.#emit("loading");
    this.#progress("engine");
    const canvas = this.shadowRoot.querySelector("canvas").transferControlToOffscreen();
    this.#canvasUsed = true;
    const worker = this.#worker = new Worker(new URL("./effect-worker.js" + sdkSearch, import.meta.url), { type: "module" });
    this.#deviceLoss = null;
    worker.onmessage = ({ data }) => {
      if (data.log) { this.#pushLog(data.log); return; }
      if (data.gpuDiagnostics) { this.#lastGpuDiagnostics = data.gpuDiagnostics; return; }
      const { id, value, error, phase, deviceLost } = data;
      if (phase) { if (this.#pending.has(id)) this.#progress(phase); return; }
      const call = this.#pending.get(id); this.#pending.delete(id);
      if (deviceLost) {
        this.#deviceLoss = error || "WebGPU device lost";
        this.pause();
      }
      if (error) call?.reject(Error(error)); else call?.resolve(value);
    };
    worker.onerror = (e) => {
      const error = Error(e.message || "渲染 Worker 加载失败");
      for (const call of this.#pending.values()) call.reject(error);
      this.#pending.clear();
      this.#emit("error", error);
    };
    const capabilities = await this.getRenderCapabilities();
    if (this.#msaaSamples === null) {
      const msaa = capabilities.settings.find(setting => setting.id === "msaa");
      if (!msaa) throw Error("Renderer did not advertise MSAA settings");
      this.#msaaSamples = msaa.default;
    }
    if (owner) {
      const [w, h] = this.#resize();
      canvas.width = w; canvas.height = h;
      await this.#send("open", { canvas, entries: owner.entries, main: owner.main,
        yaw: this.#yaw, pitch: this.#pitch, distance: orbitDistance(this.#zoom, w, h),
        msaaSamples: this.#msaaSamples }, [canvas]);
      if (owner.resident) await this.#send("attach", { entries: [] });
    } else {
      await this.#send("openScene", { canvas, msaaSamples: this.#msaaSamples }, [canvas]);
    }
    if (epoch !== this.#epoch) return;
    this.#observeCanvas();
    this.frame();
  }
  #observeCanvas() {
    this.#observer = new ResizeObserver(() => this.frame());
    this.#observer.observe(this.shadowRoot.querySelector("canvas"));
    window.addEventListener("resize", this.frame);
    this.#visibility = new IntersectionObserver(([e]) => { this.#onScreen = e.isIntersecting; this.#wake(); });
    this.#visibility.observe(this);
    document.addEventListener("visibilitychange", this.#wake);
    this.#loaded = true;
  }

  get sceneControls() {
    const choices = xs => (xs ?? []).map(({id, label}) => ({id, label: label ?? id}));
    return { parts: choices(this.#graphParts), actions: choices(this.#scene?.actions),
      selected: {...this.#selection}, resident: this.#hasResidents,
      residents: this.#residents.map(r => ({...r})),
      variants:Object.fromEntries(Array.from(this.#variantGroups??[],([k,v])=>[k,choices(v)])),
      animations:Object.fromEntries(this.#animations),transport:this.#transport,
      entityActions:Object.fromEntries([...this.#programs].map(([id,p])=>[id,p.id])),actionEntity:this.#focus,
      timeline: Boolean(this.#timeline?.roots?.length), playback:this.#playback ?? null, warnings:[...this.#warnings] };
  }
  selectPart(part, options) { return this.#select({part,variants:undefined}, options); }
  selectVariant(entity,id,options){return this.#select({part:undefined,variants:{...this.#selection?.variants,[entity]:id}},options);}
  selectAction(action, options) { return this.#select({action}, options); }
  async attachmentFrames() {
    if(this.#instances){
      const rider=this.#instances.find(n=>n.asset.kind==="actor" && n.link.parent);
      if(!rider)throw Error("No attached actor");
      const held=this.#instances.find(n=>n.asset.kind==="weapon" && n.link.parent===rider.id);
      return {parent:await this.entityWorld(rider.link.parent,rider.link.anchor),child:await this.entityWorld(rider.id),
        ...(held && {hand:await this.entityWorld(rider.id,held.link.anchor),weaponRoot:await this.entityWorld(held.id)})};
    }
    const frames = await this.#send("attachmentFrames");
    return {parent:frames.slice(0,16),child:frames.slice(16,32),
      ...(frames.length===64 && {hand:frames.slice(32,48),weaponRoot:frames.slice(48,64)})};
  }
  entityWorld(entity,bone){return this.#send("entityWorld",{entity:this.#aliases?.get(entity)??entity,bone});}
  entityState(entity){return this.#send("entityState",{entity:this.#aliases?.get(entity)??entity});}
  /** Change a rigid relationship in place. A detached root keeps its world pose. */
  async setAttachment(child,relation,rootTransform){
    const scene=this.#scene;
    if(!scene||!this.#instances.some(n=>n.id===child))throw Error(`Unknown rigid entity: ${child}`);
    if(relation?.kind==="wear")throw Error("Wear changes require reassembling the actor");
    const transform=relation?undefined:rootTransform??await this.entityWorld(child);
    const entities=scene.entities.map(e=>e.id===child?{...e,transform,
      motion:!relation && e.motion?.clock==="parent"?{...e.motion,clock:"scene"}:e.motion}:e);
    const attachments=(scene.attachments??[]).filter(e=>e.child!==child);
    if(relation)attachments.push({...relation,child});
    const next={...scene,entities,attachments},plan=compileScene(next,this.#selection);
    const {link}=plan.instances.find(n=>n.id===child);
    await this.#send("graphReparent",{entity:child,parent:link.parent,anchor:link.anchor,offset:link.transform,rigid:link.rigidAnchor});
    if(this.#scene===scene){this.#scene=next;this.#instances=plan.instances;this.frame();}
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

    const hasRider = Boolean(this.#instances?.some(n => n.id.startsWith("rider:")));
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
      if (this.#programs.has(entityId)) continue;
      const active = pb.clips.find(c => c.name === pb.record) ?? pb.clips[0];
      const dur = active?.duration ?? 0;
      if (dur <= 0) continue;
      duration = Math.max(duration, dur);
      const inst = this.#instances?.find(n => n.id === entityId);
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
  async loadScene(scene, { source, signal, selection = scene.initial ?? {}, reusePrepared = false } = {}) {
    scene = entityScene(scene);
    const pick = (xs, id, what) => {
      if (new Set(xs.map(x => x.id)).size !== xs.length || xs.some(x => !x.id)) throw Error(`Invalid ${what} IDs`);
      if (id == null) return null;
      const result = xs.find(x => x.id === id);
      if (!result) throw Error(`Unknown ${what}: ${id}`);
      return result;
    };
    const {actions = []} = scene;
    const {instances,alternatives,variants,aliases} = compileScene(scene,selection);
    const action = pick(actions, selection.action, "action");
    const candidates=instances.filter(n=>["actor","weapon"].includes(n.asset.kind));
    const actors=candidates.filter(n=>n.asset.kind==="actor");
    const target=action && (action.target!=null?candidates.find(n=>n.id===action.target):
      actors.length===1?actors[0]:candidates.length===1?candidates[0]:null);
    if(action && !target) throw Error("Action needs an unambiguous actor or weapon target ID");
    const endpointIds=new Set();
    for(const {entity,...endpoint} of actionEndpoints(action,target)){
      const node=instances.find(n=>n.id===(aliases.get(entity)??entity)),s=endpoint.target,key=s && `${s.origin}:${s.kind}:${s.id}`;
      if(!node||!key||endpointIds.has(key))throw Error(`Invalid action endpoint: ${entity}`);
      endpointIds.add(key);(node.link.endpoints??=[]).push({...endpoint,owner:target.id});
    }
    const actionOnActor=target?.asset.kind==="actor";
    this.#loadAbort?.abort();
    const cancel = this.#loadAbort = new AbortController();
    const active = signal ? AbortSignal.any([signal, cancel.signal]) : cancel.signal;
    const run = async () => {
      const tLoad0 = performance.now();
      active.throwIfAborted();
      // Start the single persistent Worker (shared for both WebGPU rendering and CPU probing —
      // only ONE 4.5MB WASM instance is ever compiled!).
      let startedFresh = false;
      const startPromise = !this.#worker ? (() => {
        startedFresh = true;
        this.#assembling = true;
        const p = this.#startScene();
        p.catch(() => {});
        return p;
      })() : null;

      const probeRpc = async (args) => {
        if (startPromise) await startPromise;
        else if (!this.#worker) {
          startedFresh = true;
          this.#assembling = true;
          await this.#startScene();
        }
        return this.#send("probe", args);
      };

      const resourceSets=new Map();
      const collect = async (root, phase, plan, required = []) => {
        const key=JSON.stringify([root,plan,required]);
        if(resourceSets.has(key))return resourceSets.get(key);
        const identity=source.identityFor?.(root);
        if(identity!=null || reusePrepared){
          const hit=this.#prepared.findIndex(e=>e.key===key && (reusePrepared || e.identity===identity));
          if(hit>=0){const [entry]=this.#prepared.splice(hit,1);this.#prepared.push(entry);return entry.entries;}
        }
        this.#progress(phase, 0, required.filter(Boolean).length);
        const entries = await readDependencies(plan,root,required,source,active,(done,total,detail)=>this.#progress(phase,done,total,detail),probeRpc,this.#recordDepRun);
        active.throwIfAborted();
        resourceSets.set(key,entries);
        if(identity!=null){
          const bytes=entries.reduce((sum,[,b])=>sum+b.byteLength,0);
          this.#prepared.push({key,identity,entries,bytes});this.#preparedBytes+=bytes;
          while(this.#preparedBytes>192*1024*1024 || this.#prepared.length>32)this.#preparedBytes-=this.#prepared.shift().bytes;
        }
        return entries;
      };

      try {
      // Phase A: prepare and fetch ALL dependencies without disturbing the active scene.
      if (scene.territory != null && (!Number.isSafeInteger(scene.territory) || scene.territory <= 0 || scene.territory > 65535)) throw Error("Invalid TerritoryType row");
      const terrain = scene.territory == null ? null : await collect("exd/territorytype.exh", "territory-collision", {kind:"territory", id:scene.territory});
      const actionFiles = action ? await collect(action.program.entry, "action-files",{
        kind:"action",effects:action.program.effects??[],props:(action.program.props??[]).map(p=>p.modelMain),
        preview:action.preview??{units_per_second:30,bindings:[]},
      },action.program.clips?.length ? [action.program.sklb,...Object.values(action.program.papSkeletons??{}),...Object.values(action.program.paps??{})] : []) : null;
      active.throwIfAborted();

      const prepared = [];
      for (const n of instances) {
        active.throwIfAborted();
        const {link, asset, motion} = n;
        const assetSig = JSON.stringify([asset, motion ?? null, link.endpoints ?? null]);
        const linkSig = JSON.stringify([link.parent ?? null, link.anchor ?? null, Boolean(link.rigidAnchor), link.transform ?? null]);
        let add;
        if (asset.kind === "actor") {
          const c = sceneCustomize(asset), clip = motion?.clip ?? asset, equipment = asset.equipment ?? [];
          const sourceRig = motion?.clip?.sklb ?? (motion?.clip ? asset.sklb : asset.poseSklb ?? asset.sklb);
          const entries = await collect(asset.sklb, "actor-files", {kind: "actor", actor: {customize: Array.from(c), equipment}}, [asset.sklb, sourceRig, clip.pap]);
          const files = new Map(entries);
          add = () => this.#send("graphActor", {
            link, entries, customize: c, equipment, sklb: files.get(sourceRig), pap: files.get(clip.pap),
            record: clip.record ?? 0, loop: true, follow: motion?.followRecords, fallback: motion?.fallbackRecord ?? clip.record,
          });
        } else if (asset.kind === "weapon" || asset.kind === "prop") {
          const animation = motion?.clip;
          const entries = await collect(asset.model, "model-files", {kind: "prop", main: asset.main}, [animation?.pap]);
          add = () => this.#send("graphWeapon", {link, entries, main: asset.main, resident: asset.resident ?? true, animation});
        } else {
          const animation = motion?.clip ?? asset.animation;
          const spec = asset.kind === "mesh"
            ? {kind: "mesh", model: asset.model, materials: asset.materials, variant: asset.variant, sklb: animation?.sklb ?? asset.sklb ?? asset.animation?.sklb}
            : asset.spec;
          const clip = animation && {...animation, record: String(animation.record ?? 0)};
          const entries = await collect(asset.model, "model-files", {kind: "object", spec, animation: clip});
          add = () => this.#send("graphObject", {link, spec, animation: clip, entries});
        }
        prepared.push({n, assetSig, linkSig, add});
      }
      active.throwIfAborted();

      // Phase B: commit into the persistent Worker / WebGPU context without destroying it.
      const tPhaseB = performance.now();
      this.#assembling = true;
        if (startPromise) {
          await startPromise;
          await this.#syncWorkerEnvironment();
        } else if (!this.#worker) {
          startedFresh = true;
          await this.#startScene();
          await this.#syncWorkerEnvironment();
        }

        const prevInstances = this.#instances;
        const prevSigs = this.#entitySignatures;
        const nextAnimations = new Map();
        const nextSigs = new Map();

        const fullRebuild = async () => {
          await this.#send("graphClear");
          this.#programs.clear();
          this.#focus = undefined;
          this.#actionTimeline = null;
          nextAnimations.clear();
          nextSigs.clear();
          for (let i = 0; i < prepared.length; i++) {
            const item = prepared[i];
            this.#progress(item.n.asset.kind === "actor" ? "unpack-actor" : "unpack-model", i + 1, prepared.length, item.n.id);
            const playback = await item.add();
            if (playback) nextAnimations.set(item.n.id, playback);
            nextSigs.set(item.n.id, {assetSig: item.assetSig, linkSig: item.linkSig, parent: item.n.link.parent ?? null, playback});
          }
        };

        const keptIds = new Set();
        if (!startedFresh && prevInstances?.length) {
          for (const item of prepared) {
            if (prevSigs.get(item.n.id)?.assetSig === item.assetSig) keptIds.add(item.n.id);
          }
        }

        if (keptIds.size > 0) {
          try {
            for (const id of this.#programs.keys()) await this.#send("stopEntityAction", {entity: id});
            this.#programs.clear();
            this.#focus = undefined;
            this.#actionTimeline = null;

            const detached = new Set();
            for (const item of prepared) {
              if (!keptIds.has(item.n.id)) continue;
              const prev = prevSigs.get(item.n.id);
              if (prev?.parent && !keptIds.has(prev.parent)) {
                await this.#send("graphReparent", {entity: item.n.id, parent: null, anchor: null, offset: IDENTITY, rigid: false});
                detached.add(item.n.id);
              }
            }
            for (const old of [...prevInstances].reverse()) {
              if (!keptIds.has(old.id)) {
                await this.#send("graphRemove", {entity: old.id}).catch(() => {});
              }
            }
            const toAdd = prepared.filter(item => !keptIds.has(item.n.id));
            let addedIdx = 0;
            for (const item of prepared) {
              if (keptIds.has(item.n.id)) {
                const prev = prevSigs.get(item.n.id);
                if (prev?.playback) nextAnimations.set(item.n.id, prev.playback);
                nextSigs.set(item.n.id, {assetSig: item.assetSig, linkSig: item.linkSig, parent: item.n.link.parent ?? null, playback: prev?.playback});
              } else {
                addedIdx++;
                this.#progress(item.n.asset.kind === "actor" ? "unpack-actor" : "unpack-model", addedIdx, toAdd.length, item.n.id);
                const playback = await item.add();
                if (playback) nextAnimations.set(item.n.id, playback);
                nextSigs.set(item.n.id, {assetSig: item.assetSig, linkSig: item.linkSig, parent: item.n.link.parent ?? null, playback});
              }
            }
            for (const item of prepared) {
              if (!keptIds.has(item.n.id)) continue;
              const prev = prevSigs.get(item.n.id);
              if (detached.has(item.n.id) || prev?.linkSig !== item.linkSig) {
                const {link} = item.n;
                await this.#send("graphReparent", {
                  entity: item.n.id,
                  parent: link.parent ?? null,
                  anchor: link.anchor ?? null,
                  offset: link.transform ?? IDENTITY,
                  rigid: Boolean(link.rigidAnchor),
                });
              }
            }
          } catch {
            await fullRebuild();
          }
        } else {
          await fullRebuild();
        }

        await this.#send("territory", {territory:scene.territory, entries:terrain});
        this.#instances = instances;
        this.#aliases = aliases;
        this.#animations = nextAnimations;
        this.#entitySignatures = nextSigs;
        this.#warnings = [];
        this.#props = [];
        this.#disabledProps.clear();
        this.#pendingSeek = null;
        this.#standaloneMotion = false;
        this.#actionActive = false;
        this.#loopRange = null;
        this.#playback = undefined;
        this.#transport = undefined;
        this.#duration = 0;
        this.#currentTime = 0;

        this.#actorPlaying = instances.some(n => (n.asset.pap || n.asset.animation || n.motion?.clip) && !n.motion?.paused);
        const first = this.#animations.entries().next().value;
        if (first) {
          this.#playback = first[1];
          this.#duration = this.#playback.clips.find(c => c.name === this.#playback.record)?.duration ?? 0;
          await this.#send("graphTransport", {entity: first[0]});
          this.#transport = first[0];
        }
        this.#progress("first-frame");
        await this.#send("graphEvaluate");
        active.throwIfAborted();

        if (action) {
          this.#progress("unpack-effect");
          const warnings = await this.#playPreparedAction(action.program, action.preview, actionFiles, actionOnActor ? "actor" : "hand", target.id);
          this.#programs.set(target.id, {id: action.id, timeline: this.#actionTimeline});
          this.#focus = target.id;
          if (warnings?.length) this.#emit("renderwarning", warnings);
          await this.#send("graphEvaluate");
        }

        this.#residents = await this.#send("graphResidents");
        this.#hasResidents = this.#residents.length > 0;
        this.#residentPlaying = this.#residents.some(r => r.enabled);
        this.#rebuildTimeline();
        active.throwIfAborted();

        this.#scene = scene;
        this.#graphParts = alternatives;
        this.#variantGroups = variants;
        this.#source = source;
        this.#selection = {
          variants: selection.variants,
          part: alternatives ? selection.variants?.[[...variants.keys()][0]] ?? selection.part ?? alternatives[0].id : undefined,
          action: action?.id ?? null,
        };
        for (const [entity, id] of Object.entries(selection.entityActions ?? {})) {
          if (this.#programs.get(entity)?.id !== id) await this.selectEntityAction(entity, id, {signal: active});
        }

        this.#paused = !(this.#actorPlaying || this.#residentPlaying || this.#actionActive || Boolean(this.#playback));
        this.#assembling = false;
        this.#lastTime = undefined;
        const tLoadEnd = performance.now();
        this.#log("info", `[icexiv-viewport] loadScene done: entities=[${instances.map(n=>n.id).join(',')}] kept=[${[...keptIds].join(',')}] phaseA=${(tPhaseB-tLoad0).toFixed(1)}ms phaseB=${(tLoadEnd-tPhaseB).toFixed(1)}ms total=${(tLoadEnd-tLoad0).toFixed(1)}ms`);
        this.#wake();
        this.#emit("timeupdate", {currentTime: this.#currentTime, duration: this.#duration});
        this.#emit("scenechange", this.sceneControls);
        return this.sceneControls;
      } catch (e) {
        if (!active.aborted) {
          const msg = e?.message ?? String(e);
          this.#lastError = { t: Number(performance.now().toFixed(1)), message: msg };
          this.#log("error", `[icexiv-viewport] loadScene failed: ${msg}`);
        }
        this.#assembling = false;
        if (startedFresh) this.#release();
        throw e;
      }
    };
    const pending = this.#loadTail.then(run);
    this.#loadTail = pending.catch(() => {});
    return pending;
  }

  async setEntityResidentEnabled(entity, enabled) {
    const entry = this.#residents.find(r => r.entity === entity);
    if (!entry) throw Error(`No resident effect on ${entity}`);
    await this.#send("graphResidentEnabled", {entity, enabled: Boolean(enabled)});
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
    await this.#send("graphResidentReplay", {entity: entity ?? undefined});
    if (entity) {
      const entry = this.#residents.find(r => r.entity === entity);
      if (entry && !entry.enabled) {
        await this.#send("graphResidentEnabled", {entity, enabled: true});
        entry.enabled = true;
      }
    } else {
      for (const entry of this.#residents) {
        if (!entry.enabled) {
          await this.#send("graphResidentEnabled", {entity: entry.entity, enabled: true});
          entry.enabled = true;
        }
      }
    }
    this.#residentPlaying = this.#residents.some(r => r.enabled);
    if (this.#paused && !this.#actionActive && !this.#actorPlaying && !this.#playback) this.#paused = false;
    this.#rebuildTimeline();
    this.#wake();
    this.#emit("scenechange", this.sceneControls);
  }

  async setEffectEnabled(enabled) {
    if (!this.sceneControls.resident) throw Error("No resident effect loaded");
    const on = Boolean(enabled);
    if (this.#residents.length) {
      for (const entry of this.#residents) {
        await this.#send("graphResidentEnabled", {entity: entry.entity, enabled: on});
        entry.enabled = on;
      }
    }
    await this.#send("residents", { enabled: on, replay: false });
    this.#residentPlaying = on;
    this.#rebuildTimeline();
    this.#wake();
    this.#emit("scenechange", this.sceneControls);
  }

  async replayEffect() {
    if (!this.sceneControls.resident) throw Error("No resident effect loaded");
    if (this.#residents.length) return this.replayEntityResident(null);
    await this.#send("residents", { enabled: true, replay: true });
    this.#residentPlaying = true;
    this.#wake();
    this.#emit("scenechange", this.sceneControls);
  }

  /** @deprecated Use `loadScene()` with an `actor` entity. */
  async setActorBundle(manifest, read, overrides = {}) {
    this.#warnDeprecated("setActorBundle", "loadScene({ entities: [{ id: 'actor', asset: { kind: 'actor', ... } }] }, { source })");
    if (!this.#worker) await this.openScene();
    const { files, customize, equipment, sklb, pap, record } = manifest;
    const mergedFiles = { ...(files ?? {}), ...(overrides.files ?? {}) };
    const entries = await this.#entries(Object.entries(mergedFiles), this.#epoch, "actor-files", read);
    const byPath = new Map(entries);
    await this.#send("clearStandalone");
    this.#standaloneMotion = false;
    await this.#send("setActor", {
      entries: entries.filter(([p]) => p !== pap),
      customize: Uint8Array.from(overrides.customize ?? customize),
      sklb: byPath.get(sklb),
      pap: byPath.get(pap),
      equipment: overrides.equipment ?? equipment ?? [],
      record: record ?? 0,
      bone: "n_buki_r",
      loop: true,
      grip: IDENTITY,
    });
    this.#actorPlaying = true;
    this.#residentPlaying = hasEffectFiles(mergedFiles);
    this.#paused = false;
    this.#wake();
  }

  /** @deprecated Use `loadScene()` with updated `actor` equipment. */
  async updateActorBundle(manifest, read, overrides = {}) {
    this.#warnDeprecated("updateActorBundle", "loadScene() with updated actor equipment");
    if (!this.#worker) return this.setActorBundle(manifest, read, overrides);
    const { files, customize, equipment, pap } = manifest;
    const mergedFiles = { ...(files ?? {}), ...(overrides.files ?? {}) };
    const entries = await this.#entries(Object.entries(mergedFiles), this.#epoch, "actor-files", read);
    await this.#send("updateActor", {
      entries: entries.filter(([p]) => p !== pap),
      customize: Uint8Array.from(overrides.customize ?? customize),
      equipment: overrides.equipment ?? equipment ?? [],
    });
    this.#actorPlaying = true;
    this.#residentPlaying = hasEffectFiles(mergedFiles);
    this.#paused = false;
    this.frame();
  }

  /** @deprecated Use `loadScene()` with an `object` entity. */
  async setStandalone(spec, files, read, animation) {
    this.#warnDeprecated("setStandalone", "loadScene({ entities: [{ id, asset: { kind: 'object', ... } }] }, { source })");
    if (!this.#worker) await this.openScene();
    const entries = await this.#entries(Object.entries(files ?? {}), this.#epoch, "model-files", read);
    await this.#send("clearActor");
    await this.#send("clearProps");
    if (this.#actionActive) await this.#send("stop-action");
    this.#actorPlaying = false;
    this.#actionActive = false;
    this.#residentPlaying = hasEffectFiles(files);
    this.#pendingSeek = this.#timeline = null;
    const playback = await this.#send("setStandalone", { spec, entries, animation });
    this.#standaloneMotion = Boolean(playback);
    this.#paused = !(this.#residentPlaying || this.#standaloneMotion);
    this.#wake();
    return playback;
  }

  async selectStandaloneAnimation(record) {
    if(this.#transport)return this.selectEntityAnimation(this.#transport,record);
    await this.#send("selectStandaloneAnimation", { record });
    if (this.#playback) {
      this.#playback.record = record;
      this.#duration = this.#playback.clips.find(c => c.name === record).duration;
      this.#currentTime = 0;
      this.#emit("timeupdate", {currentTime:0, duration:this.#duration});
    }
    this.frame();
  }
  async selectEntityAnimation(entity,record){
    const playback=this.#animations.get(entity), clip=playback?.clips.find(c=>c.name===record);
    if(!clip)throw Error(`Unknown clip for ${entity}: ${record}`);
    for(const [id,name] of await this.#send("selectStandaloneAnimation",{entity,record}))this.#animations.get(id).record=name;
    playback.record=record;
    if(entity===this.#transport && !this.#actionActive){
      this.#duration=clip.duration;
      this.#currentTime=0;
      this.#emit("timeupdate", {currentTime: 0, duration: this.#duration});
    }
    this.#rebuildTimeline();
    this.#emit("scenechange",this.sceneControls);this.frame();
  }
  async setTransportEntity(entity){
    const playback=this.#animations.get(entity);
    if(!playback)throw Error(`Entity has no motion: ${entity}`);
    await this.#send("graphTransport",{entity});
    this.#transport=entity;this.#playback=playback;
    if(!this.#actionActive){
      this.#duration=playback.clips.find(c=>c.name===playback.record)?.duration ?? 0;
      this.#emit("timeupdate", {currentTime: this.#currentTime, duration: this.#duration});
    }
    this.#rebuildTimeline();
    this.#emit("scenechange",this.sceneControls);this.frame();
  }

  async seekStandaloneAnimation(seconds) {
    await this.#send("seekStandaloneAnimation", { seconds });
    this.frame();
  }

  /** @deprecated Use `loadScene()` or `dispose()`. */
  async clearStandalone() {
    this.#warnDeprecated("clearStandalone", "loadScene() or dispose()");
    if (!this.#worker) return;
    this.#residentPlaying = false;
    this.#standaloneMotion = false;
    await this.#send("clearStandalone");
    this.frame();
  }

  /** @deprecated Use `loadScene()` with a `prop` entity and `attachments`. */
  async addProp(propId, modelMain, bone, files, read) {
    this.#warnDeprecated("addProp", "loadScene() with a prop entity and bone attachment");
    if (!this.#worker) throw Error("场景尚未打开");
    const entries = await this.#entries(Object.entries(files ?? {}), this.#epoch, "model-files", read);
    await this.#send("addProp", { propId, main: String(modelMain), bone: bone || "n_buki_r", grip: IDENTITY, entries });
    this.frame();
  }

  async setActionTarget(binding, entity) {
    await this.#send("action-target", {binding, entity});
    this.frame();
  }
  async setActionElements(selector, elements, entity) {
    await this.#send("action-elements", {selector, elements, entity});
    this.frame();
  }
  async setDirectionalGoal(frame, entity) {
    await this.#send("directional-goal", {frame, entity});
    this.frame();
  }

  /** @deprecated Use `loadScene()` with `actions` and `selectEntityAction()`. */
  async playActionBundle(bundle, preview, read) {
    this.#warnDeprecated("playActionBundle", "loadScene() with actions + selectEntityAction()");
    if (!this.#worker) throw Error("场景尚未打开");
    const epoch = this.#epoch;
    const entries = await this.#entries(Object.entries(bundle.files ?? {}), epoch, "action-files", read);
    return this.#playPreparedAction(bundle, preview, entries, "actor");
  }
  async #playPreparedAction(bundle, preview, entries, target, entity) {
    const epoch = this.#epoch;
    if(!entity)await this.#send("clearProps");
    this.#props = [];
    this.#disabledProps.clear();

    const papPaths = new Set(Object.values(bundle.paps ?? {}));
    const rigs=new Set(Object.values(bundle.papSkeletons??{}));
    const isMotion = (p) => p === bundle.sklb || papPaths.has(p) || rigs.has(p);
    const byPath = new Map(entries);

    // Mount any C198 3D props onto their target actor bones.
    const windows=bundle.props?.length?await this.#send("propWindows",{chains:bundle.props.map(p=>p.chain),preview:preview??{units_per_second:30,bindings:[]}}):[];
    const displayedProps=[];
    for (const [i, prop] of (bundle.props || []).entries()) {
      const id = `c198-${i}`;
      const range=windows[i];
      const rig=this.#instances?.find(n=>n.id===entity)?.asset.sklb;
      const binding=prop.attachmentBySkeleton && rig ? prop.attachmentBySkeleton[rig] : prop.attachment;
      const anchor=binding?.anchor ?? prop.bone;
      displayedProps.push({...prop,bone:anchor,window:range});
      if(!range)continue;
      if(!anchor)throw Error(`No attachment for ${rig??entity}: ${prop.modelMain}`);
        if(entity){
          const link={id:`@timeline/${encodeURIComponent(entity)}/${id}`,parent:entity,anchor,transform:binding?.offset,
            window:range,summonId:prop.summonId};
          await this.#send("graphWeapon",{link,entries:entries.filter(([p])=>!isMotion(p)),main:prop.modelMain,resident:true});
        }else await this.#send("addProp", {
          propId: id, main: prop.modelMain, bone: anchor, timeline:prop.summonId===undefined?undefined:{summonId:prop.summonId,window:range},
          grip: binding?.offset ?? IDENTITY, entries: entries.filter(([p]) => !isMotion(p)),
        });
      this.#props.push({ id, start: range[0], end: range[1], visible: true });
    }

    const motion = bundle.clips?.length ? {
      target, entity, gap: "rest", bone: "n_buki_r", grip: IDENTITY,
      sklb: byPath.get(bundle.sklb),
      skeletons:Object.fromEntries(Object.entries(bundle.papSkeletons??{}).map(([n,p])=>[n,byPath.get(p)])),
      paps: Object.fromEntries(Object.entries(bundle.paps).map(([n, p]) => [n, byPath.get(p)])),
    } : undefined;
    const tl = projectFfxivTimeline({...bundle,props:displayedProps}, preview);
    const [w,h]=this.#resize();
    const warnings = await this.#send("play-action", {
      events: { effects: bundle.effects ?? [], clips: bundle.clips ?? [] },
      preview: preview ?? { units_per_second: 30, bindings: [], enabled_tracks: [] },
      entries: entries.filter(([p]) => !isMotion(p)),
      motion,entity,loopRange:tl.loopRange,actionEnd:tl.duration,pan:this.#pan,roll:this.#roll,camera:[w,h,this.#yaw,this.#pitch,orbitDistance(this.#zoom,w,h)],
    });
    if (epoch !== this.#epoch) return warnings;

    this.#actionTimeline = tl;
    this.#duration = tl.duration;
    this.#loopRange = tl.loopRange;
    this.#currentTime = 0;
    this.#actionActive = true;
    this.#paused = false;
    this.#reported = false;
    this.#rebuildTimeline();
    await this.#syncPropsAt(0);
    this.#emit("ready");
    this.#emit("play");
    this.#emit("timeupdate", { currentTime: 0, duration: this.#duration });
    this.#wake();
    return warnings;
  }
  async selectEntityAction(entity,id,{signal}={}){
    const scene=this.#scene, inst=this.#instances?.find(n=>n.id===entity);
    if(!scene||!inst)throw Error(`Unknown action entity ${entity}`);
    const action=id==null?null:scene.actions?.find(a=>a.id===id&&(!a.target||a.target===entity));
    if(id!=null && !action)throw Error(`No action ${id} for ${entity}`);
    let entries;
    if(action){
      const p=action.program;
      const active=signal?AbortSignal.any([this.#loadAbort.signal,signal]):this.#loadAbort.signal;
      entries=await readDependencies({kind:"action",effects:p.effects??[],props:(p.props??[]).map(v=>v.modelMain),preview:action.preview},
        p.entry,[p.sklb,...Object.values(p.paps??{}),...Object.values(p.papSkeletons??{})],this.#source,active,()=>{},args=>this.#send("probe",args),this.#recordDepRun);
      active.throwIfAborted();
    }
    if(this.#programs.has(entity)){
      await this.#send("stopEntityAction",{entity});this.#programs.delete(entity);
    }
    if(action){
      for(const {entity:from,...e} of actionEndpoints(action,inst))await this.#send("entityEndpoint",{entity:this.#aliases?.get(from)??from,endpoint:{...e,owner:entity}});
      await this.#playPreparedAction(action.program,action.preview,entries,inst.asset.kind==="actor"?"actor":"hand",entity);
      this.#programs.set(entity,{id,timeline:this.#actionTimeline});this.#focus=entity;
    }else if(this.#focus===entity){
      this.#focus=this.#programs.keys().next().value;this.#actionTimeline=this.#programs.get(this.#focus)?.timeline??null;
      this.#duration=this.#actionTimeline?.duration??(this.#playback?.clips.find(c=>c.name===this.#playback.record)?.duration ?? 0);
      this.#loopRange=this.#actionTimeline?.loopRange??null;
      await this.#send("actionFocus",{entity:this.#focus});
    }
    this.#actionActive=this.#programs.size>0;
    this.#rebuildTimeline();
    this.#selection={...this.#selection,action:this.#programs.get(this.#focus)?.id??null,entityActions:Object.fromEntries([...this.#programs].map(([k,p])=>[k,p.id]))};
    await this.#send("graphEvaluate");this.#wake();this.#emit("scenechange",this.sceneControls);return this.sceneControls;
  }
  async seekEntityAction(entity,seconds){
    if(!this.#programs.has(entity))throw Error(`No action on ${entity}`);
    await this.#send("seekAction",{entity,seconds});this.frame();
  }
  async setActionTransport(entity){
    const p=this.#programs.get(entity);
    if(!p)throw Error(`No action on ${entity}`);
    await this.#send("actionFocus",{entity});
    this.#focus=entity;this.#actionTimeline=p.timeline;this.#duration=p.timeline.duration;this.#loopRange=p.timeline.loopRange;
    this.#rebuildTimeline();
    this.#selection={...this.#selection,action:p.id};
    this.#emit("scenechange",this.sceneControls);this.frame();
  }

  play() {
    if ((!this.#actionActive && !this.#playback && !this.#standaloneMotion && !this.#residentPlaying && !this.#actorPlaying) || !this.#paused) return;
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
    if (this.#duration > 0) { this.seek(Math.min(this.#duration, this.#currentTime + ticks/60)); return; }
    if (!this.#worker) return;
    const [w,h] = this.#resize();
    for (let i=0;i<ticks;i++) await this.#send("frame",{w,h,yaw:this.#yaw,pitch:this.#pitch,roll:this.#roll,
      distance:orbitDistance(this.#zoom,w,h),pan:this.#pan,dt:1/60,enabled:this.#residentPlaying});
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
      if (enabled) this.#disabledProps.delete(meta.propId);
      else this.#disabledProps.add(meta.propId);
      if(this.#instances)await this.#send("graphEnabled",{entity:`@timeline/${encodeURIComponent(this.#focus)}/${meta.propId}`,enabled});
      else await this.#syncPropsAt(this.#currentTime);
    }
    this.frame();
  }

  async #syncPropsAt(t) {
    if(this.#instances)return; // entity windows are evaluated before each native tick/draw
    for (const p of this.#props) {
      const want = !this.#disabledProps.has(p.id) && t >= p.start && t < p.end;
      if (want !== p.visible) {
        p.visible = want;
        await this.#send("setPropVisible", { propId: p.id, visible: want });
      }
    }
  }

  #wake = () => { this.#lastTime = undefined; this.frame(); };

  frame = () => {
    if (this.#busy) { this.#dirty = true; return; }
    if (this.#assembling || !this.#worker || !this.#loaded || this.#raf) return;
    this.#raf = requestAnimationFrame(async (now) => {
      const epoch = this.#epoch;
      this.#raf = 0;
      if (this.hidden || document.hidden || !this.#onScreen) { this.#lastTime = undefined; return; }
      const [w, h] = this.#resize();
      this.#busy = true;
      this.#dirty = false;
      try {
        if (this.#pendingSeek !== null) {
          const t = this.#pendingSeek;
          this.#pendingSeek = null;
          await this.#send(this.#actionActive ? "seekAction" : "seekStandaloneAnimation", { seconds: t });
          if (this.#actionActive) await this.#syncPropsAt(t);
          this.#lastTime = now;
        }
        const dt = this.#paused || this.#lastTime === undefined ? 0 : (now - this.#lastTime) / 1000;
        const result = await this.#send("frame", {
          w, h, yaw: this.#yaw, pitch: this.#pitch, roll: this.#roll,
          distance: orbitDistance(this.#zoom, w, h),
          pan: this.#pan,
          dt,
          enabled: this.#actionActive || this.#residentPlaying,
          report: this.#actionActive && !this.#reported,
        });
        if (epoch !== this.#epoch) return;
        if (result?.standaloneTime !== undefined && !this.#actionActive) {
          this.#currentTime = result.standaloneTime;
          this.#emit("timeupdate",{currentTime:this.#currentTime,duration:this.#duration});
          this.#emit("standalonetimeupdate", { currentTime: result.standaloneTime });
        }
        if (this.#actionActive && result?.age !== undefined) {
          let age = result.age;
          // Multi-phase seamless loop: play start once, then loop [loopRange[0], loopRange[1]].
          const loopEnd = this.#loopRange ? this.#loopRange[1] : this.#duration;
          const loopStart = this.#loopRange ? this.#loopRange[0] : 0;
          if (!this.#paused && loopEnd > 0 && age >= loopEnd) {
            await this.#send("seekAction", { seconds: loopStart });
            age = loopStart;
          }
          this.#currentTime = Math.min(age, this.#duration);
          await this.#syncPropsAt(this.#currentTime);
          this.#emit("timeupdate", { currentTime: this.#currentTime, duration: this.#duration });
        }
        const warnings = Array.isArray(result) ? result : result?.warnings;
        if (warnings) {
          this.#reported = true;
          if (warnings.length) this.#emit("renderwarning", warnings);
        }
        this.#lastTime = this.#paused ? undefined : now;
      } catch (error) {
        if (epoch === this.#epoch) this.#emit("error", error);
      } finally {
        if (epoch === this.#epoch) {
          this.#busy = false;
          if (this.#dirty || this.#pendingSeek !== null || (!this.#paused && (this.#actionActive || this.#actorPlaying || this.#residentPlaying || this.#standaloneMotion || this.#playback))) {
            this.frame();
          }
        }
      }
    });
  };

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
    const gpu = this.#lastGpuDiagnostics
      ? {
          ...this.#lastGpuDiagnostics,
          panics: workerSnap?.panics?.length ? workerSnap.panics : (this.#lastGpuDiagnostics.panics ?? []),
        }
      : (workerSnap?.panics?.length ? { panics: workerSnap.panics } : null);
    return {
      loaded: this.#loaded,
      workerActive: Boolean(this.#worker),
      deviceLoss: this.#deviceLoss ?? null,
      lastError: this.#lastError ? { ...this.#lastError } : null,
      gpu,
      warnings: [...this.#warnings],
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
      yaw: this.#yaw,
      pitch: this.#pitch,
      roll: this.#roll,
      distance: orbitDistance(this.#zoom, w, h),
      pan: this.#pan,
      enabled: this.#actionActive || this.#residentPlaying,
      mime: type,
      quality,
      ...(overrideBackground !== undefined ? { overrideBackground } : {}),
    });
  }

  dispose() {
    this.#loadAbort?.abort();
    this.#release();
  }

  #release(preservePrepared = false) {
    if (!preservePrepared) { this.#prepared=[];this.#preparedBytes=0; }
    this.#programs.clear();this.#focus=undefined;this.#actionTimeline=null;
    this.#assembling=false;this.#aliases=undefined;
    this.#instances=undefined;this.#animations.clear();this.#entitySignatures.clear();
    this.#playback=this.#transport=this.#variantGroups=this.#graphParts=undefined;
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
    this.#standaloneMotion = false;
    this.#paused = true;
    this.#timeline = null;
    this.#props = [];
    this.#disabledProps.clear();
    this.#pendingSeek = null;
    cancelAnimationFrame(this.#raf);
    this.#raf = 0;
    window.removeEventListener("resize", this.frame);
    if (this.#windowWheel) {
      window.removeEventListener("wheel", this.#windowWheel, { passive: false });
      this.#windowWheel = null;
    }
    this.#pointers.clear();
    this.#pinch = null;
    this.#observer?.disconnect();
    this.#visibility?.disconnect();
    document.removeEventListener("visibilitychange", this.#wake);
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

  disconnectedCallback() { this.dispose(); }
}

if (!customElements.get("icexiv-viewport")) customElements.define("icexiv-viewport", IcexivViewport);
