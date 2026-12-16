import { test } from "node:test";
import assert from "node:assert/strict";

function installDomGlobals() {
  const registered = new Map();
  class FakeEvent extends Event {
    constructor(type, init = {}) {
      super(type, init);
      this.detail = init.detail;
    }
  }
  class FakeCanvas {
    clientWidth = 326;
    clientHeight = 304;
    #captured = new Set();
    throwOnCapture = false;
    getBoundingClientRect() { return { width: this.clientWidth, height: this.clientHeight }; }
    addEventListener() {}
    transferControlToOffscreen() { return { width: this.clientWidth, height: this.clientHeight }; }
    setPointerCapture(id) {
      if (this.throwOnCapture) throw new DOMException("No active pointer", "NotFoundError");
      this.#captured.add(id);
    }
    hasPointerCapture(id) { return this.#captured.has(id); }
    releaseCapture(id) { this.#captured.delete(id); }
    cloneNode() { return new FakeCanvas(); }
    replaceWith() {}
  }
  class FakeHTMLElement extends EventTarget {
    style = { setProperty() {}, removeProperty() {} };
    hidden = false;
    attachShadow() {
      const canvas = new FakeCanvas();
      this.shadowRoot = {
        innerHTML: "",
        querySelector: (sel) => (sel === "canvas" ? canvas : null),
      };
      return this.shadowRoot;
    }
    setAttribute() {}
    removeAttribute() {}
  }

  globalThis.HTMLElement = FakeHTMLElement;
  globalThis.CustomEvent = FakeEvent;
  globalThis.customElements = {
    get: (name) => registered.get(name),
    define: (name, ctor) => registered.set(name, ctor),
  };
  globalThis.ResizeObserver = class { observe() {} disconnect() {} };
  globalThis.IntersectionObserver = class { observe() {} disconnect() {} };
  globalThis.devicePixelRatio = 1;
  globalThis.window = { addEventListener() {}, removeEventListener() {} };
  globalThis.document = { hidden: false, addEventListener() {}, removeEventListener() {} };
  globalThis.requestAnimationFrame = () => 1;
  globalThis.cancelAnimationFrame = () => {};
}

installDomGlobals();
const { IcexivViewport } = await import("./icexiv-viewport.js");

function makePointerEvent(props) {
  let prevented = false;
  return {
    pointerId: 1,
    pointerType: "touch",
    isPrimary: true,
    button: 0,
    shiftKey: false,
    clientX: 0,
    clientY: 0,
    preventDefault() { prevented = true; },
    get defaultPrevented() { return prevented; },
    ...props,
  };
}

function createViewport(width = 326, height = 304) {
  const vp = new IcexivViewport();
  const canvas = vp.shadowRoot.querySelector("canvas");
  canvas.clientWidth = width;
  canvas.clientHeight = height;
  const cameraEvents = [];
  let frameCount = 0;
  vp.addEventListener("camerachange", (e) => cameraEvents.push(e.detail));
  vp.frame = () => { frameCount += 1; };
  return {
    vp,
    canvas,
    cameraEvents,
    get frameCount() { return frameCount; },
    resetCounters() { cameraEvents.length = 0; frameCount = 0; },
  };
}

test("two-finger pan uses matching sign, preserves yaw/pitch, and emits single atomic event with pinch", () => {
  const ctx = createViewport(326, 304);
  const { vp, canvas, cameraEvents, resetCounters } = ctx;
  const start = vp.getCamera();

  // Start two fingers 100px apart centered at (150, 150).
  canvas.onpointerdown(makePointerEvent({ pointerId: 1, clientX: 100, clientY: 150 }));
  canvas.onpointerdown(makePointerEvent({ pointerId: 2, clientX: 200, clientY: 150 }));
  resetCounters();

  // Translate both fingers right (+30px) and down (+20px) while keeping 100px spacing.
  // First finger moves by (+30, +20): midpoint shifts by (+15, +10), dist changes slightly.
  canvas.onpointermove(makePointerEvent({ pointerId: 1, clientX: 130, clientY: 170 }));
  // Second finger catches up (+30, +20): midpoint shifts another (+15, +10), dist returns to 100px.
  canvas.onpointermove(makePointerEvent({ pointerId: 2, clientX: 230, clientY: 170 }));

  const after = vp.getCamera();
  assert.equal(after.yaw, start.yaw, "two-finger drag must not change yaw");
  assert.equal(after.pitch, start.pitch, "two-finger drag must not change pitch");
  // Dragging right (+dx) decreases pan[0]; dragging down (+dy) increases pan[1].
  assert.ok(after.pan[0] < start.pan[0], `expected pan[0] to decrease when dragging right: ${after.pan[0]} vs ${start.pan[0]}`);
  assert.ok(after.pan[1] > start.pan[1], `expected pan[1] to increase when dragging down: ${after.pan[1]} vs ${start.pan[1]}`);
  // Two pointermove events -> exactly two atomic camera updates and two frame calls (not four).
  assert.equal(cameraEvents.length, 2);
  assert.equal(ctx.frameCount, 2);
});

test("pinch enforces MIN_PINCH_DIST guard and clamps single-frame zoom ratio to [0.5, 2.0]", () => {
  const { vp, canvas, cameraEvents, resetCounters } = createViewport(400, 400);
  vp.setZoom(1.0);
  resetCounters();

  // Fingers start too close (dist = 8 < 16): moving to 20px must NOT zoom on this frame.
  canvas.onpointerdown(makePointerEvent({ pointerId: 1, clientX: 100, clientY: 100 }));
  canvas.onpointerdown(makePointerEvent({ pointerId: 2, clientX: 108, clientY: 100 }));
  canvas.onpointermove(makePointerEvent({ pointerId: 2, clientX: 120, clientY: 100 }));
  assert.equal(vp.getCamera().zoom, 1.0, "zoom must be skipped while previous dist < MIN_PINCH_DIST");

  // Now previous dist is 20 (>= 16). Jump to 120px (6x raw ratio) -> clamped to 2.0x.
  canvas.onpointermove(makePointerEvent({ pointerId: 2, clientX: 220, clientY: 100 }));
  assert.equal(vp.getCamera().zoom, 2.0, "single-frame zoom-in must clamp at 2.0x");

  // Jump from 120px down to 20px (1/6 raw ratio, still >= 16) -> clamped to 0.5x.
  canvas.onpointermove(makePointerEvent({ pointerId: 2, clientX: 120, clientY: 100 }));
  assert.equal(vp.getCamera().zoom, 1.0, "single-frame zoom-out must clamp at 0.5x");
  assert.ok(cameraEvents.length >= 2);
});

test("lifting 2->1 finger suppresses single-finger orbit until all fingers lift", () => {
  const { vp, canvas, resetCounters } = createViewport(326, 304);
  canvas.onpointerdown(makePointerEvent({ pointerId: 1, clientX: 100, clientY: 100 }));
  canvas.onpointerdown(makePointerEvent({ pointerId: 2, clientX: 200, clientY: 100 }));
  canvas.onpointerup(makePointerEvent({ pointerId: 2, clientX: 200, clientY: 100 }));
  resetCounters();

  const before = vp.getCamera();
  // Remaining finger drifts before leaving the screen: must NOT rotate camera.
  canvas.onpointermove(makePointerEvent({ pointerId: 1, clientX: 160, clientY: 140 }));
  assert.deepEqual(vp.getCamera(), before, "2->1 finger lift must not trigger orbit snap");

  // Lift the final finger (and fire duplicate lostpointercapture).
  canvas.onpointerup(makePointerEvent({ pointerId: 1, clientX: 160, clientY: 140 }));
  canvas.onlostpointercapture(makePointerEvent({ pointerId: 1, clientX: 160, clientY: 140 }));

  // Fresh single-finger touch now orbits normally.
  canvas.onpointerdown(makePointerEvent({ pointerId: 3, clientX: 100, clientY: 100 }));
  canvas.onpointermove(makePointerEvent({ pointerId: 3, clientX: 150, clientY: 120 }));
  const after = vp.getCamera();
  assert.notEqual(after.yaw, before.yaw, "fresh single-finger touch after full lift must orbit");
  assert.notEqual(after.pitch, before.pitch);
});

test("lifting 3->2 fingers re-anchors pinch baseline without pan or zoom jump", () => {
  const { vp, canvas, resetCounters } = createViewport(400, 400);
  vp.setZoom(1.0);
  // Three fingers placed at (100, 100), (200, 100), and (320, 260).
  canvas.onpointerdown(makePointerEvent({ pointerId: 1, clientX: 100, clientY: 100 }));
  canvas.onpointerdown(makePointerEvent({ pointerId: 2, clientX: 200, clientY: 100 }));
  canvas.onpointerdown(makePointerEvent({ pointerId: 3, clientX: 320, clientY: 260 }));
  resetCounters();

  // Lift finger 1 (which was part of the initial pair). Pinch must re-anchor to fingers 2 & 3.
  canvas.onpointerup(makePointerEvent({ pointerId: 1, clientX: 100, clientY: 100 }));
  const anchored = vp.getCamera();

  // Zero-displacement move on finger 2 must cause zero pan/zoom jump.
  canvas.onpointermove(makePointerEvent({ pointerId: 2, clientX: 200, clientY: 100 }));
  assert.deepEqual(vp.getCamera(), anchored, "3->2 transition must re-anchor without jumping");
});

test("desktop right-click pan uses dynamic viewport pan scale and tolerates capture errors", () => {
  const { vp, canvas } = createViewport(580, 580);
  vp.setZoom(1.0);
  const start = vp.getCamera();

  canvas.onpointerdown(makePointerEvent({
    pointerId: 10,
    pointerType: "mouse",
    button: 2,
    clientX: 200,
    clientY: 200,
  }));
  canvas.onpointermove(makePointerEvent({
    pointerId: 10,
    pointerType: "mouse",
    button: 2,
    clientX: 250,
    clientY: 230,
  }));
  const after = vp.getCamera();
  const expectedScale = (2 * 2.8 * Math.tan(Math.PI / 8)) / 580;
  assert.ok(Math.abs((after.pan[0] - start.pan[0]) - (-50 * expectedScale)) < 1e-9);
  assert.ok(Math.abs((after.pan[1] - start.pan[1]) - (30 * expectedScale)) < 1e-9);
  assert.equal(after.yaw, start.yaw);
  canvas.onpointerup(makePointerEvent({ pointerId: 10, pointerType: "mouse", button: 2 }));

  // setPointerCapture throwing must not break touch state machine.
  canvas.throwOnCapture = true;
  assert.doesNotThrow(() => {
    canvas.onpointerdown(makePointerEvent({ pointerId: 20, clientX: 50, clientY: 50 }));
    canvas.onpointerdown(makePointerEvent({ pointerId: 21, clientX: 150, clientY: 50 }));
    canvas.onpointermove(makePointerEvent({ pointerId: 21, clientX: 170, clientY: 70 }));
    canvas.onpointerup(makePointerEvent({ pointerId: 20 }));
    canvas.onpointerup(makePointerEvent({ pointerId: 21 }));
  });

  // Shadow DOM markup includes touch selection guards and touch gesture aria-label.
  assert.match(vp.shadowRoot.innerHTML, /user-select:\s*none/);
  assert.match(vp.shadowRoot.innerHTML, /-webkit-touch-callout:\s*none/);
  assert.match(vp.shadowRoot.innerHTML, /双指拖动平移/);
  assert.match(vp.shadowRoot.innerHTML, /双指捏合缩放/);
});
