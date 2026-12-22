import { test } from "node:test";
import assert from "node:assert/strict";
import { applyActionSequenceTiming, createActionPoseSampler } from "./scene-recipes.js";

const A_POSE = Float32Array.from([-999, -999, -999]);

function fakeClip(name, duration) {
  let sampled = null;
  return {
    name,
    durationSeconds: () => duration,
    sample(t) {
      assert.ok(t >= 0 && t <= duration, `${name}: sample time ${t} out of [0, ${duration}]`);
      sampled = t;
    },
    blendCurrent() {},
    pose: () => Float32Array.from([1, sampled]),
  };
}

function isAPose(pose) {
  return pose === A_POSE || pose[0] === A_POSE[0];
}

test("no-loopRange action (#57 style) clamps at t == end and seek(duration) without A-pose", () => {
  const end = 100 / 30;
  const papDur = Math.fround(100 / 30); // 3.3333332538604736
  const clip = fakeClip("cbem_salute_gcc", papDur);
  const sampler = createActionPoseSampler({
    windows: [{ name: "cbem_salute_gcc", start: 0, end, occurrence: 0 }],
    decoded: new Map([["cbem_salute_gcc", clip]]),
    loopRange: null,
    actor: true,
    gap: A_POSE,
    readPose: c => c.pose(),
  });

  assert.equal(sampler.timing.loopRange, null);
  const startPose = sampler.sample(0);
  assert.equal(isAPose(startPose), false);
  assert.equal(startPose[1], 0);

  const endPose = sampler.sample(end);
  assert.equal(isAPose(endPose), false, "t == end must not fall back to A-pose");
  assert.equal(endPose[1], papDur);

  const pastEndPose = sampler.sample(end + 0.25);
  assert.equal(isAPose(pastEndPose), false, "seek past end must hold final keyframe");
  assert.equal(pastEndPose[1], papDur);
});

test("f32 micro-overshoot (#156 push-ups style) snaps poseLoopRange to loopWindow.end", () => {
  const startClip = fakeClip("cbem_pushup_st", Math.fround(85 / 30));
  const loopPapDur = Math.fround(1.6); // 1.600000023841858 > 1.6
  assert.ok(loopPapDur > 1.6);
  const loopClip = fakeClip("cbem_pushup_lp", loopPapDur);
  const sampler = createActionPoseSampler({
    windows: [
      { name: "cbem_pushup_st", start: 0, end: 3.5, occurrence: 0 },
      { name: "cbem_pushup_lp", start: 3.5, end: 5.1, occurrence: 1 },
    ],
    decoded: new Map([
      ["cbem_pushup_st", startClip],
      ["cbem_pushup_lp", loopClip],
    ]),
    loopRange: [3.5, 5.1],
    actor: true,
    gap: A_POSE,
    readPose: c => c.pose(),
  });

  assert.deepEqual(sampler.timing.loopRange, [3.5, 5.1]);
  assert.equal(sampler.end, 5.1);

  for (const t of [3.5, 5.083333333333333, 5.1, 5.10000001, 6.7]) {
    const pose = sampler.sample(t);
    assert.equal(isAPose(pose), false, `t=${t} must not return A-pose`);
  }
  assert.equal(sampler.sample(5.1)[1], 0);

  const payload = { loopRange: [3.5, 5.1], preview: { loopRange: [3.5, 5.1], actionEnd: 5.1 } };
  applyActionSequenceTiming(payload, sampler.timing);
  assert.deepEqual(payload.loopRange, [3.5, 5.1]);
  assert.deepEqual(payload.preview.loopRange, [3.5, 5.1]);
  assert.equal(payload.preview.actionEnd, 5.1);
});

test("true PAP overshoot + persistent_loop (#65 & #332 style) extends loopWindow and syncs Rust timing", () => {
  // #65: win=[0, 3.9333], papDur=4.0, persistent_loop keeps age growing monotonically past 4.0.
  const winEnd = 118 / 30;
  const cheer = fakeClip("cbem_cheer", 4.0);
  const sampler = createActionPoseSampler({
    windows: [{ name: "cbem_cheer", start: 0, end: winEnd, occurrence: 0 }],
    decoded: new Map([["cbem_cheer", cheer]]),
    loopRange: [0, winEnd],
    actor: true,
    gap: A_POSE,
    readPose: c => c.pose(),
  });

  assert.deepEqual(sampler.timing.loopRange, [0, 4.0]);
  assert.equal(sampler.timing.actionEnd, 4.0);
  assert.equal(sampler.end, 4.0);

  for (const t of [3.933333333333333, 3.95, 3.983333333333333, 4.0, 7.95, 8.0]) {
    const pose = sampler.sample(t);
    assert.equal(isAPose(pose), false, `persistent_loop t=${t} must not return A-pose`);
    assert.equal(sampler.windowAt(t)?.name, "cbem_cheer");
  }

  const payload65 = { loopRange: [0, winEnd], preview: { loopRange: [0, winEnd], actionEnd: winEnd } };
  applyActionSequenceTiming(payload65, sampler.timing);
  assert.deepEqual(payload65.loopRange, [0, 4.0]);
  assert.deepEqual(payload65.preview.loopRange, [0, 4.0]);
  assert.equal(payload65.preview.actionEnd, 4.0);

  // #332: start>0 overshoot extends both loopWindow.end and actionEnd.
  const intro = fakeClip("intro", 9.0667);
  const loop = fakeClip("loop", 2.8333);
  const sampler332 = createActionPoseSampler({
    windows: [
      { name: "intro", start: 0, end: 9.0667, occurrence: 0 },
      { name: "loop", start: 9.0667, end: 11.4, occurrence: 1 },
    ],
    decoded: new Map([["intro", intro], ["loop", loop]]),
    loopRange: [9.0667, 11.4],
    actor: true,
    gap: A_POSE,
    readPose: c => c.pose(),
  });
  assert.ok(Math.abs(sampler332.timing.loopRange[1] - 11.9) < 1e-6);
  assert.ok(Math.abs(sampler332.timing.actionEnd - 11.9) < 1e-6);
  assert.equal(isAPose(sampler332.sample(11.6)), false);

  const payload332 = { loopRange: [9.0667, 11.4], preview: { loopRange: [9.0667, 11.4], actionEnd: 11.4 } };
  applyActionSequenceTiming(payload332, sampler332.timing);
  assert.ok(Math.abs(payload332.loopRange[1] - 11.9) < 1e-6);
  assert.ok(Math.abs(payload332.preview.actionEnd - 11.9) < 1e-6);
});

