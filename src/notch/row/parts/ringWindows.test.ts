import { test } from "node:test";
import assert from "node:assert/strict";
import { ringWindows } from "./ringWindows.ts";

const w = (kind: string, usedPercent: number) => ({ kind, usedPercent, resetsAt: null, windowSecs: null });
const kinds = (...ws: ReturnType<typeof w>[]) => ringWindows(ws).map((x) => x.kind);

test("the weekly limit outside, the session inside, however full either is", () => {
  assert.deepEqual(kinds(w("session", 5), w("weekly", 22)), ["weekly", "session"]);
  assert.deepEqual(kinds(w("session", 0), w("weekly", 91)), ["weekly", "session"]);
  assert.deepEqual(kinds(w("weekly", 22), w("session", 95)), ["weekly", "session"]);
});

test("Claude: the fuller model's limit between the weekly one and the session", () => {
  assert.deepEqual(kinds(w("session", 10), w("weekly", 30), w("weekly-opus", 60), w("weekly-sonnet", 5)), ["weekly", "weekly-opus", "session"]);
  assert.deepEqual(kinds(w("session", 10), w("weekly", 90), w("weekly-opus", 6), w("weekly-sonnet", 15)), ["weekly", "weekly-sonnet", "session"]);
});

test("Antigravity: the other models' weekly limit in the middle, the fuller session inside", () => {
  assert.deepEqual(ringWindows([w("session", 20), w("session-3p", 45), w("weekly", 10), w("weekly-3p", 15)]), [w("weekly", 10), w("weekly-3p", 15), w("session-3p", 45)]);
});

test("Z.ai: two limits on the plan, the longer one outside whichever is fuller", () => {
  assert.deepEqual(kinds(w("session", 10), w("weekly", 80), w("monthly-tools", 5)), ["monthly-tools", "weekly", "session"]);
  assert.deepEqual(kinds(w("monthly-tools", 95), w("weekly", 5), w("session", 10)), ["monthly-tools", "weekly", "session"]);
});

test("without a session window the limits take the rings, three at most", () => {
  assert.deepEqual(kinds(w("daily", 40), w("monthly", 70)), ["monthly", "daily"]);
  assert.deepEqual(kinds(w("key-limit", 12)), ["key-limit"]);
  assert.deepEqual(kinds(w("model:Premium", 12), w("model:o1", 80), w("model:o3", 40), w("model:o4", 5)), ["model:o1", "model:o3", "model:Premium"]);
});

test("a model's limit keeps a ring when the plan's limits could fill all of them", () => {
  assert.deepEqual(kinds(w("session", 1), w("daily", 2), w("weekly", 3), w("monthly", 4), w("weekly-opus", 5)), ["monthly", "weekly-opus", "session"]);
  assert.deepEqual(kinds(w("daily", 2), w("weekly", 3), w("monthly", 4), w("model:Opus", 5)), ["monthly", "weekly", "model:Opus"]);
});

test("a provider with only session windows shows its fullest one as the single ring", () => {
  assert.deepEqual(kinds(w("session", 30)), ["session"]);
  assert.deepEqual(kinds(w("session", 30), w("session-3p", 50)), ["session-3p"]);
});

test("no windows, no ring", () => {
  assert.deepEqual(ringWindows([]), []);
});
