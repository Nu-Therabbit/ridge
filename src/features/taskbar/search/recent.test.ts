import { test } from "node:test";
import assert from "node:assert/strict";
import { RECENT_MAX, readRecent, remember } from "./recent.ts";

test("what was run goes first, once, the oldest dropped past five; nothing blank is kept", () => {
  let list = remember([], { text: "volume 30" });
  list = remember(list, { text: "weather" });
  // Run again: back on top, not twice, in its latest form.
  list = remember(list, { text: "Volume 30 " });
  assert.deepEqual(list, [{ text: "Volume 30" }, { text: "weather" }]);
  assert.deepEqual(remember(list, { text: "  " }), list);
  for (let i = 0; i < 9; i++) list = remember(list, { text: `q${i}` });
  assert.equal(list.length, RECENT_MAX);
  assert.equal(list[0].text, "q8");
});

test("a saved list is read back as it was, anything else as none", () => {
  assert.deepEqual(readRecent(JSON.stringify([{ text: "weather" }])), [{ text: "weather" }]);
  // A list saved while Ask was there loses its `ai` flag.
  assert.deepEqual(readRecent(JSON.stringify([{ text: "make it pink", ai: true }])), [{ text: "make it pink" }]);
  for (const bad of [null, "", "{", "42", JSON.stringify([{ text: 3 }]), JSON.stringify({ text: "x" })]) assert.deepEqual(readRecent(bad), [], String(bad));
  assert.equal(readRecent(JSON.stringify(Array.from({ length: 9 }, (_, i) => ({ text: `q${i}`, ai: true })))).length, RECENT_MAX);
});
