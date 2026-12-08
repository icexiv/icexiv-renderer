// node tools/check-model-lod.cjs <wasm-bindgen + viewport JS directory> <item manifests and cas>
const { chromium } = require("playwright");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const http = require("node:http");
const path = require("node:path");
const { once } = require("node:events");

async function main(pkg, inputs) {
  const ids = [100, 6475, 48143, 24624];
  const manifests = new Map(
    ids.map((id) => [
      id,
      JSON.parse(fs.readFileSync(path.join(inputs, `item-${id}.json`))),
    ]),
  );
  const server = http.createServer((req, res) => {
    const url = new URL(req.url, "http://localhost").pathname;
    if (url === "/") {
      res.setHeader("Content-Type", "text/html");
      return res.end(
        '<icexiv-viewport style="display:block;width:384px;height:384px"></icexiv-viewport><script type="module" src="/icexiv-viewport.js"></script>',
      );
    }
    const match = /^\/game\/(\d+)\/(.+)$/.exec(url);
    const hash = match && manifests.get(Number(match[1]))?.files[match[2]];
    const file = hash
      ? path.join(inputs, "cas", hash.slice(0, 2), hash.slice(2))
      : /^\/[\w.-]+\.(js|wasm)$/.test(url) &&
        path.join(pkg, path.basename(url));
    if (!file || !fs.existsSync(file)) {
      res.writeHead(404);
      return res.end();
    }
    res.setHeader(
      "Content-Type",
      url.endsWith(".js")
        ? "text/javascript"
        : url.endsWith(".wasm")
          ? "application/wasm"
          : "application/octet-stream",
    );
    fs.createReadStream(file).pipe(res);
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  let browser;
  try {
    browser = await chromium.launch({
      headless: false,
      executablePath: process.env.CHROMIUM || "chromium",
      args: [
        "--ozone-platform=x11",
        "--enable-unsafe-webgpu",
        "--enable-features=Vulkan",
        "--use-angle=vulkan",
        "--disable-vulkan-surface",
        "--ignore-gpu-blocklist",
        "--no-sandbox",
      ],
    });
    const page = await browser.newPage();
    // Read the actual last indexed pass in the worker. No production diagnostics
    // or scene JSON are involved in this observation.
    await page.exposeFunction("lodDraws", async () => {
      const worker = page
        .workers()
        .find((w) => w.url().includes("effect-worker"));
      return worker.evaluate(() => {
        if (!self.observedDraws) {
          self.observedDraws = [];
          const passes = new WeakMap();
          const original = GPURenderPassEncoder.prototype.drawIndexed;
          GPURenderPassEncoder.prototype.drawIndexed = function (
            count,
            instances,
            first = 0,
            ...rest
          ) {
            const draws = passes.get(this) || [];
            passes.set(this, draws);
            draws.push([first, count]);
            self.observedDraws = draws;
            return original.call(this, count, instances, first, ...rest);
          };
        }
        return self.observedDraws;
      });
    });
    const errors = [];
    page.on("pageerror", (e) => errors.push(e.message));
    await page.goto(`http://127.0.0.1:${server.address().port}`);
    for (const [id, manifest] of manifests) {
      const run = await page.evaluate(
        async ({ id, asset }) => {
          await customElements.whenDefined("icexiv-viewport");
          const v = document.querySelector("icexiv-viewport");
          v.style.width = "384px";
          const source = {
            async read(path) {
              const r = await fetch(`/game/${id}/${path}`);
              if (!r.ok) throw new DOMException(path, "NotFoundError");
              return new Uint8Array(await r.arrayBuffer());
            },
          };
          await v.loadScene({ entities: [{ id: "model", asset }] }, { source });
          v.pause();
          await window.lodDraws();
          const frames = [];
          const views =
            id === 100
              ? [
                  [1, 384],
                  [0.35, 180],
                  [0.35, 96],
                ]
              : id === 24624
                ? [
                    [1, 384],
                    [0.56, 384],
                    [0.35, 384],
                  ]
                : [[1, 384]];
          for (const [zoom, width] of views) {
            v.style.width = width + "px";
            Object.assign(v.shadowRoot.querySelector("canvas").style, {
              width: width + "px",
              height: "384px",
            });
            await v.setCamera({ yaw: 0.65, pitch: 0.2, zoom, pan: [0, 0] });
            for (const setting of [0, 1, 2, "auto"]) {
              await v.setRenderSetting("modelLod", setting);
              if ((await v.getRenderSetting("modelLod")) !== setting)
                throw Error("setting readback");
              const blob = await v.captureScreenshot({ type: "image/png" });
              const hash = await crypto.subtle.digest(
                "SHA-256",
                await blob.arrayBuffer(),
              );
              frames.push({
                zoom,
                width,
                setting,
                draws: await window.lodDraws(),
                pngSha256: Array.from(new Uint8Array(hash), (b) =>
                  b.toString(16).padStart(2, "0"),
                ).join(""),
              });
            }
          }
          const { loaded, workerActive, lastError, deviceLoss, gpu } =
            await v.getDiagnostics();
          return {
            id,
            loaded,
            workerActive,
            lastError,
            deviceLoss,
            gpu,
            frames,
          };
        },
        { id, asset: manifest.standalone },
      );
      console.log(JSON.stringify(run));
      assert.ok(
        run.loaded &&
          run.workerActive &&
          run.gpu &&
          !run.lastError &&
          !run.deviceLoss,
      );
      assert.equal(run.gpu.panics?.length || 0, 0);
      assert.equal(run.gpu.uncapturedErrors?.length || 0, 0);
      const hashes = run.frames.map((f) => f.pngSha256);
      if (id === 48143) {
        assert.notEqual(hashes[0], hashes[1]);
        assert.equal(hashes[1], hashes[2]);
        assert.deepEqual(run.frames[2].draws, run.frames[1].draws);
        assert.deepEqual(run.frames[3].draws, run.frames[0].draws);
      }
      if (id === 6475) {
        assert.equal(new Set(hashes).size, 1);
        for (const frame of run.frames)
          assert.deepEqual(frame.draws, run.frames[0].draws);
      }
      if (id === 100 || id === 24624) {
        assert.notEqual(hashes[0], hashes[2]);
        assert.equal(hashes[3], hashes[0]);
        assert.equal(hashes[7], hashes[5]);
        assert.equal(hashes[11], hashes[10]);
        for (const [view, expected] of [0, 1, 2].entries()) {
          const controls = run.frames
            .slice(view * 4, view * 4 + 3)
            .map((f) => f.draws);
          assert.equal(
            new Set(controls.map((draws) => JSON.stringify(draws))).size,
            3,
          );
          assert.deepEqual(run.frames[view * 4 + 3].draws, controls[expected]);
        }
      }
    }
    assert.deepEqual(errors, []);
  } finally {
    await browser?.close();
    server.close();
  }
}
main(...process.argv.slice(2)).catch((e) => {
  console.error(e);
  process.exitCode = 1;
});
