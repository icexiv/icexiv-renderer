/** Canonical numeric `equipSlotCategory` values, including independent left ring (`ril`) and 7.0 `facewear`. */
export const EQUIP_SLOT_CATEGORY = Object.freeze({
  met: 3,
  top: 4,
  glv: 5,
  dwn: 7,
  sho: 8,
  ear: 9,
  nek: 10,
  wrs: 11,
  rir: 12,
  ril: 24,
  facewear: 100,
});

const SLOT_ALIAS_TO_CATEGORY = Object.freeze({
  ...EQUIP_SLOT_CATEGORY,
  head: 3,
  body: 4,
  hands: 5,
  hand: 5,
  legs: 7,
  leg: 7,
  feet: 8,
  foot: 8,
  ears: 9,
  earring: 9,
  neck: 10,
  necklace: 10,
  wrist: 11,
  wrists: 11,
  bracelet: 11,
  ring: 12,
  rightring: 12,
  right_ring: 12,
  ringr: 12,
  ring_r: 12,
  leftring: 24,
  left_ring: 24,
  ringl: 24,
  ring_l: 24,
  glasses: 100,
});

const VALID_EQUIP_SLOT_CATEGORIES = new Set(Object.values(EQUIP_SLOT_CATEGORY));

/** Normalize a numeric `equipSlotCategory` or canonical slot name/alias into its canonical numeric slot ID. */
export function resolveEquipmentSlot(slot) {
  if (typeof slot === "number" && Number.isInteger(slot) && VALID_EQUIP_SLOT_CATEGORIES.has(slot)) {
    return slot;
  }
  if (typeof slot === "string") {
    const key = slot.trim().toLowerCase();
    if (Object.hasOwn(SLOT_ALIAS_TO_CATEGORY, key)) {
      return SLOT_ALIAS_TO_CATEGORY[key];
    }
  }
  throw Error(`Unsupported equipment slot: ${slot}`);
}

/** Resolve an exported drawn-state table for this actor, without a hand convention. */
export function heldAttachment(actor,main){
  const table=actor.weaponBindings;
  if(!table)throw Error("Actor has no exported attachment table");
  const model=Number(BigInt(main)&65535n);
  const row=table.ranges.findLast(([start])=>start<=model);
  const result=table.drawn[row?.[1]];
  if(!result)throw Error(`No drawn-state ATCH row for model ${model}`);
  return {anchor:result.anchor,offset:result.offset};
}

/** Scale the mount to its driver; a passenger retains their own body scale. */
export function mountedScene(scene,recipe,occupants){
  const mount=recipe.entity??"item", driver=occupants.find(o=>o.seat===0);
  if(!driver)throw Error("A mounted preview needs a driver");
  const seatFor=o=>recipe.seats?.find(s=>s.index===o.seat);
  const scale=seatFor(driver)?.riders[driver.key]?.scale??1;
  if(!(scale>0))throw Error("Invalid mount scale");
  const used=new Set(), entities=scene.entities.map(n=>n.id===mount?{...n,transform:Array.from(new DOMMatrix(n.transform).scale(scale,scale,scale).toFloat32Array())}:n);
  const attachments=[...(scene.attachments??[])];
  for(const o of occupants){
    if(used.has(o.seat))throw Error(`Duplicate mount seat ${o.seat}`);
    used.add(o.seat);
    const seat=seatFor(o)??(!recipe.seats && o.seat===0?recipe:undefined);
    const motion=seat?.riders?.[o.key]?.motion??(!recipe.seats?recipe.motion:undefined);
    if(!seat||!motion)throw Error(`No seat ${o.seat} for actor ${o.key}`);
    entities.push({id:o.id,asset:{...o.actor,kind:"actor"},motion});
    attachments.push({parent:mount,child:o.id,anchor:seat.anchor,inheritBoneScale:false,offset:Array.from(new DOMMatrix(seat.offset).scale(1/scale,1/scale,1/scale).toFloat32Array())});
  }
  return {...scene,entities,attachments};
}

