export default `
  :host {
    display: block;
    color: inherit;
    color-scheme: inherit;
    --line: color-mix(in srgb, currentColor 15%, transparent);
    --quiet: color-mix(in srgb, currentColor 72%, transparent);
    --panel: color-mix(in srgb, currentColor 3%, transparent);
    --selected: color-mix(in srgb, currentColor 9%, transparent);
    --good: light-dark(#49766b, #79aa9c);
    --notes: light-dark(#a16d32, #c99961);
    --error: light-dark(#a84d45, #e2897e);
    --inactive: light-dark(#747a81, #adb4bc);
    font-variant-numeric: tabular-nums;
  }
  [hidden] { display: none !important; }
  .prepared { --status: var(--good); }
  .prepared-with-notes { --status: var(--notes); }
  .blocked { --status: var(--error); }
  .no-preview { --status: var(--inactive); }
  h2, h3, p { margin: 0; }
  h2 { font-size: 1.125rem; font-weight: 600; }
  h3 { font-size: .875rem; font-weight: 600; }
  button, input, select { font: inherit; color: inherit; }
  button { cursor: pointer; }
  button:disabled { cursor: default; opacity: .52; }
  :focus-visible { outline: 2px solid currentColor; outline-offset: 2px; }
  #summary {
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    margin-block: 24px;
    border-block: 1px solid var(--line);
  }
  .stat {
    display: grid;
    justify-items: start;
    gap: 4px;
    min-height: 76px;
    padding: 12px 16px;
    text-align: start;
    border: 0;
    border-bottom: 3px solid transparent;
    background: transparent;
  }
  .stat + .stat { border-inline-start: 1px solid var(--line); }
  .stat[aria-pressed="true"] { background: var(--panel); border-bottom-color: var(--status); }
  .stat:hover { background: var(--panel); }
  .stat-label { font-size: .8125rem; color: var(--quiet); }
  .stat-label::before, .item-status::before {
    content: "";
    display: inline-block;
    width: 8px;
    height: 8px;
    margin-inline-end: 8px;
    background: var(--status);
    border-radius: 50%;
    vertical-align: .06em;
  }
  .stat strong { font-size: 1.625rem; line-height: 1.2; font-weight: 600; }
  .section-heading {
    display: flex;
    justify-content: space-between;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
    margin-block-end: 12px;
  }
  .distribution { padding: 16px; border: 1px solid var(--line); border-radius: 8px; background: var(--panel); }
  .switcher { display: inline-flex; padding: 4px; border: 1px solid var(--line); border-radius: 8px; }
  .switcher button, .control {
    padding: 4px 8px;
    background: transparent;
    border: 1px solid transparent;
    border-radius: 4px;
    font-size: .8125rem;
    line-height: 1.5;
  }
  .switcher button[aria-pressed="true"], .control:hover:not(:disabled) { background: var(--selected); }
  .control { border-color: var(--line); }
  .chart-list { display: grid; gap: 2px; }
  .stage, .route {
    display: grid;
    grid-template-columns: 12rem minmax(0, 1fr) 4.5rem;
    align-items: center;
    gap: 12px;
    min-height: 36px;
    padding: 4px 8px;
    font-size: .875rem;
  }
  .stage, .route-name {
    color: inherit;
    text-align: start;
    background: transparent;
    border: 0;
    border-radius: 4px;
  }
  .stage { border-inline-start: 2px solid transparent; padding-inline-start: 6px; }
  .stage[aria-pressed="true"] { border-inline-start-color: var(--error); }
  .stage:hover, .stage[aria-pressed="true"], .route-name:hover, .route-name[aria-pressed="true"] {
    background: var(--selected);
  }
  .route-name { padding: 4px; margin-inline-start: -4px; }
  .track { display: flex; align-items: stretch; height: 8px; background: var(--line); border-radius: 2px; }
  .track > span { background: var(--status); border-radius: 2px; }
  .route .track { height: 20px; background: transparent; gap: 2px; }
  .segment {
    flex-basis: 0;
    min-width: 4px;
    padding: 0;
    border: 0;
    border-radius: 2px;
    background: var(--status);
  }
  .segment:hover { opacity: .8; }
  .segment[aria-pressed="true"] { outline: 1px solid currentColor; outline-offset: 2px; }
  .number { text-align: end; }
  .items { margin-block-start: 24px; }
  #result-title { scroll-margin-block-start: 20px; }
  #result-title:focus { outline: none; }
  #filters {
    display: grid;
    grid-template-columns: minmax(8rem, 1.3fr) repeat(3, minmax(7rem, 1fr));
    gap: 12px;
  }
  label { display: grid; gap: 4px; min-width: 0; font-size: .8125rem; }
  input, select {
    box-sizing: border-box;
    width: 100%;
    min-height: 36px;
    padding: 4px 8px;
    background: transparent;
    border: 1px solid var(--line);
    border-radius: 4px;
  }
  #result-count, #source, #pagination { color: var(--quiet); font-size: .8125rem; }
  #result-count { margin-block: 12px 8px; }
  #results { border-top: 1px solid var(--line); }
  .empty { padding: 16px 0; }
  .item { border-bottom: 1px solid var(--line); }
  summary { cursor: pointer; }
  .item > summary {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    align-items: center;
    gap: 8px 12px;
    padding: 8px 12px;
    list-style: none;
    min-height: 32px;
  }
  .item > summary::-webkit-details-marker { display: none; }
  .item > summary:hover, .item[open] > summary { background: var(--panel); }
  .identity { display: grid; grid-template-columns: 12px 4rem minmax(0, 1fr); align-items: baseline; gap: 4px; }
  .identity::before { content: "›"; color: var(--quiet); display: inline-block; }
  .item[open] .identity::before { transform: rotate(90deg); }
  .item-id, .item-route { font-size: .8125rem; color: var(--quiet); }
  .identity strong { font-weight: 550; overflow-wrap: anywhere; }
  .item-state {
    display: grid;
    grid-template-columns: 6rem minmax(8rem, auto);
    align-items: center;
    gap: 12px;
    font-size: .8125rem;
  }
  .item-status::before { width: 6px; height: 6px; }
  .detail { padding: 12px 16px 16px 28px; font-size: .875rem; overflow-wrap: anywhere; }
  .detail section + section, .resources { margin-block-start: 12px; }
  .detail ul { list-style: none; padding: 0; margin: 4px 0 0; }
  .detail li + li { margin-block-start: 8px; }
  .detail code { display: block; font-size: .8125rem; white-space: pre-wrap; }
  .errors { padding-inline-start: 8px; border-inline-start: 3px solid var(--error); }
  .evidence li > span, .errors li > span { color: var(--quiet); }
  .resources { border-top: 1px solid var(--line); padding-block-start: 8px; }
  .resource-body { padding-block-start: 8px; }
  .resource-body p { white-space: pre-wrap; margin-block-end: 8px; }
  nav { display: flex; align-items: center; gap: 12px; margin-block-start: 12px; }
  #source { margin-block: 24px 0; overflow-wrap: anywhere; }
  @media (max-width: 640px) {
    #filters { grid-template-columns: repeat(2, minmax(0, 1fr)); }
    .stage, .route { grid-template-columns: minmax(6rem, 1.4fr) minmax(0, 1fr) 3.5rem; }
    .item > summary { grid-template-columns: minmax(0, 1fr); }
    .item-state { display: flex; flex-wrap: wrap; padding-inline-start: 16px; }
  }
  @media (max-width: 440px) {
    #summary { grid-template-columns: repeat(2, minmax(0, 1fr)); }
    .stat:nth-child(3) { border-inline-start: 0; }
    .stat:nth-child(n + 3) { border-top: 1px solid var(--line); }
    .distribution { padding: 12px; }
    .stage, .route { gap: 8px; }
  }
`;
