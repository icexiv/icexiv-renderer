import styles from "./style.js";
import {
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

function makeCounts(counts) {
  const wrap = el("span", "counts");
  for (const status of STATUS_ORDER) {
    const value = counts[status] || 0;
    if (value <= 0) continue;
    const item = el("span", `cnt ${status}`);
    item.append(el("span", `dot ${status}`), document.createTextNode(`${STATUS_META[status].shortLabel} ${value}`));
    wrap.append(item);
  }
  return wrap;
}

export default class CapabilityDashboard extends HTMLElement {
  #root = this.attachShadow({ mode: "open" });
  #data = null;
  #searchIndex = null;
  #filterMode = "all";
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

      // Default: open all modules and groups on first load so the hierarchy is scannable,
      // or collapse to modules only? Keep modules open and groups open so user sees the tree cleanly,
      // actually opening all modules (groups collapsed? No, opening modules + groups makes ~130 rows
      // easy to scan immediately, and user has 全部展开 / 全部折叠 right above!).
      // Better UX for mobile + desktop: start with modules expanded and groups expanded, leaves collapsed.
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
      top.append(el("span", `dot ${status}`), document.createTextNode(STATUS_META[status].label));
      btn.append(top, el("span", "kpi-num", String(c[status] || 0)));
      btn.addEventListener("click", () => {
        this.#filterMode = this.#filterMode === status ? "all" : status;
        this.#syncFilterUI();
        this.#renderDynamic();
      });
      kpiGrid.append(btn);
    }
    hero.append(kpiGrid);

    if (data.baseline.itemAuditSummary) {
      hero.append(el("div", "audit-strip", `参考基线：${data.baseline.itemAuditSummary}`));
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
      ratio.append(strong, document.createTextNode(` / ${mc.total} (${mc.supportedRate}%)`));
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

    const searchRow = el("div", "search-row");
    const input = el("input", "search-input");
    input.id = "search";
    input.type = "search";
    input.placeholder = "搜索能力名、缺口、格式、SHPK、AVFX 或源码路径…";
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
    for (const btn of this.#root.querySelectorAll(".pill")) {
      btn.setAttribute("aria-pressed", String(btn.dataset.filter === this.#filterMode));
    }
    for (const kpi of this.#root.querySelectorAll(".kpi")) {
      kpi.setAttribute("aria-pressed", String(kpi.dataset.status === this.#filterMode));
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
    if (this.#filterMode !== "all" || this.#query.trim()) {
      const target = this.#root.getElementById(`mod-${moduleId}`);
      if (!target) {
        this.#filterMode = "all";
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
      query: this.#query,
      searchIndex: this.#searchIndex,
    });

    const resetBtn = this.#root.getElementById("reset");
    if (resetBtn) resetBtn.hidden = !result.active;

    const statusLine = this.#root.getElementById("status-line");
    if (result.active) {
      statusLine.textContent = `当前筛选命中 ${result.matchedTotals.total} / ${this.#data.counts.total} 项能力`;
    } else {
      statusLine.textContent = `共 ${this.#data.modules.length} 个一级模块、${this.#data.counts.total} 项能力（点击任意条目可展开说明、代码路径与覆盖面）`;
    }

    const tree = this.#root.getElementById("tree");
    tree.replaceChildren();

    if (result.modules.length === 0) {
      tree.append(el("div", "empty-state", "没有匹配的能力项，可清除筛选或更换关键词。"));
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
    badge.append(el("span", `dot ${item.status}`), document.createTextNode(STATUS_META[item.status].shortLabel));
    main.append(badge, el("span", "leaf-name", item.name));
    top.append(main);

    const tags = el("div", "leaf-tags");
    const topVerify = primaryVerification(item.verification);
    if (topVerify) tags.append(el("span", "vtag", topVerify));
    top.append(tags);
    row.append(top);

    // Inline subtitle: immediately surface the plain-language gap for non-green items.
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
            : "待调研边界：";
      box.append(el("strong", "", label), document.createTextNode(item.gap));
      detail.append(box);
    }

    const meta = el("div", "meta-grid");

    if (Array.isArray(item.verification) && item.verification.length > 0) {
      const vrow = el("div", "meta-row");
      vrow.append(el("span", "meta-k", "验证深度："));
      for (const v of item.verification) {
        vrow.append(el("span", "vtag", v));
      }
      meta.append(vrow);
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
