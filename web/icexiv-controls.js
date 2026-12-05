import { TimelinePanel, formatClipLabel } from "./icexiv-timeline.js";

const stateEvents = ["loading", "ready", "scenechange", "play", "pause", "ended", "emptied", "error"];

function formatTime(seconds) {
  const ticks = Math.floor(Math.max(0, seconds) * 100);
  return `${Math.floor(ticks / 6000)}:${String(Math.floor(ticks / 100) % 60).padStart(2, "0")}.${String(ticks % 100).padStart(2, "0")}`;
}

/** Unified playback, action/clip picker, resident VFX, and multi-track timeline controls bound to <icexiv-viewport>. */
export class IcexivControls extends HTMLElement {
  static observedAttributes = ["for", "timeline-expanded"];

  constructor() {
    super();
    this.attachShadow({ mode: "open" }).innerHTML = `
      <style>
        :host {
          display: block; min-width: 0; container-type: inline-size;
          --surface: var(--paper, #ffffff);
          --subtle: var(--rail, #f4f6f5);
          --text: var(--ink, #25332f);
          --muted: var(--dim, #60706b);
          --border: var(--line, #d7dfda);
          --hover: color-mix(in srgb, var(--text) 6%, var(--surface));
          --ctrl-accent: var(--accent, #17665d);
          --accent-soft: color-mix(in srgb, var(--ctrl-accent) 12%, var(--surface));
          --track: color-mix(in srgb, var(--text) 15%, var(--surface));
          --mono: ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace;
        }
        :host([hidden]) { display: none; }
        * { box-sizing: border-box; }
        .controls {
          display: flex; align-items: center; gap: 8px; padding: 6px 12px;
          border-top: 1px solid var(--border); background: var(--surface);
          min-height: 46px; flex-wrap: nowrap;
        }
        button {
          display: inline-flex; align-items: center; justify-content: center; gap: 4px;
          height: 30px; padding: 0 8px;
          border: 1px solid transparent; border-radius: 6px;
          background: transparent; color: var(--muted); cursor: pointer;
          font: inherit; font-size: 12px; white-space: nowrap; flex: 0 0 auto;
        }
        button:hover:not(:disabled) { background: var(--hover); color: var(--text); }
        button:focus-visible, select:focus-visible { outline: 2px solid var(--ctrl-accent); outline-offset: 2px; }
        button:disabled { opacity: .4; cursor: default; }
        button svg { width: 15px; height: 15px; fill: currentColor; flex: 0 0 auto; }
        .playback { width: 32px; height: 32px; padding: 0; color: var(--ctrl-accent); background: var(--accent-soft); }
        .playback:hover:not(:disabled) { background: color-mix(in srgb, var(--ctrl-accent) 20%, var(--surface)); color: var(--ctrl-accent); }
        .pause-icon, button[data-playing] .play-icon { display: none; }
        button[data-playing] .pause-icon { display: block; }
        .clip-select {
          flex: 0 1 140px; min-width: 72px; max-width: 180px; height: 28px; padding: 0 6px;
          border: 1px solid var(--border); border-radius: 6px;
          background: var(--subtle); color: var(--text); font: inherit; font-size: 12px;
        }
        .scrubber { flex: 1 1 80px; min-width: 48px; display: flex; align-items: center; gap: 8px; }
        input[type="range"] {
          appearance: none; width: 100%; min-width: 0; height: 28px; margin: 0;
          background: transparent; cursor: pointer; --progress: 0%;
        }
        input[type="range"]::-webkit-slider-runnable-track {
          height: 4px; border-radius: 4px;
          background: linear-gradient(to right, var(--ctrl-accent) var(--progress), var(--track) var(--progress));
        }
        input[type="range"]::-moz-range-track {
          height: 4px; border-radius: 4px;
          background: linear-gradient(to right, var(--ctrl-accent) var(--progress), var(--track) var(--progress));
        }
        input[type="range"]::-webkit-slider-thumb {
          appearance: none; width: 11px; height: 11px; margin-top: -3.5px;
          border: 0; border-radius: 50%; background: var(--ctrl-accent);
        }
        input[type="range"]::-moz-range-thumb {
          width: 11px; height: 11px; border: 0; border-radius: 50%; background: var(--ctrl-accent);
        }
        input[type="range"]:disabled { opacity: .35; cursor: default; }
        output.time {
          color: var(--muted); font: 11px var(--mono);
          font-variant-numeric: tabular-nums; white-space: nowrap; flex: 0 0 auto;
        }
        .continuous-label {
          flex: 1 1 auto; min-width: 0; color: var(--muted); font-size: 12px;
          white-space: nowrap; overflow: hidden; text-overflow: ellipsis;
        }
        .fx-group { display: inline-flex; align-items: center; gap: 4px; flex: 0 0 auto; }
        .fx-toggle {
          height: 28px; padding: 0 8px; border: 1px solid var(--border);
          background: var(--subtle); color: var(--muted);
        }
        .fx-toggle[aria-pressed="true"] {
          border-color: color-mix(in srgb, var(--ctrl-accent) 45%, var(--border));
          background: var(--accent-soft); color: var(--ctrl-accent);
        }
        .fx-dot { width: 6px; height: 6px; border-radius: 50%; background: currentColor; opacity: .4; }
        .fx-toggle[aria-pressed="true"] .fx-dot { opacity: 1; }
        .fx-replay { width: 28px; height: 28px; padding: 0; border: 1px solid var(--border); background: var(--surface); }
        .timeline-toggle {
          height: 28px; padding: 0 7px; border: 1px solid transparent;
          color: var(--muted);
        }
        .timeline-toggle svg { fill: none; transition: transform 120ms; }
        :host([timeline-expanded]) .timeline-toggle { background: var(--subtle); border-color: var(--border); color: var(--text); }
        :host([timeline-expanded]) .timeline-toggle svg { transform: rotate(180deg); }
        .track-badge { font: 10px var(--mono); opacity: .8; }
        .timeline { overflow: hidden; --accent: var(--ctrl-accent); }
        [hidden] { display: none !important; }
        @container (max-width: 440px) {
          .controls { flex-wrap: wrap; gap: 6px; padding: 6px 8px; }
          .scrubber { order: 10; flex-basis: 100%; }
        }
      </style>
      <div class="controls" part="controls">
        <button class="playback" type="button" aria-label="播放" title="播放" disabled>
          <svg class="play-icon" viewBox="0 0 20 20" aria-hidden="true"><path d="M5 3.8a1 1 0 0 1 1.5-.86l9.2 5.32a2 2 0 0 1 0 3.48L6.5 17.06A1 1 0 0 1 5 16.2Z"/></svg>
          <svg class="pause-icon" viewBox="0 0 20 20" aria-hidden="true"><rect x="5" y="3" width="3.5" height="14" rx="1"/><rect x="11.5" y="3" width="3.5" height="14" rx="1"/></svg>
        </button>
        <select class="clip-select" aria-label="选择动作" hidden></select>
        <div class="scrubber" hidden>
          <input type="range" min="0" max="0" step="any" value="0" aria-label="时间进度" disabled>
          <output class="time" aria-live="off">0:00.00 / 0:00.00</output>
        </div>
        <span class="continuous-label" hidden>常驻特效</span>
        <div class="fx-group" hidden>
          <button class="fx-toggle" type="button" aria-pressed="true" title="开关常驻特效">
            <span class="fx-dot" aria-hidden="true"></span><span>特效</span>
          </button>
          <button class="fx-replay" type="button" aria-label="重播常驻特效" title="重播特效">↺</button>
        </div>
        <button class="timeline-toggle" type="button" aria-label="展开时间轴" title="展开时间轴" aria-expanded="false" aria-controls="timeline-panel" hidden>
          <span class="track-badge"></span>
          <svg viewBox="0 0 20 20" aria-hidden="true"><path d="m6 8 4 4 4-4" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/></svg>
        </button>
      </div>
      <div class="timeline" id="timeline-panel" part="timeline" hidden></div>`;
    this._button = this.shadowRoot.querySelector(".playback");
    this._clipSelect = this.shadowRoot.querySelector(".clip-select");
    this._scrubber = this.shadowRoot.querySelector(".scrubber");
    this._slider = this.shadowRoot.querySelector("input[type='range']");
    this._output = this.shadowRoot.querySelector("output.time");
    this._continuousLabel = this.shadowRoot.querySelector(".continuous-label");
    this._fxGroup = this.shadowRoot.querySelector(".fx-group");
    this._fxToggle = this.shadowRoot.querySelector(".fx-toggle");
    this._fxReplay = this.shadowRoot.querySelector(".fx-replay");
    this._timelineToggle = this.shadowRoot.querySelector(".timeline-toggle");
    this._trackBadge = this.shadowRoot.querySelector(".track-badge");
    this._timelinePanel = new TimelinePanel(
      this.shadowRoot.querySelector(".timeline"),
      (seconds) => this._target?.seek(seconds),
      (node, enabled) => this._target?.setTrackEnabled?.(node, enabled),
      {
        onReplayTrack: (node) => {
          if (node?.meta?.type === "resident") this._target?.replayEntityResident?.(node.meta.entity);
        },
        onSelectClip: (node, clipName) => {
          if (node?.meta?.type === "entity-anim") this._target?.selectEntityAnimation?.(node.meta.entity, clipName);
        },
      },
    );
    this._target = null;
    this._assignedTarget = undefined;
    this._observer = null;
    this._clipMode = null;
    this._clipKey = "";
    this._onStateChange = () => this._updateControls();
    this._onTimeUpdate = () => this._updateTime();

    this._button.addEventListener("click", () => {
      if (!this._target) return;
      if (this._target.paused) this._target.play();
      else this._target.pause();
    });
    this._slider.addEventListener("input", () => this._target?.seek(Number(this._slider.value)));
    this._timelineToggle.addEventListener("click", () => { this.timelineExpanded = !this.timelineExpanded; });
    this._fxToggle.addEventListener("click", () => {
      if (!this._target) return;
      const enabled = !this._target.residentEnabled;
      Promise.all(this._target.sceneControls.residents.map(({entity}) => this._target.setEntityResidentEnabled(entity, enabled))).catch(() => {});
    });
    this._fxReplay.addEventListener("click", () => {
      this._target?.replayEntityResident().catch(() => {});
    });
    this._clipSelect.addEventListener("change", () => {
      const t = this._target;
      if (!t) return;
      if (this._clipMode === "action") {
        const id = this._clipSelect.value || null;
        const controls = t.sceneControls;
        const entity = controls.actions.find(a => a.id === id)?.target ?? controls.actionEntity;
        if (entity) t.selectEntityAction(entity, id).catch(() => {});
      } else if (this._clipMode === "clip") {
        t.selectEntityAnimation(t.sceneControls.transport, this._clipSelect.value).catch(() => {});
      }
    });
  }

