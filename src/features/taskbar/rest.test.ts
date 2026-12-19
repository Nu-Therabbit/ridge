import { test } from "node:test";
import assert from "node:assert/strict";
import { BAR_REST_MS, barRests, barRestWaitMs, type BarUse } from "./rest.ts";

const idle: BarUse = { hovered: false, panel: false, menu: false, card: false, dragging: false, live: false };

test("the bar rests only when nothing uses it", () => {
  assert.equal(barRests(idle), true);
  // Each use on its own keeps it awake: the pointer, a panel, a menu, a preview card, a drag, its live glass.
  for (const key of Object.keys(idle) as (keyof BarUse)[]) assert.equal(barRests({ ...idle, [key]: true }), false, key);
});

test("the bar waits as long as the closed notch before it rests", () => {
  assert.equal(BAR_REST_MS, 20_000);
});

test("barRestWaitMs pauses live Glass when unhovered in Saver and trims immediately on lock/asleep", () => {
  const awake = { locked: false, asleep: false };
  // Saver pauses live Glass when unhovered, so the bar can rest in ~5 s; hovering keeps it awake.
  assert.equal(barRestWaitMs({ ...idle, live: true, hovered: false }, "saver", awake), 5_000);
  assert.equal(barRestWaitMs({ ...idle, live: true, hovered: true }, "saver", awake), null);
  // Balanced keeps live Glass active and rests after 20 s only when idle without live Glass.
  assert.equal(barRestWaitMs({ ...idle, live: true, hovered: false }, "balanced", awake), null);
  assert.equal(barRestWaitMs(idle, "balanced", awake), 20_000);
  // Smooth never trims while screen is on and unlocked.
  assert.equal(barRestWaitMs(idle, "smooth", awake), null);
  // Lock or screen off trims immediately in every mode, even with live Glass.
  for (const mode of ["saver", "balanced", "smooth"] as const) {
    assert.equal(barRestWaitMs({ ...idle, live: true }, mode, { locked: true, asleep: false }), 0);
    assert.equal(barRestWaitMs({ ...idle, live: true }, mode, { locked: false, asleep: true }), 0);
  }
});
