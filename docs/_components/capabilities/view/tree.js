export const STATUS_ORDER = ["supported", "partial", "missing", "investigate"];

export const STATUS_META = {
  supported: { label: "完整支持", shortLabel: "完整", tone: "supported" },
  partial: { label: "部分支持", shortLabel: "部分", tone: "partial" },
  missing: { label: "待实现", shortLabel: "待实现", tone: "missing" },
  investigate: { label: "待调研", shortLabel: "待调研", tone: "investigate" },
};

const VERIFICATION_RANK = new Map([
  ["源码核对", 1],
  ["单元测试", 2],
  ["CPU 装配", 3],
  ["GPU 渲染", 4],
  ["实机对照", 5],
]);

export function emptyCounts() {
  return {
    supported: 0,
    partial: 0,
    missing: 0,
    investigate: 0,
    total: 0,
  };
}

export function primaryVerification(levels) {
  if (!Array.isArray(levels) || levels.length === 0) return "";
  let best = levels[0];
  let bestRank = VERIFICATION_RANK.get(best) ?? 0;
  for (const level of levels) {
    const rank = VERIFICATION_RANK.get(level) ?? 0;
    if (rank >= bestRank) {
      best = level;
      bestRank = rank;
    }
  }
  return best;
}

export function buildSearchIndex(data) {
  const index = new Map();
  for (const mod of data.modules ?? []) {
    for (const grp of mod.groups ?? []) {
      for (const item of grp.items ?? []) {
        const parts = [
          item.id,
          item.name,
          item.summary,
          item.gap ?? "",
          item.details ?? "",
          item.coverage ?? "",
          ...(item.verification ?? []),
          ...(item.code ?? []),
          mod.name,
          grp.name,
          STATUS_META[item.status]?.label ?? item.status,
        ];
        index.set(item.id, parts.join(" ").toLowerCase());
      }
    }
  }
  return index;
}

export function matchesStatusFilter(status, filterMode) {
  if (!filterMode || filterMode === "all") return true;
  if (filterMode === "gaps") {
    return status === "partial" || status === "missing";
  }
  return status === filterMode;
}

export function filterModules(data, options = {}) {
  const { filterMode = "all", query = "", moduleId = "", searchIndex = null } = options;
  const idx = searchIndex ?? buildSearchIndex(data);
  const tokens = query
    .trim()
    .toLowerCase()
    .split(/\s+/)
    .filter(Boolean);
  const active = filterMode !== "all" || tokens.length > 0 || Boolean(moduleId);

  const matchedTotals = emptyCounts();
  const modules = [];

  for (const mod of data.modules ?? []) {
    if (moduleId && mod.id !== moduleId) continue;
    const modMatched = emptyCounts();
    const groups = [];

    for (const grp of mod.groups ?? []) {
      const grpMatched = emptyCounts();
      const items = [];

      for (const item of grp.items ?? []) {
        if (!matchesStatusFilter(item.status, filterMode)) continue;
        if (tokens.length > 0) {
          const hay = idx.get(item.id) ?? "";
          if (!tokens.every((token) => hay.includes(token))) continue;
        }
        items.push(item);
        grpMatched[item.status] += 1;
        grpMatched.total += 1;
      }

      if (items.length > 0) {
        for (const key of [...STATUS_ORDER, "total"]) {
          modMatched[key] += grpMatched[key];
        }
        groups.push({ ...grp, matchedCounts: grpMatched, items });
      }
    }

    if (groups.length > 0) {
      for (const key of [...STATUS_ORDER, "total"]) {
        matchedTotals[key] += modMatched[key];
      }
      modules.push({ ...mod, matchedCounts: modMatched, groups });
    }
  }

  return { active, matchedTotals, modules };
}
