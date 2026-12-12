// node tools/check-cloth.cjs <wasm-bindgen + viewport directory> <CLOTH_WEB_INPUT> <output>
const { chromium } = require("playwright");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const http = require("node:http");
const path = require("node:path");
const { once } = require("node:events");

function clearance(node, c) {
  const axis = c.end.map((v, i) => v - c.start[i]),
    p = node.position.map((v, i) => v - c.start[i]);
  const dot = (a, b) => a.reduce((r, v, i) => r + v * b[i], 0);
  const t = Math.max(
    0,
    Math.min(1, dot(p, axis) / Math.max(dot(axis, axis), 1e-12)),
  );
  return (
    Math.hypot(...p.map((v, i) => v - t * axis[i])) -
    node.localRadius -
    c.radius
  );
}

async function main(pkg, inputs, output) {
  const server = http.createServer((req, res) => {
    const url = new URL(req.url, "http://localhost").pathname;
    if (url === "/") {
      res.setHeader("Content-Type", "text/html");
      return res.end(
        '<link rel="icon" href="data:,"><icexiv-viewport style="display:block;width:512px;--viewport-height:512px"></icexiv-viewport><script type="module" src="/icexiv-viewport.js"></script>',
      );
    }
    const file = url.startsWith("/game/")
      ? path.join(inputs, url.slice(6))
      : /^\/[\w.-]+\.(js|wasm)$/.test(url) &&
        path.join(pkg, path.basename(url));
    if (!file || !fs.existsSync(file)) {
      res.writeHead(204);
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
    console.log(browser.version());
    for (const sample of ["cape", "tail"]) {
      const page = await browser.newPage();
      const errors = [];
      page.on("pageerror", (e) => errors.push(e.message));
      page.on("console", (msg) => {
        if (msg.type() === "error") errors.push(msg.text());
      });
      await page.goto("http://127.0.0.1:" + server.address().port);
      const frames = [];
      for (const enabled of [false, true]) {
        await page.evaluate(
          async ({ sample, enabled }) => {
            await customElements.whenDefined("icexiv-viewport");
            const v = (window.v = document.querySelector("icexiv-viewport"));
            const tail = sample === "tail",
              race = tail ? "0801" : "0201";
            const asset = {
              kind: "actor",
              customize: [
                tail ? 4 : 1,
                1,
                1,
                50,
                tail ? 7 : 1,
                1,
                1,
                ...Array(14).fill(0),
                50,
                0,
                0,
                0,
                0,
              ],
              equipment: tail
                ? []
                : [{ modelMain: "66158", equipSlotCategory: 4 }],
              sklb: `chara/human/c${race}/skeleton/base/b0001/skl_c${race}b0001.sklb`,
              pap: "chara/human/c0201/animation/a0001/bt_common/resident/idle.pap",
              record: "cbnm_id0",
            };
            const source = {
              async read(path) {
                const r = await fetch("/game/" + path);
                if (!r.ok || r.status === 204)
                  throw new DOMException(path, "NotFoundError");
                return new Uint8Array(await r.arrayBuffer());
              },
            };
            await v.loadScene(
              { entities: [{ id: "actor", asset }] },
              { source },
            );
            v.pause();
            v.seek(0);
            await v.setCamera({ yaw: 2.8, pitch: 0, zoom: 0.875, pan: [0, 0] });
            await v.setActorCloth("actor", enabled ? [0, 0, 0] : null);
            await v.stepScene();
          },
          { sample, enabled },
        );

        for (let frame = 0; frame < 4; frame++) {
          await page.evaluate(async (frame) => {
            for (let i = 1; i <= 12; i++) {
              const a = 0.85 * Math.sin((frame * 12 + i) / 10),
                c = Math.cos(a),
                s = Math.sin(a);
              await v.setAttachment("actor", null, [
                c,
                0,
                -s,
                0,
                0,
                1,
                0,
                0,
                s,
                0,
                c,
                0,
                0,
                0,
                0,
                1,
              ]);
              await v.stepScene();
            }
          }, frame);
          const { nodes, capsules } = await page.evaluate(() =>
            v.actorClothState("actor"),
          );
          if (enabled) {
            const tail = sample === "tail";
            const tracked = nodes.filter((n) =>
              n.bone.startsWith(tail ? "n_sippo" : "j_ex_top"),
            );
            const angle =
              (Math.max(...tracked.map((n) => n.angle)) * 180) / Math.PI;
            const bodies = tail
              ? capsules
              : capsules.filter((c) => Math.abs(c.radius - 0.115) < 1e-5);
            if (!tail) assert.equal(bodies.length, 1);
            const points = tracked.filter((n) =>
              tail ? n.bone !== "n_sippo_b" : n.bone.startsWith("j_ex_top_b"),
            );
            const gap = Math.min(
              ...points.flatMap((n) => bodies.map((c) => clearance(n, c))),
            );
            console.log(sample, frame, angle, gap);
            assert(
              angle > 0.1 &&
                angle < 100 &&
                Number.isFinite(gap) &&
                gap >= -1e-4,
            );
          } else {
            assert.equal(nodes.length + capsules.length, 0);
          }
          frames.push(
            await page.evaluate(async () => {
              const blob = await v.captureScreenshot({ type: "image/png" });
              return new Promise((resolve) => {
                const r = new FileReader();
                r.onload = () => resolve(r.result.split(",")[1]);
                r.readAsDataURL(blob);
              });
            }),
          );
        }
        const { gpu, deviceLoss, lastError } = await page.evaluate(() =>
          v.getDiagnostics(),
        );
        assert.equal(gpu.adapter.backend, "BrowserWebGpu");
        assert.deepEqual(gpu.uncapturedErrors, []);
        assert.deepEqual(gpu.panics, []);
        assert.equal(deviceLoss, null);
        assert.equal(lastError, null);
      }
      const result = await page.evaluate(async (frames) => {
        const c = document.createElement("canvas");
        c.width = 2048;
        c.height = 1024;
        const ctx = c.getContext("2d", { willReadFrequently: true }),
          counts = [];
        for (const [i, data] of frames.entries()) {
          const img = new Image();
          img.src = "data:image/png;base64," + data;
          await img.decode();
          if (img.width !== 512 || img.height !== 512)
            throw Error([img.width, img.height].join("x"));
          const x = (i % 4) * 512;
          ctx.drawImage(img, x, i < 4 ? 0 : 512);
          if (i < 4) continue;
          const a = ctx.getImageData(x, 0, 512, 512).data,
            b = ctx.getImageData(x, 512, 512, 512).data;
          let n = 0;
          for (let j = 0; j < a.length; j += 4)
            if (a[j] !== b[j] || a[j + 1] !== b[j + 1] || a[j + 2] !== b[j + 2])
              n++;
          counts.push(n);
        }
        return { counts, png: c.toDataURL().split(",")[1] };
      }, frames);
      console.log(sample, result.counts, errors);
      fs.writeFileSync(
        path.join(output, sample + "-web.png"),
        Buffer.from(result.png, "base64"),
      );
      assert.deepEqual(errors, []);
      assert(result.counts.every((n) => n > 200 && n < 100000));
      await page.close();
    }
  } finally {
    await browser?.close();
    server.close();
  }
}
main(...process.argv.slice(2)).catch((e) => {
  console.error(e);
  process.exitCode = 1;
});
