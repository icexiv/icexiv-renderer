import {projectFfxivTimeline} from "./icexiv-timeline.js";
import {compileScene, entityScene} from "./scene-graph.js";
export {entityScene,heldAttachment,mountedScene} from "./scene-graph.js";
const STUDIO_RGB=[37,44,49];

const HOME = { yaw: 0.35, pitch: 0.1, zoom: 1, pan: [0, 0] };
const PRESETS = {
  full: { yaw: 0.35, pitch: 0.1, zoom: 1.0, pan: [0, 0] },
  upper: { yaw: 0.25, pitch: 0.08, zoom: 1.45, pan: [0, 0.26] },
  head: { yaw: 0.18, pitch: 0.04, zoom: 2.1, pan: [0, 0.56] },
};
const IDENTITY = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1];
const orbitDistance = (zoom, w, h) => 2.8 / zoom / Math.min(1, w / h);
const hasEffectFiles = files => Object.keys(files ?? {}).some(path => /(?:^|\/)vfx\/|\.avfx$/i.test(path));

function sceneCustomize(actor) {
  const bytes = Uint8Array.from(actor.customize), a = actor.appearance;
  if (a?.kind === "hair") {
    bytes[6] = a.feature;
    if (a.color != null) bytes[10] = a.color;
    bytes[7] = a.highlight == null ? 0 : 0x80;
    bytes[11] = a.highlight ?? 0;
  } else if (a?.kind === "facePaint") {
    bytes[24] = (a.feature & 0x7f) | (a.flip ? 0x80 : 0);
    bytes[25] = a.color;
  }
  return bytes;
}

