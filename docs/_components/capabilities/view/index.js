import styles from "./style.js";

const filters = {
  stage: "阶段",
  path: "处理路径",
  status: "实现语义",
  level: "验证层次",
  route: "物品路由",
};
const pageSize = 16;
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
  #page = 0;
  #request;
  #get(id) {
    return this.#root.getElementById(id);
  }

  async connectedCallback() {
    this.#root.innerHTML = `<style>${styles}</style>
      <div id="totals" role="status">正在读取能力清单…</div>
      <form hidden><label>查能力、样本或资源<input id="q" type="search" placeholder="例如 Cube、10132、C012、Reserve0"></label>
      <div id="filters"></div><button type="reset">清除筛选</button></form>
      <p id="count" aria-live="polite"></p><div id="list"></div>
      <nav hidden aria-label="能力清单分页"><button id="previous">上一页</button><span id="page"></span><button id="next">下一页</button></nav>`;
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
      this.#searchText = new Map(data.rows.map((row) => [row.id, JSON.stringify(row).toLowerCase()]));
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
      this.#get("totals").textContent =
        `${data.rows.length.toLocaleString()} 项可查询记录 · ${Object.entries(data.statuses)
          .map(([key, n]) => key + " " + n)
          .join(" / ")}`;
      const form = this.#root.querySelector("form");
      form.hidden = false;
      form.oninput = () => {
        this.#page = 0;
        this.#draw();
      };
      form.onsubmit = (event) => event.preventDefault();
      form.onreset = () => {
        this.#page = 0;
        setTimeout(() => this.#draw(), 0);
      };
      this.#get("previous").onclick = () => this.#turn(-1);
      this.#get("next").onclick = () => this.#turn(1);
      this.#draw();
    } catch (error) {
      if (!req.signal.aborted) this.#get("totals").textContent = "能力清单读取失败 · " + error.message;
    }
  }
  disconnectedCallback() {
    this.#request?.abort();
  }
  #turn(step) {
    this.#page += step;
    this.#draw();
    this.#get("count").scrollIntoView({ block: "nearest" });
  }
  #draw() {
    const q = this.#get("q").value.trim().toLowerCase();
    const choices = Object.keys(filters).map((k) => [k, this.#get(k).value]);
    const exact = this.#rows.find((r) => r.id.toLowerCase() === q);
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
    const total = Math.ceil(matches.length / pageSize);
    const start = this.#page * pageSize;
    this.#get("count").textContent = matches.length
      ? `找到 ${matches.length} 项 · 显示 ${start + 1}–${Math.min(start + pageSize, matches.length)}`
      : "没有匹配项。可清除筛选后按资源名或物品 ID 搜索。";
    const fragment = document.createDocumentFragment();
    for (const r of matches.slice(start, start + pageSize)) {
      const d = document.createElement("details");
      const s = document.createElement("summary");
      s.append(
        node("b", r.title),
        node("small", r.stage + " · " + r.path + " · " + r.status + " · " + r.level),
      );
      const body = node("div", "");
      body.className = "detail";
      body.append(node("p", r.condition));
      const dl = node("dl", "");
      for (const [key, value] of [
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
        if (value) dl.append(node("dt", key), node("dd", value));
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
      d.open = matches.length === 1;
      fragment.append(d);
    }
    this.#get("list").replaceChildren(fragment);
    this.#root.querySelector("nav").hidden = total <= 1;
    this.#get("previous").disabled = !start;
    this.#get("next").disabled = this.#page + 1 >= total;
    this.#get("page").textContent = `${this.#page + 1} / ${total}`;
  }
}
