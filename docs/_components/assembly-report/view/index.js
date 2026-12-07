import styles from "./style.js";

const statuses = {
  prepared: "完成 · 无提示",
  "prepared-with-notes": "完成 · 有提示",
  blocked: "装配中断",
  "no-preview": "无预览配方",
};
const routes = {
  weapon: "武器／盾牌", equipment: "防具／首饰", heldProp: "手持道具",
  mount: "坐骑", companion: "宠物", ornament: "时尚配饰", barding: "陆行鸟装甲",
  indoor: "室内家具", outdoor: "庭具", facewear: "面部配饰",
  outfit: "套装", customize: "发型／面妆", emote: "动作教材", none: "无配方",
};
const stages = {
  "db-recipe": "DB 配方", "db-metadata": "DB 元数据", "db-scene": "DB 场景构建",
  "scene-graph": "renderer 场景图", "object-loader": "物件加载器",
  "weapon-loader": "武器加载器", "weapon-bind-points": "武器挂点",
  "actor-loader": "角色加载器", "actor-pap": "角色 PAP",
  "actor-partial-sklb": "角色局部 SKLB", "actor-base-sklb": "角色基础 SKLB",
  "actor-equipment": "角色装备", "sklb-parse": "SKLB 解析", "sgb-load": "SGB 读取",
  "mdl-load": "MDL 加载", "object-pap": "物件 PAP",
  "db-action-missing": "DB 动作程序缺失", "db-action-mismatch": "DB 首选动作不匹配",
  "action-plan": "动作时间轴", "action-pap": "动作 PAP",
  "action-prop": "动作道具", "action-vfx": "动作 AVFX",
  "cpu-batches": "CPU 绘制批次", vfs: "VFS",
  "resident-vfx": "常驻 AVFX", mdl: "MDL", "mdl-parse": "MDL 解析",
  mtrl: "MTRL", "mtrl-parse": "MTRL 解析", sgb: "SGB", tex: "TEX", "tex-decode": "TEX 解码",
  "native-panic": "原生加载器异常", "wasm-trap": "WASM 运行异常", "audit-bridge": "审计接口", request: "审计请求",
};
const issueLabels = {
  blocked: "中断", "vfs-error": "读取错误", absent: "查无路径", candidate: "后续候选",
  unresolved: "未选中资源", diagnostic: "加载器诊断", fallback: "复用回退", "effect-note": "特效备注",
  "audit-retry": "首轮异常（已换进程复跑）", "last-read": "中断前最后一次读取",
};
const pageSize = 24;
const count = new Intl.NumberFormat("zh-CN");
const element = (tag, text, cls) => {
  const node = document.createElement(tag);
  if (text != null) node.textContent = text;
  if (cls) node.className = cls;
  return node;
};
const heading = name => stages[name] ?? name;

const blockedStages = issues => [...new Set((issues ?? []).filter(issue => issue[0] === "blocked").map(issue => issue[1]))];
const pct = (part, total) => `${(part / total * 100).toFixed(1)}%`;

export default class AssemblyReport extends HTMLElement {
  #root;
  #rows = [];
  #page = 0;
  #request;
  #chartMode = "stages";

