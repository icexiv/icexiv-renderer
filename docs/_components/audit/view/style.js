export default `
  :host {
    display: block;
    container-type: inline-size;
    margin-block: 1em;
    font-size: 13px;
    line-height: 1.5;
    overflow-wrap: anywhere;
    font-variant-numeric: tabular-nums;
    --audit-bg: var(--bg, light-dark(#fff, #171a1f));
    --audit-card: var(--code, light-dark(#f8fafc, #20242b));
    --audit-line: var(--line, light-dark(#e2e8f0, #414957));
    --audit-muted: var(--audit-step, light-dark(#f1f5f9, #272d37));
    --audit-text: var(--muted, light-dark(#52647b, #bbc6d6));
  }
  * { box-sizing: border-box; min-width: 0; }
  .card h2, .lane-title { flex-wrap: wrap; }
  .tag { display: inline-block; }
  table { table-layout: fixed; }
  @container (max-width: 560px) {
    .bars .bar-row { grid-template-columns: 1fr auto; gap: 3px; }
    .bar-track { grid-row: 2; grid-column: 1 / -1; }
    table, tbody, td { display: block; }
    thead { display: none; }
    tr { display: grid; grid-template-columns: 1fr auto; }
    tr td:nth-child(n+3) { grid-column: 1 / -1; }
    td:last-child::before { content: attr(data-label) " · "; font-weight: 600; }
  }
  .card {
    background: var(--audit-card);
    color: inherit;
    border: 1px solid var(--audit-line);
    border-radius: var(--radius, 8px);
    padding: 16px;
  }
  .card h2 {
    margin: 0 0 10px;
    font-size: 14px;
    font-weight: 600;
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    gap: 8px;
  }
  .sub {
    font-size: 11.5px;
    font-weight: 400;
    color: var(--audit-text);
    font-family: var(--font-code, ui-monospace, SFMono-Regular, Menlo, monospace);
  }
  .grid2 {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 12px;
  }
  @container (max-width: 700px) { .grid2 { grid-template-columns: 1fr; } }
  .lane {
    background: var(--audit-bg);
    border: 1px solid var(--audit-line);
    border-radius: calc(var(--radius, 8px) - 2px);
    padding: 12px;
  }
  .lane-title {
    font-size: 12.5px;
    font-weight: 600;
    margin: 0 0 8px;
    display: flex;
    justify-content: space-between;
    align-items: center;
  }
  .tag {
    font-size: 11px;
    padding: 1px 6px;
    border-radius: 999px;
    font-weight: 500;
    font-family: var(--font-code, ui-monospace, monospace);
  }
  .tag-ok { background: color-mix(in srgb, #16a34a 15%, transparent); color: light-dark(#15803d, #4ade80); }
  .tag-warn { background: color-mix(in srgb, #d97706 16%, transparent); color: light-dark(#b45309, #fbbf24); }
  .tag-bad { background: color-mix(in srgb, #dc2626 15%, transparent); color: light-dark(#b91c1c, #f87171); }
  .tag-info { background: color-mix(in srgb, #2563eb 15%, transparent); color: light-dark(#1d4ed8, #60a5fa); }

  .step {
    position: relative;
    padding: 6px 8px;
    margin-bottom: 6px;
    border-left: 3px solid var(--line, #cbd5e1);
    background: var(--audit-muted);
    border-radius: 0 4px 4px 0;
    font-size: 12px;
  }
  .step:last-child { margin-bottom: 0; }
  .step strong { display: block; font-size: 12px; }
  .step span { color: var(--audit-text); font-size: 11.5px; }
  .step.real { border-left-color: #2563eb; }
  .step.hack { border-left-color: #dc2626; }
  .step.approx { border-left-color: #d97706; }
  .step.good { border-left-color: #16a34a; }

  table {
    width: 100%;
    border-collapse: collapse;
    font-size: 12px;
  }
  th, td {
    text-align: left;
    padding: 7px 8px;
    border-bottom: 1px solid var(--audit-line);
    vertical-align: top;
  }
  th {
    font-size: 11.5px;
    color: var(--audit-text);
    font-weight: 600;
  }
  tr:last-child td { border-bottom: none; }
  .mono {
    font-family: var(--font-code, ui-monospace, SFMono-Regular, Menlo, monospace);
    font-size: 11.5px;
  }
  .bars { display: flex; flex-direction: column; gap: 8px; }
  .bar-row { display: grid; grid-template-columns: 160px 1fr 100px; align-items: center; gap: 10px; font-size: 12px; }
  .bar-track {
    height: 10px;
    background: var(--audit-line);
    border-radius: 999px;
    overflow: hidden;
  }
  .bar-fill { height: 100%; border-radius: 999px; }
  .fill-green { background: #16a34a; }
  .fill-amber { background: #d97706; }
  .fill-red { background: #dc2626; }
  .fill-blue { background: #2563eb; }
  .kpi-row {
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    gap: 10px;
  }
  @container (max-width: 640px) { .kpi-row { grid-template-columns: repeat(2, minmax(0, 1fr)); } }
  .kpi {
    background: var(--audit-bg);
    border: 1px solid var(--audit-line);
    border-radius: calc(var(--radius, 8px) - 2px);
    padding: 10px 12px;
  }
  .kpi .num { font-size: clamp(14px, 2.3cqi, 18px); font-weight: 700; font-family: var(--font-code, monospace); }
  .kpi .lbl { font-size: 11.5px; color: var(--audit-text); margin-top: 2px; }
`;
