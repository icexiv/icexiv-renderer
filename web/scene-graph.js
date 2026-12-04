// The public representation is a forest of instances, not an ordered draw list.
// Resolve IDs and parentage before selecting the native renderers for its assets.
export function resolveSceneGraph(scene, selection = scene.initial ?? {}) {
  if (!Array.isArray(scene.entities) || !scene.entities.length) throw Error("Scene needs entities");
  const nodes = new Map(), parents = new Map(), edges = scene.attachments ?? [];
  if (scene.entities.length > 256 || edges.length > 255) throw Error("Scene graph exceeds instance budget");
  const variants=new Map();
  for (const entity of scene.entities) {
    if (typeof entity.id!=="string" || !entity.id || entity.id.startsWith("@timeline/") || nodes.has(entity.id)) throw Error(`Invalid or duplicate entity: ${entity.id}`);
    let asset = entity.asset;
    if (entity.variants) {
      if (asset || !entity.variants.length) throw Error("Invalid part selection group");
      const alternatives = entity.variants;
      variants.set(entity.id,alternatives);
      const ids = alternatives.map(v=>v.id);
      if (ids.some(id=>!id) || new Set(ids).size!==ids.length) throw Error("Invalid variant IDs");
      asset = alternatives.find(v=>v.id===(selection.variants?.[entity.id] ?? selection.part ?? ids[0]))?.asset;
    }
    if (!asset?.kind) throw Error(`Missing asset for ${entity.id}`);
    nodes.set(entity.id,{id:entity.id,asset,motion:entity.motion,transform:entity.transform});
  }
  const alternatives=variants.size===1?[...variants.values()][0]:undefined;
  if (selection.part != null && !alternatives) throw Error("Part selection needs an entity ID");
  for(const id of Object.keys(selection.variants??{})) if(!variants.has(id))throw Error(`Unknown variant group: ${id}`);
  for (const edge of edges) {
    if (!nodes.has(edge.parent) || !nodes.has(edge.child)) throw Error("Unknown attachment endpoint");
    if (parents.has(edge.child)) throw Error(`Multiple parents for ${edge.child}`);
    if (edge.kind === "wear") {
      if (edge.anchor || edge.offset) throw Error("Wear uses a skinned slot, not a bone offset");
    } else {
      if (edge.kind==="origin" ? edge.anchor!=null : (edge.kind && edge.kind!=="bone") || !edge.anchor) throw Error("Invalid attachment anchor");
      if (edge.offset && (edge.offset.length!==16 || !Array.from(edge.offset).every(Number.isFinite)))
        throw Error("Invalid attachment offset");
    }
    parents.set(edge.child,edge);
  }
  const ordered = [], done = new Set(), visiting = new Set();
  function visit(id) {
    if (done.has(id)) return;
    if (visiting.has(id)) throw Error(`Attachment cycle at ${id}`);
    visiting.add(id);
    const edge = parents.get(id);
    if (edge) visit(edge.parent);
    visiting.delete(id); done.add(id); ordered.push(nodes.get(id));
  }
  for (const id of nodes.keys()) visit(id);
  return {ordered,nodes,parents,alternatives,variants};
}

export function compileScene(scene, selection) {
  const {ordered,nodes,parents,alternatives,variants} = resolveSceneGraph(scene,selection);
  const wear=new Map(), aliases=new Map(), instances=[];
  for(const node of ordered){
    const {id,asset,motion,transform}=node, edge=parents.get(id);
    if(typeof id!=="string" || !["actor","object","equipment","weapon","prop","mesh"].includes(asset.kind)) throw Error(`Invalid entity ${id}`);
    if(transform && (edge || transform.length!==16 || !Array.from(transform).every(Number.isFinite))) throw Error(`Invalid root transform: ${id}`);
    if(motion && (!Number.isFinite(motion.time??0) || (motion.time??0)<0 || !["scene","parent"].includes(motion.clock??"scene") || (!edge && motion.clock==="parent"))) throw Error(`Invalid motion: ${id}`);
    if(edge?.kind==="wear"){
      const piece=asset.kind==="equipment"?asset.piece:asset.spec?.kind==="equipment"?asset.spec:null;
      if(!piece || nodes.get(edge.parent).asset.kind!=="actor" || motion) throw Error(`Invalid skinned attachment: ${id}`);
      const slots=wear.get(edge.parent)??new Map();
      if(slots.has(piece.equipSlotCategory)) throw Error(`Occupied equipment slot: ${id}`);
      slots.set(piece.equipSlotCategory,piece);wear.set(edge.parent,slots);aliases.set(id,edge.parent);continue;
    }
    if(asset.kind==="equipment") node.asset={kind:"object",model:asset.model,spec:{...asset.piece,kind:"equipment",raceId:asset.raceId}};
    // A worn piece shares the wearer's animated skeleton. Children can bind to that skeleton.
    const parent=edge && (parents.get(edge.parent)?.kind==="wear"?parents.get(edge.parent).parent:edge.parent);
    const local=edge?.offset??transform;
    instances.push({...node,link:{id,parent,anchor:edge?.anchor,rigidAnchor:edge?.inheritBoneScale===false,transform:local && Array.from(local),
      time:motion?.time,paused:motion?.paused,parentClock:motion?.clock==="parent"}});
  }
  for(const n of instances){
    const slots=wear.get(n.id);
    if(slots)n.asset={...n.asset,equipment:[...(n.asset.equipment??[]).filter(p=>!slots.has(p.equipSlotCategory)),...slots.values()]};
  }
  return {instances,alternatives,nodes,parents,variants,aliases};
}

// Read stored SDK/DB scenes without changing the meaning of mutually exclusive
// parts. New callers can construct entities and attachments directly.
export function entityScene(input) {
  if (input.entities) return input;
  const entities=[], attachments=[];
  if (input.actor) entities.push({id:"actor",asset:{...input.actor,kind:"actor"}});
  if (input.parts?.length) entities.push({id:"item",variants:input.parts.map(p=>({id:p.id,label:p.label,asset:p}))});
  if (input.attachment) attachments.push({parent:"actor",child:"item",anchor:input.attachment.bone,offset:input.attachment.grip});
  for (const p of input.props??[]) {
    const child=`prop:${p.id}`;
    entities.push({id:child,asset:{kind:"prop",model:p.model,main:p.main}});
    attachments.push({parent:"actor",child,anchor:p.bone,offset:p.grip});
  }
  return {entities,attachments,actions:input.actions,initial:input.initial,...(input.territory==null?{}:{territory:input.territory})};
}

/** Resolve an exported drawn-state table for this actor, without a hand convention. */
export function heldAttachment(actor,main,legacy){
  const table=actor.weaponBindings;
  if(!table){
    if(legacy?.anchor||legacy?.bone)return {anchor:legacy.anchor??legacy.bone,offset:legacy.offset??legacy.grip};
    throw Error("Actor has no exported attachment table");
  }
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