  constructor() {
    super();
    this.#root = this.attachShadow({mode: "open"});
    this.#root.innerHTML = `
      <style>${styles}</style>
      <p id="notice" role="status">正在读取装配快照…</p>
      <section id="report" hidden>
        <div id="summary" role="group" aria-label="按装配结果筛选"></div>
        <section class="distribution" aria-label="装配结果分布">
          <header class="section-heading">
            <h2>装配分布</h2>
            <div class="switcher" role="group" aria-label="分布视图">
              <button id="show-stages" type="button" aria-pressed="true">按中断位置</button>
              <button id="show-routes" type="button" aria-pressed="false">按物品分支</button>
            </div>
          </header>
          <div id="chart" aria-label="中断位置分布"></div>
        </section>
        <section class="items" aria-labelledby="result-title">
          <header class="section-heading">
            <h2 id="result-title" tabindex="-1">物品明细</h2>
            <button id="reset" type="button" class="control">清除筛选</button>
          </header>
          <div id="filters">
            <label>物品<input id="search" type="search" placeholder="ID 或名称"></label>
            <label>分支<select id="route"><option value="">全部分支</option></select></label>
            <label>结果<select id="status"><option value="">全部结果</option></select></label>
            <label>中断位置<select id="stage"><option value="">全部位置</option></select></label>
          </div>
          <p id="result-count" role="status" aria-live="polite"></p>
          <div id="results"></div>
          <nav id="pager" aria-label="物品结果分页">
            <button id="prev" type="button" class="control">上一页</button>
            <span id="pagination"></span>
            <button id="next" type="button" class="control">下一页</button>
          </nav>
        </section>
        <p id="source"></p>
      </section>`;
    for (const id of ["search", "route", "status", "stage"]) {
      this.#get(id).addEventListener("input", () => this.#apply({[id]: this.#get(id).value}));
    }
    for (const mode of ["stages", "routes"]) {
      this.#get(`show-${mode}`).onclick = () => {
        this.#chartMode = mode;
        this.#get("show-stages").setAttribute("aria-pressed", String(mode === "stages"));
        this.#get("show-routes").setAttribute("aria-pressed", String(mode === "routes"));
        this.#get("chart").setAttribute("aria-label", mode === "stages" ? "中断位置分布" : "物品分支分布");
        this.#get("stages").hidden = mode !== "stages";
        this.#get("routes").hidden = mode !== "routes";
      };
    }
    this.#get("reset").onclick = () => this.#apply({search: "", route: "", status: "", stage: ""});
    this.#get("prev").onclick = () => this.#turn(-1);
    this.#get("next").onclick = () => this.#turn(1);
  }

  #get(id) { return this.#root.getElementById(id); }
  disconnectedCallback() { this.#request?.abort(); }

  async connectedCallback() {
    this.#request?.abort();
    const request = this.#request = new AbortController();
    try {
      const response = await fetch(new URL(this.getAttribute("notist-source"), this.baseURI), {signal: request.signal});
      if (!response.ok) throw Error(`HTTP ${response.status}`);
      const file = await response.blob();
      const magic = new Uint8Array(await file.slice(0, 2).arrayBuffer());
      const stream = magic[0] === 0x1f && magic[1] === 0x8b
        ? file.stream().pipeThrough(new DecompressionStream("gzip"))
        : file.stream();
      const {source, rows} = await new Response(stream).json();
      if (request.signal.aborted) return;
      this.#rows = rows;
      this.#fill(source);
      this.#apply({});
      this.#get("notice").hidden = true;
      this.#get("report").hidden = false;
    } catch (error) {
      if (!request.signal.aborted) this.#get("notice").textContent = `无法读取装配快照（${error.message}）`;
    }
  }

  #apply(changes, jump = false) {
    for (const [key, value] of Object.entries(changes)) this.#get(key).value = value;
    if (changes.stage) this.#get("status").value = "blocked";
    else if ("status" in changes && changes.status !== "blocked") this.#get("stage").value = "";
    this.#page = 0;
    this.#render();
    if (jump) {
      const title = this.#get("result-title");
      if (title.getBoundingClientRect().top >= this.ownerDocument.defaultView.innerHeight * .75) {
        this.#focusResults();
      }
    }
  }

  #turn(delta) {
    this.#page += delta;
    this.#render();
    this.#focusResults();
  }

  #focusResults() {
    const title = this.#get("result-title");
    title.focus({preventScroll: true});
    title.scrollIntoView({block: "start"});
  }

  #filterButton(label, key, value, cls) {
    const button = element("button", null, cls);
    button.type = "button";
    button.dataset.filter = key;
    button.dataset.value = value;
    button.setAttribute("aria-label", label);
    button.onclick = () => this.#apply({[key]: this.#get(key).value === value ? "" : value}, true);
    return button;
  }

  #fill(source) {
    const totals = new Map(), byRoute = new Map(), failures = new Map();
    for (const [, , route, status, , , issues] of this.#rows) {
      totals.set(status, (totals.get(status) ?? 0) + 1);
      if (!byRoute.has(route)) byRoute.set(route, new Map());
      const counts = byRoute.get(route);
      counts.set(status, (counts.get(status) ?? 0) + 1);
      for (const stage of blockedStages(issues)) failures.set(stage, (failures.get(stage) ?? 0) + 1);
    }
    const summary = this.#get("summary");
    summary.replaceChildren();
    for (const id of ["route", "status", "stage"]) this.#get(id).length = 1;

    for (const [key, label] of Object.entries(statuses)) {
      const n = count.format(totals.get(key) ?? 0);
      const button = this.#filterButton(`${label} ${n}`, "status", key, `stat ${key}`);
      button.append(element("span", label, "stat-label"), element("strong", n));
      summary.append(button);
      this.#get("status").add(new Option(label, key));
    }

    const stageList = element("div", null, "chart-list");
    stageList.id = "stages";
    for (const [stage, n] of [...failures].sort((a, b) => b[1] - a[1])) {
      const label = heading(stage);
      const button = this.#filterButton(`${label} ${count.format(n)} 件`, "stage", stage, "stage");
      const bar = element("span", null, "track");
      const fill = element("span", null, "blocked");
      fill.style.width = pct(n, totals.get("blocked"));
      bar.append(fill);
      button.append(element("span", label), bar, element("span", count.format(n), "number"));
      this.#get("stage").add(new Option(label, stage));
      stageList.append(button);
    }
    if (!failures.size) stageList.append(element("p", "没有中断记录"));

    const routeList = element("div", null, "chart-list");
    routeList.id = "routes";
    for (const [key, label] of Object.entries(routes)) {
      const values = byRoute.get(key);
      if (!values) continue;
      this.#get("route").add(new Option(label, key));
      if (key === "none") continue;
      const row = element("div", null, "route");
      const button = this.#filterButton(label, "route", key, "route-name");
      button.textContent = label;
      const bar = element("div", null, "track");
      const total = [...values.values()].reduce((a, b) => a + b, 0);
      for (const status of Object.keys(statuses)) {
        const n = values.get(status);
        if (!n) continue;
        const description = `${label} · ${statuses[status]} ${count.format(n)} 件（${pct(n, total)}）`;
        const part = element("button", null, `segment ${status}`);
        part.type = "button";
        part.setAttribute("aria-label", description);
        part.title = description;
        part.style.flexGrow = n;
        part.dataset.routeStatus = key;
        part.dataset.status = status;
        part.onclick = () => {
          const same = this.#get("route").value === key && this.#get("status").value === status && !this.#get("stage").value;
          this.#apply({route: key, status: same ? "" : status, stage: ""}, true);
        };
        bar.append(part);
      }
      row.append(button, bar, element("span", count.format(total), "number"));
      routeList.append(row);
    }

    stageList.hidden = this.#chartMode !== "stages";
    routeList.hidden = this.#chartMode !== "routes";
    this.#get("chart").replaceChildren(stageList, routeList);
    const runtime = source.nativeSha256 ? `native ${source.nativeSha256.slice(0, 12)}` : `WASM ${source.wasmSha256.slice(0, 12)}`;
    this.#get("source").textContent = `国服 CSV ${source.csvCommit.slice(0, 7)} · 资源 ${source.gameVersion} · VFS ${source.vfsRoot.slice(0, 12)} · ${runtime}`;
  }

  #render() {
    const query = this.#get("search").value.trim().toLowerCase();
    const route = this.#get("route").value, status = this.#get("status").value, stage = this.#get("stage").value;
    for (const button of this.#root.querySelectorAll("[data-filter]")) {
      const {filter, value} = button.dataset;
      button.setAttribute("aria-pressed", String(this.#get(filter).value === value));
    }
    for (const button of this.#root.querySelectorAll("[data-route-status]")) {
      button.setAttribute("aria-pressed", String(button.dataset.routeStatus === route && button.dataset.status === status && !stage));
    }

    const idQuery = /^#?\d+$/.test(query) ? query.replace(/^#/, "") : null;
    const matches = this.#rows.filter(([id, name, itemRoute, itemStatus, , , issues]) =>
      (!query || (idQuery ? String(id) === idQuery : name.toLowerCase().includes(query))) &&
      (!route || itemRoute === route) && (!status || itemStatus === status) &&
      (!stage || issues?.some(issue => issue[0] === "blocked" && issue[1] === stage)));
    const filters = [route && routes[route], status && statuses[status], stage && heading(stage)].filter(Boolean);
    const unfiltered = !query && !filters.length;
    if (unfiltered) matches.sort((a, b) => Number(b[3] === "blocked") - Number(a[3] === "blocked"));
    const pages = Math.ceil(matches.length / pageSize);
    this.#page = Math.max(0, Math.min(this.#page, pages - 1));
    const visible = matches.slice(this.#page * pageSize, (this.#page + 1) * pageSize);
    this.#get("results").replaceChildren(...visible.map(row => this.#item(row)));
    this.#get("result-count").textContent = [`${count.format(matches.length)} 件`,
      ...(unfiltered ? ["中断优先"] : filters)].join(" · ");
    if (!pages) this.#get("results").append(element("p", "没有符合当前筛选的物品", "empty"));
    this.#get("reset").disabled = unfiltered;
    this.#get("pager").hidden = pages < 2;
    this.#get("pagination").textContent = `第 ${this.#page + 1} / ${count.format(pages)} 页`;
    this.#get("prev").disabled = this.#page === 0;
    this.#get("next").disabled = this.#page + 1 >= pages;
  }

  #item([id, name, route, status, graph, roots, issues, completed]) {
    const details = element("details", null, "item");
    const summary = element("summary");
    const identity = element("span", null, "identity");
    identity.append(element("span", `#${id}`, "item-id"), element("strong", name));
    const state = element("span", null, "item-state");
    const blocked = blockedStages(issues);
    state.append(element("span", routes[route] ?? route, "item-route"),
      element("span", blocked.length ? blocked.map(heading).join("／") : statuses[status], `item-status ${status}`));
    summary.append(identity, state);
    details.append(summary);
    details.addEventListener("toggle", () => {
      if (!details.open || details.lastElementChild !== summary) return;
      const body = element("div", null, "detail");
      const show = (title, entries, cls) => {
        if (!entries.length) return;
        const list = element("ul");
        list.append(...entries);
        const section = element("section", null, cls);
        section.append(element("h3", title), list);
        body.append(section);
      };
      const itemIssue = ([kind, stage, target, message]) => {
        const line = element("li");
        line.append(element("span", [issueLabels[kind] ?? kind, heading(stage), target].filter(Boolean).join(" · ")),
          element("code", message));
        return line;
      };
      const entries = issues ?? [];
      show("中断原因", entries.filter(issue => issue[0] === "blocked").map(itemIssue), "errors");
      const secondary = new Set(["absent", "effect-note", "audit-retry"]);
      show("回退与诊断", entries.filter(issue => issue[0] !== "blocked" && !secondary.has(issue[0])).map(itemIssue), "evidence");
      const extra = element("details", null, "resources");
      extra.append(element("summary", "场景入口、实际资源与探测记录"));
      const metadata = element("div", null, "resource-body");
      if (graph?.length) metadata.append(element("p", graph.map(node =>
        `${node.id} · ${node.kind} · ${node.path ?? ""}${node.parent ? " ← " + node.parent : ""}`).join("\n")));
      if (completed?.length) metadata.append(element("p",
        completed.map(([target, stage]) => `${target} · ${heading(stage)}`).join(" / ")));
      if (roots?.length) {
        const list = element("ul");
        for (const [target, paths] of roots) for (const path of paths) list.append(element("li", `${target} · ${path}`));
        metadata.append(element("h3", "实际采用的模型、骨架与效果"), list);
      }
      const optional = entries.filter(issue => secondary.has(issue[0]));
      if (optional.length) {
        const list = element("ul", null, "evidence");
        list.append(...optional.map(itemIssue));
        metadata.append(element("h3", "探测与备注"), list);
      }
      if (metadata.hasChildNodes()) {
        extra.append(metadata);
        extra.open = !body.hasChildNodes();
        body.append(extra);
      }
      if (!body.hasChildNodes()) body.append(element("p", "此物品没有 3D 预览配方"));
      details.append(body);
    });
    return details;
  }
}
