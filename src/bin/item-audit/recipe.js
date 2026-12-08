// The DB owns preview recipes. The native host owns VFS I/O, scene compilation,
// clip scheduling and CPU preparation. Only JSON crosses this boundary.
import {buildPreviewScene, previewChoices, describeCapabilities, selectPreviewActor,
  loadEmoteProgram, usesActor} from "./preview-scene-builder.js";
import * as sceneGraph from "./scene-recipes.js";

globalThis.DOMException = class DOMException extends Error {
  constructor(message, name) { super(message); this.name = name; }
};

function optionalJson(path) {
  const text = readMetadata(path);
  return text == null ? null : JSON.parse(text);
}
function metadataSource() {
  return {
    exists: existsMetadata,
    readJson(path) {
      const text = readMetadata(path);
      if (text == null) throw new DOMException(`VFS 缺少 ${path}`, "NotFoundError");
      return JSON.parse(text);
    },
  };
}

function inspect(target, plan) {
  return {target, ...JSON.parse(inspectAssembly(JSON.stringify(plan)))};
}

const blankPreview = {units_per_second: 30, bindings: []};
async function auditItem({id, name, preview, members}) {
  const row = {id, name, route: preview?.kind ?? "none"};
  if (!preview) return {...row, status: "no-preview"};
  const source = metadataSource();
  const original = {...preview, itemId: id};
  const entities = [];
  let stage = "db-recipe";
  try {
    if (preview.kind === "outfit") original.members = preview.itemIds.map((itemId, i) => {
      const member = members[i];
      if (member?.preview?.kind !== "equipment") throw Error(`Missing outfit member ${itemId}`);
      return {...member.preview, itemId, name: member.name};
    });
    const {spec} = previewChoices(original)[0];
    row.selection = {kind: spec.kind, emote: spec.emote, timelines: spec.timelines};
    stage = "db-metadata";
    const actors = usesActor(spec.kind) ? (optionalJson("_actors.json") ?? {}) : {};
    const mountMeta = spec.kind === "mount" ? optionalJson(`_mounts/${id}.json`) : null;
    const actionMeta = spec.kind === "emote" ? await loadEmoteProgram(source, spec) : null;
    const context = {actors, mountMeta, actionMeta};
    const caps = describeCapabilities(spec, context);
    const {race, gender} = selectPreviewActor(spec, context);
    const state = {mode: caps.actorOnly ? "actor" : "standalone", race, gender, subIndex: 0,
      stainIds: [0, 0], colorIdx: null, extraOn: false};
    Object.assign(row.selection, {mode: state.mode, race, gender});
    stage = "db-scene";
    const {scene} = await buildPreviewScene(spec, state, {actors, mountMeta, actionMeta, source, sdk: sceneGraph});
    stage = "scene-graph";
    const {instances, aliases} = JSON.parse(compileScene(JSON.stringify(scene, (_, value) =>
      ArrayBuffer.isView(value) ? Array.from(value) : value)));
    row.graph = instances.map(({id, asset, link}) => ({
      id, path: asset.model ?? asset.sklb, kind: asset.kind, parent: link.parent, anchor: link.anchor,
    }));
    row.worn = Object.entries(aliases);
    const action = scene.actions?.find(entry => entry.id === scene.initial?.action);
    for (const {id, asset, motion} of instances) {
      const clip = motion?.clip ?? asset;
      if (asset.kind === "actor") {
        entities.push(inspect(id, {kind: "actor",
          actor: {customize: Array.from(sceneGraph.sceneCustomize(asset)), equipment: asset.equipment ?? []},
          clip: clip.pap ? {pap: clip.pap, sklb: motion?.clip?.sklb ?? (motion?.clip ? asset.sklb : asset.poseSklb ?? asset.sklb),
            record: clip.record ?? 0} : null}));
      } else {
        const animation = motion?.clip ?? asset.animation;
        const {model, animation: _anim, ...rest} = asset;
        const object = asset.kind === "mesh" ? {
          kind: "mesh", model, materials: asset.materials, variant: asset.variant,
          sklb: animation?.sklb ?? asset.sklb,
        } : rest;
        entities.push(inspect(id, {kind: "object", spec: object,
          animation: animation ? {...animation, record: String(animation.record ?? 0)} : null}));
      }
    }
    if (action) {
      stage = "action-plan";
      const program = action.program, preview = action.preview ?? blankPreview;
      Object.assign(row.selection, {timeline: program.timeline, entry: program.entry});
      const {bodyClips, faceClips} = sceneGraph.actionClipLayers(program);
      const windows = [], warnings = [];
      for (const group of [bodyClips, faceClips]) {
        if (!group.length) continue;
        const [active, notes] = JSON.parse(scheduleClips(JSON.stringify(group), JSON.stringify(preview), group === faceClips));
        windows.push(...active);
        warnings.push(...notes);
      }
      const clips = [...new Set(windows.map(window => window.name))].map(name => ({
        pap: program.paps?.[name], sklb: program.papSkeletons?.[name] ?? program.sklb,
        record: name, layer: program.papLayers?.[name],
      }));
      const missingClips = clips.filter(clip => !clip.pap || !clip.sklb).map(clip => clip.record);
      const evidence = inspect(`action:${action.id}`, {kind: "action", effects: program.effects ?? [], preview,
        props: (program.props ?? []).map(prop => prop.modelMain), clips: clips.filter(clip => clip.pap && clip.sklb)});
      if (missingClips.length) evidence.failure ??= {stage: "action-pap", message: `Missing PAP or SKLB mapping: ${missingClips.join(", ")}`};
      if (warnings.length) evidence.steps.unshift({stage: "action-plan", diagnostics: warnings});
      entities.push(evidence);
    }
  } catch (error) {
    row.failure = {stage, message: error.message};
  }
  row.metadata = JSON.parse(metadataEvents());
  row.entities = entities;
  const resources = row.metadata.concat(entities.flatMap(entity => entity.resources));
  const steps = entities.flatMap(entity => entity.steps);
  const models = steps.flatMap(step => step.models ?? []);
  const choices = entities.flatMap(entity => entity.choices ?? []);
  row.flags = {
    vfsError: resources.some(event => event[2] === "vfs-error"),
    laterCandidate: choices.some(([, , , index]) => index > 0),
    unselectedInput: choices.some(([layer, , path]) => path === null && layer !== "mdl"),
    materialRecovery: models.some(model => model.materials.some(m => m.fallback)),
    missingMaterial: models.some(model => model.materials.some(m => m.path === null)),
    loaderDiagnostic: steps.some(step => step.diagnostics?.length || step.resident?.diagnostics?.length)
      || models.some(model => model.diagnostics.length),
    effectNote: steps.some(step => step.resident?.effectNotes?.length),
  };
  if (row.failure || entities.some(e => e.failure)) row.status = "blocked";
  else if (row.flags.vfsError || row.flags.laterCandidate || row.flags.unselectedInput
    || row.flags.materialRecovery || row.flags.missingMaterial || row.flags.loaderDiagnostic) row.status = "prepared-with-notes";
  else row.status = "prepared";
  return row;
}

globalThis.auditItemJson = async text => JSON.stringify(await auditItem(JSON.parse(text)));
