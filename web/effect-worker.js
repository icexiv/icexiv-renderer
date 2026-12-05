import init, {
  DressedActor, EffectFiles, SceneViewportEngine, SkeletonClip,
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
let logNextFrame = false;
function entriesMB(entries) {
  let b = 0;
  for (const [, buf] of entries || []) b += buf?.byteLength ?? 0;
  return (b / (1024 * 1024)).toFixed(2);
}

let canvas, viewer, ownerFiles, clip;
let deviceLoss;
let activeBackground = null;
function applyViewerBackground(bg) {
  if (!viewer) return;
  if (!bg) viewer.clear_background();
  else viewer.set_background(bg[0], bg[1], bg[2], bg[3]);
}
function useViewer(next) {
  viewer = next;
  deviceLoss = undefined;
  activeBackground = null;
  try {
    const gpuDiagnostics = JSON.parse(next.gpu_diagnostics());
    self.postMessage({ gpuDiagnostics });
  } catch (e) {
    recordWorkerLog("warn", `gpu_diagnostics snapshot failed: ${e?.message ?? e}`);
  }
  next.device_lost().then(message => {
    if (viewer === next) {
      deviceLoss = message;
      recordWorkerLog("error", message);
    }
  });
}
let actorClip;
let transport;
let actionWarningCount;
let sequence;
const entityRigs=new Map();
const entityActions=new Map();
let actionFocus;
function clearSequence() {
  if (!sequence) return;
  if(sequence.entity)viewer.entity_action_pose(sequence.entity,undefined);
  else viewer.clear_action_hand();
  sequence.free();
  sequence = undefined;
}
async function prepareSequence(clips, previewJson, options) {
  if (!Array.isArray(clips)) throw Error("Expected a C010 clip list");
  if (!clips.length) return {warnings:[]};
  const [windows, warnings] = JSON.parse(c010_windows(JSON.stringify(clips), previewJson));
  if (!windows.length) return {warnings};
  if (!options) throw Error("Active C010 requires a motion resource mapping");
  const {sklb, paps, bone, gapHand, grip, loopRange} = options;
  const actor = options.target==="actor";
  if(options.target!==undefined && !actor && options.target!=="hand")throw Error("Unknown C010 pose target");
  const names=actor?(options.entity?entityRigs.get(options.entity)?.names:viewer.actor_bone_names()):undefined;
  const restLocals=actor?(options.entity?entityRigs.get(options.entity)?.restLocals:viewer.actor_rest_locals()):undefined;
  const gapLocals=actor&&(options.gap==="rest"||options.gapLocals===undefined)?restLocals:options.gapLocals;
  const matrix = (m) => m?.length===16 && Array.from(m).every(Number.isFinite);
  if (actor && (!names.length || restLocals?.length!==names.length*10 || gapLocals?.length!==names.length*10)) throw Error("Actor C010 requires an attached actor and gapLocals or gap:'rest'");
  if (!actor && (!bone || (gapHand!==undefined&&!matrix(gapHand)) || !matrix(grip))) throw Error("Invalid C010 bone, gapHand or grip");
  await initWasm();
  const decoded = new Map();
  const free = () => {for (const c of decoded.values()) c.free(); decoded.clear();};
  let bytes=0;
  try {
    const load=(name,key)=>{
      if (decoded.has(key))return;
      if (!paps || !Object.hasOwn(paps,name)) throw Error(`Missing C010 PAP: ${name}`);
      bytes+=paps[name].byteLength;
      if (decoded.size>=64 || bytes>128*1024*1024) throw Error("C010 clip resource budget exceeded");
      const c = SkeletonClip.loadNamed(options.skeletons?.[name]??sklb, paps[name], name);
      decoded.set(key,c);
      if(actor)c.retargetedLocalPose(names,restLocals,0);else c.boneWorld(bone,0);
    };
    for (const [i,w] of windows.entries()) {
      load(w.name,w.name);
      // A self-transition has two distinct local clocks; sampling a single
      // WASM object for both sides would overwrite the outgoing pose.
      if(i && windows[i-1].end>w.start && windows[i-1].name===w.name)load(w.name,w.occurrence);
    }
    const gap = actor ? Float32Array.from(gapLocals) : gapHand===undefined
      ? decoded.values().next().value.restBoneWorld(bone) : Float32Array.from(gapHand);
    const indexAt=t=>windows.findIndex(w => w.start<=t && t<w.end);
    const windowAt=t=>windows[indexAt(t)];
    const loopsInPhase=w=>Boolean(loopRange && w.end>loopRange[0] && w.start<loopRange[1]);
    const clipTime=(clip,age,loop)=>{
      const duration=clip.durationSeconds();
      return loop && duration>0 ? age%duration : Math.min(age,duration);
    };
    const sample = t => {
      const i=indexAt(t),w=windows[i],next=windows[i+1];
      if (!w) return gap;
      const c = decoded.get(w.name);
      c.sample(clipTime(c,t-w.start,loopsInPhase(w)));
      if(next && t>=next.start){
        const incoming=decoded.get(w.name===next.name?next.occurrence:next.name);
        incoming.sample(clipTime(incoming,t-next.start,loopsInPhase(next)));
        c.blendCurrent(incoming,(t-next.start)/(w.end-next.start));
      }
      return actor?c.currentRetargetedLocalPose(names,restLocals):c.currentBoneWorld(bone);
    };
    return {warnings, free, sample, grip, actor, entity:options.entity, windowAt, end:windows.at(-1).end};
  } catch(e) {free();throw e;}
}
function bundle(entries) {
  const files = new EffectFiles();
  try {
    for (const [path, bytes] of entries) files.add(path, bytes);
    return files;
  } catch (error) { files.free(); throw error; }
}
let queue=Promise.resolve();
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
self.onmessage = ({data:m}) => {queue=queue.then(()=>dispatch(m));};
async function dispatch(m) {
  try {
    if (m.type === "collectDiagnostics") {
      let gpu = null;
      try { if (viewer) gpu = JSON.parse(viewer.gpu_diagnostics()); } catch {}
      let panics = [];
      try { if (wasmReady) panics = wasm_panics(); } catch {}
      self.postMessage({
        id: m.id,
        value: {
          deviceLoss: deviceLoss ?? null,
          gpu,
          panics,
          cachedDependencyFiles: dependencyBytes.size,
          absentProbeCount: absentDependencies.size,
          logs: [...workerLogs],
        },
      });
      return;
    }
    if (deviceLoss) throw Error(deviceLoss);
    let value;
    switch (m.type) {
      case "renderCapabilities":
        await initWasm();
        value=JSON.parse(render_capabilities());
        break;
      case "compileScene":
        await initWasm();
        value=JSON.parse(compile_scene_document(
          JSON.stringify(m.scene),
          m.selection ? JSON.stringify(m.selection) : undefined,
        ));
        break;
      case "propWindows":value=JSON.parse(c198_windows(JSON.stringify(m.chains),JSON.stringify(m.preview)));break;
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
        for (const [path,bytes] of m.added) dependencyBytes.set(path,bytes);
        for (const path of m.absent) absentDependencies.add(path);
        const missing = new Set();
        const read = (name, exists) => {
          const path = name.toLowerCase().replaceAll("\\","/");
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
      case "open":
        await initWasm();
        canvas = m.canvas;
        ownerFiles = m.entries;
        self.postMessage({id:m.id,phase:"unpack-model"});
        useViewer(await SceneViewportEngine.create_with_msaa(canvas, BigInt(m.main), bundle(ownerFiles), m.msaaSamples ?? 4));
        self.postMessage({id:m.id,phase:"first-frame"});
        viewer.frame(m.yaw,m.pitch,m.distance,0,false);
        await viewer.submitted();
        break;
      case "openScene": {
        await initWasm();
        const t0 = performance.now();
        canvas = m.canvas;
        ownerFiles = null;
        useViewer(await SceneViewportEngine.create_with_options(
          canvas,
          JSON.stringify({ msaaSamples: m.msaaSamples ?? 4 }),
        ));
        console.log(`[icexiv-worker] openScene (WebGPU adapter+device+pipelines, bc=${viewer.has_bc_compression()}): ${(performance.now() - t0).toFixed(1)}ms`);
        break;
      }
      case "setPan":
        viewer.set_pan(m.x, m.y);
        break;
      case "sceneEnvironment":
        if (m.background !== undefined) {
          activeBackground = m.background;
          applyViewerBackground(activeBackground);
        }
        if (m.lighting) {
          viewer.set_lighting(m.lighting.yaw, m.lighting.key, m.lighting.ambient);
        }
        break;
      case "bindActorToObject":
        viewer.bind_actor_to_object(m.anchor, m.offset);
        break;
      case "attachmentFrames":
        value = viewer.attachment_frames(); break;
      case "graphTransport": transport=m.entity;break;
      case "graphEvaluate": {
        const t0 = performance.now();
        viewer.graph_evaluate();
        logNextFrame = true;
        console.log(`[icexiv-worker] graphEvaluate: ${(performance.now() - t0).toFixed(1)}ms`);
        break;
      }
      case "graphClear":
        for (const rig of entityRigs.values()) rig.free?.();
        entityRigs.clear();
        for (const seq of entityActions.values()) seq.free?.();
        entityActions.clear();
        transport = undefined;
        actionFocus = undefined;
        viewer.graph_clear();
        break;
      case "graphRemove":
        entityRigs.get(m.entity)?.free?.();
        entityRigs.delete(m.entity);
        entityActions.get(m.entity)?.free?.();
        entityActions.delete(m.entity);
        if (transport === m.entity) transport = undefined;
        if (actionFocus === m.entity) actionFocus = undefined;
        viewer.graph_remove(m.entity);
        break;
      case "graphResidents":
        value = JSON.parse(viewer.graph_residents());
        break;
      case "graphResidentEnabled":
        viewer.graph_resident_enabled(m.entity, !!m.enabled);
        break;
      case "graphResidentReplay":
        viewer.graph_resident_replay(m.entity ?? undefined);
        break;
      case "graphReparent":viewer.graph_reparent(m.entity,m.parent,m.anchor,m.offset,!!m.rigid);if(entityRigs.has(m.entity))entityRigs.get(m.entity).parent=m.parent;break;
      case "graphEnabled": viewer.graph_enabled(m.entity,m.enabled);break;
      case "entityWorld": value=viewer.entity_world(m.entity,m.bone);break;
      case "entityState": value={world:viewer.entity_world(m.entity,undefined),visible:viewer.graph_visible(m.entity),time:viewer.graph_clock(m.entity),actionTime:viewer.entity_action_time(m.entity)};break;
      case "entityEndpoint":viewer.entity_endpoint(m.entity,JSON.stringify(m.endpoint));break;
      case "stopEntityAction":
        viewer.stop_entity_action(m.entity);entityActions.get(m.entity)?.free?.();entityActions.delete(m.entity);
        if(actionFocus===m.entity)actionFocus=undefined;break;
      case "actionFocus":actionFocus=m.entity;break;
      case "territory": {
        if (m.entries) {
          const files = new Map(m.entries);
          viewer.set_territory(m.territory, (path, exists) => exists ? files.has(path) : files.get(path));
        } else viewer.clear_territory();
        break;
      }
      case "graphObject": {
        const t0 = performance.now();
        const b = bundle(m.entries);
        const t1 = performance.now();
        value=JSON.parse(viewer.graph_object(JSON.stringify(m.link),JSON.stringify(m.spec),
          m.animation?JSON.stringify(m.animation):undefined,b));
        const t2 = performance.now();
        console.log(`[icexiv-worker] graphObject(${m.link.id}): files=${m.entries.length} (${entriesMB(m.entries)}MB) bundle=${(t1-t0).toFixed(1)}ms build=${(t2-t1).toFixed(1)}ms`);
        break;
      }
      case "graphWeapon": {
        const t0 = performance.now();
        const b = bundle(m.entries);
        const t1 = performance.now();
        value=JSON.parse(viewer.graph_weapon(JSON.stringify(m.link),BigInt(m.main),m.resident,m.animation?JSON.stringify(m.animation):undefined,b));
        const t2 = performance.now();
        console.log(`[icexiv-worker] graphWeapon(${m.link.id}): files=${m.entries.length} (${entriesMB(m.entries)}MB) bundle=${(t1-t0).toFixed(1)}ms build=${(t2-t1).toFixed(1)}ms`);
        break;
      }
      case "setStandalone":
        value = JSON.parse(viewer.set_standalone(JSON.stringify(m.spec), bundle(m.entries),
          m.animation ? JSON.stringify(m.animation) : undefined));
        if (m.motion) viewer.set_object_motion(m.motion.time ?? 0, Boolean(m.motion.paused));
        break;
      case "selectStandaloneAnimation":
        if(transport){
          value=[];
          const select=(id,name,synced)=>{
            const rig=entityRigs.get(id);
            const duration=rig?.select(name);
            viewer.graph_select(id,name,duration,synced);value.push([id,name]);
            for(const [child,r] of entityRigs)if(r.parent===id && r.follow){
              select(child,r.follow[name]??r.fallback,true);
            }
          };
          select(m.entity??transport,m.record,false);
        }else viewer.select_standalone_animation(m.record);
        break;
      case "seekStandaloneAnimation":
        if(transport)viewer.graph_seek(m.seconds);else viewer.seek_standalone_animation(m.seconds);
        break;
      case "clearStandalone":
        viewer.clear_standalone();
        break;
      case "addProp":
        viewer.add_prop(m.propId, BigInt(m.main), m.bone, m.grip, bundle(m.entries), m.timeline && JSON.stringify(m.timeline));
        break;
      case "setPropVisible":
        viewer.set_prop_visible(m.propId, !!m.visible);
        break;
      case "clearProps":
        viewer.clear_props();
        break;
      case "setActionOccurrenceEnabled":
        if(actionFocus)viewer.entity_occurrence_enabled(actionFocus,m.occurrence,!!m.enabled);
        else viewer.set_action_occurrence_enabled(m.occurrence, !!m.enabled);
        break;
      case "seekAction":
        if(m.entity??actionFocus)viewer.seek_entity_action(m.entity??actionFocus,m.seconds);else viewer.seek_action(m.seconds);
        break;
      case "attach":
        viewer.attach(bundle([...ownerFiles, ...m.entries]));
        ownerFiles = null;
        break;
      case "residents":
        viewer.show_residents(m.enabled,m.replay);break;
      case "hasResidents":
        value = viewer.has_residents();break;
      case "reset":
        if(m.seed === undefined) viewer.reset();
        else viewer.replay_with_random_seed(m.seed);
        if (actionWarningCount !== undefined) actionWarningCount = 0;
        break;
      case "random-state": value=Array.from(viewer.random_state());break;
      case "actor-placement": viewer.set_actor_placement(m.position,m.rotation);break;
      case "action-trigger": value=viewer.trigger_action(m.occurrence,m.scheduler,m.trigger);break;
      case "action-controller": viewer.set_controller_input(JSON.stringify(m.input));break;
      case "controller-status": value=JSON.parse(viewer.controller_status(m.occurrence));break;
      case "end-action-commands": clearSequence();viewer.end_action_commands();break;
      case "action-fade": value=viewer.fade_action(m.occurrence,m.scheduler,m.frames,m.mode,m.keep);break;
      case "resident-trigger": value=viewer.trigger_resident(m.owner,m.scheduler,m.trigger);break;
      case "particle-tone":
        viewer.set_particle_tone(m.tX, m.tW, m.centerRed);
        break;
      case "set-offhand":
        viewer.set_offhand(BigInt(m.main),m.owner,JSON.stringify(m.mounts),bundle(m.entries),m.grip);
        break;
      case "clear-offhand":
        viewer.clear_offhand();
        break;
      case "owner-visible":
        viewer.set_owner_visible(m.visible);break;
      case "offhand-visible":
        viewer.set_offhand_visible(m.visible);
        break;
      case "offhand-trigger":
        value=viewer.trigger_offhand(m.scheduler,m.trigger);
        break;
      case "offhand-diagnostics":
        value=viewer.offhand_diagnostics();
        break;
      case "play-action": {
        const manifest = Array.isArray(m.events)?{effects:m.events,clips:[]}:m.events;
        // Both admissions use the same host variable/override snapshot.
        const preview = Number.isFinite(m.actionEnd)
          ? {...m.preview, actionEnd:m.actionEnd, loopRange:m.loopRange}
          : m.preview;
        const previewJson = JSON.stringify(preview);
        const next = await prepareSequence(manifest.clips,previewJson,{...m.motion,loopRange:m.loopRange});
        viewer.set_pan(m.pan[0],m.pan[1]);
        if (Number.isFinite(m.roll)) viewer.set_camera_roll(m.roll);
        if(m.entity){
          try{
            viewer.install_action(m.entity,JSON.stringify(manifest.effects),previewJson,bundle(m.entries));
            viewer.entity_action_pose(m.entity,next.sample);
            viewer.prime_action_camera(m.entity,...m.camera);
            entityActions.get(m.entity)?.free?.();entityActions.set(m.entity,next);
            actionFocus=m.entity;next.warned=0;next.loopRange=m.loopRange;
            value=next.warnings;
          }catch(e){next.free?.();throw e;}
          break;
        }
        try {
          viewer.play_action(JSON.stringify(manifest.effects), previewJson, bundle(m.entries));
          clearSequence();
          if(next.sample) {
            const selector=JSON.stringify(m.motion.weaponBinding??null);
            try {if(next.entity)viewer.entity_action_pose(next.entity,next.sample);
              else if(next.actor)viewer.follow_action_actor(next.sample,selector);
              else viewer.follow_action_hand(next.sample,next.grip,selector);}
            catch(e) {viewer.stop_action();actionWarningCount=undefined;throw e;}
            sequence=next;
          }
          viewer.prime_action_camera(undefined,...m.camera);
          value = viewer.diagnostics();
          actionWarningCount = viewer.action_warning_count();
          value.push(...next.warnings);
        } catch(e) {if(sequence!==next)next.free?.();throw e;}
        break;
      }
      case "stop-action": clearSequence();viewer.stop_action(); actionWarningCount = undefined; break;
      case "action-elements": viewer.set_action_elements(JSON.stringify(m.selector),JSON.stringify(m.elements),m.entity);break;
      case "directional-goal": viewer.set_directional_goal(JSON.stringify(m.frame),m.entity);break;
      case "action-target": viewer.set_action_target(JSON.stringify(m.binding),m.entity);break;
      case "weaponSkeleton":
        if(m.entries)viewer.prepare_skeleton(bundle(m.entries));
        value = { names: viewer.bone_names(), rest: viewer.rest_local_pose() };
        break;
      case "graphActor":
      case "setActor": {
        const t0 = performance.now();
        if(m.type==="setActor")clearSequence();
        let actor,c;
        try {
          if (m.pap) {
            await initWasm();
            c=m.overlay ? SkeletonClip.loadLayered(m.sklb,m.pap,m.record,
              m.overlay.pap,m.overlay.record??0,m.overlay.weight??1) : typeof m.record==="string"
              ? SkeletonClip.loadNamed(m.sklb,m.pap,m.record) : SkeletonClip.load(m.sklb,m.pap,m.record);
          }
          const t1 = performance.now();
          const b = bundle(m.entries);
          const t2 = performance.now();
          actor=DressedActor.load(b,m.customize,JSON.stringify(m.equipment));
          const t3 = performance.now();
          const names=actor.bone_names(), restLocals=actor.rest_locals();
          let duration=c?.durationSeconds();
          const sample=t=>{
            if (!c) return restLocals;
            const local=(m.motion?.time ?? 0)+(m.motion?.paused ? 0 : t);
            return c.retargetedLocalPose(names,restLocals,m.loop&&duration>0?local%duration:Math.min(local,duration));
          };
          const owned=actor;
          actor=undefined;
          if(m.type==="graphActor"){
            const records=new Map([[String(m.record),c]]);
            for(const name of new Set(m.follow?[...Object.values(m.follow),m.fallback].filter(Boolean):[]))if(!records.has(name)){
              records.set(name,SkeletonClip.loadNamed(m.sklb,m.pap,name));
            }
            entityRigs.set(m.link.id,{names,restLocals,parent:m.link.parent,follow:m.follow,fallback:m.fallback,
              free(){for(const clip of records.values())clip?.free();records.clear();},
              select(name){const next=records.get(name);if(!next)throw Error(`No actor record ${name}`);c=next;return duration=c.durationSeconds();}});
            viewer.graph_actor(JSON.stringify({...m.link,duration}),owned,sample);
            const t4 = performance.now();
            console.log(`[icexiv-worker] graphActor(${m.link.id}): files=${m.entries.length} (${entriesMB(m.entries)}MB) pap=${(t1-t0).toFixed(1)}ms bundle=${(t2-t1).toFixed(1)}ms dress=${(t3-t2).toFixed(1)}ms gpu=${(t4-t3).toFixed(1)}ms`);
            if(duration>0)value={record:String(m.record),clips:[...records].map(([name,clip])=>({name,duration:clip.durationSeconds()}))};
          }else viewer.set_actor(owned,m.bone,m.grip,sample);
        } catch(e) {c?.free();throw e;}
        finally {actor?.free();}
        if(m.type==="setActor"){actorClip?.free();actorClip=c;clip?.free();clip=undefined;}
        break;
      }
      case "clearActor":
        clearSequence();viewer.clear_actor();actorClip?.free();actorClip=undefined;break;
      case "updateActor": {
        let actor;
        try {
          actor = DressedActor.load(bundle(m.entries), m.customize, JSON.stringify(m.equipment));
          const owned = actor;
          actor = undefined;
          viewer.update_actor(owned);
        } finally { actor?.free(); }
        break;
      }
      case "actorPartialRigs": value=viewer.actor_partial_rigs();break;
      case "actorPartialSkeleton": value={names:viewer.actor_partial_names(m.path),rest:viewer.actor_partial_rest(m.path)};break;
      case "setActorPartialPose": viewer.set_actor_partial_pose(m.path,m.locals);break;
      case "setActorPartialClip": value=viewer.set_actor_partial_clip(m.path,m.pap,m.name,m.looping);break;
      case "clearActorPartial": viewer.clear_actor_partial(m.path);break;
      case "weaponPose":
        viewer.set_local_pose(m.trs);sequence?.free();sequence=undefined;clip?.free();clip=undefined;break;
      case "followHand": {
        await initWasm();
        const next = m.overlay ? SkeletonClip.loadLayered(m.sklb,m.pap,m.record,
          m.overlay.pap,m.overlay.record??0,m.overlay.weight??1) : SkeletonClip.load(m.sklb, m.pap, m.record);
        let weapon;
        const free=()=>{weapon?.free();next.free();};
        try {
          const duration = next.durationSeconds();
          const time=(t,d)=>m.loop&&d>0 ? t%d : Math.min(t,d);
          if(m.weaponClip)weapon=SkeletonClip.load(m.weaponClip.sklb,m.weaponClip.pap,m.weaponClip.record??0);
          const names=viewer.bone_names(), weaponDuration=weapon?.durationSeconds();
          viewer.follow_hand(t => {
            const hand=next.boneWorld(m.bone,time(t,duration));
            if(!weapon)return hand;
            const locals=weapon.localPose(names,time(t,weaponDuration));
            const packet=new Float32Array(16+locals.length);
            packet.set(hand);packet.set(locals,16);return packet;
          }, m.grip);
        } catch(e) {free();throw e;}
        sequence?.free();sequence=undefined;clip?.free();clip={free};break;
      }
      case "frame": {
        const logFrame = logNextFrame;
        const tf0 = logFrame ? performance.now() : 0;
        if (canvas.width !== m.w) canvas.width = m.w;
        if (canvas.height !== m.h) canvas.height = m.h;
        if (m.pan) viewer.set_pan(m.pan[0], m.pan[1]);
        if (Number.isFinite(m.roll)) viewer.set_camera_roll(m.roll);
        viewer.frame(m.yaw, m.pitch, m.distance, m.dt, m.enabled);
        const tf1 = logFrame ? performance.now() : 0;
        if(m.dt>0)for(const [id,seq] of entityActions)if(seq.loopRange && viewer.entity_action_time(id)>=seq.loopRange[1]){
          viewer.seek_entity_action(id,seq.loopRange[0]);
        }
        if(actionFocus){
          const seq=entityActions.get(actionFocus);
          const [finished,count,warnings]=JSON.parse(viewer.entity_action_status(actionFocus,seq.warned));
          const age=viewer.entity_action_time(actionFocus);seq.warned=count;
          value={age,finished:finished && (!seq.end||age>=seq.end),warnings:warnings.length?warnings:undefined};
        } else if (actionWarningCount !== undefined) {
          const count = viewer.action_warning_count();
          const age=viewer.preview_seconds();
          value = {age, finished: viewer.action_finished() && (!sequence || age>=sequence.end), warnings: count > actionWarningCount
            ? viewer.action_warnings_since(actionWarningCount) : undefined};
          if(m.report && sequence)value.clip=sequence.windowAt(age)??null;
          actionWarningCount = count;
        } else {
          const standaloneTime = transport?viewer.graph_clock(transport):viewer.standalone_seconds();
          if (standaloneTime !== undefined) {
            value = {standaloneTime, warnings: m.report ? viewer.diagnostics() : undefined};
          } else if (m.report) value = viewer.diagnostics();
        }
        await viewer.submitted();
        if (logFrame) {
          logNextFrame = false;
          const tf2 = performance.now();
          console.log(`[icexiv-worker] firstFrame: encode=${(tf1-tf0).toFixed(1)}ms gpuSubmitted=${(tf2-tf1).toFixed(1)}ms total=${(tf2-tf0).toFixed(1)}ms`);
        }
        break;
      }
      case "captureScreenshot": {
        if (!viewer || !canvas?.convertToBlob) throw Error("当前没有可截图的渲染画面");
        const overrideBg = m.overrideBackground !== undefined;
        if (overrideBg) applyViewerBackground(m.overrideBackground);
        try {
          if (m.pan) viewer.set_pan(m.pan[0], m.pan[1]);
          if (Number.isFinite(m.roll)) viewer.set_camera_roll(m.roll);
          viewer.frame(m.yaw, m.pitch, m.distance, 0, m.enabled);
          const blobPromise = canvas.convertToBlob({ type: m.mime || "image/webp", quality: m.quality ?? 0.86 });
          await viewer.submitted();
          value = await blobPromise;
        } finally {
          if (overrideBg) {
            applyViewerBackground(activeBackground);
            viewer.frame(m.yaw, m.pitch, m.distance, 0, m.enabled);
            await viewer.submitted();
          }
        }
        break;
      }
    }
    if (deviceLoss) throw Error(deviceLoss);
    self.postMessage({id:m.id, value});
  } catch (error) {
    const errText = `${m.type}: ${deviceLoss ?? error.message ?? error}`;
    recordWorkerLog("error", errText);
    self.postMessage({id:m.id, deviceLost:Boolean(deviceLoss), error:errText});
  }
}
