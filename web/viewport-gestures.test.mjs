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
const { IcexivViewport, mapScreenOrbitDelta } = await import("./icexiv-viewport.js");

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

// Exact mirror of Rust `camera_uniform_and_vfx_view` camera basis & projection
// so gesture tests verify actual projected screen-space motion (NDC) for all roll angles.
function buildCameraBasis(cam, w = 701, h = 496, center = [0, 0, 0], radius = 1) {
  const aspect = w / Math.max(1, h);
  const distance = radius * Math.max(1.15, 2.8 / cam.zoom / Math.min(1, aspect));
  const pitch = Math.max(-1.35, Math.min(1.35, cam.pitch));
  const yaw = cam.yaw;
  const roll = cam.roll ?? 0;

  const viewDir = [
    Math.sin(yaw) * Math.cos(pitch),
    Math.sin(pitch),
    Math.cos(yaw) * Math.cos(pitch),
  ];
  // right_0 = normalize(Y x view_dir)
  let r0 = [viewDir[2], 0, -viewDir[0]];
  const r0Len = Math.hypot(r0[0], r0[1], r0[2]);
  r0 = r0Len > 0 ? r0.map(v => v / r0Len) : [1, 0, 0];
  // up_0 = view_dir x right_0
  const u0 = [
    viewDir[1] * r0[2] - viewDir[2] * r0[1],
    viewDir[2] * r0[0] - viewDir[0] * r0[2],
    viewDir[0] * r0[1] - viewDir[1] * r0[0],
  ];
  const cosR = Math.cos(roll);
  const sinR = Math.sin(roll);
  const right = [
    r0[0] * cosR + u0[0] * sinR,
    r0[1] * cosR + u0[1] * sinR,
    r0[2] * cosR + u0[2] * sinR,
  ];
  const up = [
    u0[0] * cosR - r0[0] * sinR,
    u0[1] * cosR - r0[1] * sinR,
    u0[2] * cosR - r0[2] * sinR,
  ];
  const target = [
    center[0] + (right[0] * cam.pan[0] + up[0] * cam.pan[1]) * radius,
    center[1] + (right[1] * cam.pan[0] + up[1] * cam.pan[1]) * radius,
    center[2] + (right[2] * cam.pan[0] + up[2] * cam.pan[1]) * radius,
  ];
  const eye = [
    target[0] + viewDir[0] * distance,
    target[1] + viewDir[1] * distance,
    target[2] + viewDir[2] * distance,
  ];
  const tanHalfFov = Math.tan(Math.PI / 8);
  const dot = (a, b) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
  return {
    viewDir,
    right,
    up,
    target,
    eye,
    projectNdc(worldPoint) {
      const rel = [worldPoint[0] - eye[0], worldPoint[1] - eye[1], worldPoint[2] - eye[2]];
      const xCam = dot(rel, right);
      const yCam = dot(rel, up);
      const zCam = dot(rel, viewDir);
      const depth = -zCam;
      assert.ok(depth > 0, "projected point must stay in front of camera");
      return [xCam / (depth * aspect * tanHalfFov), yCam / (depth * tanHalfFov)];
    },
  };
}

function makeKeyEvent(key) {
  let prevented = false;
  return {
    key,
    preventDefault() { prevented = true; },
    get defaultPrevented() { return prevented; },
  };
}

test("roll=0 orbit and pan are bit-identical to unrolled behavior", async () => {
  for (const pitch of [-1.35, -0.4, 0, 0.1, 1.35]) {
    const [dYaw, dPitch] = mapScreenOrbitDelta(-0.17, 0.09, pitch, 0);
    assert.ok(Object.is(dYaw, -0.17), `expected bit-identical yaw delta at pitch=${pitch}`);
    assert.ok(Object.is(dPitch, 0.09), `expected bit-identical pitch delta at pitch=${pitch}`);
  }

  const { vp, canvas } = createViewport(701, 496);
  await vp.setCamera({ yaw: 0.35, pitch: 0.1, roll: 0, zoom: 1, pan: [0, 0] });
  const before = vp.getCamera();

  canvas.onpointerdown(makePointerEvent({ pointerId: 1, pointerType: "mouse", button: 0, clientX: 100, clientY: 100 }));
  canvas.onpointermove(makePointerEvent({ pointerId: 1, pointerType: "mouse", button: 0, clientX: 125, clientY: 115 }));
  canvas.onpointerup(makePointerEvent({ pointerId: 1, pointerType: "mouse", button: 0 }));

  const after = vp.getCamera();
  assert.ok(Object.is(after.yaw, before.yaw - 25 * 0.01));
  assert.ok(Object.is(after.pitch, before.pitch + 15 * 0.01));
});