export function sceneCustomize(actor) {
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

/** C010 body and face clips have independent schedules and skeletons. */
export function actionClipLayers(program) {
  const bodyClips = [], faceClips = [];
  for (const clip of program.clips ?? []) {
    const layer = program.papLayers?.[clip.name];
    if (!layer) bodyClips.push(clip);
    else if (layer === "face") {
      faceClips.push({...clip, sklb: program.papSkeletons?.[clip.name], pap: program.paps?.[clip.name]});
    } else throw Error(`Unknown PAP layer: ${layer}`);
  }
  return {bodyClips, faceClips};
}

const POSE_LOOP_SNAP_EPS = 1e-4;

/** Align C010 pose windows with PAP loop durations and guard actor boundary gaps. */
export function createActionPoseSampler({
  windows,
  decoded,
  loopRange = null,
  authoredWindows = false,
  actor = true,
  gap,
  readPose,
}) {
  const resolvedWindows = windows.map(w => ({...w}));
  const loopIndex = loopRange
    ? resolvedWindows.findIndex(w => w.end > loopRange[0] && w.start < loopRange[1])
    : -1;
  const loopWindow = loopIndex >= 0 ? resolvedWindows[loopIndex] : null;
  const loopDuration = loopWindow ? decoded.get(loopWindow.name).durationSeconds() : 0;
  let poseLoopRange = loopRange ?? null;
  if (!authoredWindows && loopRange && loopWindow && loopDuration > 0) {
    const rawEnd = loopRange[0] + loopDuration;
    if (Math.abs(rawEnd - loopWindow.end) <= POSE_LOOP_SNAP_EPS) {
      poseLoopRange = [loopRange[0], loopWindow.end];
    } else if (rawEnd > loopWindow.end) {
      const nextWindow = resolvedWindows[loopIndex + 1];
      if (!nextWindow || rawEnd <= nextWindow.start) {
        loopWindow.end = rawEnd;
        poseLoopRange = [loopRange[0], rawEnd];
      } else {
        poseLoopRange = [loopRange[0], Math.min(rawEnd, loopWindow.end)];
      }
    } else {
      poseLoopRange = [loopRange[0], rawEnd];
    }
  }

  const wrapTime = time => {
    if (poseLoopRange && poseLoopRange[1] > poseLoopRange[0] && time >= poseLoopRange[1]) {
      const [start, end] = poseLoopRange;
      time = start + (time - start) % (end - start);
      if (time >= end) time = start;
    }
    return time;
  };
  const clipTime = (clip, window, time) => {
    const duration = clip.durationSeconds();
    const age = Math.max(0, time - window.start);
    const looping = Boolean(poseLoopRange && window.end > poseLoopRange[0] && window.start < poseLoopRange[1]);
    return looping && duration > 0 ? age % duration : Math.min(age, duration);
  };
  const firstWindow = resolvedWindows[0];
  const lastWindow = resolvedWindows.at(-1);

  function sample(time) {
    time = wrapTime(time);
    const i = resolvedWindows.findIndex(w => w.start <= time && time < w.end);
    if (i < 0) {
      if (!actor) return gap;
      if (time < firstWindow.start) {
        const clip = decoded.get(firstWindow.name);
        clip.sample(0);
        return readPose(clip);
      }
      if (time >= lastWindow.end) {
        const clip = decoded.get(lastWindow.name);
        clip.sample(Math.min(Math.max(0, lastWindow.end - lastWindow.start), clip.durationSeconds()));
        return readPose(clip);
      }
      return gap;
    }
    const window = resolvedWindows[i], next = resolvedWindows[i + 1];
    const clip = decoded.get(window.name);
    clip.sample(clipTime(clip, window, time));
    if (next && time >= next.start) {
      const incoming = decoded.get(next.name === window.name ? next.occurrence : next.name);
      incoming.sample(clipTime(incoming, next, time));
      clip.blendCurrent(incoming, (time - next.start) / (window.end - next.start));
    }
    return readPose(clip);
  }

  const end = lastWindow.end;
  return {
    sample,
    end,
    windows: resolvedWindows,
    windowAt: time => {
      const wrapped = wrapTime(time);
      return resolvedWindows.find(w => w.start <= wrapped && wrapped < w.end) ?? null;
    },
    timing: {loopRange: poseLoopRange, actionEnd: end, authoredWindows},
  };
}

/** Sync resolved C010 pose loop timing onto the Rust playAction payload. */
export function applyActionSequenceTiming(payload, timing) {
  if (!timing || timing.authoredWindows || !timing.loopRange) return payload;
  const [start, end] = timing.loopRange;
  if (!Number.isFinite(start) || !Number.isFinite(end) || start < 0 || end <= start) return payload;
  payload.loopRange = timing.loopRange;
  payload.preview = {...payload.preview, loopRange: timing.loopRange};
  const resolvedEnd = start === 0 ? end : timing.actionEnd;
  if (Number.isFinite(resolvedEnd) && resolvedEnd > 0) {
    payload.preview.actionEnd = Number.isFinite(payload.preview.actionEnd)
      ? Math.max(payload.preview.actionEnd, resolvedEnd)
      : resolvedEnd;
  }
  return payload;
}

const SOFTWARE_RENDERER_PATTERNS = [
  "swiftshader",
  "llvmpipe",
  "lavapipe",
  "software",
  "microsoft basic render",
];
const WARP_TOKEN_PATTERN = /(?:^|[^a-z0-9])warp(?:[^a-z0-9]|$)/i;

/** Return true when a GPU adapter metadata string names a known CPU/software renderer. */
export function isSoftwareRendererText(text) {
  if (typeof text !== "string" || !text) return false;
  const lower = text.toLowerCase();
  if (SOFTWARE_RENDERER_PATTERNS.some(pattern => lower.includes(pattern))) return true;
  return WARP_TOKEN_PATTERN.test(lower);
}

/** Normalize browser WebGPU adapter metadata and classify software fallback renderers. */
export function classifyWebGpuAdapter(adapter, info = adapter?.info) {
  const rawInfo = info && typeof info === "object" ? info : null;
  const normalizedInfo = rawInfo ? {
    vendor: typeof rawInfo.vendor === "string" ? rawInfo.vendor : "",
    architecture: typeof rawInfo.architecture === "string" ? rawInfo.architecture : "",
    device: typeof rawInfo.device === "string" ? rawInfo.device : "",
    description: typeof rawInfo.description === "string" ? rawInfo.description : "",
  } : null;
  const isFallbackAdapter = Boolean(
    adapter?.isFallbackAdapter === true || rawInfo?.isFallbackAdapter === true,
  );
  const softwareByInfo = normalizedInfo
    ? [
        normalizedInfo.vendor,
        normalizedInfo.architecture,
        normalizedInfo.device,
        normalizedInfo.description,
      ].some(isSoftwareRendererText)
    : false;
  return {
    isFallbackAdapter,
    softwareFallback: isFallbackAdapter || softwareByInfo,
    info: normalizedInfo,
  };
}

/** Probe navigator.gpu once for fallback-adapter and adapter info metadata. */
export async function probeWebGpuAdapter(gpu = globalThis.navigator?.gpu) {
  if (!gpu || typeof gpu.requestAdapter !== "function") return null;
  try {
    const adapter = await gpu.requestAdapter();
    if (!adapter) return null;
    let info = adapter.info ?? null;
    if (!info && typeof adapter.requestAdapterInfo === "function") {
      try { info = await adapter.requestAdapterInfo(); } catch {}
    }
    return classifyWebGpuAdapter(adapter, info);
  } catch {
    return null;
  }
}

/** Compute canvas backing pixel dimensions; clamp auto-tier DPR to <= 1.0 on software fallback adapters. */
export function computeCanvasPixelSize(
  cssWidth,
  cssHeight,
  dpr = 1,
  { softwareFallback = false, qualityTier = "auto" } = {},
) {
  const width = Number.isFinite(cssWidth) && cssWidth > 0 ? cssWidth : 0;
  const height = Number.isFinite(cssHeight) && cssHeight > 0 ? cssHeight : 0;
  const rawDpr = Number.isFinite(dpr) && dpr > 0 ? dpr : 1;
  const autoTier = !qualityTier || qualityTier === "auto";
  const maxDpr = softwareFallback && autoTier ? 1 : 2.5;
  const ratio = Math.min(rawDpr, maxDpr, 2560 / Math.max(1, width, height));
  return [Math.max(1, Math.round(width * ratio)), Math.max(1, Math.round(height * ratio))];
}