function actionEndpoints(action,instance) {
  const explicit=action?.endpoints??[];
  if(!action)return [];
  const generated=[];
  for(const {target} of action.preview?.bindings??[]){
    if(target.origin!==1 || target.id!==-1)continue;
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

// CPU-only discovery worker. A missing candidate is not an I/O failure. The
// source does not enumerate a manifest: it only answers actual loader reads.
async function readDependencies(plan, root, required, source, signal, progress) {
  const worker = new Worker(new URL("./effects/effect-worker.js",import.meta.url),{type:"module"});
  const entries = new Map(), absent = new Set(), request = JSON.stringify(plan);
  let rejectPending, size = 0, count = 0;
  const abort = () => rejectPending?.(signal.reason);
  const round = (added,notFound) => new Promise((resolve,reject) => {
    rejectPending = reject;
    worker.onerror = e => reject(Error(e.message));
    worker.onmessage = ({data}) => data.error ? reject(Error(data.error)) : resolve(data.value);
    signal.throwIfAborted();
    worker.postMessage({type:"probe",plan:request,added,absent:notFound});
  });
  signal.addEventListener("abort",abort);
  try {
    let pending = [...new Set(required.filter(Boolean))];
    for (let n=0; n<256; n++) {
      signal.throwIfAborted();
      if ((count += pending.length)>16384) throw Error("Scene dependency probe budget exceeded");
      const added=[], notFound=[], paths=pending.values();
      await Promise.all(Array.from({length:Math.min(4,pending.length)}, async () => {
        for (const path of paths) {
          signal.throwIfAborted();
          try {
            const bytes = await source.read(path,{root,signal});
            if (!(bytes instanceof Uint8Array) || bytes.byteLength>64<<20 ||
              (size+=bytes.byteLength)>128<<20 || entries.size>=1024) throw Error(`Invalid or oversized resource: ${path}`);
            entries.set(path,bytes);added.push([path,bytes]);
          } catch (e) {
            if (e.name !== "NotFoundError" || required.includes(path)) throw e;
            absent.add(path);notFound.push(path);
          }
        }
      }));
      progress(entries.size);
      pending = await round(added,notFound);
      if (!pending.length) return [...entries];
      if (pending.some(p=>absent.has(p)||entries.has(p))) throw Error("Dependency discovery made no progress");
    }
    throw Error("Scene dependency depth exceeded");
  } finally {
    signal.removeEventListener("abort",abort);
    worker.terminate();
  }
}

/** Unified PBR + VFX + Actor WebGPU scene viewport. Pair with <icexiv-controls>. */
export class IcexivViewport extends HTMLElement {
  #worker; #observer; #visibility; #raf = 0; #epoch = 0; #drag = null;
  #onScreen = true; #canvasUsed = false; #loaded = false;
  #pending = new Map(); #seq = 0; #busy = false; #dirty = false;
  #yaw = HOME.yaw; #pitch = HOME.pitch; #zoom = HOME.zoom; #pan = [...HOME.pan];
  #paused = true; #lastTime; #currentTime = 0; #duration = 0; #loopRange = null;
  #timeline = null; #actionActive = false; #actorPlaying = false; #residentPlaying = false; #reported = false;
  #standaloneMotion = false;
  #props = []; #disabledProps = new Set(); #pendingSeek = null;
  #scene; #source; #selection;
  #loadAbort; #loadTail = Promise.resolve();
  #playback; #warnings = []; #hasResidents = false;
  #graphParts; #variantGroups; #transport;
  #instances; #animations=new Map();
  #aliases; #assembling=false;
  #programs=new Map(); #focus;
  #prepared=[]; #preparedBytes=0;

  constructor() {
    super();
    const root = this.attachShadow({ mode: "open" });
    root.innerHTML = `<style>
      :host { display: block; min-width: 0; position: relative; background: rgb(${STUDIO_RGB.join(" ")}); }
      :host([hidden]) { display: none; }
      canvas { display: block; width: 100%; height: var(--viewport-height, clamp(16rem, 45vw, 29rem)); touch-action: none; cursor: grab; background: rgb(${STUDIO_RGB.join(" ")}); }
      canvas:active { cursor: grabbing; }
      canvas:focus-visible { outline: 2px solid var(--accent, #17665d); outline-offset: -3px; }
    </style><canvas tabindex="0" aria-label="3D 预览画布，拖动旋转，滚轮缩放，方向键微调，Home 复位"></canvas>`;
    this.#bindCanvas(root.querySelector("canvas"));
  }

  get paused() { return this.#paused; }
  get currentTime() { return this.#currentTime; }
  get duration() { return this.#duration; }
  get timeline() { return this.#timeline; }
  get zoom() { return this.#zoom; }
  get residentEnabled() { return this.#residentPlaying; }

  #emit(name, detail) {
    this.dispatchEvent(new CustomEvent(name, { bubbles: true, detail }));
  }

  #bindCanvas(c) {
    c.onpointerdown = (e) => {
      if (!e.isPrimary || e.button !== 0) return;
      c.setPointerCapture(e.pointerId);
      this.#drag = [e.clientX, e.clientY];
    };
    c.onlostpointercapture = () => { this.#drag = null; };
    c.onpointermove = (e) => {
      if (!this.#drag || !c.hasPointerCapture(e.pointerId)) return;
      this.#orbit((this.#drag[0] - e.clientX) * 0.01, (e.clientY - this.#drag[1]) * 0.01);
      this.#drag = [e.clientX, e.clientY];
    };
    c.addEventListener("wheel", (e) => {
      if (e.ctrlKey) return;
      e.preventDefault();
      this.#scale(Math.exp(-Math.sign(e.deltaY) * 0.09));
    }, { passive: false });
    c.onkeydown = (e) => {
      const move = { ArrowLeft: [-0.14, 0], ArrowRight: [0.14, 0], ArrowUp: [0, 0.12], ArrowDown: [0, -0.12] }[e.key];
      if (move) this.#orbit(...move);
      else if (e.key === "Home") this.resetCamera();
      else if (["+", "=", "-"].includes(e.key)) this.#scale(e.key === "-" ? 1 / 1.12 : 1.12);
      else return;
      e.preventDefault();
    };
  }

  #orbit(y, p) { this.#yaw += y; this.#pitch = Math.max(-1.35, Math.min(1.35, this.#pitch + p)); this.frame(); }
  #scale(f) { this.#zoom = Math.min(2.4, Math.max(0.5, this.#zoom * f)); this.frame(); }

  setZoom(zoom) { this.#zoom = Math.min(2.4, Math.max(0.5, Number(zoom) || 1)); this.frame(); }

  async setCameraPreset(name) {
    const p = PRESETS[name] || HOME;
    this.#yaw = p.yaw; this.#pitch = p.pitch; this.#zoom = p.zoom; this.#pan = [...p.pan];
    if (this.#worker) await this.#send("setPan", { x: p.pan[0], y: p.pan[1] });
    this.frame();
  }

  resetCamera() { return this.setCameraPreset("full"); }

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

  #progress(phase, done = 0, total = 0) {
    this.#emit("loadprogress", { phase, done, total });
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

  /** Open a unified empty PBR + VFX WebGPU scene (no fake weapon required). */
  async openScene() {
    this.dispose();
    await this.#startScene();
  }

  async #startScene(owner) {
    const epoch = this.#epoch;
    this.#emit("loading");
    this.#progress("engine");
    const canvas = this.shadowRoot.querySelector("canvas").transferControlToOffscreen();
    this.#canvasUsed = true;
    const worker = this.#worker = new Worker(new URL("./effects/effect-worker.js", import.meta.url), { type: "module" });
    worker.onmessage = ({ data: { id, value, error, phase } }) => {
      if (phase) { if (this.#pending.has(id)) this.#progress(phase); return; }
      const call = this.#pending.get(id); this.#pending.delete(id);
      if (error) call?.reject(Error(error)); else call?.resolve(value);
    };
    worker.onerror = (e) => {
      const error = Error(e.message || "渲染 Worker 加载失败");
      for (const call of this.#pending.values()) call.reject(error);
      this.#pending.clear();
      this.#emit("error", error);
    };
    if (owner) {
      const [w, h] = this.#resize();
      canvas.width = w; canvas.height = h;
      await this.#send("open", { canvas, entries: owner.entries, main: owner.main,
        yaw: this.#yaw, pitch: this.#pitch, distance: orbitDistance(this.#zoom, w, h) }, [canvas]);
      if (owner.resident) await this.#send("attach", { entries: [] });
    } else {
      await this.#send("openScene", { canvas }, [canvas]);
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
      variants:Object.fromEntries(Array.from(this.#variantGroups??[],([k,v])=>[k,choices(v)])),
      animations:Object.fromEntries(this.#animations),transport:this.#transport,
      entityActions:Object.fromEntries([...this.#programs].map(([id,p])=>[id,p.id])),actionEntity:this.#focus,
      timeline: this.#actionActive, playback:this.#playback ?? null, warnings:[...this.#warnings] };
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

  /** Parts are alternatives; the actor, bone attachment and selected action
   * coexist. Only the resource source knows storage locations. */
  async loadScene(scene, { source, signal, selection = scene.initial ?? {} } = {}) {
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
      active.throwIfAborted();
      const resourceSets=new Map();
      const collect = async (root, phase, plan, required = []) => {
        const key=JSON.stringify([root,plan,required]);
        if(resourceSets.has(key))return resourceSets.get(key);
        const identity=source.identityFor?.(root);
        if(identity!=null){
          const hit=this.#prepared.findIndex(e=>e.key===key && e.identity===identity);
          if(hit>=0){const [entry]=this.#prepared.splice(hit,1);this.#prepared.push(entry);return entry.entries;}
        }
        this.#progress(phase);
        const entries = await readDependencies(plan,root,required,source,active,n=>this.#progress(phase,n));
        active.throwIfAborted();
        resourceSets.set(key,entries);
        if(identity!=null){
          const bytes=entries.reduce((sum,[,b])=>sum+b.byteLength,0);
          this.#prepared.push({key,identity,entries,bytes});this.#preparedBytes+=bytes;
          while(this.#preparedBytes>192*1024*1024 || this.#prepared.length>32)this.#preparedBytes-=this.#prepared.shift().bytes;
        }
        return entries;
      };
      const actionFiles = action ? await collect(action.program.entry, "action-files",{
        kind:"action",effects:action.program.effects??[],props:(action.program.props??[]).map(p=>p.modelMain),
        preview:action.preview??{units_per_second:30,bindings:[]},
      },action.program.clips?.length ? [action.program.sklb,...Object.values(action.program.papSkeletons??{}),...Object.values(action.program.paps??{})] : []) : null;
      active.throwIfAborted();
      this.#release();
      this.#assembling=true;
      try {
      await this.#startScene();
      this.#instances=instances;
      this.#aliases=aliases;
      for(const n of instances){
        active.throwIfAborted();
        const {link,asset,motion}=n;
        let playback;
        if(asset.kind==="actor"){
          const c=sceneCustomize(asset), clip=motion?.clip??asset, equipment=asset.equipment??[];
          const sourceRig=motion?.clip?.sklb??(motion?.clip?asset.sklb:asset.poseSklb??asset.sklb);
          const entries=await collect(asset.sklb,"actor-files",{kind:"actor",actor:{customize:Array.from(c),equipment}},[asset.sklb,sourceRig,clip.pap]);
          const files=new Map(entries);
          playback=await this.#send("graphActor",{link,entries,customize:c,equipment,sklb:files.get(sourceRig),pap:files.get(clip.pap),record:clip.record??0,loop:true,
            follow:motion?.followRecords,fallback:motion?.fallbackRecord??clip.record});
        } else if(asset.kind==="weapon" || asset.kind==="prop"){
          const animation=motion?.clip;
          const entries=await collect(asset.model,"model-files",{kind:"prop",main:asset.main},[animation?.pap]);
          playback=await this.#send("graphWeapon",{link,entries,main:asset.main,resident:asset.resident??true,animation});
        } else {
          const animation=motion?.clip??asset.animation;
          const spec=asset.kind==="mesh"?{kind:"mesh",model:asset.model,materials:asset.materials,variant:asset.variant,sklb:animation?.sklb??asset.sklb??asset.animation?.sklb}:asset.spec;
          const clip=animation && {...animation,record:String(animation.record??0)};
          const entries=await collect(asset.model,"model-files",{kind:"object",spec,animation:clip});
          playback=await this.#send("graphObject",{link,spec,animation:clip,entries});
        }
        if(playback)this.#animations.set(n.id,playback);
      }
      this.#actorPlaying=instances.some(n=>(n.asset.pap||n.asset.animation||n.motion?.clip)&&!n.motion?.paused);
      // The transport defaults to the first animated ancestor. Each animated instance remains addressable.
      const first=this.#animations.entries().next().value;
      if(first){
        this.#playback=first[1];this.#duration=this.#playback.clips.find(c=>c.name===this.#playback.record).duration;
        await this.#send("graphTransport",{entity:first[0]});
        this.#transport=first[0];
      }
      await this.#send("graphEvaluate");
      active.throwIfAborted();
      if (action) {
        const warnings = await this.#playPreparedAction(action.program, action.preview, actionFiles, actionOnActor ? "actor" : "hand",target.id);
        this.#programs.set(target.id,{id:action.id,timeline:this.#timeline});this.#focus=target.id;
        if (warnings?.length) this.#emit("renderwarning", warnings);
        await this.#send("graphEvaluate");
      }
      this.#hasResidents = this.#worker ? await this.#send("hasResidents") : false;
      if (this.#hasResidents) await this.setEffectEnabled(true);
      if (!this.#hasResidents) this.#residentPlaying = false;
      active.throwIfAborted();
      this.#scene = scene;
      this.#graphParts = alternatives;
      this.#variantGroups=variants;
      this.#source = source;
      this.#selection = {variants:selection.variants,part:alternatives ? selection.variants?.[[...variants.keys()][0]]??selection.part ?? alternatives[0].id : undefined, action:action?.id ?? null};
      for(const [entity,id] of Object.entries(selection.entityActions??{})){
        if(this.#programs.get(entity)?.id!==id)await this.selectEntityAction(entity,id,{signal:active});
      }
      this.#paused = !(this.#actorPlaying || this.#residentPlaying || this.#actionActive);
      this.#assembling=false;
      this.#wake();
      this.#emit("scenechange", this.sceneControls);
      return this.sceneControls;
      } catch(e){this.#release();throw e;}
    };
    const pending = this.#loadTail.then(run);
    this.#loadTail = pending.catch(() => {});
    return pending;
  }

  async setEffectEnabled(enabled) {
    if (!this.sceneControls.resident) throw Error("No resident effect loaded");
    await this.#send("residents", { enabled, replay: false });
    this.#residentPlaying = Boolean(enabled);
    this.#wake();
  }

  async replayEffect() {
    if (!this.sceneControls.resident) throw Error("No resident effect loaded");
    await this.#send("residents", { enabled: true, replay: true });
    this.#residentPlaying = true;
    this.#wake();
  }

  async setActorBundle(manifest, read, overrides = {}) {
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

  /** Hot-swap actor equipment, 2-channel dyes, hair, face paint, or colors in place. */
  async updateActorBundle(manifest, read, overrides = {}) {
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

  /** Load a standalone model (equipment, weapon, mount, minion, furniture, or chocobo) in the unified scene. */
  async setStandalone(spec, files, read, animation) {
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
    if(entity===this.#transport && !this.#actionActive){this.#duration=clip.duration;this.#currentTime=0;}
    this.#emit("scenechange",this.sceneControls);this.frame();
  }
  async setTransportEntity(entity){
    const playback=this.#animations.get(entity);
    if(!playback)throw Error(`Entity has no motion: ${entity}`);
    await this.#send("graphTransport",{entity});
    this.#transport=entity;this.#playback=playback;
    if(!this.#actionActive)this.#duration=playback.clips.find(c=>c.name===playback.record).duration;
    this.#emit("scenechange",this.sceneControls);this.frame();
  }

  async seekStandaloneAnimation(seconds) {
    await this.#send("seekStandaloneAnimation", { seconds });
    this.frame();
  }

  async clearStandalone() {
    if (!this.#worker) return;
    this.#residentPlaying = false;
    this.#standaloneMotion = false;
    await this.#send("clearStandalone");
    this.frame();
  }

  /** Attach a 3D prop or weapon directly to an actor bone (e.g. "n_buki_r" for try-on). */
  async addProp(propId, modelMain, bone, files, read) {
    if (!this.#worker) throw Error("场景尚未打开");
    const entries = await this.#entries(Object.entries(files ?? {}), this.#epoch, "model-files", read);
    await this.#send("addProp", { propId, main: String(modelMain), bone: bone || "n_buki_r", grip: IDENTITY, entries });
    this.frame();
  }

  async playActionBundle(bundle, preview, read) {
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
            window:range};
          await this.#send("graphWeapon",{link,entries:entries.filter(([p])=>!isMotion(p)),main:prop.modelMain,resident:true});
        }else await this.#send("addProp", {
          propId: id, main: prop.modelMain, bone: anchor,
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
      motion,entity,loopRange:tl.loopRange,camera:[w,h,this.#yaw,this.#pitch,orbitDistance(this.#zoom,w,h)],
    });
    if (epoch !== this.#epoch) return warnings;

    this.#timeline = tl;
    this.#duration = tl.duration;
    this.#loopRange = tl.loopRange;
    this.#currentTime = 0;
    this.#actionActive = true;
    this.#paused = false;
    this.#reported = false;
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
        p.entry,[p.sklb,...Object.values(p.paps??{}),...Object.values(p.papSkeletons??{})],this.#source,active,()=>{});
      active.throwIfAborted();
    }
    if(this.#programs.has(entity)){
      await this.#send("stopEntityAction",{entity});this.#programs.delete(entity);
    }
    if(action){
      for(const {entity:from,...e} of actionEndpoints(action,inst))await this.#send("entityEndpoint",{entity:this.#aliases?.get(from)??from,endpoint:{...e,owner:entity}});
      await this.#playPreparedAction(action.program,action.preview,entries,inst.asset.kind==="actor"?"actor":"hand",entity);
      this.#programs.set(entity,{id,timeline:this.#timeline});this.#focus=entity;
    }else if(this.#focus===entity){
      this.#focus=this.#programs.keys().next().value;this.#timeline=this.#programs.get(this.#focus)?.timeline??null;
      this.#duration=this.#timeline?.duration??0;this.#loopRange=this.#timeline?.loopRange??null;
      await this.#send("actionFocus",{entity:this.#focus});
    }
    this.#actionActive=this.#programs.size>0;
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
    this.#focus=entity;this.#timeline=p.timeline;this.#duration=p.timeline.duration;this.#loopRange=p.timeline.loopRange;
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
    for (let i=0;i<ticks;i++) await this.#send("frame",{w,h,yaw:this.#yaw,pitch:this.#pitch,
      distance:orbitDistance(this.#zoom,w,h),dt:1/60,enabled:this.#residentPlaying});
  }

  async setTrackEnabled(node, enabled) {
    const meta = node?.meta;
    if (!meta || !this.#worker) return;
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
      const want = !this.#disabledProps.has(p.id) && t >= p.start && t <= p.end;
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
          w, h, yaw: this.#yaw, pitch: this.#pitch,
          distance: orbitDistance(this.#zoom, w, h),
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

  dispose() {
    this.#prepared=[];this.#preparedBytes=0;
    this.#loadAbort?.abort();
    this.#release();
  }

  #release() {
    this.#programs.clear();this.#focus=undefined;
    this.#assembling=false;this.#aliases=undefined;
    this.#instances=undefined;this.#animations.clear();
    this.#playback=this.#transport=this.#variantGroups=this.#graphParts=undefined;
    this.#warnings = [];
    this.#hasResidents = false;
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
