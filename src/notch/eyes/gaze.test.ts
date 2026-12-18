import { test } from "node:test";
import assert from "node:assert/strict";
import { BLINK, NEAR, REACH, blinkDelay, gaze, pollsPointer } from "./gaze.ts";

const eye = { x: 100, y: 15 };

test("the pupils look straight ahead without a pointer or on it", () => {
  assert.deepEqual(gaze(null, eye), { x: 0, y: 0 });
  assert.deepEqual(gaze({ x: 100, y: 15 }, eye), { x: 0, y: 0 });
  for (const bad of [Number.NaN, Infinity]) assert.deepEqual(gaze({ x: bad, y: 0 }, eye), { x: 0, y: 0 });
});

test("a far pointer moves the pupils to the edge of their reach, in its direction", () => {
  const right = gaze({ x: 2000, y: 15 }, eye);
  assert.ok(Math.abs(right.x - REACH.x) < 1e-9 && Math.abs(right.y) < 1e-9);
  const below = gaze({ x: 100, y: 900 }, eye);
  assert.ok(Math.abs(below.y - REACH.y) < 1e-9 && Math.abs(below.x) < 1e-9);
  const left = gaze({ x: -5000, y: 15 }, eye);
  assert.ok(Math.abs(left.x + REACH.x) < 1e-9);
  // Diagonally, never past the ellipse of the reach.
  const d = gaze({ x: 900, y: 815 }, eye);
  assert.ok((d.x / REACH.x) ** 2 + (d.y / REACH.y) ** 2 <= 1 + 1e-9 && d.x > 0 && d.y > 0);
});

test("a near pointer moves them less, growing with the distance up to NEAR", () => {
  const half = gaze({ x: 100 + NEAR / 2, y: 15 }, eye);
  assert.ok(Math.abs(half.x - REACH.x / 2) < 1e-9);
  const at = gaze({ x: 100 + NEAR, y: 15 }, eye), past = gaze({ x: 100 + NEAR * 3, y: 15 }, eye);
  assert.ok(Math.abs(at.x - past.x) < 1e-9);
});

test("blinks come every few seconds, a little apart each time", () => {
  assert.equal(blinkDelay(0), BLINK.min);
  assert.ok(blinkDelay(0.999999) <= BLINK.max);
  for (const r of [-1, 2, Number.NaN]) {
    const ms = blinkDelay(r);
    assert.ok(ms >= BLINK.min && ms <= BLINK.max, `${r}: ${ms}`);
  }
  assert.notEqual(blinkDelay(0.2), blinkDelay(0.7));
});

test("the pointer is read only while the eyes are seen and can follow it", () => {
  const shown = { still: false, covered: false, hidden: false };
  assert.equal(pollsPointer(shown), true);
  assert.equal(pollsPointer({ ...shown, still: true }), false);
  assert.equal(pollsPointer({ ...shown, covered: true }), false);
  assert.equal(pollsPointer({ ...shown, hidden: true }), false);
});
