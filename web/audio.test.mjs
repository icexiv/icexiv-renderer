import { test } from "node:test";
import assert from "node:assert/strict";
import { playScd } from "./icexiv-timeline.js";

test("playScd copies planes, converts exclusive frame bounds and releases WASM memory", () => {
  const planes = [];
  let freed = 0;
  const decoded = {
    channels: 2, sample_rate: 48000, loop_start: 0, loop_end: 2,
    channel: i => Float32Array.of(i, -0.5),
    free: () => freed++,
  };
  const ctx = {
    destination: {},
    createBuffer(channels, frames, rate) {
      assert.deepEqual([channels, frames, rate], [2, 2, 48000]);
      return { copyToChannel: (plane, i) => { planes[i] = Array.from(plane); } };
    },
    createBufferSource: () => ({
      connect: node => assert.equal(node, ctx.destination),
      start: time => assert.equal(time, 3.5),
    }),
  };
  const node = playScd(ctx, decoded, 3.5);
  assert.deepEqual(planes, [[0, -0.5], [1, -0.5]]);
  assert.deepEqual([node.loop, node.loopStart, node.loopEnd], [true, 0, 2 / 48000]);
  assert.equal(freed, 1);
  assert.throws(() => playScd({}, decoded));
  assert.equal(freed, 2);
});
