import { animationRecords, baseColorTexture, diffuseOverlay } from "../../pkg/icexiv_renderer.js";
import "../../pkg/component.js";
import "../../pkg/icexiv-viewport.js";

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
    if (!digest) throw Error(`清单缺少 ${path}`);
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
    // Shield models (w01xx) are the off-hand weapon; every other weapon class
    // uses the main hand. Bone choice is part of try-on orientation.
    // w01xx are shields and use the dedicated forearm shield bone; all other
    // weapon classes use the main hand.
    const bone = /\/weapon\/w01\d\d\//.test(part?.model ?? "") ? "n_buki_tate_l" : "n_buki_r";
    return { host: "actor", prop: { modelMain, bone }, preset: "full" };
  }
  return null;
}

function updateModeAvailability() {
  const available = Boolean(manifest && tryOnInfo(manifest));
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
  animWrap.hidden = !show;
  animSeek.disabled = !show;
  animPlay.disabled = !show;
  animSeek.max = String(value || 0);
  animSeek.value = "0";
  animPlaying = show;
  animPlay.textContent = show ? "暂停动作" : "播放";
}

function showEffectControls(effect, tryOn = false) {
  const active = Boolean(effect) && !tryOn;
  effectToggle.disabled = !active;
  replay.disabled = !active;
  pause.disabled = !active;
  step1.disabled = !active;
  step6.disabled = !active;
  effectToggle.checked = effectEnabled;
}

async function applyMaterials(viewer, manifest, part, read) {
  const missing = [];
  for (const [slot, name] of viewer.materialNames().entries()) {
    const path = part.materials?.[name];
    if (!path) { missing.push(`材质槽 ${name} 未绑定`); continue; }
    try {
      const mtrl = await read(path);
      const texture = baseColorTexture(mtrl);
      const diffuse = diffuseOverlay(mtrl);
      viewer.setMaterialWithDiffuse(
        slot,
        mtrl,
        texture ? await read(texture) : new Uint8Array(),
        diffuse ? await read(diffuse) : new Uint8Array(),
      );
    } catch (error) {
      missing.push(`${name}: ${error.message}`);
    }
  }
  return missing;
}

async function renderSingle(signal) {
  actorWrap.hidden = true;
  const part = selectedPart();
  if (!part) throw Error("清单没有可预览的部件");
  stage = replaceStage("icexiv-equipment-canvas");
  showAnimation(false);
  if (part.effect) {
    const effectFiles = part.effect.files ?? {};
    const read = makeReader(manifest, effectFiles, signal);
    showEffectControls(true, false);
    await stage.openItem(part.effect, read);
    if (!effectEnabled) await stage.setEffectEnabled(false);
    notes.push(...(part.effect.notes ?? []).map(note => `说明：${note}`));
    notes.push(...(part.effect.diagnostics ?? []));
    const mounts = part.effect.mounts ?? [];
    notes.push(`特效挂载：${mounts.length ? mounts.join(", ") : "无"}`);
    stage.show();
    setStatus(`特效场景已加载 · ${mounts.length} 个挂载 · ${Object.keys(effectFiles).length} 个资源`);
    return;
  }

  showEffectControls(false, false);
  const read = makeReader(manifest, {}, signal);
  const viewer = await stage.open();
  const animation = manifest.animation;
  let animated = false;
  if (animation) {
    try {
      const sklb = await read(animation.sklb);
      const pap = await read(animation.pap);
      const record = animation.record ?? 0;
      const records = animationRecords(pap);
      const index = records.indexOf(record);
      if (index < 0) throw Error(`动作记录 ${record} 不存在`);
      const mdl = await read(part.model);
      duration = stage.setAnimatedModel(mdl, sklb, pap, index);
      if (!(duration > 0)) throw Error("动作时长为零");
      animated = true;
      showAnimation(true, duration);
    } catch (error) {
      notes.push(`动作不可用：${error.message}`);
    }
  }
  if (!animated) {
    viewer.setModel(await read(part.model));
    showAnimation(false);
  }
  // Apply materials before the first visible frame. Drawing first and then
  // binding MTRL leaves a static item neutral until the user rotates it.
  notes.push(...await applyMaterials(viewer, manifest, part, read));
  stage.show();
  if (animated) stage.playAnimation(true);
  setStatus(animated ? "静态模型与待机动作已加载" : "静态模型已加载");
}

async function renderTryOn(signal) {
  const part = selectedPart();
  const info = tryOnInfo(manifest, part);
  if (!info) throw Error("该物品没有试穿预览");
  const effectFiles = mergeEffectFiles(manifest);
  const read = makeReader(manifest, effectFiles, signal);
  stage = replaceStage("icexiv-viewport");
  showEffectControls(false, true);
  showAnimation(false);
  actorWrap.hidden = info.host !== "actor";
  await stage.openScene();
  const merged = { ...(manifest.files ?? {}), ...effectFiles };
  if (info.host === "chocobo") {
    const actor = await fetchJson(new URL("actions/actors/chocobo.json", dataRoot), signal);
    await stage.setStandalone(info.spec, { ...actor.files, ...merged }, read);
    setStatus("陆行鸟试穿已加载");
    return;
  }
  const actor = await fetchJson(new URL(`actions/actors/${actorKey}.json`, dataRoot), signal);
  await stage.setCameraPreset(info.preset || "full");
  const overrides = { files: merged };
  if (info.equipment) overrides.equipment = info.equipment;
  await stage.setActorBundle(actor, read, overrides);
  if (info.prop) {
    await stage.addProp("lab-prop", info.prop.modelMain, info.prop.bone, merged, read);
  }
  notes.push(...(part.effect?.notes ?? []).map(note => `说明：${note}`));
  notes.push(...(part.effect?.diagnostics ?? []));
  setStatus(`角色试穿已加载 · ${actorKey}${info.prop ? " · 手持" : ""}`);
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
    manifest.animation ? (part?.effect ? "动作未驱动特效" : "可播放动作") : "",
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
    const effectPart = parts.findIndex(part => part.effect);
    partIndex = Math.min(
      manifest.defaultPart ?? (effectPart >= 0 ? effectPart : 0),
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
    if (stage?.setEffectEnabled) stage.setEffectEnabled(effectEnabled).catch(error => setStatus(error.message, true));
  };
  replay.onclick = () => stage?.replayEffect?.().catch(error => setStatus(error.message, true));
  pause.onclick = () => {
    if (!stage?.pauseScene) return;
    paused = !paused;
    if (paused) stage.pauseScene(); else stage.resumeScene();
    pause.textContent = paused ? "继续" : "暂停";
  };
  const step = ticks => async () => {
    if (!stage?.stepScene) return;
    paused = true;
    pause.textContent = "继续";
    try { await stage.stepScene(ticks); } catch (error) { setStatus(error.message, true); }
  };
  step1.onclick = step(1);
  step6.onclick = step(6);
  nextButton.onclick = nextItem;
  autoNext.onchange = () => setAutoNext(autoNext.checked);
  animPlay.onclick = () => {
    if (!stage) return;
    animPlaying = !animPlaying;
    if (animPlaying) stage.playAnimation(true); else stage.pauseAnimation();
    animPlay.textContent = animPlaying ? "暂停动作" : "播放动作";
  };
  animSeek.oninput = () => {
    if (!stage?.seekAnimation) return;
    stage.pauseAnimation();
    animPlaying = false;
    animPlay.textContent = "播放动作";
    stage.seekAnimation(Number(animSeek.value));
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
