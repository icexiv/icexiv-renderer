import { heldAttachment, mountedScene } from "../../pkg/icexiv-viewport.js";

const SLOT_CATEGORY = { met: 3, top: 4, glv: 5, dwn: 7, sho: 8, ear: 9, nek: 10, wrs: 11, rir: 12, ril: 12 };
const KIND_LABEL = {
  weapon: "武器", armor: "防具", accessory: "饰品", facewear: "面部配饰",
  barding: "陆行鸟装甲", mount: "坐骑", companion: "宠物", ornament: "时尚配饰",
  heldProp: "手持", indoor: "室内家具", outdoor: "室外家具", other: "其他",
};
const PAGE = 240;
const PHASE = {
  engine: "加载渲染器", "model-files": "加载模型文件", "effect-files": "加载特效文件",
  "actor-files": "加载角色文件", "unpack-model": "解包模型", "unpack-effect": "解包特效",
  "first-frame": "绘制首帧", "skeleton-files": "加载骨架",
};

const $ = selector => document.querySelector(selector);
const list = $("#list");
const stageHost = $("#stage-host");
const statusBox = $("#status");
const details = $("#diagnostics");
const search = $("#search");
const kindSelect = $("#kind");
const sortSelect = $("#sort");
const tabs = [...document.querySelectorAll(".tabs button")];
const count = $("#count");
const more = $("#more");
const title = $("#item-title");
const sub = $("#item-sub");
const partWrap = $("#part-wrap");
const partSelect = $("#part");
const effectToggle = $("#effect-enabled");
const replay = $("#replay");
const pause = $("#pause");
const step1 = $("#step1");
const step6 = $("#step6");
const nextButton = $("#next");
const autoNext = $("#auto-next");
const actorWrap = $("#actor-wrap");
const actorRace = $("#actor-race");
const actorGender = $("#actor-gender");
const animWrap = $("#anim-wrap");
const animPlay = $("#anim-play");
const animSeek = $("#anim-seek");
const animRecord = $("#anim-record");
const modeButtons = [...document.querySelectorAll(".mode-switch button")];

let index;
let dataRoot;
let items = [];
let aliasToPrimary = new Map();
let filtered = [];
let shown = PAGE;
let selectedId = null;
let manifest = null;
let partIndex = 0;
let mode = "single";
let tab = "all";
let effectEnabled = true;
let stage = null;
let abort = null;
let renderAbort = null;
let loadSeq = 0;
let notes = [];
let paused = false;
let animPlaying = false;
let standalonePlayback = null;
let autoTimer = null;
let actorKey = "6-1";
let duration = 0;

const setStatus = (text, error = false) => {
  statusBox.textContent = text || "";
  statusBox.classList.toggle("error", error);
};

const setDetails = lines => {
  details.textContent = lines.length ? lines.join("\n") : "—";
};

const kindLabel = kind => KIND_LABEL[kind] || kind;

const nextFrame = () => new Promise(resolve => requestAnimationFrame(() => resolve()));

async function fetchJson(url, signal) {
  const response = await fetch(url, { signal, cache: "no-store" });
  if (!response.ok) throw Error(`${url.pathname ?? url}: HTTP ${response.status}`);
  return response.json();
}

function makeReader(manifest, effectFiles = {}, signal) {
  const files = { ...(manifest.files ?? {}), ...effectFiles };
  const cache = new Map();
  return async (path, sha) => {
    const digest = sha || files[path];
    if (!digest) throw new DOMException(`清单缺少 ${path}`, "NotFoundError");
    if (!cache.has(digest)) {
      cache.set(digest, (async () => {
        const url = new URL(`objects/sha256/${digest.slice(0, 2)}/${digest.slice(2)}`, dataRoot);
        const response = await fetch(url, { signal });
        if (!response.ok) throw Error(`${path}: HTTP ${response.status}`);
        return new Uint8Array(await response.arrayBuffer());
      })());
    }
    return cache.get(digest);
  };
}

function mergeEffectFiles(manifest) {
  return Object.assign({}, ...(manifest.parts ?? []).map(part => part.effect?.files ?? {}));
}

function materialVariant(part) {
  for (const path of Object.values(part?.materials ?? {})) {
    const match = /\/material\/v(\d{4})\//.exec(path);
    if (match) return Number(match[1]);
  }
  return 1;
}

