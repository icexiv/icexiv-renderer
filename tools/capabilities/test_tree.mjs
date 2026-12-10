import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import {
  PARITY_ORDER,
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
  assert.equal(res.matchedParityTotals.total, data.parityCounts.total);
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

test("parityFilter isolates assembly-verified, visual-verified, and runtime-only items", () => {
  for (const parity of PARITY_ORDER) {
    const res = filterModules(data, { parityFilter: parity });
    assert.equal(res.active, true);
    assert.equal(res.matchedTotals.total, data.parityCounts[parity]);
    assert.equal(res.matchedParityTotals[parity], data.parityCounts[parity]);
    for (const mod of res.modules) {
      for (const grp of mod.groups) {
        for (const item of grp.items) {
          assert.equal(item.parity, parity);
        }
      }
    }
  }
});

test("supported filter combines with each parity, including the empty runtime-only group", () => {
  for (const parity of PARITY_ORDER) {
    const res = filterModules(data, {
      filterMode: "supported",
      parityFilter: parity,
    });
    assert.equal(res.active, true);
    assert.equal(
      res.matchedTotals.total,
      data.supportedParityCounts[parity],
    );
    assert.equal(res.matchedTotals.supported, res.matchedTotals.total);
    if (parity === "runtime-only") assert.deepEqual(res.modules, []);
    for (const mod of res.modules) {
      for (const grp of mod.groups) {
        for (const item of grp.items) {
          assert.equal(item.status, "supported");
          assert.equal(item.parity, parity);
        }
      }
    }
  }
});

test("multi-token search matches contracts, tests, knownIssues, and split characterlegacy node", () => {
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

  const issue10 = filterModules(data, { query: "icexiv-db#10", searchIndex });
  assert.ok(
    issue10.modules.some((m) =>
      m.groups.some((g) => g.items.some((i) => i.id === "assembly.imc_variant")),
    ),
  );

  const issue11 = filterModules(data, { query: "icexiv-db#11", searchIndex });
  assert.ok(
    issue11.modules.some((m) =>
      m.groups.some((g) =>
        g.items.some((i) => i.id === "material.shpk.characterlegacy"),
      ),
    ),
  );

  const testAnchor = filterModules(data, {
    query: "gpu_bitangent_skinning_rotates_tangent_normal_under_large_bone_rotation",
    searchIndex,
  });
  assert.ok(testAnchor.matchedTotals.total >= 1);
});

test("empty search match produces empty modules list", () => {
  const res = filterModules(data, { query: "nonexistent-capability-xyz" });
  assert.equal(res.active, true);
  assert.equal(res.matchedTotals.total, 0);
  assert.deepEqual(res.modules, []);
});
