// Real game resources; run against the local DB with the checkout's SDK.
const {chromium}=require("playwright");
const assert=require("node:assert/strict");
(async()=>{
  const browser=await chromium.launch({headless:false,executablePath:process.env.CHROMIUM||"chromium",
    args:["--ozone-platform=x11","--class=capture-chromium","--enable-unsafe-webgpu","--enable-features=Vulkan",
      "--use-angle=vulkan","--disable-vulkan-surface","--ignore-gpu-blocklist","--no-sandbox"]});
  try{
    for(const item of [24624,32838]){
      const page=await browser.newPage();const errors=[];
      page.on("pageerror",e=>errors.push(e.message));
      await page.route("**/_notist/serve/client.js*",r=>r.abort());
      await page.goto(`${process.env.DB_URL??"http://127.0.0.1:8000"}/items/${item}.html`,{waitUntil:"domcontentloaded"});
      const result=await page.evaluate(async item=>{
        const {resolveAsset}=await import("/assets.js"), {legacySceneSource}=await import("/preview-scene.js");
        const {createObjectLoader}=await import("/model-viewer.js");
        const {mountedScene}=await import("/model-sdk/icexiv-viewport.js");
        const read=async path=>(await fetch(resolveAsset(`models/${path}.json`))).json();
        const m=await read(`manifests/${item}`),part=m.parts[m.defaultPart??0],recipe=m.tryOn,keys=["1h-0","8-0","7-1","8-1","2-0","3-0","5-1","6-0"];
        const bundle = part.standalonePreview ?? part.effect;
        const scene = part.scene?.entities ? part.scene : {entities: [{id: "item", asset: {kind: "object",
          model: part.model, spec: bundle.standalone, animation: bundle.animation}}]};
        const groups = new Map([[part.model, bundle.files]]), occupants = [];
        for(const s of recipe.seats){
          const key=keys[s.index],{files,...actor}=await read(`actions/actors/${key}`);
          groups.set(actor.sklb,{...files,...groups.get(part.model)});
          occupants.push({key,seat:s.index,actor,id:`seat:${s.index}`});
        }
        const composed=mountedScene(scene,recipe,occupants);
        const vp=document.createElement("icexiv-viewport");vp.style.cssText="display:block;width:850px;height:560px";
        document.body.prepend(vp);const runtimeErrors=[];vp.addEventListener("error",e=>runtimeErrors.push(e.detail.message));
        await vp.loadScene(composed,{source:legacySceneSource(groups,createObjectLoader())});vp.pause();
        const driverScale=recipe.seats[0].riders[keys[0]].scale;
        let error=0;const points=[];
        for(const s of recipe.seats){
          const w=await vp.entityWorld(`seat:${s.index}`),mount=await vp.entityWorld("item",s.anchor);
          for(let i=0;i<12;i+=4){const k=driverScale/Math.hypot(...mount.slice(i,i+3));for(let j=i;j<i+3;j++)mount[j]*=k;}
          const expected=new DOMMatrix(mount).multiply(new DOMMatrix(s.offset)).scale(1/driverScale,1/driverScale,1/driverScale).toFloat32Array();
          if(Math.abs(Math.hypot(...w.slice(0,3))-1)>1e-4)throw Error("seat bone scaled its rider");
          error=Math.max(error,...Array.from(w,(v,i)=>Math.abs(v-expected[i])));
          points.push(Array.from(w.slice(12,15),v=>v.toFixed(2)).join(","));
        }
        const from=recipe.seats[0].riders[keys[0]].motion,other=Object.keys(from.followRecords).find(k=>from.followRecords[k]!==from.clip.record);
        const initial=vp.sceneControls.animations.item.record;
        if(other){
          await vp.selectEntityAnimation("item",other);
          if(vp.sceneControls.animations["seat:0"].record!==from.followRecords[other])throw Error("rider record failed to follow mount");
          await vp.selectEntityAnimation("item",initial);
        }
        vp.setZoom(2);
        return {error,positions:new Set(points).size,capacity:recipe.capacity,runtimeErrors};
      },item);
      if(process.env.SEAT_SCREENSHOTS){
        const canvas=page.locator("icexiv-viewport canvas").first();
        await canvas.focus();
        for(let i=0;i<8;i++)await canvas.press("ArrowUp");
        for(let i=0;i<6;i++)await canvas.press("ArrowRight");
        await page.evaluate(()=>new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r))));
        await canvas.screenshot({path:`${process.env.SEAT_SCREENSHOTS}/seat-${item}.png`});
      }
      console.log(item,result);assert.ok(result.error<1e-4);assert.equal(result.positions,result.capacity);
      assert.deepEqual([...errors,...result.runtimeErrors],[]);await page.close();
    }
  }finally{await browser.close()}
})().catch(e=>{console.error(e);process.exitCode=1});
