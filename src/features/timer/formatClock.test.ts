import { test } from "node:test";
import assert from "node:assert/strict";
import { formatClock } from "./formatClock.ts";

test("seconds read as minutes and seconds, with hours from an hour on, rounded up", () => {
  assert.equal(formatClock(0), "0:00");
  assert.equal(formatClock(0.2), "0:01");
  assert.equal(formatClock(59.4), "1:00");
  assert.equal(formatClock(125), "2:05");
  assert.equal(formatClock(3725), "1:02:05");
  assert.equal(formatClock(Number.POSITIVE_INFINITY), "0:00");
  assert.equal(formatClock(-3), "0:00");
});
