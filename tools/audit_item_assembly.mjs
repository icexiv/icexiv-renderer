// Run the DB's default preview and the renderer's resource/CPU assembly for every Item.
import {createHash} from "node:crypto";
import {spawn} from "node:child_process";
import {createReadStream, createWriteStream, existsSync, readFileSync} from "node:fs";
import {mkdir, rename, truncate} from "node:fs/promises";
import {dirname, join, resolve} from "node:path";
import {pathToFileURL} from "node:url";
import {once} from "node:events";
import {createInterface} from "node:readline";
import {isDeepStrictEqual, parseArgs} from "node:util";
import {gunzipSync} from "node:zlib";
import {DatabaseSync} from "node:sqlite";
import * as sceneGraph from "../web/scene-recipes.js";

const {values: options} = parseArgs({options: {
  db: {type: "string", default: "../icexiv-db"},
  wasm: {type: "string", default: "target/assembly-wasm"},
  out: {type: "string", default: "target/item-assembly.jsonl"},
  items: {type: "string"},
  jobs: {type: "string", default: "1"},
  "resume-dir": {type: "string"},
  shards: {type: "string"},
  shard: {type: "string"},
  interleave: {type: "boolean"},
}});
const db = resolve(options.db);
const wasm = resolve(options.wasm);
const out = resolve(options.out);
const jobs = Number(options.jobs);
if (!Number.isInteger(jobs) || jobs < 1) throw Error("--jobs must be a positive integer");
const shardCount = Number(options.shards ?? jobs);
if (!Number.isInteger(shardCount) || shardCount < jobs) throw Error("--shards must be at least --jobs");
if (!options.shard && (shardCount > 1 || options["resume-dir"])) {
  const directory = resolve(options["resume-dir"] ?? out + ".parts");
  await mkdir(directory, {recursive: true});
  const paths = Array.from({length: shardCount}, (_, index) => join(directory, `${index}.jsonl`));
  let next = 0;
  const workers = Array.from({length: jobs}, async () => {
    while (next < paths.length) {
      const index = next++;
      await runShard(paths[index], index);
    }
  });
  const results = await Promise.allSettled(workers);
  const failed = results.find(result => result.status === "rejected");
  if (failed) throw failed.reason;
  const merged = createWriteStream(out + ".tmp");
  let source, total = 0;
  for (const path of paths) {
    const lines = createInterface({input: createReadStream(path), crlfDelay: Infinity});
    let first = true;
    for await (const line of lines) {
      if (first) {
        first = false;
        const {source: header} = JSON.parse(line);
        if (!source) {
          source = header;
          if (!merged.write(JSON.stringify({source: {...source, items: source.runItems}}) + "\n")) await once(merged, "drain");
        } else if (source.wasmSha256 !== header.wasmSha256 || source.vfsRoot !== header.vfsRoot) {
          throw Error("Audit inputs changed between shards");
        }
      } else {
        total++;
        if (!merged.write(line + "\n")) await once(merged, "drain");
      }
    }
  }
  merged.end();
  await once(merged, "finish");
  if (total !== source.runItems) throw Error(`Expected ${source.runItems} results; found ${total}`);
  await rename(out + ".tmp", out);
  console.log(`Merged ${total} item records into ${out}`);
  process.exit(0);
}

function runShard(path, index) {
  const args = [process.argv[1], "--db", db, "--wasm", wasm, "--out", path, "--shard", `${index}/${shardCount}`];
  if (options.items) args.push("--items", options.items);
  if (options.interleave) args.push("--interleave");
  const child = spawn(process.execPath, args, {stdio: ["ignore", "inherit", "inherit"]});
  return once(child, "exit").then(([code, signal]) => {
    if (code !== 0) throw Error(`Audit shard ${index} failed: ${code ?? signal}`);
  });
}

const dbModule = name => import(pathToFileURL(join(db, "src/client", name + ".js")));
const {buildPreviewScene, previewChoices, describeCapabilities, availableGenders, loadEmoteProgram, usesActor}
  = await dbModule("preview-scene-builder");
const {upperBound, normalizeVfsPath} = await dbModule("vfs-source");
const {default: init, inspect_scene_assembly, compile_scene_document, c010_windows, wasm_panics}
  = await import(pathToFileURL(join(wasm, "icexiv_renderer.js")));