  connectedCallback() {
    for (const property of ["target", "timelineExpanded"]) {
      if (Object.hasOwn(this, property)) {
        const value = this[property];
        delete this[property];
        this[property] = value;
      }
    }
    this._watchTarget();
    this._timelinePanel.connect();
    this._updateExpansion();
  }

  disconnectedCallback() {
    this._observer?.disconnect();
    this._observer = null;
    this._timelinePanel.disconnect();
    this._bind(null);
  }

  attributeChangedCallback(name) {
    if (name === "timeline-expanded") {
      this._updateExpansion();
      return;
    }
    this._assignedTarget = undefined;
    this._watchTarget();
  }

  get target() { return this._assignedTarget !== undefined ? this._assignedTarget : this._target; }
  set target(target) {
    this._assignedTarget = target;
    this._watchTarget();
  }

  get timelineExpanded() { return this.hasAttribute("timeline-expanded"); }
  set timelineExpanded(value) { this.toggleAttribute("timeline-expanded", Boolean(value)); }

  _updateExpansion() {
    const open = this.timelineExpanded;
    this._timelineToggle.setAttribute("aria-expanded", String(open));
    this._timelineToggle.setAttribute("aria-label", open ? "收起时间轴" : "展开时间轴");
    this._timelineToggle.title = open ? "收起时间轴" : "展开时间轴";
    this._timelinePanel.setVisible(open);
  }

