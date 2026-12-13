import styles from "./style.js";

function el(tag, className, ...children) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  node.append(...children);
  return node;
}

const div = (name, ...children) => el("div", name, ...children);
const badge = (tone, text) => el("span", "tag tag-" + tone, text);
const mono = text => el("span", "mono", text);

function pipeline(lanes) {
  return div("grid2", ...lanes.map(({ name, tone, badge: label, steps }) =>
    div("lane",
      div("lane-title", el("span", "", name), badge(tone, label)),
      ...steps.map(([status, title, detail]) =>
        div("step " + status, el("strong", "", title), el("span", "", detail)))
    )
  ));
}

function scores(rows) {
  return div("bars", ...rows.map(([label, value, color, rating]) => {
    const fill = div("bar-fill fill-" + color);
    fill.style.width = value + "%";
    return div("bar-row", el("span", "", label), div("bar-track", fill), mono(`~${value}% ${rating}`));
  }));
}

function diagnosis(rows) {
  const columns = ["问题 / Hack", "级别", "具体表现（已核实代码位置）", "治本解法"];
  const headers = columns.map((text, i) => {
    const th = el("th", "", text);
    th.style.width = [24, 12, 34, 30][i] + "%";
    return th;
  });
  const rich = text => text.split("`").map((part, i) => i % 2 ? mono(part) : part);
  const body = rows.map(([issue, tone, level, symptom, remedy]) => {
    const solution = el("td", "", ...rich(remedy));
    solution.dataset.label = columns[3];
    return el("tr", "",
      el("td", "", el("strong", "", issue)), el("td", "", badge(tone, level)),
      el("td", "", ...rich(symptom)), solution);
  });
  return el("table", "", el("thead", "", el("tr", "", ...headers)), el("tbody", "", ...body));
}

function render(kind, data) {
  if (kind === "kpi") {
    return div("kpi-row", ...data.map(([value, label]) =>
      div("kpi", div("num", value), div("lbl", label.replaceAll("_", "_\u200b")))));
  }
  const { title, subtitle, rows } = data;
  return el("section", "card",
    el("h2", "", title, el("span", "sub", subtitle)),
    ({ pipeline, scores, diagnosis })[kind](rows));
}

export default class AuditView extends HTMLElement {
  static observedAttributes = ["notist-kind", "notist-source"];

  constructor() {
    super();
    this.attachShadow({ mode: "open" });
  }

  connectedCallback() {
    this.render();
  }

  render() {
    const kind = this.getAttribute("notist-kind");
    const source = this.getAttribute("notist-source");
    if (!kind || !source) return;
    this.shadowRoot.replaceChildren(el("style", "", styles), render(kind, JSON.parse(source)));
  }

  attributeChangedCallback() {
    if (this.isConnected) this.render();
  }
}
