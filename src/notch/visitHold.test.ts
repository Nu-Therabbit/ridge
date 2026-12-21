import { test } from "node:test";
import assert from "node:assert/strict";
import { VISIT_SETTLE_MS, canClearVisitHoldOnLeave, canClearVisitHoldOnVisit, shouldArmVisitHold } from "./visitHold.ts";

test("initial open navigation never arms visit hold, while switching tools on an open notch does", () => {
  // Opening from closed onto a different starting tool (stay = false) must not hold the notch open.
  assert.equal(shouldArmVisitHold(true, "media", "calendar", false), false);
  // Closed notch navigating never arms it either.
  assert.equal(shouldArmVisitHold(false, "media", "calendar", true), false);
  // Navigating to the same tool does not shrink the panel.
  assert.equal(shouldArmVisitHold(true, "calendar", "calendar", true), false);
  // Switching to a different tool while already open arms the hold (#29).
  assert.equal(shouldArmVisitHold(true, "media", "calendar", true), true);
});

test("leaving clears visit hold once settled if the pointer stayed inside, without breaking #29 or remote holds", () => {
  const t0 = 1000;
  // Not waiting: nothing to clear.
  assert.equal(canClearVisitHoldOnLeave(false, t0, t0 + VISIT_SETTLE_MS, true), false);
  // Inside settle window: shrinking panel leaving the pointer outside must not close (#29).
  assert.equal(canClearVisitHoldOnLeave(true, t0, t0 + VISIT_SETTLE_MS - 1, true), false);
  // Pointer was already outside (e.g. colour picker on another screen): wait for an actual visit.
  assert.equal(canClearVisitHoldOnLeave(true, t0, t0 + VISIT_SETTLE_MS + 500, false), false);
  // Settled while pointer stayed inside: moving away now is deliberate and clears the hold.
  assert.equal(canClearVisitHoldOnLeave(true, t0, t0 + VISIT_SETTLE_MS, true), true);
  // Visiting clears only once settled.
  assert.equal(canClearVisitHoldOnVisit(true, t0, t0 + VISIT_SETTLE_MS - 1), false);
  assert.equal(canClearVisitHoldOnVisit(true, t0, t0 + VISIT_SETTLE_MS), true);
});