function tryOnInfo(manifest, part = manifest.parts?.[manifest.defaultPart ?? 0]) {
  if (Object.hasOwn(manifest,"tryOn")) return manifest.tryOn;
  const parts = manifest.parts ?? [manifest];
  if (manifest.kind === "barding") {
    const spec = { kind: "chocobo", headId: 1, bodyId: 1, feetId: 1, headVariant: 1, bodyVariant: 1, feetVariant: 1 };
    let found = false;
    for (const p of parts) {
      const match = /chara\/demihuman\/d0001\/obj\/equipment\/e(\d{4})\/model\/d0001e\d{4}_(met|top|sho)\.mdl$/.exec(p.model ?? "");
      if (!match) continue;
      found = true;
      const id = Number(match[1]), variant = materialVariant(p);
      if (match[2] === "met") { spec.headId = id; spec.headVariant = variant; }
      else if (match[2] === "top") { spec.bodyId = id; spec.bodyVariant = variant; }
      else if (match[2] === "sho") { spec.feetId = id; spec.feetVariant = variant; }
    }
    return found ? { host: "chocobo", spec } : null;
  }
  if (manifest.kind === "armor" || manifest.kind === "accessory") {
    const match = /chara\/(?:equipment|accessory)\/[ea](\d{4})\/model\/c\d{4}[ea]\d{4}_(met|top|glv|dwn|sho|ear|nek|wrs|rir|ril)\.mdl$/.exec(part?.model ?? "");
    if (!match || !SLOT_CATEGORY[match[2]]) return null;
    const id = BigInt(Number(match[1])), variant = BigInt(materialVariant(part));
    // A resident VFX may live on a different IMC variant than the material
    // path in the static preview. The effect manifest's packed model id is the
    // variant that actually owns the mount, so try-on must load that variant.
    const modelMain = part?.effect?.main !== undefined
      ? String(part.effect.main)
      : String((variant << 16n) | id);
    const preset = ["met", "ear", "nek"].includes(match[2]) ? "head" : "full";
    return { host: "actor", equipment: [{ modelMain, equipSlotCategory: SLOT_CATEGORY[match[2]], itemId: 0, stainIds: [0, 0] }], preset };
  }
  if (manifest.kind === "weapon" || manifest.kind === "heldProp") {
    const match = /chara\/weapon\/w(\d{4})\/obj\/body\/b(\d{4})\/model\//.exec(part?.model ?? "");
    if (!match) return null;
    const w = BigInt(Number(match[1])), b = BigInt(Number(match[2])), variant = BigInt(materialVariant(part));
    const modelMain = part?.effect?.main !== undefined
      ? String(part.effect.main)
      : String((variant << 32n) | (b << 16n) | w);
    return { host: "actor", prop: { modelMain }, preset: "full" };
  }
  return null;
}

function updateModeAvailability() {
  const available = Boolean(manifest && tryOnInfo(manifest));
  $("#mode-tryon").textContent = manifest?.tryOn?.host==="mount"?"骑乘":"试穿";
  $("#mode-tryon").disabled = !available;
  if (!available && mode === "tryon") mode = "single";
  for (const button of modeButtons) {
    button.setAttribute("aria-pressed", String(button.dataset.mode === mode));
  }
}

function selectedPart() {
  return manifest?.parts?.[partIndex] ?? manifest?.parts?.[0] ?? null;
}

function replaceStage(tag) {
  paused = false;
  pause.textContent = "暂停";
  stageHost.replaceChildren();
  const element = document.createElement(tag);
  if (tag === "icexiv-equipment-canvas") element.setAttribute("framed", "");
  element.addEventListener("loadprogress", ({ detail }) => {
    const phase = PHASE[detail.phase] || detail.phase || "加载中";
    const total = detail.total ? ` ${detail.done ?? 0}/${detail.total}` : "";
    setStatus(`${phase}${total}…`);
  });
  const fail = event => setStatus(`渲染失败：${event.detail?.message ?? event.detail ?? "未知错误"}`, true);
  element.addEventListener("rendererror", fail);
  element.addEventListener("error", fail);
  element.addEventListener("renderwarning", ({ detail }) => {
    notes.push(...(detail ?? []));
    setDetails(notes);
  });
  stageHost.append(element);
  return element;
}