test("Issue #20 & arbitrary roll angles: mouse orbit, touch orbit, keyboard orbit, mouse pan, and two-finger pan follow rolled screen directions", async () => {
  const cases = [
    // Exact Issue #20 diagnostic camera state (weapon #47470, roll = -90°).
    { name: "issue-20", yaw: 3.40250000000002, pitch: -0.010000000000000469, roll: -Math.PI / 2 },
    { name: "roll-0", yaw: 0.35, pitch: 0.1, roll: 0 },
    { name: "roll-+90", yaw: 0.35, pitch: 0.1, roll: Math.PI / 2 },
    { name: "roll--90", yaw: 0.35, pitch: 0.1, roll: -Math.PI / 2 },
    { name: "roll-180", yaw: 0.35, pitch: 0.1, roll: Math.PI },
    { name: "roll-+45-low-pitch", yaw: 0.35, pitch: 0.1, roll: Math.PI / 4 },
    { name: "roll-+45-high-pitch", yaw: 0.65, pitch: 0.8, roll: Math.PI / 4 },
    { name: "roll--45-neg-pitch", yaw: -1.1, pitch: -1.0, roll: -Math.PI / 4 },
  ];

  const W = 701;
  const H = 496;

  for (const c of cases) {
    const { vp, canvas } = createViewport(W, H);

    // 1. Mouse left-drag orbit & mobile single-finger touch orbit (right, left, down, up).
    for (const pointerType of ["mouse", "touch"]) {
      for (const [label, dx, dy, expectAxis, expectSign] of [
        ["drag-right", 3, 0, 0, +1],
        ["drag-left", -3, 0, 0, -1],
        ["drag-down", 0, 3, 1, -1],
        ["drag-up", 0, -3, 1, +1],
      ]) {
        await vp.setCamera({ yaw: c.yaw, pitch: c.pitch, roll: c.roll, zoom: 1, pan: [0, 0] });
        const before = buildCameraBasis(vp.getCamera(), W, H);
        const frontPoint = before.viewDir.map(v => v * 0.5);

        canvas.onpointerdown(makePointerEvent({ pointerId: 1, pointerType, button: 0, clientX: 200, clientY: 200 }));
        canvas.onpointermove(makePointerEvent({ pointerId: 1, pointerType, button: 0, clientX: 200 + dx, clientY: 200 + dy }));
        canvas.onpointerup(makePointerEvent({ pointerId: 1, pointerType, button: 0 }));

        const after = buildCameraBasis(vp.getCamera(), W, H);
        const ndc = after.projectNdc(frontPoint);
        const primary = ndc[expectAxis];
        const ortho = ndc[1 - expectAxis];
        assert.ok(
          primary * expectSign > 1e-3,
          `${c.name} ${pointerType} ${label}: expected primary axis sign ${expectSign}, got ndc=${JSON.stringify(ndc)}`,
        );
        assert.ok(
          Math.abs(ortho / primary) < 0.02,
          `${c.name} ${pointerType} ${label}: off-axis drift too high: ndc=${JSON.stringify(ndc)}`,
        );
      }
    }

    // 2. Keyboard arrow keys follow rolled screen directions (matching roll=0 conventions).
    for (const [key, expectAxis, expectSign] of [
      ["ArrowLeft", 0, +1],
      ["ArrowRight", 0, -1],
      ["ArrowUp", 1, -1],
      ["ArrowDown", 1, +1],
    ]) {
      await vp.setCamera({ yaw: c.yaw, pitch: c.pitch, roll: c.roll, zoom: 1, pan: [0, 0] });
      const before = buildCameraBasis(vp.getCamera(), W, H);
      const frontPoint = before.viewDir.map(v => v * 0.5);

      const ev = makeKeyEvent(key);
      canvas.onkeydown(ev);
      assert.equal(ev.defaultPrevented, true);

      const after = buildCameraBasis(vp.getCamera(), W, H);
      const ndc = after.projectNdc(frontPoint);
      const primary = ndc[expectAxis];
      const ortho = ndc[1 - expectAxis];
      assert.ok(
        primary * expectSign > 1e-2,
        `${c.name} ${key}: expected primary axis sign ${expectSign}, got ndc=${JSON.stringify(ndc)}`,
      );
      assert.ok(
        Math.abs(ortho / primary) < 0.08,
        `${c.name} ${key}: off-axis drift too high: ndc=${JSON.stringify(ndc)}`,
      );
    }

    // 3. Mouse pan (right-click, middle-click, Shift+left-click): 1:1 CSS pixel tracking on rolled screen.
    for (const panInit of [
      { label: "right-drag", button: 2, shiftKey: false },
      { label: "middle-drag", button: 1, shiftKey: false },
      { label: "shift-left-drag", button: 0, shiftKey: true },
    ]) {
      await vp.setCamera({ yaw: c.yaw, pitch: c.pitch, roll: c.roll, zoom: 1, pan: [0, 0] });
      canvas.onpointerdown(makePointerEvent({ pointerId: 2, pointerType: "mouse", ...panInit, clientX: 200, clientY: 200 }));
      canvas.onpointermove(makePointerEvent({ pointerId: 2, pointerType: "mouse", ...panInit, clientX: 240, clientY: 225 }));
      canvas.onpointerup(makePointerEvent({ pointerId: 2, pointerType: "mouse", ...panInit }));

      const after = buildCameraBasis(vp.getCamera(), W, H);
      const [ndcX, ndcY] = after.projectNdc([0, 0, 0]);
      const pxX = ndcX * (W / 2);
      const pxY = -ndcY * (H / 2);
      assert.ok(Math.abs(pxX - 40) < 1e-6, `${c.name} ${panInit.label}: expected +40px right, got ${pxX}`);
      assert.ok(Math.abs(pxY - 25) < 1e-6, `${c.name} ${panInit.label}: expected +25px down, got ${pxY}`);
    }

    // 4. Mobile two-finger touch pan + pinch zoom under roll.
    await vp.setCamera({ yaw: c.yaw, pitch: c.pitch, roll: c.roll, zoom: 1, pan: [0, 0] });
    canvas.onpointerdown(makePointerEvent({ pointerId: 10, pointerType: "touch", clientX: 150, clientY: 200 }));
    canvas.onpointerdown(makePointerEvent({ pointerId: 11, pointerType: "touch", clientX: 250, clientY: 200 }));
    // Shift both fingers right (+30) and down (+20) while expanding spacing 100px -> 120px (1.2x zoom).
    canvas.onpointermove(makePointerEvent({ pointerId: 10, pointerType: "touch", clientX: 170, clientY: 220 }));
    canvas.onpointermove(makePointerEvent({ pointerId: 11, pointerType: "touch", clientX: 290, clientY: 220 }));
    canvas.onpointerup(makePointerEvent({ pointerId: 10, pointerType: "touch" }));
    canvas.onpointerup(makePointerEvent({ pointerId: 11, pointerType: "touch" }));

    const afterTouch = vp.getCamera();
    assert.ok(afterTouch.zoom > 1.15, `${c.name} two-finger pinch should zoom in, got ${afterTouch.zoom}`);
    const afterTouchBasis = buildCameraBasis(afterTouch, W, H);
    const [touchNdcX, touchNdcY] = afterTouchBasis.projectNdc([0, 0, 0]);
    assert.ok(touchNdcX > 0.05, `${c.name} two-finger pan right should move model +x_ndc, got ${touchNdcX}`);
    assert.ok(touchNdcY < -0.05, `${c.name} two-finger pan down should move model -y_ndc, got ${touchNdcY}`);
  }
});

