import { test } from "node:test";
import assert from "node:assert/strict";
import { playScd, setScdListener } from "./icexiv-timeline.js";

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

test("playScd schedules gain, playback rate and world coordinates with the listener", () => {
  const links = [];
  const param = () => ({ setValueAtTime(value, time) { this.event = [value, time]; } });
  const node = name => ({ name, connect(other) { links.push([name, other.name]); } });
  const vector = name => Object.fromEntries(["X", "Y", "Z"].map(axis => [name + axis, param()]));
  const panner = { ...node("panner"), ...vector("position") };
  const volume = { ...node("gain"), gain: param() };
  const stereo = { ...node("stereo"), pan: param() };
  const ctx = {
    currentTime: 2,
    destination: node("output"),
    listener: { ...vector("position"), ...vector("forward"), ...vector("up") },
    createBuffer: () => ({ copyToChannel() {} }),
    createBufferSource: () => ({ ...node("source"), playbackRate: param(), start() {} }),
    createPanner: () => panner,
    createStereoPanner: () => stereo,
    createGain: () => volume,
  };
  const buffer = () => ({ sample_rate: 48000, channels: 1, channel: () => Float32Array.of(1), free() {} });
  setScdListener(ctx, [1, 2, 3], [0, 0, -1], [0, 1, 0]);
  const source = playScd(ctx, buffer(), 3, ctx.destination, { position: [-3, 0, -4], gain: 0.8, pitch: 1.25 });
  assert.deepEqual(links, [["source", "gain"], ["gain", "panner"], ["panner", "output"]]);
  assert.deepEqual(ctx.listener.forwardZ.event, [-1, 2]);
  assert.deepEqual(ctx.listener.upY.event, [1, 2]);
  assert.deepEqual(panner.positionX.event, [-3, 3]);
  assert.deepEqual(volume.gain.event, [0.8, 3]);
  assert.deepEqual(source.playbackRate.event, [1.25, 3]);
  assert.equal(panner.distanceModel, "inverse");
  playScd(ctx, buffer(), 4, ctx.destination, { pan: -0.5 });
  assert.deepEqual(stereo.pan.event, [-0.5, 4]);
  assert.deepEqual(links.slice(-2), [["source", "stereo"], ["stereo", "output"]]);
});