function showAnimation(show, value = 0) {
  animRecord.hidden = true;
  animWrap.hidden = !show;
  animSeek.disabled = !show;
  animPlay.disabled = !show;
  animSeek.max = String(value || 0);
  animSeek.value = "0";
  animPlaying = show;
  animPlay.textContent = show ? "暂停动作" : "播放";
}

function showEffectControls(effect, tryOn = false, motion = false) {
  const active = Boolean(effect) && !tryOn;
  effectToggle.disabled = !active;
  replay.disabled = !active;
  pause.disabled = step1.disabled = step6.disabled = !active && !motion;
  effectToggle.checked = effectEnabled;
}

function previewPart(manifest, part, basic = false) {
  const bundle = !basic && (part.effect ?? part.standalonePreview);
  const asset = bundle ? bundle.standalone
    ? {kind: "object", model: part.model, spec: bundle.standalone, animation: bundle.animation}
    : {kind: "weapon", model: part.model, main: bundle.main, resident: Boolean(bundle.mounts?.length)}
    : {kind: "mesh", model: part.model, materials: part.materials, animation: manifest.animation};
  const scene = !basic && part.scene?.entities ? part.scene : {entities: [{id: "item", asset}]};
  const groups = new Map(Object.entries(manifest.resourceGroups ?? {}));
  for (const p of manifest.parts ?? []) {
    const group = p.effect ?? p.standalonePreview;
    if (group && !groups.has(p.model)) groups.set(p.model, group.files);
  }
  groups.set(part.model, bundle ? bundle.files : manifest.files);
  return {scene, groups};
}

async function setResidents(viewport, enabled) {
  for (const {entity} of viewport.sceneControls.residents) {
    await viewport.setEntityResidentEnabled(entity, enabled);
  }
}

function sceneSource(groups, signal) {
  const read = makeReader(manifest, {}, signal);
  const indices = new Map(Array.from(groups,([root,files])=>[root,
    new Map(Object.entries(files).map(([path,sha])=>[path.toLowerCase().replaceAll("\\","/"),sha]))]));
  return {identityFor:root=>groups.get(root), read:(path,{root})=>{
    const sha=indices.get(root)?.get(path.toLowerCase().replaceAll("\\","/"));
    if (!sha) throw new DOMException(`清单缺少 ${path}`,"NotFoundError");
    return read(path,sha);
  }};
}

async function renderSingle(signal) {
  actorWrap.hidden = true;
  const part = selectedPart();
  if (!part) throw Error("清单没有可预览的部件");
  if (!stage || !stage.isConnected) stage = replaceStage("icexiv-viewport");
  standalonePlayback = null;
  showAnimation(false);
  const bundle = part.effect ?? part.standalonePreview;
  {
    let {scene,groups} = previewPart(manifest,part);
    let caps;
    try {caps = await stage.loadScene(scene,{source:sceneSource(groups,signal),signal});}
    catch (e) {
      signal.throwIfAborted();
      if (!bundle) throw e;
      notes.push(`基础模型回退：${e.message}`);
      ({scene,groups} = previewPart(manifest,part,true));
      caps = await stage.loadScene(scene,{source:sceneSource(groups,signal),signal});
    }
    paused = stage.paused;
    pause.textContent = paused ? "继续" : "暂停";
    const current = stage, playback = caps.playback;
    signal.throwIfAborted();
    const mounts = bundle?.mounts ?? [];
    showEffectControls(caps.resident, false, Boolean(playback));
    if (!effectEnabled && caps.resident) await setResidents(current, false);
    if (playback) {
      standalonePlayback = playback;
      showAnimation(true, playback.clips.find(clip => clip.name === playback.record).duration);
      animRecord.replaceChildren(...playback.clips.map(({name}) => new Option(name, name)));
      animRecord.value = playback.record;
      animRecord.hidden = false;
      current.addEventListener("timeupdate", ({detail}) => {
        if (!signal.aborted) animSeek.value = detail.currentTime;
      }, {signal});
    }
    notes.push(...(bundle?.notes ?? []).map(note => `说明：${note}`));
    notes.push(...(bundle?.diagnostics ?? []),...caps.warnings);
    notes.push(`特效挂载：${mounts.length ? mounts.join(", ") : "无"}`);
    setStatus(`独立场景已加载 · ${mounts.length} 个特效挂载${playback ? ` · ${playback.clips.length} 个动作` : ""}`);
    return;
  }

}

