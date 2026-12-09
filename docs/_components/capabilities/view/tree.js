export const STATUS_ORDER = ["supported", "partial", "missing", "investigate"];

export const STATUS_META = {
  supported: { label: "完整支持", shortLabel: "完整", tone: "supported" },
  partial: { label: "部分支持", shortLabel: "部分", tone: "partial" },
  missing: { label: "待实现", shortLabel: "待实现", tone: "missing" },
  investigate: { label: "待调研", shortLabel: "待调研", tone: "investigate" },
};

export const PARITY_ORDER = [
  "assembly-verified",
  "visual-verified",
  "runtime-only",
];

export const PARITY_META = {
  "assembly-verified": {
    label: "汇编/二进制核对",
    shortLabel: "汇编核对",
    tone: "assembly",
    description: "已逐项核对原包 SHPK DXBC 汇编、二进制表结构或全量资产扫描语义",
  },
  "visual-verified": {
    label: "GPU 视觉实证",
    shortLabel: "视觉实证",
    tone: "visual",
    description: "已完成真实原包样本 GPU 渲染对比实证，尚未逐指令核对游戏汇编",
  },
  "runtime-only": {
    label: "仅运行时待核对",
    shortLabel: "仅运行时",
    tone: "runtime",
    description: "仅验证可解析/可运行不报错，存在潜在虚绿风险，建议优先核对原包语义",
  },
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

export function emptyParityCounts() {
  return {
    "assembly-verified": 0,
    "visual-verified": 0,
    "runtime-only": 0,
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
        const parityInfo = PARITY_META[item.parity];
        const parts = [
          item.id,
          item.name,
          item.summary,
          item.gap ?? "",
          item.details ?? "",
          item.coverage ?? "",
          item.parity ?? "",
          parityInfo?.label ?? "",
          parityInfo?.shortLabel ?? "",
          ...(item.verification ?? []),
          ...(item.code ?? []),
          ...(item.tests ?? []),
          ...(item.contracts ?? []).flatMap((c) => [c.name, c.status, c.test ?? ""]),
          ...(item.knownIssues ?? []).flatMap((issue) => [
            issue.id,
            issue.summary,
            issue.status,
          ]),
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

export function matchesParityFilter(parity, parityFilter) {
  if (!parityFilter || parityFilter === "all") return true;
  return parity === parityFilter;
}

export function filterModules(data, options = {}) {
  const {
    filterMode = "all",
    parityFilter = "all",
    query = "",
    moduleId = "",
    searchIndex = null,
  } = options;
  const idx = searchIndex ?? buildSearchIndex(data);
  const tokens = query
    .trim()
    .toLowerCase()
    .split(/\s+/)
    .filter(Boolean);
  const active =
    filterMode !== "all" ||
    parityFilter !== "all" ||
    tokens.length > 0 ||
    Boolean(moduleId);

  const matchedTotals = emptyCounts();
  const matchedParityTotals = emptyParityCounts();
  const modules = [];

  for (const mod of data.modules ?? []) {
    if (moduleId && mod.id !== moduleId) continue;
    const modMatched = emptyCounts();
    const modParity = emptyParityCounts();
    const groups = [];

    for (const grp of mod.groups ?? []) {
      const grpMatched = emptyCounts();
      const grpParity = emptyParityCounts();
      const items = [];

      for (const item of grp.items ?? []) {
        if (!matchesStatusFilter(item.status, filterMode)) continue;
        if (!matchesParityFilter(item.parity, parityFilter)) continue;
        if (tokens.length > 0) {
          const hay = idx.get(item.id) ?? "";
          if (!tokens.every((token) => hay.includes(token))) continue;
        }
        items.push(item);
        grpMatched[item.status] += 1;
        grpMatched.total += 1;
        if (item.parity && grpParity[item.parity] !== undefined) {
          grpParity[item.parity] += 1;
          grpParity.total += 1;
        }
      }

      if (items.length > 0) {
        for (const key of [...STATUS_ORDER, "total"]) {
          modMatched[key] += grpMatched[key];
        }
        for (const key of [...PARITY_ORDER, "total"]) {
          modParity[key] += grpParity[key];
        }
        groups.push({
          ...grp,
          matchedCounts: grpMatched,
          matchedParityCounts: grpParity,
          items,
        });
      }
    }

    if (groups.length > 0) {
      for (const key of [...STATUS_ORDER, "total"]) {
        matchedTotals[key] += modMatched[key];
      }
      for (const key of [...PARITY_ORDER, "total"]) {
        matchedParityTotals[key] += modParity[key];
      }
      modules.push({
        ...mod,
        matchedCounts: modMatched,
        matchedParityCounts: modParity,
        groups,
      });
    }
  }

  return { active, matchedTotals, matchedParityTotals, modules };
}
