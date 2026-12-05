// Real WebGPU scene and actual game files. This verifies instance binding, not
// the client's choice of a rider clip or its seat correction.
const {chromium}=require("playwright");
const assert=require("node:assert/strict");
const origin=process.env.DB_URL || "http://127.0.0.1:8000";
(async()=>{
  const browser=await chromium.launch({headless:false,executablePath:process.env.CHROMIUM||"chromium",
    args:["--ozone-platform=x11","--class=capture-chromium","--enable-unsafe-webgpu","--enable-features=Vulkan",
      "--use-angle=vulkan","--disable-vulkan-surface","--ignore-gpu-blocklist","--no-sandbox"]});
  try {
    const page=await browser.newPage();
    const errors=[];
    page.on("pageerror",e=>errors.push(e.message));
    await page.route("**/_notist/serve/client.js*",r=>r.abort());
    await page.goto(`${origin}/items/52259.html`,{waitUntil:"domcontentloaded"});
    if(process.env.RIDER_SCREENSHOT) await page.exposeFunction("captureRider",async()=>{
      await page.locator("icexiv-viewport").first().screenshot({path:process.env.RIDER_SCREENSHOT});
    });
    const result=await page.evaluate(async()=>{
      const {resolveAsset}=await import("/assets.js");
      const {legacySceneSource}=await import("/preview-scene.js");
      const {createObjectLoader}=await import("/model-viewer.js");
      await import("/model-sdk/icexiv-viewport.js");
      const read=async path=>(await fetch(resolveAsset(`models/${path}.json`))).json();
      const [m,a,w]=await Promise.all([read("manifests/52259"),read("actions/actors/1-0"),read("manifests/51778")]);
      const mount=m.parts[0].effect, sword=w.parts[0].effect;
      const {files,...character}=a;
      const source=legacySceneSource(new Map([[mount.owner,mount.files],[character.sklb,{...files,...mount.files}],[sword.owner,sword.files]]),createObjectLoader());
      const vp=document.createElement("icexiv-viewport");
      vp.style.cssText="display:block;width:800px;height:560px";
      document.body.prepend(vp);
      const runtimeErrors=[];
      vp.addEventListener("error",e=>runtimeErrors.push(e.detail.message));
      const entities=[
        {id:"blade",asset:{kind:"weapon",main:sword.main,model:sword.owner,resident:true}},
        {id:"rider",asset:{kind:"actor",...character},motion:m.tryOn.motion},
        {id:"mount",asset:{kind:"object",model:mount.owner,spec:mount.standalone,animation:mount.animation}},
      ];
      const offset=[1,0,0,0,0,1,0,0,0,0,1,0,.11,.24,.07,1];
      const bind=(anchor)=>[{parent:"rider",anchor:"n_buki_r",child:"blade"},{parent:"mount",anchor,child:"rider",offset}];
      // Use the real mount-point bone, then a moving wing to distinguish a
      // continuously evaluated link from a one-time placement at load.
      let maximumError=0,delta=0;
      for (const anchor of ["n_mount","j_upperwing_a_l"]) {
        entities[1].motion={...m.tryOn.motion,paused:anchor!=="n_mount"};
        const caps=await vp.loadScene({entities,attachments:bind(anchor)},{source});
        if (!caps.playback || !caps.resident) throw Error("missing mount clip or weapon effect");
        vp.pause();
        let start;
        for (const time of [0,.3,.9]) {
          const rendered=new Promise(resolve=>vp.addEventListener("standalonetimeupdate",resolve,{once:true}));
          vp.seek(time);
          await rendered;
          const [parent,child,hand,weaponRoot] = await Promise.all([vp.entityWorld("mount", anchor), vp.entityWorld("rider"), vp.entityWorld("rider", "n_buki_r"), vp.entityWorld("blade")]);
          maximumError=Math.max(maximumError,...Array.from(weaponRoot,(v,i)=>Math.abs(v-hand[i])));
          const product=new DOMMatrix(parent).multiply(new DOMMatrix(offset)).toFloat64Array();
          maximumError=Math.max(maximumError,...Array.from(child,(v,i)=>Math.abs(v-product[i])));
          if (!start) start=child;
          else if (anchor==="j_upperwing_a_l") delta=Math.max(delta,...Array.from(child,(v,i)=>Math.abs(v-start[i])));
          if(anchor==="n_mount" && time===.3) await window.captureRider?.();
        }
      }
      // Two copies of each asset, plus a fourth level mounted on the first
      // weapon. Reversing declarations must not change the direction of evaluation.
      const translate=x=>new DOMMatrix().translate(x,0,0).toFloat32Array();
      const copies=["A","B"].flatMap((side,i)=>entities.map(n=>({...n,id:n.id+side,
        ...(n.id==="mount"?{transform:translate(i?2:-2),motion:{time:i*.5,paused:!!i}}:{}),
        ...(n.id==="rider"?{motion:{...m.tryOn.motion,paused:!!i}}:{})})));
      const tag={id:"tag",asset:{kind:"mesh",model:sword.owner}};
      const links=["A","B"].flatMap(s=>bind("n_mount").map(e=>({...e,parent:e.parent+s,child:e.child+s})));
      await vp.loadScene({entities:[tag,...copies.reverse()],attachments:[...links,{kind:"origin",parent:"bladeA",child:"tag",offset:translate(.37)}]},{source});
      vp.pause();
      const sample=async t=>{
        const next=new Promise(r=>vp.addEventListener("standalonetimeupdate",r,{once:true}));
        vp.seek(t);await next;
        return Promise.all([["mountA","j_upperwing_a_l"],["mountB","j_upperwing_a_l"],["bladeA"],["tag"],["bladeB"],["riderB","n_buki_r"]].map(([id,bone])=>vp.entityWorld(id,bone)));
      };
      const x=await sample(.1),y=await sample(.8);
      const diff=(a,b)=>Math.max(...Array.from(a,(v,i)=>Math.abs(v-b[i])));
      const chainError=diff(y[3],new DOMMatrix(y[2]).multiply(new DOMMatrix(translate(.37))).toFloat32Array());
      if(diff(x[0],y[0])<1e-4 || diff(x[1],y[1])>1e-6 || diff(y[4],y[5])>1e-5 || chainError>1e-5 ||
        Math.abs(y[2][12]-y[4][12])<3) throw Error("instance isolation / fourth-level attachment failed");
      if(window.captureRider)await window.captureRider();
      await vp.setAttachment("riderA",{parent:"mountB",anchor:"n_mount",offset});
      const moved=await vp.entityWorld("tag");
      if(diff(moved,y[3])<1 || diff(moved,new DOMMatrix(await vp.entityWorld("bladeA")).multiply(new DOMMatrix(translate(.37))).toFloat32Array())>1e-5)throw Error("reparent lost descendants");
      await vp.setAttachment("mountB",{kind:"origin",parent:"tag"}).then(()=>{throw Error("accepted cycle")},()=>{});
      await vp.setAttachment("tag",null);
      if(diff(moved,await vp.entityWorld("tag"))>1e-6)throw Error("detach changed world pose");
      // An action targets the second rider, on the same graph as static gear.
      const action=await read("actions/23363"),{files:actionFiles,...program}=action.bundle;
      const actionSource=legacySceneSource(new Map([[mount.owner,mount.files],[character.sklb,{...files,...mount.files}],
        [sword.owner,sword.files],[program.entry,actionFiles]]),createObjectLoader());
      const selector=action.preview.bindings[1].target;
      await vp.loadScene({entities:copies,attachments:links,actions:[{id:"perform",target:"riderB",endpoints:[{target:selector,entity:"riderA"}],program,preview:action.preview}],
        initial:{action:"perform"}},{source:actionSource});
      vp.pause();
      const at=async t=>{
        const next=new Promise(r=>vp.addEventListener("timeupdate",function wait(e){
          if(e.detail.currentTime>=t-.02){vp.removeEventListener("timeupdate",wait);r();}
        }));
        vp.seek(t);await next;
        // A completed native frame, rather than the optimistic transport event.
        await new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)));
        for(let i=0;i<120;i++){
          const p=await vp.entityState("@timeline/riderB/c198-0");
          if(p.visible===(t>=20/30))return p;
          await new Promise(r=>requestAnimationFrame(r));
        }
        throw Error("timed prop did not follow action window");
      };
      await at(0);const prop=await at(1);
      const binding=program.props[0].attachmentBySkeleton[character.sklb];
      if(binding.anchor!=="j_sebo_c" || diff(prop.world,new DOMMatrix(await vp.entityWorld("riderB",binding.anchor)).multiply(new DOMMatrix(binding.offset)).toFloat32Array())>1e-5)throw Error("C198 missed the actor-specific ATCH frame");
      await at(0);
      // Start the same program on A while B is live; each has its own C010,
      // C012 playback and timed prop. Seeking or stopping B must not reset A.
      const two={entities:copies,attachments:links,actions:[{id:"same",program,preview:action.preview}],
        initial:{entityActions:{riderA:"same",riderB:"same"}}};
      await vp.loadScene(two,{source:actionSource});vp.pause();
      await vp.seekEntityAction("riderA",1.25);
      await vp.seekEntityAction("riderB",.2);
      const pA=await vp.entityState("@timeline/riderA/c198-0"),pB=await vp.entityState("@timeline/riderB/c198-0");
      if(!pA.visible||pB.visible)throw Error("shared action or C198 clock");
      await vp.selectEntityAction("riderB",null);
      if(Math.abs((await vp.entityState("riderA")).actionTime-1.25)>.02)throw Error("stopping B reset A");
      const nav=await read("actions/52290"),{files:navFiles,...navProgram}=nav.bundle;
      const navSource=legacySceneSource(new Map([[character.sklb,files],[navProgram.entry,navFiles]]),createObjectLoader());
      await vp.loadScene({entities:[{id:"map-reader",asset:{kind:"actor",...character}}],actions:[{id:"navigate",target:"map-reader",program:navProgram,preview:nav.preview}],initial:{action:"navigate"}},{source:navSource});
      vp.pause();await vp.seekEntityAction("map-reader",6);
      for(const [i,p] of navProgram.props.entries()){
        const binding=p.attachmentBySkeleton[character.sklb], instance=await vp.entityState(`@timeline/map-reader/c198-${i}`);
        if(binding.anchor!==({1969:"n_buki_l",1970:"n_buki_r"})[p.modelId] || !instance.visible ||
          diff(instance.world,new DOMMatrix(await vp.entityWorld("map-reader",binding.anchor)).multiply(new DOMMatrix(binding.offset)).toFloat32Array())>1e-5)
          throw Error("map/compass did not use their two authored ATCH rows");
      }
      const invalid=await vp.loadScene({entities,attachments:bind("absent-bone-for-test")},{source})
        .then(()=>false,e=>e.message.includes("absent-bone-for-test"));
      vp.dispose();return {maximumError,delta,invalid,runtimeErrors};
    });
    console.log(result);
    assert.ok(result.maximumError<1e-4);assert.ok(result.delta>1e-4);
    assert.equal(result.invalid,true);assert.deepEqual([...errors,...result.runtimeErrors],[]);
  } finally {await browser.close();}
})().catch(e=>{console.error(e);process.exitCode=1});