async function renderTryOn(signal) {
  const part = selectedPart();
  const info = tryOnInfo(manifest, part);
  if (!info) throw Error("该物品没有试穿预览");
  const effectFiles = mergeEffectFiles(manifest);
  if (!stage || !stage.isConnected) stage = replaceStage("icexiv-viewport");
  standalonePlayback = null;
  showEffectControls(false, true);
  showAnimation(false);
  actorWrap.hidden = info.host !== "actor" && !info.seats;
  const merged = { ...(manifest.files ?? {}), ...effectFiles };
  if (info.host === "chocobo") {
    const actor = await fetchJson(new URL("actions/actors/chocobo.json", dataRoot), signal);
    await stage.loadScene({entities:[{id:"chocobo",asset:{kind:"object",model:part.model,spec:info.spec}}]},
      {source:sceneSource(new Map([[part.model,{...actor.files,...merged}]]),signal),signal});
    setStatus("陆行鸟试穿已加载");
    return;
  }
  const riderKey=info.seats?.[0].riders[actorKey]?actorKey:info.actor??actorKey;
  const actor = await fetchJson(new URL(`actions/actors/${riderKey}.json`, dataRoot), signal);
  await stage.setCameraPreset(info.preset || "full");
  const {files,...character} = actor;
  const {scene,groups} = previewPart(manifest,part);
  groups.set(actor.sklb,{...files,...merged,...groups.get(part.model)});
  const held = info.prop && (part.effect?.kind === "weapon" || part.effect && !part.effect.kind);
  const entities = [{id:"actor",asset:{kind:"actor",...character},motion:info.motion}];
  const attachments = [];
  for(const [i,piece] of (info.equipment??[]).entries()){
    entities.push({id:`gear:${i}`,asset:{kind:"equipment",piece}});
    attachments.push({kind:"wear",parent:"actor",child:`gear:${i}`});
  }
  if(info.host==="mount"){
    const mounted=mountedScene(scene,info,[{id:"actor",seat:0,key:riderKey,actor:character}]);
    entities.splice(0,entities.length,...mounted.entities);attachments.push(...mounted.attachments);
  } else if (info.prop) {
    const child = held ? part.tryOnEntity ?? "item" : "hand";
    if (held) entities.push(...scene.entities);
    else entities.push({id:child,asset:{kind:"prop",model:part.model,main:info.prop.modelMain}});
    const anchor = info.prop.anchor ?? info.prop.bone;
    const placement = anchor ? {anchor, offset: info.prop.offset ?? info.prop.grip}
      : heldAttachment(character, info.prop.modelMain);
    attachments.push({parent:"actor",child,...placement});
  }
  await stage.loadScene({entities,attachments},
    {source:sceneSource(groups,signal),signal});
  showEffectControls(stage.sceneControls.resident);
  notes.push(...(part.effect?.notes ?? []).map(note => `说明：${note}`));
  notes.push(...(part.effect?.diagnostics ?? []));
  setStatus(`${info.host==="mount"?"骑乘":"角色试穿"}已加载 · ${info.actor??actorKey}${info.prop ? " · 手持" : ""}`);
}

async function renderCurrent() {
  if (!manifest) return;
  renderAbort?.abort();
  renderAbort = new AbortController();
  const signal = renderAbort.signal;
  notes = [];
  const group = items.find(item => item.id === selectedId);
  if (group && (group.copies ?? 1) > 1) {
    notes.push(`同模型组（${group.copies} 件）：${group.ids.join(", ")}`);
  }
  setDetails(notes);
  updateModeAvailability();
  partWrap.hidden = (manifest.parts?.length ?? 0) <= 1;
  const part = selectedPart();
  sub.textContent = [
    kindLabel(manifest.kind),
    `${manifest.parts?.length ?? 0} 个部件`,
    part?.effect ? "常驻特效" : "无特效",
    manifest.animation || part?.effect?.animation || part?.standalonePreview?.animation ? "可播放动作" : "",
    manifest.incompleteParts ? "部分部件未解析" : "",
  ].filter(Boolean).join(" · ");
  if (manifest.gaps?.length) notes.push(...manifest.gaps.map(gap => `资源缺口：${gap.join(" · ")}`));
  try {
    if (mode === "tryon") await renderTryOn(signal);
    else await renderSingle(signal);
    setDetails(notes);
  } catch (error) {
    if (signal.aborted || error.name === "AbortError") return;
    setStatus(error.message, true);
    throw error;
  }
}