const wasmBytes = readFileSync(join(wasm, "icexiv_renderer_bg.wasm"));
await init({module_or_path: wasmBytes});

const data = join(db, "cdn/assets");
const {vfsRoot, gameVersion} = JSON.parse(readFileSync(join(data, "manifest.json")));
const routesBytes = readFileSync(join(db, "static/docs/item-routes.json.gz"));
const routes = JSON.parse(gunzipSync(routesBytes));
const dataManifestBytes = readFileSync(join(db, "cdn/data/manifest.json"));
const dataManifest = JSON.parse(dataManifestBytes);
const database = dataManifest.files?.database;
if (!database?.path || !database.sha256) throw Error("DB manifest is missing files.database");
const databaseBytes = readFileSync(join(db, "cdn/data", database.path));
const sha256 = bytes => createHash("sha256").update(bytes).digest("hex");
const databaseSha256 = sha256(databaseBytes);
if (databaseSha256 !== database.sha256) throw Error("icexiv.sqlite differs from its manifest");
const routesSha256 = sha256(routesBytes);
const databaseDb = new DatabaseSync(join(db, "cdn/data", database.path), {readOnly: true});
const items = new Map(databaseDb.prepare("SELECT id, name, preview_json FROM items ORDER BY id").all()
  .map(({id, name, preview_json}) => [id, {id, name, preview: preview_json ? JSON.parse(preview_json) : null}]));
databaseDb.close();
if (items.size !== routes.rows.length) throw Error("SQLite items differ from the routing snapshot count");
for (const row of routes.rows) {
  const item = items.get(row.id);
  if (!item || item.name !== row.name || !isDeepStrictEqual(item.preview, row.preview)) {
    throw Error(`SQLite item ${row.id} differs from its routing snapshot`);
  }
}
const nodes = new Map(), blobs = new Map();
let cachedBytes = 0;
// Shards are long-lived WASM processes; keep the JS blob cache small so a
// late high-resolution material cannot cumulative-OOM the whole audit.
const blobLimit = (options.shard ? 8 : 384) * 1024 * 1024;
function casPath(kind, hash, suffix = "") {
  if (!/^[0-9a-f]{64}$/.test(hash)) throw Error(`Invalid VFS digest: ${hash}`);
  return join(data, kind, hash.slice(0, 2), hash + suffix);
}
function lookup(path) {
  let hash = vfsRoot;
  while (true) {
    if (!nodes.has(hash)) {
      const bytes = readFileSync(casPath("index", hash, ".json"));
      if (sha256(bytes) !== hash) throw Error(`Invalid VFS index SHA-256: ${hash}`);
      nodes.set(hash, JSON.parse(bytes));
    }
    const node = nodes.get(hash);
    if (node.kind === "leaf") return Object.hasOwn(node.entries, path) ? node.entries[path] : null;
    if (node.kind !== "node") throw Error(`Invalid VFS index node ${hash}`);
    hash = node.children[upperBound(node.keys, path)];
  }
}
function readBlob(hash) {
  const cached = blobs.get(hash);
  if (cached) {
    blobs.delete(hash);
    blobs.set(hash, cached);
    return cached;
  }
  const bytes = readFileSync(casPath("blobs", hash));
  if (sha256(bytes) !== hash) throw Error(`Invalid VFS blob SHA-256: ${hash}`);
  if (bytes.length <= blobLimit) {
    while (cachedBytes + bytes.length > blobLimit) {
      const [key, value] = blobs.entries().next().value;
      blobs.delete(key);
      cachedBytes -= value.length;
    }
    blobs.set(hash, bytes);
    cachedBytes += bytes.length;
  }
  return bytes;
}

function resourceTrace() {
  const paths = new Map();
  const read = (name, exists = false) => {
    const path = normalizeVfsPath(name);
    const operation = exists ? "exists" : "read";
    const key = operation + ":" + path;
    try {
      const hash = lookup(path);
      if (!hash) {
        paths.set(key, [operation, path, "absent"]);
        return exists ? false : null;
      }
      const bytes = exists ? true : readBlob(hash);
      paths.set(key, [operation, path, exists ? "indexed" : "loaded"]);
      return bytes;
    } catch (error) {
      paths.set(key, [operation, path, "vfs-error", error.message]);
      return `VFS ${path}: ${error.message}`;
    }
  };
  return {
    read,
    source: {
      exists(path) {
        const value = read(path, true);
        if (typeof value === "string") throw Error(value);
        return value;
      },
      readJson(path) {
        const bytes = read(path);
        if (bytes === null) throw new DOMException(`VFS 缺少 ${path}`, "NotFoundError");
        if (typeof bytes === "string") throw Error(bytes);
        return JSON.parse(bytes);
      },
    },
    events: () => [...paths.values()],
  };
}