test("orbit mapping stays finite, bounded, and cleanly clamped near pitch poles (±1.35 and ±π/2)", async () => {
  for (const pitch of [-Math.PI / 2, -1.35, 1.35, Math.PI / 2]) {
    for (const roll of [-Math.PI, -Math.PI / 2, -Math.PI / 4, 0, Math.PI / 4, Math.PI / 2, Math.PI]) {
      const [dYaw, dPitch] = mapScreenOrbitDelta(-0.1, 0.05, pitch, roll);
      assert.ok(Number.isFinite(dYaw) && Number.isFinite(dPitch), `non-finite at pitch=${pitch}, roll=${roll}`);
      assert.ok(Math.abs(dYaw) < 2.0 && Math.abs(dPitch) < 0.5, `unbounded at pitch=${pitch}, roll=${roll}`);
    }
  }
  assert.deepEqual(mapScreenOrbitDelta(-0.1, 0.05, 0.2, Number.NaN), [-0.1, 0.05]);

  // At roll = -π/2 and pitch = 1.35 (upper clamp), dragging right clamps pitch cleanly
  // while dragging down still smoothly orbits yaw without NaN or inversion.
  const { vp, canvas } = createViewport(400, 400);
  await vp.setCamera({ yaw: 0.5, pitch: 1.35, roll: -Math.PI / 2, zoom: 1, pan: [0, 0] });
  canvas.onpointerdown(makePointerEvent({ pointerId: 1, pointerType: "mouse", button: 0, clientX: 200, clientY: 200 }));
  canvas.onpointermove(makePointerEvent({ pointerId: 1, pointerType: "mouse", button: 0, clientX: 250, clientY: 200 }));
  assert.equal(vp.getCamera().pitch, 1.35);
  canvas.onpointermove(makePointerEvent({ pointerId: 1, pointerType: "mouse", button: 0, clientX: 250, clientY: 230 }));
  assert.ok(vp.getCamera().yaw > 0.5, "vertical drag at roll=-π/2 must still orbit yaw at clamped pitch");
  assert.ok(Number.isFinite(vp.getCamera().yaw) && Number.isFinite(vp.getCamera().pitch));
  canvas.onpointerup(makePointerEvent({ pointerId: 1, pointerType: "mouse", button: 0 }));
});