async function loadItem(id, { force = false } = {}) {
  id = aliasToPrimary.get(id) ?? id;
  if (!id || (!force && id === selectedId && manifest)) return;
  const seq = ++loadSeq;
  selectedId = id;
  if (location.hash !== `#${id}`) history.replaceState(null, "", `#${id}`);
  const at = filtered.findIndex(item => item.id === id);
  if (at >= shown) {
    shown = Math.ceil((at + 1) / PAGE) * PAGE;
    renderList();
  }
  for (const button of list.querySelectorAll("button")) {
    button.setAttribute("aria-current", String(button.dataset.id === id));
  }
  requestAnimationFrame(() => list.querySelector('button[aria-current="true"]')?.scrollIntoView({ block: "nearest" }));
  abort?.abort();
  renderAbort?.abort();
  abort = new AbortController();
  const signal = abort.signal;
  manifest = null;
  title.textContent = `#${id}`;
  notes = [];
  setDetails(notes);
  setStatus("读取清单…");
  try {
    const next = await fetchJson(new URL(`manifests/${id}.json`, dataRoot), signal);
    if (seq !== loadSeq) return;
    manifest = next;
    const parts = manifest.parts ?? [];
    const previewPart = parts.findIndex(part => part.effect || part.standalonePreview);
    partIndex = Math.min(
      manifest.defaultPart ?? (previewPart >= 0 ? previewPart : 0),
      Math.max(0, parts.length - 1),
    );
    title.textContent = `#${id} ${items.find(item => item.id === id)?.name ?? ""}`;
    buildPartSelect();
    resetActorSelects();
    await renderCurrent();
  } catch (error) {
    if (signal.aborted || error.name === "AbortError") return;
    setStatus(`加载失败：${error.message}`, true);
  }
}

function buildPartSelect() {
  const parts = manifest?.parts ?? [];
  partSelect.replaceChildren(...parts.map((part, index) =>
    new Option(`${index + 1} · ${part.model.split("/").pop()}`, String(index))));
  partSelect.value = String(partIndex);
  partWrap.hidden = parts.length <= 1;
}

function resetActorSelects() {
  if (!index?.races?.length) return;
  const available = new Set(index.actors ?? []);
  if (!available.size) {
    actorWrap.hidden = true;
    return;
  }
  const currentRace = actorKey.split("-")[0];
  actorRace.replaceChildren(...index.races.map(race => {
    const option = new Option(race.label, String(race.id));
    option.disabled = ![0, 1].some(gender => available.has(`${race.id}-${gender}`));
    return option;
  }));
  actorRace.value = [...actorRace.options].some(option => option.value === currentRace) ? currentRace : [...available][0]?.split("-")[0];
  resetActorSelectsForRace();
}

function filterItems(reset = true) {
  const query = search.value.trim().toLocaleLowerCase();
  const kind = kindSelect.value;
  const inTab = item =>
    tab === "all" ||
    (tab === "effect" && item.effect) ||
    (tab === "animation" && item.animation) ||
    (tab === "tryon" && item.tryon);
  filtered = items.filter(item =>
    inTab(item) &&
    (!kind || item.kind === kind) &&
    (!query ||
      item.id.includes(query) ||
      item.name.toLocaleLowerCase().includes(query) ||
      item.ids?.some(id => id.includes(query)) ||
      item.names?.some(name => name.toLocaleLowerCase().includes(query))));
  if (sortSelect.value === "effect") filtered.sort((a, b) => Number(b.effect) - Number(a.effect) || Number(a.id) - Number(b.id));
  else if (sortSelect.value === "name") filtered.sort((a, b) => a.name.localeCompare(b.name, "zh-CN"));
  else filtered.sort((a, b) => Number(a.id) - Number(b.id));
  if (reset) shown = PAGE;
  renderList();
}

