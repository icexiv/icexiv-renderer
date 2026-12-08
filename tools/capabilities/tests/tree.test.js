import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { gunzipSync } from "node:zlib";
import { buildTree, countMatches, statuses, summarize } from "../../../docs/_components/capabilities/view/tree.js";

const data = JSON.parse(gunzipSync(readFileSync(new URL("../../../docs/renderer-capabilities.json.gz", import.meta.url))));
const { root, paths } = buildTree(data.rows);

test("canonical tree contains each inventory ID once, with reconstructible counts at every node", () => {
  const seen = new Set();
  function visit(group) {
    const counts = [0, 0, 0, 0];
    for (const row of group.rows) {
      assert.ok(!seen.has(row.id), row.id);
      seen.add(row.id);
      assert.equal(paths.get(row.id).at(-1), group);
      counts[statuses.indexOf(row.status)]++;
    }
    for (const child of group.children.values()) {
      visit(child).forEach((n, i) => counts[i] += n);
    }
    assert.deepEqual(group.counts, counts, group.name);
    return counts;
  }
  assert.deepEqual(visit(root), statuses.map((s) => data.statuses[s]));
  assert.deepEqual(seen, new Set(data.rows.map((r) => r.id)));
  assert.equal(seen.size, 2930);
  assert.throws(() => buildTree([data.rows[0], data.rows[0]]), /重复/);
});

test("uniform and mixed states distinguish unsupported and uninvestigated paths", () => {
  for (const [counts, state] of [
    [[3, 0, 0, 0], "完整"], [[0, 7, 0, 0], "部分"], [[0, 0, 4, 0], "缺失"],
    [[0, 0, 0, 2], "未知"], [[1, 2, 3, 4], "支持程度混合"], [[0, 0, 1, 6], "缺失与未知"],
  ]) assert.equal(summarize(counts), state);
});

test("matching an old deep link keeps its ancestor chain and full denominators", () => {
  const id = "review/lod";
  const matches = countMatches(paths, [id]);
  assert.deepEqual([...matches.keys()], paths.get(id));
  assert.ok([...matches.values()].every((n) => n === 1));
  assert.equal(root.counts.reduce((a, b) => a + b), data.rows.length);
  assert.equal(paths.get(id)[1].name, "模型与部件");
});

test("reserved values and uncharacterized TMB commands need evidence", () => {
  const reserve = data.rows.find((r) => r.id.startsWith("pack/type.Ptcl/") && r.title.includes("Reserve0"));
  assert.equal(reserve.status, "未知");
  assert.equal(data.rows.find((r) => r.id === "pack/opcode/C006").status, "未知");
  assert.equal(data.rows.find((r) => r.id === "review/lod").status, "部分");
});