  _watchTarget() {
    this._observer?.disconnect();
    this._observer = null;
    if (!this.isConnected) return;
    if (this._assignedTarget !== undefined) {
      this._bind(this._assignedTarget);
      return;
    }
    const id = this.getAttribute("for");
    if (!id) {
      this._bind(null);
      return;
    }
    const root = this.getRootNode();
    const resolve = () => this._bind(root.getElementById(id));
    resolve();
    this._observer = new MutationObserver(resolve);
    this._observer.observe(root, { childList: true, subtree: true, attributes: true, attributeFilter: ["id"] });
  }

  _bind(target) {
    if (target !== this._target) {
      if (this._target) {
        for (const ev of stateEvents) this._target.removeEventListener(ev, this._onStateChange);
        this._target.removeEventListener("timeupdate", this._onTimeUpdate);
      }
      this._target = target;
      if (this._target) {
        for (const ev of stateEvents) this._target.addEventListener(ev, this._onStateChange);
        this._target.addEventListener("timeupdate", this._onTimeUpdate);
      }
    }
    this._updateControls();
  }

  _updateTime() {
    const t = this._target;
    if (!t) return;
    const duration = t.duration ?? 0;
    const current = t.currentTime ?? 0;
    if (duration > 0) {
      this._slider.max = String(duration);
      this._slider.value = String(current);
      this._slider.style.setProperty("--progress", `${(current / duration) * 100}%`);
      this._output.textContent = `${formatTime(current)} / ${formatTime(duration)}`;
    }
    this._timelinePanel.setTime(current);
  }