function renderList() {
  const slice = filtered.slice(0, shown);
  const fragment = document.createDocumentFragment();
  for (const item of slice) {
    const li = document.createElement("li");
    const button = document.createElement("button");
    button.dataset.id = item.id;
    button.setAttribute("aria-current", String(item.id === selectedId));
    const id = document.createElement("span");
    id.className = "id";
    id.textContent = item.id;
    const name = document.createElement("span");
    name.className = "name";
    name.textContent = item.name;
    if ((item.copies ?? 1) > 1) name.title = (item.names ?? []).join(" / ");
    const badges = document.createElement("span");
    badges.className = "badges";
    const kind = document.createElement("span");
    kind.className = "badge";
    kind.textContent = kindLabel(item.kind);
    badges.append(kind);
    if (item.effect) {
      const effect = document.createElement("span");
      effect.className = "badge effect";
      effect.textContent = "特效";
      badges.append(effect);
    }
    if (item.animation) {
      const anim = document.createElement("span");
      anim.className = "badge anim";
      anim.textContent = "动作";
      badges.append(anim);
    }
    if ((item.copies ?? 1) > 1) {
      const copies = document.createElement("span");
      copies.className = "badge copies";
      copies.textContent = `×${item.copies}`;
      copies.title = `同模型：${item.ids.join(", ")}`;
      badges.append(copies);
    }
    button.append(id, name, badges);
    button.onclick = () => loadItem(item.id);
    li.append(button);
    fragment.append(li);
  }
  list.replaceChildren(fragment);
  count.textContent = `${filtered.length} / ${items.length} 个模型组 · 已显示 ${slice.length}`;
  more.hidden = shown >= filtered.length;
}

function nextItem() {
  if (!filtered.length) return;
  const at = filtered.findIndex(item => item.id === selectedId);
  const item = filtered[(at + 1) % filtered.length];
  loadItem(item.id);
}

function setAutoNext(enabled) {
  if (autoTimer) clearInterval(autoTimer);
  autoTimer = null;
  if (enabled) autoTimer = setInterval(() => {
    if (!document.hidden) nextItem();
  }, 1600);
}

async function loadIndex() {
  try {
    const response = await fetch("./index.json", { cache: "no-store" });
    if (!response.ok) throw Error(`index.json HTTP ${response.status}`);
    index = await response.json();
  } catch (error) {
    $("#index-info").textContent = "缺少索引";
    setStatus(
      `读取 web/lab/index.json 失败：${error.message}\n` +
      "请在 renderer 目录运行 `just lab`。",
      true,
    );
    return;
  }
  dataRoot = new URL(index.dataRoot, location.href);
  if (!dataRoot.pathname.endsWith("/")) dataRoot.pathname += "/";
  items = index.items ?? [];
  aliasToPrimary = new Map();
  for (const item of items) {
    for (const alias of item.ids ?? [item.id]) aliasToPrimary.set(alias, item.id);
  }
  const kinds = [...new Set(items.map(item => item.kind))].sort();
  kindSelect.replaceChildren(new Option("全部", ""), ...kinds.map(kind => new Option(kindLabel(kind), kind)));
  const sourceItems = index.sourceItems ?? items.length;
  const sourceEffects = index.sourceEffects ?? items.filter(item => item.effect).length;
  $("#index-info").textContent =
    `${items.length} 个模型组 / ${sourceItems} 个物品 · ${sourceEffects} 个带特效 · ${index.actors?.length ?? 0} 个角色`;
  const number = value => value.toLocaleString("zh-CN");
  $("#tab-all").textContent = number(items.length);
  $("#tab-effect").textContent = number(items.filter(item => item.effect).length);
  $("#tab-animation").textContent = number(items.filter(item => item.animation).length);
  $("#tab-tryon").textContent = number(items.filter(item => item.tryon).length);
  filterItems();
  const hash = location.hash.slice(1);
  const target = aliasToPrimary.get(hash) ?? (items.some(item => item.id === hash) ? hash : null);
  if (target) await loadItem(target);
  else if (filtered.length) await loadItem(filtered[0].id);
  else setStatus("索引中没有可预览物品");
}

