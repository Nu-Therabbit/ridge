import { test } from "node:test";
import assert from "node:assert/strict";
import { OVERVIEW_PARTS, OVERVIEW_PARTS_DEFAULT, normalizeOverviewParts, overviewHeight, setOverviewPart, type OverviewParts } from "./parts.ts";

const only = (...on: (keyof OverviewParts)[]): OverviewParts => Object.fromEntries(OVERVIEW_PARTS.map((id) => [id, on.includes(id)])) as OverviewParts;

test("every part but the Recycle Bin shows by default, at today's height", () => {
  assert.ok(OVERVIEW_PARTS.every((id) => OVERVIEW_PARTS_DEFAULT[id] === (id !== "recycle")));
  assert.deepEqual(normalizeOverviewParts(undefined), OVERVIEW_PARTS_DEFAULT);
  assert.equal(overviewHeight(OVERVIEW_PARTS_DEFAULT), 252);
});

test("saved parts keep their booleans, anything else shows", () => {
  const p = normalizeOverviewParts({ weather: false, brightness: false, focus: "no", extra: false });
  assert.equal(p.weather, false);
  assert.equal(p.brightness, false);
  assert.equal(p.focus, true);
  assert.ok(!("extra" in p));
  // An array is an object too, and holds no parts.
  assert.deepEqual(normalizeOverviewParts([false, false]), OVERVIEW_PARTS_DEFAULT);
  assert.deepEqual(normalizeOverviewParts("clock"), OVERVIEW_PARTS_DEFAULT);
});

test("a file with nothing left that always shows keeps the clock", () => {
  const none = { clock: false, weather: false, activity: false, focus: false, awake: false, volume: false };
  assert.equal(normalizeOverviewParts(none).clock, true);
  // A tile that is on keeps Overview by itself.
  const tiles = { clock: false, weather: false, activity: false };
  assert.equal(normalizeOverviewParts(tiles).clock, false);
});

test("the last part that always shows stays on; brightness and quick controls can always go", () => {
  const p = only("clock", "brightness", "controls");
  assert.equal(setOverviewPart(p, "clock", false), p);
  assert.equal(setOverviewPart(p, "brightness", false).brightness, false);
  assert.equal(setOverviewPart(p, "controls", false).controls, false);
  const both = setOverviewPart(p, "weather", true);
  assert.equal(both.weather, true);
  assert.equal(setOverviewPart(both, "clock", false).clock, false);
  // Nothing to change: the same object, so nothing is written.
  assert.equal(setOverviewPart(p, "clock", true), p);
  // With a tile on, the clock can go.
  const tiled = only("clock", "focus", "awake", "volume");
  assert.equal(setOverviewPart(tiled, "clock", false).clock, false);
});

test("a hidden row gives back its height and its gap", () => {
  const off = (...ids: (keyof OverviewParts)[]) => overviewHeight({ ...OVERVIEW_PARTS_DEFAULT, ...Object.fromEntries(ids.map((id) => [id, false])) });
  // The weather alone keeps the row, at its own 42 px instead of the clock's 54.
  assert.equal(off("clock"), 240);
  assert.equal(off("weather"), 252);
  assert.equal(off("clock", "weather"), 188);
  assert.equal(off("activity"), 198);
  assert.equal(off("focus", "awake"), 252);
  assert.equal(off("focus", "awake", "volume"), 202);
  // Brightness and quick controls grow the panel only while they show (OverviewView's requestSize).
  assert.equal(off("brightness", "controls"), 252);
  // Under the 150 px floor, which sizeFor raises it to.
  assert.equal(overviewHeight(only("clock")), 148);
  assert.equal(overviewHeight(only("weather")), 136);
});

test("the Recycle Bin's row is opt-in and never keeps Overview alone", () => {
  assert.equal(normalizeOverviewParts({ recycle: true }).recycle, true);
  assert.equal(normalizeOverviewParts({ recycle: "yes" }).recycle, false);
  // Its row and gap.
  assert.equal(overviewHeight({ ...OVERVIEW_PARTS_DEFAULT, recycle: true }), 306);
  // It can always go, and it does not count as a part that keeps Overview alone.
  const p = only("clock", "recycle");
  assert.equal(setOverviewPart(p, "recycle", false).recycle, false);
  assert.equal(setOverviewPart(p, "clock", false), p);
  assert.equal(normalizeOverviewParts(only("recycle")).clock, true);
});
