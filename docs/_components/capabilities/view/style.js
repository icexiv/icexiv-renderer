export default `
:host {
  --c-supported: light-dark(#157347, #5fd39a);
  --c-supported-bg: light-dark(#e9f7ef, #123325);
  --c-partial: light-dark(#b45309, #f7b255);
  --c-partial-bg: light-dark(#fef3e2, #382510);
  --c-missing: light-dark(#be2634, #f5828d);
  --c-missing-bg: light-dark(#fdebec, #3a171c);
  --c-investigate: light-dark(#5c6672, #9aa6b4);
  --c-investigate-bg: light-dark(#eef1f4, #232a33);

  --c-parity-assembly: light-dark(#0f766e, #4fd1c5);
  --c-parity-assembly-bg: light-dark(#e6f7f5, #103331);
  --c-parity-visual: light-dark(#1d4ed8, #7cb3ff);
  --c-parity-visual-bg: light-dark(#eaf2ff, #142642);
  --c-parity-runtime: light-dark(#a16207, #f5c35b);
  --c-parity-runtime-bg: light-dark(#fef8e2, #36290e);

  --c-surface: light-dark(#ffffff, #171a1f);
  --c-surface-subtle: light-dark(#f7f8fa, #1d2128);
  --c-border: color-mix(in srgb, currentColor 15%, transparent);
  --c-border-strong: color-mix(in srgb, currentColor 26%, transparent);
  --c-muted: color-mix(in srgb, currentColor 66%, transparent);

  display: block;
  min-width: 0;
  max-width: 100%;
  color: inherit;
  font-variant-numeric: tabular-nums;
  line-height: 1.5;
}

*, *::before, *::after {
  box-sizing: border-box;
}

[hidden] {
  display: none !important;
}

.loading {
  padding: 1.5rem 1rem;
  border: 1px solid var(--c-border);
  border-radius: 10px;
  color: var(--c-muted);
  font-size: 0.94rem;
}

/* Top Overview Card */
.hero {
  background: var(--c-surface);
  border: 1px solid var(--c-border);
  border-radius: 12px;
  padding: 1.15rem 1.25rem;
  margin-bottom: 1rem;
}

.hero-head {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  justify-content: space-between;
  gap: 0.4rem 1rem;
  margin-bottom: 0.75rem;
}

.hero-metric {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  gap: 0.45rem;
}

.hero-label {
  font-size: 0.92rem;
  color: var(--c-muted);
  font-weight: 500;
}

.hero-value {
  font-size: 1.55rem;
  font-weight: 700;
  letter-spacing: -0.02em;
}

.hero-rate {
  font-size: 1rem;
  font-weight: 600;
  color: var(--c-supported);
}

.hero-meta {
  font-size: 0.8rem;
  color: var(--c-muted);
  overflow-wrap: anywhere;
}

/* Segmented progress bar */
.bar {
  display: flex;
  width: 100%;
  height: 10px;
  border-radius: 999px;
  overflow: hidden;
  background: color-mix(in srgb, currentColor 10%, transparent);
  gap: 1.5px;
}

.bar.mini {
  height: 6px;
}

.bar-seg {
  height: 100%;
  min-width: 2px;
  transition: width 0.2s ease;
}

.bar-seg.supported { background: var(--c-supported); }
.bar-seg.partial { background: var(--c-partial); }
.bar-seg.missing { background: var(--c-missing); }
.bar-seg.investigate { background: var(--c-investigate); }
.bar-seg.parity-assembly { background: var(--c-parity-assembly); }
.bar-seg.parity-visual { background: var(--c-parity-visual); }
.bar-seg.parity-runtime { background: var(--c-parity-runtime); }

/* KPI tiles */
.kpi-grid {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 0.6rem;
  margin-top: 0.9rem;
}

.kpi {
  appearance: none;
  font: inherit;
  color: inherit;
  text-align: left;
  background: var(--c-surface-subtle);
  border: 1px solid var(--c-border);
  border-radius: 9px;
  padding: 0.65rem 0.78rem;
  cursor: pointer;
  display: flex;
  flex-direction: column;
  gap: 0.12rem;
  transition: border-color 0.15s ease, background-color 0.15s ease;
  min-width: 0;
}

.kpi:hover {
  border-color: var(--c-border-strong);
}

.kpi[aria-pressed="true"] {
  border-color: currentColor;
  box-shadow: inset 0 0 0 1px currentColor;
}

.kpi.supported[aria-pressed="true"] { border-color: var(--c-supported); box-shadow: inset 0 0 0 1px var(--c-supported); }
.kpi.partial[aria-pressed="true"] { border-color: var(--c-partial); box-shadow: inset 0 0 0 1px var(--c-partial); }
.kpi.missing[aria-pressed="true"] { border-color: var(--c-missing); box-shadow: inset 0 0 0 1px var(--c-missing); }
.kpi.investigate[aria-pressed="true"] { border-color: var(--c-investigate); box-shadow: inset 0 0 0 1px var(--c-investigate); }

.kpi-top {
  display: flex;
  align-items: center;
  gap: 0.38rem;
  font-size: 0.8rem;
  color: var(--c-muted);
  font-weight: 500;
}

.kpi-num {
  font-size: 1.35rem;
  font-weight: 700;
  line-height: 1.2;
}

.kpi.supported .kpi-num { color: var(--c-supported); }
.kpi.partial .kpi-num { color: var(--c-partial); }
.kpi.missing .kpi-num { color: var(--c-missing); }
.kpi.investigate .kpi-num { color: var(--c-investigate); }

.dot {
  display: inline-block;
  width: 0.54rem;
  height: 0.54rem;
  border-radius: 50%;
  flex: 0 0 auto;
}

.dot.supported { background: var(--c-supported); }
.dot.partial { background: var(--c-partial); }
.dot.missing { background: var(--c-missing); }
.dot.investigate { background: var(--c-investigate); }
.dot.parity-assembly { background: var(--c-parity-assembly); }
.dot.parity-visual { background: var(--c-parity-visual); }
.dot.parity-runtime { background: var(--c-parity-runtime); }

/* Anti-false-green parity panel inside hero */
.parity-panel {
  margin-top: 0.85rem;
  padding-top: 0.78rem;
  border-top: 1px solid var(--c-border);
  display: flex;
  flex-direction: column;
  gap: 0.5rem;
}

.parity-overview { margin-top: 0.75rem; }

.parity-head {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  justify-content: space-between;
  gap: 0.25rem 0.75rem;
}

.parity-title {
  font-size: 0.84rem;
  font-weight: 650;
}

.parity-summary {
  font-size: 0.78rem;
  color: var(--c-muted);
}

.parity-tiles {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 0.5rem;
}

.parity-tile {
  appearance: none;
  font: inherit;
  color: inherit;
  background: var(--c-surface-subtle);
  border: 1px solid var(--c-border);
  border-radius: 8px;
  padding: 0.48rem 0.7rem;
  cursor: pointer;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 0.45rem;
  min-width: 0;
  transition: border-color 0.14s ease, background-color 0.14s ease;
}

.parity-tile:hover {
  border-color: var(--c-border-strong);
}

.parity-tile-label {
  display: inline-flex;
  align-items: center;
  gap: 0.36rem;
  font-size: 0.8rem;
  font-weight: 550;
  color: var(--c-muted);
  min-width: 0;
}

.parity-tile-num {
  font-size: 1rem;
  font-weight: 700;
  flex: 0 0 auto;
}

.parity-tile.parity-assembly .parity-tile-num { color: var(--c-parity-assembly); }
.parity-tile.parity-visual .parity-tile-num { color: var(--c-parity-visual); }
.parity-tile.parity-runtime .parity-tile-num { color: var(--c-parity-runtime); }

.parity-tile.parity-assembly[aria-pressed="true"] {
  background: var(--c-parity-assembly-bg);
  border-color: var(--c-parity-assembly);
}
.parity-tile.parity-visual[aria-pressed="true"] {
  background: var(--c-parity-visual-bg);
  border-color: var(--c-parity-visual);
}
.parity-tile.parity-runtime[aria-pressed="true"] {
  background: var(--c-parity-runtime-bg);
  border-color: var(--c-parity-runtime);
}

.audit-strip {
  margin-top: 0.75rem;
  padding-top: 0.65rem;
  border-top: 1px solid var(--c-border);
  font-size: 0.8rem;
  color: var(--c-muted);
  overflow-wrap: anywhere;
}

/* Module Overview Strip */
.section-title {
  font-size: 0.82rem;
  font-weight: 600;
  color: var(--c-muted);
  margin: 0 0 0.5rem;
  letter-spacing: 0.02em;
}

.mod-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 0.55rem;
  margin-bottom: 1.1rem;
}

.mod-card {
  appearance: none;
  font: inherit;
  color: inherit;
  text-align: left;
  background: var(--c-surface);
  border: 1px solid var(--c-border);
  border-radius: 9px;
  padding: 0.65rem 0.8rem;
  cursor: pointer;
  display: flex;
  flex-direction: column;
  gap: 0.42rem;
  min-width: 0;
  transition: border-color 0.15s ease, background-color 0.15s ease;
}

.mod-card:hover {
  border-color: var(--c-border-strong);
  background: var(--c-surface-subtle);
}

.mod-card-head {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  gap: 0.5rem;
  min-width: 0;
}

.mod-card-name {
  font-size: 0.9rem;
  font-weight: 600;
  overflow-wrap: anywhere;
}

.mod-card-ratio {
  font-size: 0.8rem;
  color: var(--c-muted);
  white-space: nowrap;
  flex: 0 0 auto;
}

.mod-card-ratio strong {
  color: var(--c-supported);
  font-weight: 650;
}

/* Compact status counters */
.counts {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 0.35rem 0.55rem;
  font-size: 0.76rem;
}

.cnt {
  display: inline-flex;
  align-items: center;
  gap: 0.25rem;
  white-space: nowrap;
  font-weight: 550;
}

.cnt.supported { color: var(--c-supported); }
.cnt.partial { color: var(--c-partial); }
.cnt.missing { color: var(--c-missing); }
.cnt.investigate { color: var(--c-investigate); }

/* Controls & Filters */
.controls {
  display: flex;
  flex-direction: column;
  gap: 0.6rem;
  margin-bottom: 0.8rem;
  scroll-margin-top: 4.5rem;
}

.filter-pills {
  display: flex;
  flex-wrap: wrap;
  gap: 0.4rem;
}

.pill {
  appearance: none;
  font: inherit;
  font-size: 0.82rem;
  font-weight: 500;
  color: inherit;
  background: var(--c-surface);
  border: 1px solid var(--c-border-strong);
  border-radius: 999px;
  padding: 0.34rem 0.75rem;
  min-height: 34px;
  cursor: pointer;
  display: inline-flex;
  align-items: center;
  gap: 0.35rem;
  white-space: nowrap;
  transition: background-color 0.14s ease, border-color 0.14s ease;
}

.pill:hover {
  background: var(--c-surface-subtle);
}

.pill[aria-pressed="true"] {
  background: color-mix(in srgb, currentColor 12%, transparent);
  border-color: currentColor;
  font-weight: 650;
}

.pill.supported[aria-pressed="true"] {
  background: var(--c-supported-bg);
  border-color: var(--c-supported);
  color: var(--c-supported);
}

.pill.partial[aria-pressed="true"] {
  background: var(--c-partial-bg);
  border-color: var(--c-partial);
  color: var(--c-partial);
}

.pill.missing[aria-pressed="true"] {
  background: var(--c-missing-bg);
  border-color: var(--c-missing);
  color: var(--c-missing);
}

.pill.investigate[aria-pressed="true"] {
  background: var(--c-investigate-bg);
  border-color: var(--c-investigate);
  color: var(--c-investigate);
}

.parity-pill {
  font-size: 0.78rem;
  padding: 0.26rem 0.66rem;
  min-height: 30px;
}

.parity-pill.parity-assembly[aria-pressed="true"] {
  background: var(--c-parity-assembly-bg);
  border-color: var(--c-parity-assembly);
  color: var(--c-parity-assembly);
}

.parity-pill.parity-visual[aria-pressed="true"] {
  background: var(--c-parity-visual-bg);
  border-color: var(--c-parity-visual);
  color: var(--c-parity-visual);
}

.parity-pill.parity-runtime[aria-pressed="true"] {
  background: var(--c-parity-runtime-bg);
  border-color: var(--c-parity-runtime);
  color: var(--c-parity-runtime);
}

.pill-count {
  opacity: 0.75;
  font-size: 0.9em;
}

.search-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 0.45rem;
}

.search-input {
  flex: 1 1 14rem;
  min-width: 0;
  max-width: 100%;
  font: inherit;
  font-size: 0.88rem;
  color: inherit;
  background: var(--c-surface);
  border: 1px solid var(--c-border-strong);
  border-radius: 8px;
  padding: 0.46rem 0.72rem;
  min-height: 36px;
}

.search-input::placeholder {
  color: var(--c-muted);
}

.action-btn {
  appearance: none;
  font: inherit;
  font-size: 0.82rem;
  color: inherit;
  background: var(--c-surface);
  border: 1px solid var(--c-border-strong);
  border-radius: 8px;
  padding: 0.42rem 0.72rem;
  min-height: 36px;
  cursor: pointer;
  white-space: nowrap;
}

.action-btn:hover {
  background: var(--c-surface-subtle);
}

.status-line {
  font-size: 0.82rem;
  color: var(--c-muted);
  margin: 0 0 0.65rem;
}

/* Tree container */
.tree {
  display: flex;
  flex-direction: column;
  gap: 0.7rem;
}

.empty-state {
  padding: 1.5rem 1rem;
  text-align: center;
  border: 1px dashed var(--c-border-strong);
  border-radius: 10px;
  color: var(--c-muted);
  font-size: 0.9rem;
}

/* Module node */
details.mod {
  background: var(--c-surface);
  border: 1px solid var(--c-border);
  border-radius: 11px;
  overflow: hidden;
  min-width: 0;
  scroll-margin-top: 4.5rem;
}

details.mod > summary {
  list-style: none;
  cursor: pointer;
  padding: 0.82rem 0.95rem;
  background: var(--c-surface-subtle);
  display: grid;
  grid-template-columns: 0.9rem minmax(0, 1fr);
  gap: 0.25rem 0.55rem;
  align-items: start;
}

details.mod > summary::-webkit-details-marker,
details.grp > summary::-webkit-details-marker,
details.leaf > summary::-webkit-details-marker {
  display: none;
}

.chev {
  display: inline-block;
  width: 0.44rem;
  height: 0.44rem;
  border-right: 1.7px solid currentColor;
  border-bottom: 1.7px solid currentColor;
  transform: rotate(-45deg);
  transition: transform 0.14s ease;
  margin-top: 0.42rem;
  opacity: 0.65;
}

details[open] > summary > .chev {
  transform: rotate(45deg);
}

.mod-summary-body {
  display: flex;
  flex-direction: column;
  gap: 0.28rem;
  min-width: 0;
}

.mod-title-row {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  justify-content: space-between;
  gap: 0.25rem 0.75rem;
}

.mod-title {
  font-size: 1rem;
  font-weight: 700;
  overflow-wrap: anywhere;
}

.mod-right {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 0.35rem 0.6rem;
}

.ratio-pill {
  font-size: 0.82rem;
  font-weight: 600;
  white-space: nowrap;
}

.ratio-pill .ok {
  color: var(--c-supported);
}

.mod-desc {
  font-size: 0.82rem;
  color: var(--c-muted);
  overflow-wrap: anywhere;
}

.mod-children {
  border-top: 1px solid var(--c-border);
}

/* Group node */
details.grp {
  border-top: 1px solid var(--c-border);
  min-width: 0;
}

details.grp:first-child {
  border-top: 0;
}

details.grp > summary {
  list-style: none;
  cursor: pointer;
  padding: 0.62rem 0.95rem 0.62rem 1.35rem;
  background: color-mix(in srgb, currentColor 2.5%, transparent);
  display: grid;
  grid-template-columns: 0.8rem minmax(0, 1fr);
  gap: 0.2rem 0.45rem;
  align-items: start;
}

details.grp > summary:hover,
details.mod > summary:hover,
details.leaf > summary:hover {
  background: color-mix(in srgb, currentColor 5%, transparent);
}

.grp-head {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  justify-content: space-between;
  gap: 0.2rem 0.65rem;
  min-width: 0;
}

.grp-title {
  font-size: 0.9rem;
  font-weight: 650;
  overflow-wrap: anywhere;
}

.grp-children {
  border-top: 1px solid color-mix(in srgb, currentColor 9%, transparent);
}

/* Leaf capability row */
details.leaf {
  border-top: 1px solid color-mix(in srgb, currentColor 8%, transparent);
  min-width: 0;
}

details.leaf:first-child {
  border-top: 0;
}

details.leaf > summary {
  list-style: none;
  cursor: pointer;
  padding: 0.58rem 0.95rem 0.58rem 2rem;
  display: grid;
  grid-template-columns: 0.72rem minmax(0, 1fr);
  gap: 0.18rem 0.45rem;
  align-items: start;
}

.leaf-row {
  display: flex;
  flex-direction: column;
  gap: 0.22rem;
  min-width: 0;
}

.leaf-top {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 0.25rem 0.6rem;
  min-width: 0;
}

.leaf-main {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 0.32rem 0.5rem;
  min-width: 0;
}

.badge {
  display: inline-flex;
  align-items: center;
  gap: 0.28rem;
  font-size: 0.74rem;
  font-weight: 650;
  padding: 0.1rem 0.48rem;
  border-radius: 999px;
  white-space: nowrap;
  flex: 0 0 auto;
}

.badge.supported { color: var(--c-supported); background: var(--c-supported-bg); }
.badge.partial { color: var(--c-partial); background: var(--c-partial-bg); }
.badge.missing { color: var(--c-missing); background: var(--c-missing-bg); }
.badge.investigate { color: var(--c-investigate); background: var(--c-investigate-bg); }

.leaf-name {
  font-size: 0.9rem;
  font-weight: 600;
  overflow-wrap: anywhere;
}

.leaf-tags {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 0.3rem;
  flex: 0 0 auto;
}

.vtag {
  font-size: 0.72rem;
  color: var(--c-muted);
  border: 1px solid var(--c-border-strong);
  border-radius: 6px;
  padding: 0.06rem 0.42rem;
  white-space: nowrap;
}

.ptag {
  font-size: 0.72rem;
  font-weight: 600;
  border-radius: 6px;
  padding: 0.06rem 0.44rem;
  white-space: nowrap;
  border: 1px solid transparent;
}

.ptag.parity-assembly {
  color: var(--c-parity-assembly);
  background: var(--c-parity-assembly-bg);
  border-color: color-mix(in srgb, var(--c-parity-assembly) 35%, transparent);
}

.ptag.parity-visual {
  color: var(--c-parity-visual);
  background: var(--c-parity-visual-bg);
  border-color: color-mix(in srgb, var(--c-parity-visual) 35%, transparent);
}

.ptag.parity-runtime {
  color: var(--c-parity-runtime);
  background: var(--c-parity-runtime-bg);
  border-color: color-mix(in srgb, var(--c-parity-runtime) 35%, transparent);
}

.ptag.is-risk {
  border-style: dashed;
  border-color: var(--c-parity-runtime);
}

.sub-block-title {
  font-size: 0.78rem;
  font-weight: 650;
  color: var(--c-muted);
  margin-bottom: 0.25rem;
}

.contracts-box,
.issues-box {
  background: var(--c-surface-subtle);
  border: 1px solid var(--c-border);
  border-radius: 7px;
  padding: 0.5rem 0.7rem;
}

.contract-list,
.issue-list {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: 0.3rem;
}

.contract-item,
.issue-item {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  gap: 0.3rem 0.45rem;
  font-size: 0.81rem;
  line-height: 1.45;
}

.contract-mark {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 1.05rem;
  height: 1.05rem;
  border-radius: 4px;
  font-size: 0.72rem;
  font-weight: 700;
  flex: 0 0 auto;
}

.contract-mark.is-pass {
  color: var(--c-supported);
  background: var(--c-supported-bg);
}

.contract-mark.is-gap {
  color: var(--c-partial);
  background: var(--c-partial-bg);
}

.contract-mark.is-unverified {
  color: var(--c-investigate);
  background: var(--c-investigate-bg);
}

.issue-badge {
  font-size: 0.7rem;
  font-weight: 650;
  padding: 0.05rem 0.4rem;
  border-radius: 999px;
  flex: 0 0 auto;
}

.issue-badge.is-fixed {
  color: var(--c-supported);
  background: var(--c-supported-bg);
}

.issue-badge.is-open {
  color: var(--c-missing);
  background: var(--c-missing-bg);
}

.issue-summary,
.parity-desc {
  color: var(--c-muted);
}

.test-chip {
  font-size: 0.73rem;
}

.leaf-sub {
  font-size: 0.82rem;
  color: var(--c-muted);
  overflow-wrap: anywhere;
  line-height: 1.42;
}

.leaf-sub.is-gap {
  color: light-dark(#8a3c05, #f5bd6e);
}

.leaf-sub.is-missing {
  color: light-dark(#9e1f2b, #f59aa3);
}

.leaf-sub.is-investigate {
  color: var(--c-muted);
}

details.leaf[open] > summary .leaf-sub.is-gap,
details.leaf[open] > summary .leaf-sub.is-missing,
details.leaf[open] > summary .leaf-sub.is-investigate {
  display: none;
}

/* Leaf expanded detail drawer */
.leaf-detail {
  padding: 0.35rem 1rem 0.9rem 3.15rem;
  display: flex;
  flex-direction: column;
  gap: 0.55rem;
  font-size: 0.85rem;
  overflow-wrap: anywhere;
}

.detail-text {
  margin: 0;
  color: inherit;
}

.gap-box {
  margin: 0;
  padding: 0.5rem 0.7rem;
  border-radius: 7px;
  border-left: 3px solid var(--c-partial);
  background: var(--c-partial-bg);
  font-size: 0.83rem;
}

.gap-box.missing {
  border-left-color: var(--c-missing);
  background: var(--c-missing-bg);
}

.gap-box.investigate {
  border-left-color: var(--c-investigate);
  background: var(--c-investigate-bg);
}

.gap-box strong {
  font-weight: 650;
}

.meta-grid {
  display: flex;
  flex-direction: column;
  gap: 0.38rem;
  font-size: 0.8rem;
}

.meta-row {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  gap: 0.3rem 0.45rem;
}

.meta-k {
  color: var(--c-muted);
  font-weight: 600;
  flex: 0 0 auto;
}

.code-chip {
  font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
  font-size: 0.76rem;
  padding: 0.08rem 0.4rem;
  border-radius: 5px;
  background: color-mix(in srgb, currentColor 7%, transparent);
  word-break: break-all;
}

.doc-link {
  color: light-dark(#0b5cab, #7ab8ff);
  text-decoration: none;
  font-weight: 550;
}

.doc-link:hover {
  text-decoration: underline;
}

:focus-visible {
  outline: 2px solid Highlight;
  outline-offset: 2px;
}

/* Mobile 390px+ polish */
@media (max-width: 640px) {
  .hero {
    padding: 0.9rem 0.85rem;
  }

  .hero-value {
    font-size: 1.32rem;
  }

  .kpi-grid {
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 0.45rem;
  }

  .parity-tiles {
    grid-template-columns: minmax(0, 1fr);
    gap: 0.4rem;
  }

  .kpi {
    padding: 0.55rem 0.65rem;
  }

  .mod-grid {
    grid-template-columns: minmax(0, 1fr);
    gap: 0.45rem;
  }

  .search-input {
    flex-basis: 100%;
  }

  details.mod > summary {
    padding: 0.72rem 0.72rem;
  }

  details.grp > summary {
    padding: 0.58rem 0.72rem 0.58rem 0.95rem;
  }

  details.leaf > summary {
    padding: 0.58rem 0.72rem 0.58rem 1.2rem;
  }

  .leaf-detail {
    padding: 0.3rem 0.75rem 0.8rem 1.85rem;
  }
}
`;
