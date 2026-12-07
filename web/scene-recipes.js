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
