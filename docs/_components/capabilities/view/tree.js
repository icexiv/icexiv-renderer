export const statuses = ["完整", "部分", "缺失", "未知"];
export const stageOrder = [
  "模型与部件", "材质", "动作", "AVFX", "骨架与蒙皮", "纹理", "绑定与模拟",
  "场景", "GPU 与输出", "入口", "依赖", "格式与版本",
];

export function summarize(counts) {
  const total = counts.reduce((sum, n) => sum + n, 0);
  if (!total) return "无记录";
  const uniform = counts.indexOf(total);
  if (uniform >= 0) return statuses[uniform];
  return counts[0] + counts[1] ? "支持程度混合" : "缺失与未知";
}

function branch(name) {
  return { name, counts: [0, 0, 0, 0], children: new Map(), rows: [] };
}

export function buildTree(rows) {
  const root = branch("能力总览");
  const paths = new Map();
  for (const row of rows) {
    if (paths.has(row.id)) throw Error("重复能力 ID · " + row.id);
    const status = statuses.indexOf(row.status);
    if (status < 0) throw Error("未知状态值 · " + row.status);
    let current = root;
    const path = [root];
    for (const name of [row.stage, ...row.groups]) {
      if (!current.children.has(name)) current.children.set(name, branch(name));
      current = current.children.get(name);
      path.push(current);
    }
    for (const group of path) group.counts[status]++;
    current.rows.push(row);
    paths.set(row.id, path);
  }
  root.children = new Map([...root.children].sort(
    ([a], [b]) => stageOrder.indexOf(a) - stageOrder.indexOf(b),
  ));
  return { root, paths };
}

export function countMatches(paths, ids) {
  const counts = new Map();
  for (const id of ids) {
    for (const group of paths.get(id)) counts.set(group, (counts.get(group) ?? 0) + 1);
  }
  return counts;
}