function bindEvents() {
  search.oninput = () => filterItems();
  kindSelect.onchange = () => filterItems();
  sortSelect.onchange = () => filterItems();
  for (const button of tabs) {
    button.onclick = () => {
      tab = button.dataset.tab;
      for (const other of tabs) other.setAttribute("aria-pressed", String(other === button));
      filterItems();
      list.scrollTop = 0;
      if (!filtered.some(item => item.id === selectedId) && filtered.length) {
        loadItem(filtered[0].id).catch(() => {});
      }
    };
  }
  more.onclick = () => { shown += PAGE; renderList(); };
  partSelect.onchange = () => { partIndex = Number(partSelect.value); renderCurrent().catch(() => {}); };
  effectToggle.onchange = () => {
    effectEnabled = effectToggle.checked;
    if (stage) setResidents(stage, effectEnabled).catch(error => setStatus(error.message, true));
  };
  replay.onclick = () => stage?.replayEntityResident().catch(error => setStatus(error.message, true));
  pause.onclick = () => {
    if (!stage) return;
    paused = !paused;
    if (paused) stage.pause(); else stage.play();
    pause.textContent = paused ? "继续" : "暂停";
    if (standalonePlayback) animPlay.textContent = paused ? "播放动作" : "暂停动作";
  };
  const step = ticks => async () => {
    if (!stage?.stepScene) return;
    paused = true;
    pause.textContent = "继续";
    if (standalonePlayback) animPlay.textContent = "播放动作";
    try { await stage.stepScene(ticks); } catch (error) { setStatus(error.message, true); }
  };
  step1.onclick = step(1);
  step6.onclick = step(6);
  nextButton.onclick = nextItem;
  autoNext.onchange = () => setAutoNext(autoNext.checked);
  animPlay.onclick = () => {
    if (!stage) return;
    if (standalonePlayback) { pause.click(); return; }
    animPlaying = !animPlaying;
    if (animPlaying) stage.play(); else stage.pause();
    animPlay.textContent = animPlaying ? "暂停动作" : "播放动作";
  };
  animSeek.oninput = () => {
    if (!stage) return;
    if (standalonePlayback) {
      if (!paused) pause.click();
      stage.seek(Number(animSeek.value));
      return;
    }
    stage.pause();
    animPlaying = false;
    animPlay.textContent = "播放动作";
    stage.seek(Number(animSeek.value));
  };
  animRecord.onchange = () => {
    if (!standalonePlayback) return;
    const name = animRecord.value;
    animSeek.max = standalonePlayback.clips.find(clip => clip.name === name).duration;
    animSeek.value = "0";
    stage.selectEntityAnimation(stage.sceneControls.transport, name).catch(error => setStatus(error.message, true));
  };
  for (const button of modeButtons) {
    button.onclick = () => {
      if (button.disabled || button.dataset.mode === mode) return;
      mode = button.dataset.mode;
      for (const other of modeButtons) other.setAttribute("aria-pressed", String(other === button));
      renderCurrent().catch(() => {});
    };
  }
  actorRace.onchange = () => { resetActorSelectsForRace(); if (mode === "tryon") renderCurrent().catch(() => {}); };
  actorGender.onchange = () => { actorKey = `${actorRace.value}-${actorGender.value}`; if (mode === "tryon") renderCurrent().catch(() => {}); };
  window.addEventListener("hashchange", () => {
    const id = location.hash.slice(1);
    if (id && id !== selectedId) loadItem(id);
  });
  window.addEventListener("keydown", event => {
    if (event.target.closest("input,select,textarea")) return;
    if (event.key === "/") { event.preventDefault(); search.focus(); return; }
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      const at = filtered.findIndex(item => item.id === selectedId);
      const next = filtered[Math.max(0, Math.min(filtered.length - 1, at + (event.key === "ArrowDown" ? 1 : -1)))];
      if (next) loadItem(next.id);
    } else if (event.key === "Enter" && selectedId) {
      loadItem(selectedId, { force: true });
    }
  });
}

function resetActorSelectsForRace() {
  const available = new Set(index?.actors ?? []);
  const race = actorRace.value;
  const genders = [0, 1].filter(gender => available.has(`${race}-${gender}`));
  const preferred = Number(actorKey.split("-")[1]);
  actorGender.replaceChildren(...genders.map(gender => new Option(gender ? "女" : "男", String(gender))));
  actorGender.value = String(genders.includes(preferred) ? preferred : (genders[0] ?? 0));
  actorKey = `${race}-${actorGender.value}`;
}

bindEvents();
loadIndex();