async function inspect(target, plan) {
  const trace = resourceTrace();
  let result;
  try {
    result = JSON.parse(await inspect_scene_assembly(JSON.stringify(plan), (_group, requests) =>
      requests.map(({path,exists}) => {
        const value = trace.read(path, exists);
        return typeof value === "string" ? {error:value} : value;
      })));
  } catch (error) {
    const trapped = error instanceof WebAssembly.RuntimeError;
    const panic = trapped ? wasm_panics().at(-1) : undefined;
    result = {steps: [], failure: {stage: trapped ? "wasm-trap" : "audit-bridge",
      message: panic ? `${error.message}: ${panic}` : error.message}};
  }
  return {target, ...result, resources: trace.events()};
}

const blankPreview = {units_per_second: 30, bindings: []};
async function auditItem({id, name, preview}) {
  const row = {id, name, route: preview?.kind ?? "none"};
  if (!preview) return {...row, status: "no-preview"};
  const meta = resourceTrace();
  const original = {...preview, itemId: id};
  const entities = [];
  let stage = "db-recipe";
  try {
    if (preview.kind === "outfit") original.members = preview.itemIds.map(itemId => {
      const member = items.get(itemId);
      if (member?.preview?.kind !== "equipment") throw Error(`Missing outfit member ${itemId}`);
      return {...member.preview, itemId, name: member.name};
    });
    const {spec} = previewChoices(original)[0];
    stage = "db-metadata";
    const actors = usesActor(spec.kind) ? readActors(meta) : {};
    const mountMeta = spec.kind === "mount" ? optionalJson(meta.source, `_mounts/${id}.json`) : null;
    const actionMeta = spec.kind === "emote" ? await loadEmoteProgram(meta.source, spec) : null;
    const caps = describeCapabilities(spec, {actors, mountMeta});
    const race = caps.availRaces.some(([id]) => id === "6") ? "6" : (caps.availRaces[0]?.[0] ?? "1");
    const genders = availableGenders(race, {actors, mountMeta});
    const state = {mode: caps.actorOnly ? "actor" : "standalone", race,
      gender: genders.includes(1) ? 1 : (genders[0] ?? 0), subIndex: 0,
      stainIds: [0, 0], colorIdx: null, extraOn: false};
    stage = "db-scene";
    const {scene} = await buildPreviewScene(spec, state, {actors, mountMeta, actionMeta, source: meta.source, sdk: sceneGraph});
    stage = "scene-graph";
    const {instances, aliases} = JSON.parse(compile_scene_document(JSON.stringify(scene, (_, value) =>
      ArrayBuffer.isView(value) ? Array.from(value) : value)));
    row.graph = instances.map(({id, asset, link}) => ({
      id, path: asset.model ?? asset.sklb, kind: asset.kind, parent: link.parent, anchor: link.anchor,
    }));
    row.worn = Object.entries(aliases);
    const action = scene.actions?.find(entry => entry.id === scene.initial?.action);
    for (const {id, asset, motion} of instances) {
      const clip = motion?.clip ?? asset;
      if (asset.kind === "actor") {
        entities.push(await inspect(id, {kind: "actor",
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
        entities.push(await inspect(id, {kind: "object", spec: object,
          animation: animation ? {...animation, record: String(animation.record ?? 0)} : null}));
      }
    }
    if (action) {
      stage = "action-plan";
      const program = action.program, preview = action.preview ?? blankPreview;
      const [windows, warnings] = JSON.parse(c010_windows(JSON.stringify(program.clips ?? []), JSON.stringify(preview)));
      const clips = [...new Set(windows.map(window => window.name))].map(name => ({
        pap: program.paps?.[name], sklb: program.papSkeletons?.[name] ?? program.sklb, record: name,
      }));
      const missingClips = clips.filter(clip => !clip.pap || !clip.sklb).map(clip => clip.record);
      const evidence = await inspect(`action:${action.id}`, {kind: "action", effects: program.effects ?? [], preview,
        props: (program.props ?? []).map(prop => prop.modelMain), clips: clips.filter(clip => clip.pap && clip.sklb)});
      if (missingClips.length) evidence.failure ??= {stage: "action-pap", message: `Missing PAP or SKLB mapping: ${missingClips.join(", ")}`};
      if (warnings.length) evidence.steps.unshift({stage: "action-plan", diagnostics: warnings});
      entities.push(evidence);
    }
  } catch (error) {
    row.failure = {stage, message: error.message};
  }
  row.metadata = meta.events();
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

function optionalJson(source, path) {
  try { return source.readJson(path); }
  catch (error) {
    if (error.name !== "NotFoundError") throw error;
    return null;
  }
}

let actorPresets;
function readActors(trace) {
  // Keep the dependency visible in each trace, without reparsing it for every item.
  const bytes = trace.read("_actors.json");
  if (bytes === null) return {};
  if (typeof bytes === "string") throw Error(bytes);
  return actorPresets ??= JSON.parse(bytes);
}

const requested = options.items ? new Set(options.items.split(",").map(Number)) : null;
const run = routes.rows.filter(row => !requested || requested.has(row.id));
if (requested && run.length !== requested.size) throw Error("Requested item ID is absent from DB");
const [shard, shards] = (options.shard ?? "0/1").split("/").map(Number);
if (!Number.isInteger(shard) || !Number.isInteger(shards) || shard < 0 || shard >= shards) throw Error("Invalid shard");
const selected = options.interleave
  ? run.filter((_, index) => index % shards === shard)
  : run.slice(Math.floor(run.length * shard / shards), Math.floor(run.length * (shard + 1) / shards));
const temp = out + ".tmp";
await mkdir(dirname(out), {recursive: true});
const header = {source: {vfsRoot, gameVersion, csvCommit: routes.source.csvCommit,
  resolverSha256: routes.source.resolverSha256, databaseSha256, routesSha256,
  wasmSha256: sha256(wasmBytes), items: selected.length, runItems: run.length,
  selection: "first target, default mode, first part/form, no dye", boundary: "CPU assembly"}};
const counts = {};
let offset = 0;
if (options.shard && existsSync(out)) {
  offset = await previousRows(out, true);
  if (offset !== selected.length) throw Error(`Incomplete finished shard ${out}`);
  process.exit(0);
}
if (options.shard && existsSync(temp)) offset = await previousRows(temp, false);
const stream = createWriteStream(temp, {flags: offset ? "a" : "w"});
async function write(value) {
  if (!stream.write(JSON.stringify(value) + "\n")) await once(stream, "drain");
}
if (!offset) await write(header);
for (let index = offset; index < selected.length; index++) {
  const item = selected[index];
  const row = await auditItem(item);
  counts[row.status] = (counts[row.status] ?? 0) + 1;
  await write(row);
  if ((index + 1) % 500 === 0) console.error(`Shard ${shard + 1}/${shards} · ${index + 1}/${selected.length}`, counts);
}
stream.end();
await once(stream, "finish");
await rename(temp, out);
console.log(JSON.stringify({out, ...counts}));

async function previousRows(path, finished) {
  const bytes = readFileSync(path);
  const lastNewline = bytes.lastIndexOf(10);
  if (lastNewline < 0) return 0;
  const lines = bytes.subarray(0, lastNewline).toString().split("\n");
  const {source} = JSON.parse(lines[0]);
  for (const key of ["wasmSha256", "vfsRoot", "databaseSha256", "routesSha256", "items", "runItems"]) {
    if (source[key] !== header.source[key]) throw Error(`Cannot resume ${path}: ${key} changed`);
  }
  for (let index = 1; index < lines.length; index++) {
    const {id, status} = JSON.parse(lines[index]);
    if (id !== selected[index - 1]?.id) throw Error(`Cannot resume ${path}: unexpected item ${id}`);
    counts[status] = (counts[status] ?? 0) + 1;
  }
  if (!finished && lastNewline + 1 !== bytes.length) await truncate(path, lastNewline + 1);
  return lines.length - 1;
}