test("true PAP overshoot truncates poseLoopRange when extending would overlap the next window", () => {
  const loopClip = fakeClip("loop", 2.5);
  const outroClip = fakeClip("outro", 1.5);
  const adjacent = createActionPoseSampler({
    windows: [
      { name: "loop", start: 0, end: 2.0, occurrence: 0 },
      { name: "outro", start: 2.0, end: 3.5, occurrence: 1 },
    ],
    decoded: new Map([["loop", loopClip], ["outro", outroClip]]),
    loopRange: [0, 2.0],
    actor: true,
    gap: A_POSE,
    readPose: c => c.pose(),
  });
  assert.deepEqual(adjacent.timing.loopRange, [0, 2.0]);
  assert.equal(adjacent.windows[0].end, 2.0);
  assert.equal(isAPose(adjacent.sample(2.0)), false);
  assert.equal(adjacent.sample(2.0)[1], 0);

  // When a non-overlapping gap exists before nextWindow and rawEnd fits, extend without overlapping.
  const spaced = createActionPoseSampler({
    windows: [
      { name: "loop", start: 0, end: 2.0, occurrence: 0 },
      { name: "outro", start: 2.6, end: 4.0, occurrence: 1 },
    ],
    decoded: new Map([["loop", loopClip], ["outro", outroClip]]),
    loopRange: [0, 2.0],
    actor: true,
    gap: A_POSE,
    readPose: c => c.pose(),
  });
  assert.deepEqual(spaced.timing.loopRange, [0, 2.5]);
  assert.equal(spaced.windows[0].end, 2.5);
  assert.equal(isAPose(spaced.sample(2.3)), false);
});

test("leading and trailing gaps (#86 throw snowball style) clamp for actor only, preserving hand and mid-gap behavior", () => {
  const start = 1 / 30;
  const end = 1.8;
  const papDur = Math.fround(53 / 30);
  const clip = fakeClip("cbem_throw_snow", papDur);

  const actorSampler = createActionPoseSampler({
    windows: [{ name: "cbem_throw_snow", start, end, occurrence: 0 }],
    decoded: new Map([["cbem_throw_snow", clip]]),
    loopRange: null,
    actor: true,
    gap: A_POSE,
    readPose: c => c.pose(),
  });
  // Leading 1-frame gap at t=0 and t=1/60 clamps to first frame of firstWindow.
  assert.equal(isAPose(actorSampler.sample(0)), false);
  assert.equal(actorSampler.sample(0)[1], 0);
  assert.equal(actorSampler.sample(1 / 60)[1], 0);
  // Trailing VFX tail (1.8..1.9333) clamps to last frame of lastWindow.
  assert.equal(isAPose(actorSampler.sample(1.8)), false);
  assert.equal(actorSampler.sample(1.8)[1], papDur);
  assert.equal(actorSampler.sample(1.9333)[1], papDur);

  // Non-actor ("hand") target must keep returning gap outside windows.
  const handGap = Float32Array.from([1, 0, 0, 0]);
  const handSampler = createActionPoseSampler({
    windows: [{ name: "cbem_throw_snow", start, end, occurrence: 0 }],
    decoded: new Map([["cbem_throw_snow", clip]]),
    loopRange: null,
    actor: false,
    gap: handGap,
    readPose: c => c.pose(),
  });
  assert.equal(handSampler.sample(0), handGap);
  assert.equal(handSampler.sample(1.85), handGap);

  // Intentional mid-action gap between two windows still reports null window and returns gap.
  const first = fakeClip("first", 0.1);
  const second = fakeClip("second", 0.1);
  const midGapSampler = createActionPoseSampler({
    windows: [
      { name: "first", start: 0, end: 0.1, occurrence: 0 },
      { name: "second", start: 0.2, end: 0.3, occurrence: 1 },
    ],
    decoded: new Map([["first", first], ["second", second]]),
    loopRange: null,
    actor: true,
    gap: A_POSE,
    readPose: c => c.pose(),
  });
  assert.equal(midGapSampler.windowAt(0.15), null);
  assert.equal(midGapSampler.sample(0.15), A_POSE);
});
