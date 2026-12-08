import { buildTree, countMatches, statuses, summarize } from "./tree.js";
import styles from "./style.js";

const filters = {
  stage: "阶段",
  path: "处理路径",
  status: "实现语义",
  level: "验证层次",
  route: "物品路由",
};

function levels(row) {
  return row.level.split(" + ").map((v) => (v.startsWith("客户端") ? "客户端程序" : v));
}

const node = (tag, text) => {
  const el = document.createElement(tag);
  el.textContent = text;
  return el;
};

export default class CapabilityInventory extends HTMLElement {
  #root = this.attachShadow({ mode: "open" });
  #rows;
  #searchText;
  #tree;
  #expanded;
  #request;
  #get(id) {
    return this.#root.getElementById(id);
  }

  async connectedCallback() {
    this.#root.innerHTML = `<style>${styles}</style>
      <div id="totals" role="status">正在读取能力树…</div>
      <form hidden>
        <label class="search">搜索能力或证据<input id="q" type="search" placeholder="名称、物品 ID、资源或能力路径"></label>
        <details id="facets"><summary>筛选条件</summary><div id="filters"></div></details>
        <button type="reset" hidden>清除筛选</button>
      </form>
      <div id="count" role="status"></div><div id="list"></div>`;
    const req = new AbortController();
    this.#request = req;
    try {
      const response = await fetch(new URL(this.getAttribute("notist-source"), this.baseURI), {
        signal: req.signal,
      });
      if (!response.ok) throw Error(`HTTP ${response.status}`);
      const bytes = new Uint8Array(await response.arrayBuffer());
      const blob = new Blob([bytes]);
      const stream =
        bytes[0] === 31 && bytes[1] === 139
          ? blob.stream().pipeThrough(new DecompressionStream("gzip"))
          : blob.stream();
      const data = await new Response(stream).json();
      if (req.signal.aborted) return;
      this.#rows = data.rows;
      this.#tree = buildTree(data.rows);
      this.#expanded = new Set([this.#tree.root]);
      this.#searchText = new Map(data.rows.map((row) => [row.id, (JSON.stringify(row) + (row.stage === "AVFX" ? " 特效" : "")).toLowerCase()]));
      const q = this.#get("q");
      const params = new URLSearchParams(location.search);
      q.value = params.get("id") ?? params.get("q") ?? "";
      for (const [key, label] of Object.entries(filters)) {
        const select = node("select", "");
        select.id = key;
        const options = data.rows.flatMap((r) => {
          if (key === "route") return Object.keys(r.routes ?? {});
          if (key === "level") return levels(r);
          return [r[key]];
        });
        select.add(new Option("全部", ""));
        for (const text of [...new Set(options)].sort()) select.add(new Option(text, text));
        select.value = params.get(key) ?? "";
        const wrapper = node("label", label);
        wrapper.append(select);
        this.#get("filters").append(wrapper);
      }
      this.#get("totals").hidden = true;
      this.#get("facets").open = Object.keys(filters).some((key) => this.#get(key).value);
      const form = this.#root.querySelector("form");
      form.hidden = false;
      q.oninput = () => this.#draw();
      this.#get("filters").onchange = () => this.#draw();
      form.onsubmit = (event) => event.preventDefault();
      form.onreset = () => setTimeout(() => this.#draw(), 0);
      this.#draw();
    } catch (error) {
      if (!req.signal.aborted) {
        this.#get("totals").hidden = false;
        this.#get("totals").textContent = "能力树读取失败 · " + error.message;
      }
    }
  }
  disconnectedCallback() {
    this.#request?.abort();
  }
  #draw() {
    const q = this.#get("q").value.trim().toLowerCase();
    const choices = Object.keys(filters).map((k) => [k, this.#get(k).value]);
    const exact = this.#rows.find((r) => r.id.toLowerCase() === q);
    const filtered = !!q || choices.some(([, v]) => v);
    const matches = (exact ? [exact] : this.#rows).filter(
      (r) =>
        choices.every(([k, v]) => {
          if (!v) return true;
          if (k === "route") return v in (r.routes ?? {});
          if (k === "level") return levels(r).includes(v);
          return v === r[k];
        }) &&
        (!q || this.#searchText.get(r.id).includes(q)),
    );
    const ids = new Set(matches.map((r) => r.id));
    const matched = filtered ? countMatches(this.#tree.paths, ids) : null;
    this.#root.querySelector("button[type=reset]").hidden = !filtered;
    this.#get("count").textContent = filtered
      ? `匹配 ${ids.size} / ${this.#rows.length} 项` + (ids.size ? "" : " · 可清除筛选或更换搜索词")
      : "";
    const list = this.#get("list");
    list.replaceChildren();
    if (!ids.size) return;
    const expanded = filtered ? new Set([this.#tree.root]) : this.#expanded;
    if (filtered && ids.size <= 16) {
      for (const group of matched.keys()) expanded.add(group);
    }

    function renderGroup(group, depth) {
      const d = node("details", "");
      d.className = "branch depth-" + depth;
      const s = node("summary", "");
      const line = node("span", "");
      line.className = "line";
      const name = node("strong", depth === 1 && group.name === "AVFX" ? "特效 · AVFX" : group.name);
      const total = group.counts.reduce((sum, n) => sum + n, 0);
      const state = summarize(group.counts);
      const ratio = node("span", `完整 ${group.counts[0]}/${total}`);
      ratio.className = "ratio" + (state === "完整" ? " all" : "");
      line.append(name, ratio);
      const stats = node("span", "");
      stats.className = "stats";
      for (const [i, n] of group.counts.entries()) {
        const badge = node("span", statuses[i] + " " + n);
        badge.className = "state s" + i + (n ? "" : " zero");
        stats.append(badge);
      }
      const reading = node("small", state);
      reading.className = "reading";
      if (statuses.includes(state)) reading.classList.add("s" + statuses.indexOf(state));
      if (matched) reading.append(` · 匹配 ${matched.get(group)}`);
      stats.append(reading);
      s.append(line, stats);
      d.append(s);

      const populate = () => {
        if (d.children.length > 1) return;
        const children = node("div", "");
        children.className = "children";
        for (const child of group.children.values()) {
          if (!matched || matched.has(child)) children.append(renderGroup(child, depth + 1));
        }
        for (const r of group.rows) {
          if (!matched || ids.has(r.id)) children.append(renderLeaf(r, filtered && ids.size === 1));
        }
        d.append(children);
      };
      d.open = expanded.has(group);
      if (d.open) populate();
      d.ontoggle = () => {
        if (d.open) {
          expanded.add(group);
          populate();
        } else {
          expanded.delete(group);
        }
      };
      return d;
    }
    list.append(renderGroup(this.#tree.root, 0));
  }
}

function renderLeaf(r, open) {
  const d = node("details", "");
  d.className = "leaf";
  const s = node("summary", "");
  const line = node("span", "");
  line.className = "line";
  const badge = node("span", r.status + " · 完整 " + (r.status === "完整" ? "1/1" : "0/1"));
  badge.className = "state s" + statuses.indexOf(r.status);
  line.append(node("strong", r.title), badge);
  s.append(line);
  const body = node("div", "");
  body.className = "detail";
  body.append(node("p", r.condition));
  const dl = node("dl", "");
  for (const [key, value] of [
    ["验证层次", r.level],
    ["处理路径", r.stage + " · " + r.path],
    ["证据", r.proof],
    [
      "物品路由",
      Object.entries(r.routes ?? {})
        .map(([k, v]) => k + " " + v)
        .join(" / "),
    ],
    ["待补基准", r.next],
    ["来源", r.source],
  ]) {
    if (!value) continue;
    const entry = node("dd", value);
    if (key === "来源") {
      for (const match of value.matchAll(/docs\/verification\/([\w-]+)\/README\.md/g)) {
        const proof = node("a", match[1] === "integrated" ? "整合验收" : "专项实证");
        proof.href = new URL(`../verification/${match[1]}/`, location.href);
        entry.append(" · ", proof);
      }
    }
    dl.append(node("dt", key), entry);
  }
  body.append(dl);
  if (r.ids?.length) {
    const ids = node("details", "");
    ids.append(node("summary", `相关物品 ID（${r.ids.length}）`), node("p", r.ids.join("、")));
    body.append(ids);
  }
  const link = node("a", r.id);
  const url = new URL(location.href);
  url.search = new URLSearchParams({ id: r.id }).toString();
  url.hash = "";
  link.href = url.href;
  body.append(link);
  d.append(s, body);
  d.open = open;
  return d;
}
