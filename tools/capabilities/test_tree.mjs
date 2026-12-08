import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import {
  buildSearchIndex,
  filterModules,
  primaryVerification,
} from "../../docs/_components/capabilities/view/tree.js";

const dataPath = path.resolve(
  import.meta.dirname,
  "../../docs/capabilities-data.json",
);
const data = JSON.parse(fs.readFileSync(dataPath, "utf8"));

test("primaryVerification selects highest verification depth", () => {
  assert.equal(primaryVerification(["源码核对", "单元测试"]), "单元测试");
  assert.equal(
    primaryVerification(["源码核对", "GPU 渲染", "CPU 装配"]),
    "GPU 渲染",
  );
  assert.equal(
    primaryVerification(["源码核对", "实机对照", "GPU 渲染"]),
    "实机对照",
  );
  assert.equal(primaryVerification([]), "");
});

test("filterModules returns full totals when unfiltered", () => {
  const res = filterModules(data);
  assert.equal(res.active, false);
  assert.equal(res.matchedTotals.total, data.counts.total);
  assert.equal(res.modules.length, data.modules.length);
});

test("gaps filter keeps only partial and missing items", () => {
  const res = filterModules(data, { filterMode: "gaps" });
  assert.equal(res.active, true);
  assert.equal(res.matchedTotals.supported, 0);
  assert.equal(res.matchedTotals.investigate, 0);
  assert.equal(
    res.matchedTotals.total,
    data.counts.partial + data.counts.missing,
  );
});

test("multi-token search narrows by name, gap, SHPK, and code path", () => {
  const searchIndex = buildSearchIndex(data);
  const cube = filterModules(data, { query: "crystal cube", searchIndex });
  assert.equal(cube.active, true);
  assert.ok(cube.matchedTotals.total >= 1);
  assert.ok(
    cube.modules.some((m) =>
      m.groups.some((g) => g.items.some((i) => i.id === "material.shpk.crystal")),
    ),
  );

  const volume = filterModules(data, { query: "volume 3d", searchIndex });
  assert.equal(volume.matchedTotals.total, 1);
  assert.equal(volume.modules[0].groups[0].items[0].id, "data.tex_layouts");
});

test("empty search match produces empty modules list", () => {
  const res = filterModules(data, { query: "nonexistent-capability-xyz" });
  assert.equal(res.active, true);
  assert.equal(res.matchedTotals.total, 0);
  assert.deepEqual(res.modules, []);
});