  _syncClipSelect(ctrl) {
    const actions = ctrl?.actions ?? [];
    const clips = ctrl?.playback?.clips ?? [];
    if (actions.length > 1) {
      const allowNone = ctrl.selected?.action == null;
      const key = `action:${allowNone}:${actions.map((a) => `${a.id}=${a.label}`).join("|")}`;
      if (this._clipKey !== key) {
        this._clipSelect.replaceChildren();
        if (allowNone) this._clipSelect.add(new Option("无动作", ""));
        for (const a of actions) this._clipSelect.add(new Option(a.label, a.id));
        this._clipKey = key;
      }
      this._clipMode = "action";
      this._clipSelect.value = ctrl.selected?.action ?? actions[0].id;
      this._clipSelect.hidden = false;
      return;
    }
    if (actions.length === 0 && clips.length > 1) {
      const key = `clip:${clips.map((c) => c.name).join("|")}`;
      if (this._clipKey !== key) {
        this._clipSelect.replaceChildren();
        for (const c of clips) this._clipSelect.add(new Option(formatClipLabel(c.name), c.name));
        this._clipKey = key;
      }
      this._clipMode = "clip";
      this._clipSelect.value = ctrl.playback.record ?? clips[0].name;
      this._clipSelect.hidden = false;
      return;
    }
    this._clipMode = null;
    this._clipKey = "";
    this._clipSelect.hidden = true;
  }

  _updateControls() {
    const t = this._target;
    const ctrl = t?.sceneControls;
    const tl = t?.timeline ?? null;
    const duration = t?.duration ?? 0;
    const current = t?.currentTime ?? 0;
    const hasFinite = duration > 0;
    const hasResident = Boolean(ctrl?.resident);
    const ready = Boolean(t && (hasFinite || hasResident));
    const playing = Boolean(ready && !t.paused);

    this._button.disabled = !ready;
    this._button.toggleAttribute("data-playing", playing);
    this._button.setAttribute("aria-label", playing ? "暂停" : "播放");
    this._button.title = playing ? "暂停" : "播放";

    this._syncClipSelect(ctrl);

    this._scrubber.hidden = !hasFinite;
    this._slider.disabled = !hasFinite;
    this._slider.max = String(duration);
    this._slider.value = String(current);
    this._slider.style.setProperty("--progress", `${duration > 0 ? (current / duration) * 100 : 0}%`);
    this._output.textContent = `${formatTime(current)} / ${formatTime(duration)}`;

    this._continuousLabel.hidden = hasFinite || !hasResident;
    this._fxGroup.hidden = !hasResident;
    if (hasResident) {
      const on = Boolean(t.residentEnabled);
      this._fxToggle.setAttribute("aria-pressed", String(on));
      this._fxReplay.hidden = !on;
    }

    const trackCount = tl?.roots?.length ?? 0;
    this._timelineToggle.hidden = trackCount === 0;
    this._timelineToggle.disabled = trackCount === 0;
    this._trackBadge.textContent = trackCount > 0 ? `${trackCount} 轨` : "";
    if (trackCount === 0 && this.timelineExpanded) this.timelineExpanded = false;

    this._timelinePanel.setTimeline(tl);
    this._timelinePanel.setTime(current);
  }
}

if (!customElements.get("icexiv-controls")) customElements.define("icexiv-controls", IcexivControls);
