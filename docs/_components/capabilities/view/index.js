import styles from "./style.js";
import {
  PARITY_META,
  PARITY_ORDER,
  STATUS_META,
  STATUS_ORDER,
  buildSearchIndex,
  filterModules,
  primaryVerification,
} from "./tree.js";

function el(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

function makeBar(counts, mini = false) {
  const bar = el("div", mini ? "bar mini" : "bar");
  bar.setAttribute("aria-hidden", "true");
  const total = counts.total || 1;
  for (const status of STATUS_ORDER) {
    const value = counts[status] || 0;
    if (value <= 0) continue;
    const seg = el("span", `bar-seg ${status}`);
    seg.style.width = `${(value / total) * 100}%`;
    bar.append(seg);
  }
  return bar;
}

function makeParityBar(parityCounts) {
  const bar = el("div", "bar mini");
  bar.setAttribute("aria-hidden", "true");
  const total = parityCounts?.total || 1;
  for (const parity of PARITY_ORDER) {
    const value = parityCounts?.[parity] || 0;
    if (value <= 0) continue;
    const seg = el("span", `bar-seg parity-${PARITY_META[parity].tone}`);
    seg.style.width = `${(value / total) * 100}%`;
    bar.append(seg);
  }
  return bar;
}

function makeCounts(counts) {
  const wrap = el("span", "counts");
  for (const status of STATUS_ORDER) {
    const value = counts[status] || 0;
    if (value <= 0) continue;
    const item = el("span", `cnt ${status}`);
    item.append(
      el("span", `dot ${status}`),
      document.createTextNode(`${STATUS_META[status].shortLabel} ${value}`),
    );
    wrap.append(item);
  }
  return wrap;
}

function makeParityBadge(parity, isSupported = false) {
  const meta = PARITY_META[parity];
  if (!meta) return null;
  const isRisk = isSupported && parity === "runtime-only";
  const label = isRisk ? `${meta.shortLabel}·待核` : meta.shortLabel;
  const cls = isRisk ? `ptag parity-${meta.tone} is-risk` : `ptag parity-${meta.tone}`;
  const badge = el("span", cls, label);
  badge.title = meta.description;
  return badge;
}

export default class CapabilityDashboard extends HTMLElement {
  #root = this.attachShadow({ mode: "open" });
  #data = null;
  #searchIndex = null;
  #filterMode = "all";
  #parityFilter = "all";
  #query = "";
  #openModules = new Set();
  #openGroups = new Set();
  #openLeaves = new Set();
  #request = null;

  async connectedCallback() {
    this.#root.innerHTML = `<style>${styles}</style><div class="loading" role="status">正在加载能力覆盖统计…</div>`;
    const controller = new AbortController();
    this.#request = controller;

    try {
      const sourceAttr = this.getAttribute("notist-source");
      const url = new URL(sourceAttr, this.baseURI);
      const response = await fetch(url, { signal: controller.signal });
      if (!response.ok) throw new Error(`HTTP ${response.status}`);
      const data = await response.json();
      if (controller.signal.aborted) return;

      this.#data = data;
      this.#searchIndex = buildSearchIndex(data);

      for (const mod of data.modules) {
        this.#openModules.add(mod.id);
        for (const grp of mod.groups) {
          this.#openGroups.add(grp.id);
        }
      }

      const params = new URLSearchParams(location.search);
      const statusParam = params.get("status");
      if (statusParam && ["all", "gaps", ...STATUS_ORDER].includes(statusParam)) {
        this.#filterMode = statusParam;
      }
      const parityParam = params.get("parity");
      if (parityParam && ["all", ...PARITY_ORDER].includes(parityParam)) {
        this.#parityFilter = parityParam;
      }
      const qParam = params.get("q");
      if (qParam) {
        this.#query = qParam;
      }

      this.#renderShell();
      this.#renderDynamic();
    } catch (err) {
      if (!controller.signal.aborted) {
        this.#root.innerHTML = `<style>${styles}</style><div class="loading" role="alert">能力覆盖数据加载失败：${err.message}</div>`;
      }
    }
  }

  disconnectedCallback() {
    this.#request?.abort();
  }

  #renderShell() {
    const data = this.#data;
    const c = data.counts;
    const sp = data.supportedParityCounts ?? {
      "assembly-verified": 0,
      "visual-verified": 0,
      "runtime-only": 0,
      total: 0,
    };
    const ap = data.parityCounts ?? sp;
    const gapsCount = (c.partial || 0) + (c.missing || 0);

    const frag = document.createDocumentFragment();
    frag.append(el("style", "", styles));

    // 1. Hero Overview
    const hero = el("section", "hero");
    const head = el("div", "hero-head");
    const metric = el("div", "hero-metric");
    metric.append(
      el("span", "hero-label", "已完整支持"),
      el("span", "hero-value", `${c.supported} / ${c.total}`),
      el("span", "hero-rate", `（${c.supportedRate}%）`),
    );
    const metaText = `${data.baseline.gameVersion} · renderer ${data.baseline.rendererVersion} · icexiv-data ${data.baseline.dataCrateRev}`;
    head.append(metric, el("span", "hero-meta", metaText));
    hero.append(head, makeBar(c, false));

    const kpiGrid = el("div", "kpi-grid");
    for (const status of STATUS_ORDER) {
      const btn = el("button", `kpi ${status}`);
      btn.type = "button";
      btn.dataset.status = status;
      btn.setAttribute("aria-pressed", String(this.#filterMode === status));
      const top = el("span", "kpi-top");
      top.append(
        el("span", `dot ${status}`),
        document.createTextNode(STATUS_META[status].label),
      );
      btn.append(top, el("span", "kpi-num", String(c[status] || 0)));
      btn.addEventListener("click", () => {
        this.#filterMode = this.#filterMode === status ? "all" : status;
        this.#syncFilterUI();
        this.#renderDynamic();
      });
      kpiGrid.append(btn);
    }
    hero.append(kpiGrid);

    if (ap.total > 0) {
      const overview = el("div", "parity-head parity-overview");
      const verified = ap["assembly-verified"] + ap["visual-verified"];
      overview.append(
        el("span", "parity-title", `全库已实证 ${verified}/${ap.total}`),
        el(
          "span",
          "parity-summary",
          PARITY_ORDER.map((id) => `${PARITY_META[id].shortLabel} ${ap[id]}`).join(" · "),
        ),
      );
      hero.append(overview);
    }

    if (sp.total > 0) {
      const parityPanel = el("div", "parity-panel");
      const pHead = el("div", "parity-head");
      const verifiedCount =
        (sp["assembly-verified"] || 0) + (sp["visual-verified"] || 0);
      const verifiedRate = Math.round((verifiedCount / sp.total) * 1000) / 10;
      pHead.append(
        el("span", "parity-title", "防虚绿核对进度（完整支持绿项）"),
        el(
          "span",
          "parity-summary",
          `已实证 ${verifiedCount}/${sp.total}（${verifiedRate}%）· 点击可直达排查`,
        ),
      );

      const pBtns = el("div", "parity-tiles");
      for (const parity of PARITY_ORDER) {
        const meta = PARITY_META[parity];
        const count = sp[parity] || 0;
        const btn = el("button", `parity-tile parity-${meta.tone}`);
        btn.type = "button";
        btn.dataset.supportedParity = parity;
        btn.setAttribute(
          "aria-pressed",
          String(
            this.#filterMode === "supported" && this.#parityFilter === parity,
          ),
        );
        btn.title = meta.description;
        const left = el("span", "parity-tile-label");
        left.append(
          el("span", `dot parity-${meta.tone}`),
          document.createTextNode(meta.label),
        );
        btn.append(left, el("span", "parity-tile-num", String(count)));
        btn.addEventListener("click", () => {
          const isActive =
            this.#filterMode === "supported" && this.#parityFilter === parity;
          if (isActive) {
            this.#filterMode = "all";
            this.#parityFilter = "all";
          } else {
            this.#filterMode = "supported";
            this.#parityFilter = parity;
          }
          this.#syncFilterUI();
          this.#renderDynamic();
        });
        pBtns.append(btn);
      }
      parityPanel.append(pHead, makeParityBar(sp), pBtns);
      hero.append(parityPanel);
    }

    if (data.baseline.itemAuditSummary) {
      hero.append(
        el("div", "audit-strip", `参考基线：${data.baseline.itemAuditSummary}`),
      );
    }
    frag.append(hero);

    // 2. Module Overview Strip
    frag.append(el("div", "section-title", "一级模块进度总览（点击跳转并展开）"));
    const modGrid = el("div", "mod-grid");
    for (const mod of data.modules) {
      const mc = mod.counts;
      const card = el("button", "mod-card");
      card.type = "button";
      const ch = el("div", "mod-card-head");
      const ratio = el("span", "mod-card-ratio");
      const strong = el("strong", "", String(mc.supported));
      ratio.append(
        strong,
        document.createTextNode(` / ${mc.total} (${mc.supportedRate}%)`),
      );
      ch.append(el("span", "mod-card-name", mod.name), ratio);
      card.append(ch, makeBar(mc, true), makeCounts(mc));
      card.addEventListener("click", () => this.#jumpToModule(mod.id));
      modGrid.append(card);
    }
    frag.append(modGrid);

    // 3. Controls & Filters
    const controls = el("div", "controls");
    const pills = el("div", "filter-pills");
    const filterDefs = [
      { id: "all", label: "全部", count: c.total },
      { id: "gaps", label: "仅看缺口", count: gapsCount },
      { id: "supported", label: "完整支持", count: c.supported, tone: "supported" },
      { id: "partial", label: "部分支持", count: c.partial, tone: "partial" },
      { id: "missing", label: "待实现", count: c.missing, tone: "missing" },
      { id: "investigate", label: "待调研", count: c.investigate, tone: "investigate" },
    ];

    for (const def of filterDefs) {
      const btn = el("button", def.tone ? `pill ${def.tone}` : "pill");
      btn.type = "button";
      btn.dataset.filter = def.id;
      btn.setAttribute("aria-pressed", String(this.#filterMode === def.id));
      if (def.tone) btn.append(el("span", `dot ${def.tone}`));
      btn.append(
        document.createTextNode(def.label),
        el("span", "pill-count", String(def.count)),
      );
      btn.addEventListener("click", () => {
        this.#filterMode = def.id;
        this.#syncFilterUI();
        this.#renderDynamic();
      });
      pills.append(btn);
    }
    controls.append(pills);

    // 3b. Parity Filter Pills
    const parityPills = el("div", "filter-pills parity-pills");
    const parityDefs = [
      { id: "all", label: "全部核对深度", count: ap.total },
      ...PARITY_ORDER.map((id) => ({
        id,
        label: PARITY_META[id].shortLabel,
        count: ap[id] || 0,
        tone: `parity-${PARITY_META[id].tone}`,
      })),
    ];
    for (const def of parityDefs) {
      const btn = el(
        "button",
        def.tone ? `pill parity-pill ${def.tone}` : "pill parity-pill",
      );
      btn.type = "button";
      btn.dataset.parity = def.id;
      btn.setAttribute("aria-pressed", String(this.#parityFilter === def.id));
      if (def.tone) btn.append(el("span", `dot ${def.tone}`));
      btn.append(
        document.createTextNode(def.label),
        el("span", "pill-count", String(def.count)),
      );
      btn.addEventListener("click", () => {
        this.#parityFilter = def.id;
        this.#syncFilterUI();
        this.#renderDynamic();
      });
      parityPills.append(btn);
    }
    controls.append(parityPills);

    const searchRow = el("div", "search-row");
    const input = el("input", "search-input");
    input.id = "search";
    input.type = "search";
    input.placeholder = "搜索能力名、契约、测试名、缺陷号（如 #10/#11）、SHPK 或源码路径…";
    input.value = this.#query;
    input.addEventListener("input", () => {
      this.#query = input.value;
      this.#renderDynamic();
    });

    const expandBtn = el("button", "action-btn", "全部展开");
    expandBtn.type = "button";
    expandBtn.addEventListener("click", () => this.#setAllOpen(true));

    const collapseBtn = el("button", "action-btn", "全部折叠");
    collapseBtn.type = "button";
    collapseBtn.addEventListener("click", () => this.#setAllOpen(false));

    const resetBtn = el("button", "action-btn", "清除筛选");
    resetBtn.type = "button";
    resetBtn.id = "reset";
    resetBtn.hidden = true;
    resetBtn.addEventListener("click", () => {
      this.#filterMode = "all";
      this.#parityFilter = "all";
      this.#query = "";
      input.value = "";
      this.#syncFilterUI();
      this.#renderDynamic();
    });

    searchRow.append(input, expandBtn, collapseBtn, resetBtn);
    controls.append(searchRow);
    frag.append(controls);

    // 4. Match status & Tree root
    const statusLine = el("div", "status-line");
    statusLine.id = "status-line";
    statusLine.setAttribute("role", "status");
    const tree = el("div", "tree");
    tree.id = "tree";

    frag.append(statusLine, tree);
    this.#root.replaceChildren(frag);
  }

  #syncFilterUI() {
    for (const btn of this.#root.querySelectorAll(".pill[data-filter]")) {
      btn.setAttribute(
        "aria-pressed",
        String(btn.dataset.filter === this.#filterMode),
      );
    }
    for (const btn of this.#root.querySelectorAll(".parity-pill[data-parity]")) {
      btn.setAttribute(
        "aria-pressed",
        String(btn.dataset.parity === this.#parityFilter),
      );
    }
    for (const kpi of this.#root.querySelectorAll(".kpi")) {
      kpi.setAttribute(
        "aria-pressed",
        String(kpi.dataset.status === this.#filterMode),
      );
    }
    for (const tile of this.#root.querySelectorAll(".parity-tile")) {
      tile.setAttribute(
        "aria-pressed",
        String(
          this.#filterMode === "supported" &&
            tile.dataset.supportedParity === this.#parityFilter,
        ),
      );
    }
  }

  #setAllOpen(open) {
    this.#openModules.clear();
    this.#openGroups.clear();
    this.#openLeaves.clear();
    if (open) {
      for (const mod of this.#data.modules) {
        this.#openModules.add(mod.id);
        for (const grp of mod.groups) {
          this.#openGroups.add(grp.id);
          for (const item of grp.items) {
            this.#openLeaves.add(item.id);
          }
        }
      }
    }
    this.#renderDynamic();
  }

  #jumpToModule(moduleId) {
    this.#openModules.add(moduleId);
    const mod = this.#data.modules.find((m) => m.id === moduleId);
    if (mod) {
      for (const grp of mod.groups) this.#openGroups.add(grp.id);
    }
    if (
      this.#filterMode !== "all" ||
      this.#parityFilter !== "all" ||
      this.#query.trim()
    ) {
      const target = this.#root.getElementById(`mod-${moduleId}`);
      if (!target) {
        this.#filterMode = "all";
        this.#parityFilter = "all";
        this.#query = "";
        const search = this.#root.getElementById("search");
        if (search) search.value = "";
        this.#syncFilterUI();
      }
    }
    this.#renderDynamic();
    const target = this.#root.getElementById(`mod-${moduleId}`);
    if (target) {
      target.scrollIntoView({ behavior: "smooth", block: "start" });
    }
  }

  #renderDynamic() {
    const result = filterModules(this.#data, {
      filterMode: this.#filterMode,
      parityFilter: this.#parityFilter,
      query: this.#query,
      searchIndex: this.#searchIndex,
    });

    const resetBtn = this.#root.getElementById("reset");
    if (resetBtn) resetBtn.hidden = !result.active;

    const statusLine = this.#root.getElementById("status-line");
    if (result.active) {
      const tags = [];
      if (this.#filterMode !== "all") {
        tags.push(
          this.#filterMode === "gaps"
            ? "仅看缺口"
            : (STATUS_META[this.#filterMode]?.label ?? this.#filterMode),
        );
      }
      if (this.#parityFilter !== "all") {
        tags.push(PARITY_META[this.#parityFilter]?.label ?? this.#parityFilter);
      }
      const suffix = tags.length > 0 ? `（${tags.join(" + ")}）` : "";
      statusLine.textContent = `当前筛选命中 ${result.matchedTotals.total} / ${this.#data.counts.total} 项能力${suffix}`;
    } else {
      statusLine.textContent = `共 ${this.#data.modules.length} 个一级模块、${this.#data.counts.total} 项能力（点击任意条目可展开核对深度、核心契约、回归测试与缺陷记录）`;
    }

    const tree = this.#root.getElementById("tree");
    tree.replaceChildren();

    if (result.modules.length === 0) {
      tree.append(
        el("div", "empty-state", "没有匹配的能力项，可清除筛选或更换关键词。"),
      );
      return;
    }

    for (const mod of result.modules) {
      tree.append(this.#renderModule(mod, result.active));
    }
  }

  #renderModule(mod, isFiltered) {
    const details = el("details", "mod");
    details.id = `mod-${mod.id}`;
    details.open = isFiltered || this.#openModules.has(mod.id);
    details.addEventListener("toggle", () => {
      if (!isFiltered) {
        if (details.open) this.#openModules.add(mod.id);
        else this.#openModules.delete(mod.id);
      }
    });

    const summary = el("summary");
    summary.append(el("span", "chev"));

    const body = el("div", "mod-summary-body");
    const titleRow = el("div", "mod-title-row");
    titleRow.append(el("span", "mod-title", mod.name));

    const right = el("div", "mod-right");
    const displayCounts = isFiltered ? mod.matchedCounts : mod.counts;
    const ratio = el("span", "ratio-pill");
    const ok = el("span", "ok", String(displayCounts.supported));
    ratio.append(ok, document.createTextNode(` / ${displayCounts.total}`));
    right.append(ratio, makeCounts(displayCounts));
    titleRow.append(right);

    body.append(titleRow, el("div", "mod-desc", mod.summary));
    summary.append(body);
    details.append(summary);

    const children = el("div", "mod-children");
    for (const grp of mod.groups) {
      children.append(this.#renderGroup(grp, isFiltered));
    }
    details.append(children);
    return details;
  }

  #renderGroup(grp, isFiltered) {
    const details = el("details", "grp");
    details.open = isFiltered || this.#openGroups.has(grp.id);
    details.addEventListener("toggle", () => {
      if (!isFiltered) {
        if (details.open) this.#openGroups.add(grp.id);
        else this.#openGroups.delete(grp.id);
      }
    });

    const summary = el("summary");
    summary.append(el("span", "chev"));

    const head = el("div", "grp-head");
    head.append(el("span", "grp-title", grp.name));

    const displayCounts = isFiltered ? grp.matchedCounts : grp.counts;
    const right = el("div", "mod-right");
    const ratio = el("span", "ratio-pill");
    ratio.append(
      el("span", "ok", String(displayCounts.supported)),
      document.createTextNode(` / ${displayCounts.total}`),
    );
    right.append(ratio, makeCounts(displayCounts));
    head.append(right);
    summary.append(head);
    details.append(summary);

    const children = el("div", "grp-children");
    for (const item of grp.items) {
      children.append(this.#renderLeaf(item));
    }
    details.append(children);
    return details;
  }

  #renderLeaf(item) {
    const details = el("details", "leaf");
    details.open = this.#openLeaves.has(item.id);
    details.addEventListener("toggle", () => {
      if (details.open) this.#openLeaves.add(item.id);
      else this.#openLeaves.delete(item.id);
    });

    const summary = el("summary");
    summary.append(el("span", "chev"));

    const row = el("div", "leaf-row");
    const top = el("div", "leaf-top");

    const main = el("div", "leaf-main");
    const badge = el("span", `badge ${item.status}`);
    badge.append(
      el("span", `dot ${item.status}`),
      document.createTextNode(STATUS_META[item.status].shortLabel),
    );
    main.append(badge, el("span", "leaf-name", item.name));
    top.append(main);

    const tags = el("div", "leaf-tags");
    const parityBadge = makeParityBadge(
      item.parity,
      item.status === "supported",
    );
    if (parityBadge) tags.append(parityBadge);
    const topVerify = primaryVerification(item.verification);
    if (topVerify) tags.append(el("span", "vtag", topVerify));
    top.append(tags);
    row.append(top);

    let subText = item.summary;
    let subClass = "leaf-sub";
    if (item.status === "partial" && item.gap) {
      subText = `差：${item.gap}`;
      subClass = "leaf-sub is-gap";
    } else if (item.status === "missing" && item.gap) {
      subText = `待实现：${item.gap}`;
      subClass = "leaf-sub is-missing";
    } else if (item.status === "investigate" && item.gap) {
      subText = `待调研：${item.gap}`;
      subClass = "leaf-sub is-investigate";
    }
    row.append(el("div", subClass, subText));

    summary.append(row);
    details.append(summary);

    // Expanded details panel
    const detail = el("div", "leaf-detail");
    detail.append(el("p", "detail-text", item.details));

    if (item.gap) {
      const box = el("p", `gap-box ${item.status}`);
      const label =
        item.status === "partial"
          ? "当前缺口："
          : item.status === "missing"
            ? "未实现范围："
            : item.status === "supported"
              ? "边界说明："
              : "待调研边界：";
      box.append(el("strong", "", label), document.createTextNode(item.gap));
      detail.append(box);
    }

    if (Array.isArray(item.contracts) && item.contracts.length > 0) {
      const cBox = el("div", "contracts-box");
      cBox.append(el("div", "sub-block-title", "核心语义契约"));
      const ul = el("ul", "contract-list");
      for (const c of item.contracts) {
        const li = el("li", `contract-item is-${c.status}`);
        const mark =
          c.status === "pass" ? "✓" : c.status === "gap" ? "✗" : "?";
        li.append(
          el("span", `contract-mark is-${c.status}`, mark),
          el("span", "contract-name", c.name),
        );
        if (c.test) {
          li.append(el("code", "code-chip test-chip", c.test));
        }
        ul.append(li);
      }
      cBox.append(ul);
      detail.append(cBox);
    }

    if (Array.isArray(item.knownIssues) && item.knownIssues.length > 0) {
      const iBox = el("div", "issues-box");
      iBox.append(el("div", "sub-block-title", "已知缺陷记录"));
      const ul = el("ul", "issue-list");
      for (const issue of item.knownIssues) {
        const li = el("li", `issue-item is-${issue.status}`);
        const stText = issue.status === "fixed" ? "已修复" : "未关闭";
        li.append(el("span", `issue-badge is-${issue.status}`, stText));
        if (issue.url) {
          const link = el("a", "issue-id doc-link", issue.id);
          link.href = issue.url;
          link.target = "_blank";
          link.rel = "noopener noreferrer";
          li.append(link);
        } else {
          li.append(el("code", "code-chip", issue.id));
        }
        li.append(el("span", "issue-summary", issue.summary));
        ul.append(li);
      }
      iBox.append(ul);
      detail.append(iBox);
    }

    const meta = el("div", "meta-grid");

    if (item.parity && PARITY_META[item.parity]) {
      const prow = el("div", "meta-row");
      prow.append(el("span", "meta-k", "对齐深度："));
      const pbadge = makeParityBadge(item.parity, item.status === "supported");
      if (pbadge) prow.append(pbadge);
      prow.append(el("span", "parity-desc", PARITY_META[item.parity].description));
      meta.append(prow);
    }

    if (Array.isArray(item.verification) && item.verification.length > 0) {
      const vrow = el("div", "meta-row");
      vrow.append(el("span", "meta-k", "验证深度："));
      for (const v of item.verification) {
        vrow.append(el("span", "vtag", v));
      }
      meta.append(vrow);
    }

    if (Array.isArray(item.tests) && item.tests.length > 0) {
      const trow = el("div", "meta-row");
      trow.append(el("span", "meta-k", "测试锚点："));
      for (const t of item.tests) {
        trow.append(el("code", "code-chip test-chip", t));
      }
      meta.append(trow);
    }

    if (item.coverage) {
      const crow = el("div", "meta-row");
      crow.append(el("span", "meta-k", "游戏覆盖面："), el("span", "", item.coverage));
      meta.append(crow);
    }

    if (Array.isArray(item.code) && item.code.length > 0) {
      const coderow = el("div", "meta-row");
      coderow.append(el("span", "meta-k", "代码位置："));
      for (const p of item.code) {
        coderow.append(el("code", "code-chip", p));
      }
      meta.append(coderow);
    }

    if (item.doc) {
      const drow = el("div", "meta-row");
      drow.append(el("span", "meta-k", "专项实证："));
      const a = el("a", "doc-link", "查看详细验证文档 →");
      a.href = item.doc;
      drow.append(a);
      meta.append(drow);
    }

    detail.append(meta);
    details.append(detail);
    return details;
  }
}
