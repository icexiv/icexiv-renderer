// Run against a local DB site with real game assets and the local SDK installed.
// NODE_PATH may point at a separate Playwright installation.
const {chromium} = require("playwright");
const assert = require("node:assert/strict");
const origin = process.env.DB_URL || "http://127.0.0.1:8000";

(async () => {
  const browser = await chromium.launch({headless:false, executablePath:process.env.CHROMIUM || "chromium",
    args:["--ozone-platform=x11","--class=capture-chromium","--enable-unsafe-webgpu","--enable-features=Vulkan",
      "--use-angle=vulkan","--disable-vulkan-surface","--ignore-gpu-blocklist","--no-sandbox"]});
  try {
    for (const [item, mode] of [[2988,"tryon"],[2963,"tryon"],[44259,"animation"],[6513,"mesh"],[6020,"tryon"],
      [52259,"clip"],[24624,"passengers"],[10084,"appearance"],[28614,"appearance"],[23363,"action"],[51778,"tryon"]]) {
      const page = await browser.newPage();
      const errors = [];
      page.on("pageerror", e=>errors.push(e.message));
      await page.route("**/_notist/serve/client.js*",r=>r.abort());
      try {
        await page.goto(`${origin}/items/${item}.html`,{waitUntil:"domcontentloaded"});
        await page.getByRole("button",{name:mode==="action"?"查看动作":mode==="appearance"?"预览外观":"查看 3D 模型",exact:true}).click();
        await page.waitForFunction(() => {
          const vp=document.querySelector("icexiv-viewport");
          return vp && !document.querySelector(".preview-progress")?.checkVisibility() &&
            Object.hasOwn(vp.sceneControls.selected,"variants");
        },null,{timeout:45000});
        const vp=page.locator("icexiv-viewport");
        if (mode==="tryon") {
          await vp.evaluate(v=>window.initialPreview=v);
          await page.getByRole("button",{name:"试穿",exact:true}).click();
          if (item===2988) await page.locator(".preview-head select.action-race").selectOption("3");
          if (item===2963) {
            await page.locator(".action-race").selectOption("1");
            await page.locator("[data-gender='0']").click();
          }
          await page.waitForFunction(()=>[...document.querySelectorAll("[role=status]")].some(n=>/角色试穿预览|陆行鸟试装预览/.test(n.textContent)));
          assert.ok(await vp.evaluate(v=>v===window.initialPreview));
          if (item===2963 || item===51778) {
            assert.ok(await vp.evaluate(v=>v.sceneControls.resident));
            await vp.evaluate(v=>Promise.all(v.sceneControls.residents.map(({entity})=>v.setEntityResidentEnabled(entity,false))));
            assert.equal(await vp.evaluate(v=>v.residentEnabled),false);
          }
        } else if(mode==="passengers"){
          await page.getByRole("button",{name:"骑乘",exact:true}).click();
          await page.waitForFunction(()=>[...document.querySelectorAll("[role=status]")].some(n=>n.textContent==="骑乘预览"),null,{timeout:90000});
          await page.getByLabel("乘客 1",{exact:true}).selectOption("8-1");
          await page.waitForFunction(()=>Object.hasOwn(document.querySelector("icexiv-viewport").sceneControls.animations,"rider:1"),null,{timeout:90000});
          assert.ok(await vp.evaluate(async v=>(await v.entityState("rider:1")).visible));
        } else if (mode==="animation" || mode==="clip") {
          const playback=await vp.evaluate(v=>v.sceneControls.playback);
          assert.ok(playback?.clips.length);
          if (playback.clips.length>1) await vp.evaluate((v,clip)=>v.selectEntityAnimation(v.sceneControls.transport,clip),playback.clips[1].name);
          await vp.evaluate(v=>{v.pause();v.seek(v.duration/2)});
          assert.ok(await vp.evaluate(v=>v.currentTime>0 && v.paused));
          if (item===52259) {
            await page.getByRole("button",{name:"骑乘",exact:true}).click();
            await page.waitForFunction(()=>[...document.querySelectorAll("[role=status]")].some(n=>n.textContent==="骑乘预览"));
            const frames=await vp.evaluate(async v=>({parent:await v.entityWorld("item","n_mount"),child:await v.entityWorld("rider:0")}));
            // The rider retains its own size when MountCustomize scales the mount.
            assert.ok(Math.abs(frames.parent[12]-frames.child[12])<1e-5);
            assert.ok(Math.abs(frames.parent[13]-frames.child[13])<1e-5);
          }
        } else if (mode==="action") assert.ok(await vp.evaluate(v=>v.timeline.roots.length>=3));
        else if (mode==="appearance") {
          const extra=page.locator(".customize-extra");
          if (await extra.isVisible()) {
            await vp.evaluate(v=>v.addEventListener("scenechange",()=>window.appearanceUpdated=true,{once:true}));
            await extra.click();await page.waitForFunction(()=>window.appearanceUpdated===true);
          }
        }
        assert.deepEqual(errors,[]);
        console.log(`OK ${item}: ${mode}`);
      } catch (e) {throw Error(`${item}: ${e.message}\n${(await page.locator("body").innerText()).slice(-1200)}`);}
      finally {await page.close();}
    }
  } finally {await browser.close();}
})().catch(e=>{console.error(e);process.exitCode=1});
