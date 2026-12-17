import { test } from "node:test";
import assert from "node:assert/strict";
import { followPaused, startingPaused, type PausedSource } from "./follow.ts";

/** A Rust side the test drives: `emit` is a change event, `answer` settles the pending question. */
function fakeSource() {
  const order: string[] = [];
  let handler: ((p: boolean) => void) | null = null;
  let answer: (p: boolean) => void = () => {};
  let fail: () => void = () => {};
  const source: PausedSource = {
    paused: () => {
      order.push("ask");
      return new Promise((resolve, reject) => {
        answer = resolve;
        fail = () => reject(new Error("no answer"));
      });
    },
    onPaused: async (h) => {
      order.push("listen");
      handler = h;
      return () => {
        handler = null;
      };
    },
  };
  return { source, order, emit: (p: boolean) => handler?.(p), answer: (p: boolean) => answer(p), fail: () => fail(), listening: () => handler !== null };
}

const tick = () => new Promise((r) => setTimeout(r, 0));

test("listens before it asks, and takes Rust's answer", async () => {
  const rust = fakeSource();
  const seen: boolean[] = [];
  const done = followPaused(rust.source, (p) => seen.push(p));
  await tick();
  assert.deepEqual(rust.order, ["listen", "ask"]);
  rust.answer(true);
  await done;
  assert.deepEqual(seen, [true]);
});

test("a change heard before the answer wins over the answer", async () => {
  const rust = fakeSource();
  const seen: boolean[] = [];
  const done = followPaused(rust.source, (p) => seen.push(p));
  await tick();
  // Crest ended while the question was on its way: the old answer must not bring the pause back.
  rust.emit(false);
  rust.answer(true);
  await done;
  assert.deepEqual(seen, [false]);
});

test("every change after the answer is followed, and stopping ends it", async () => {
  const rust = fakeSource();
  const seen: boolean[] = [];
  const done = followPaused(rust.source, (p) => seen.push(p));
  await tick();
  rust.answer(false);
  const off = await done;
  rust.emit(true);
  rust.emit(false);
  assert.deepEqual(seen, [false, true, false]);
  off();
  assert.equal(rust.listening(), false);
});

test("no answer counts as not paused, so the syncs stop waiting, and it keeps listening", async () => {
  const rust = fakeSource();
  const seen: boolean[] = [];
  const done = followPaused(rust.source, (p) => seen.push(p));
  await tick();
  rust.fail();
  await done;
  assert.deepEqual(seen, [false]);
  rust.emit(true);
  assert.deepEqual(seen, [false, true]);
});

test("a failed answer after a change heard does not undo the change", async () => {
  const rust = fakeSource();
  const seen: boolean[] = [];
  const done = followPaused(rust.source, (p) => seen.push(p));
  await tick();
  rust.emit(true);
  rust.fail();
  await done;
  assert.deepEqual(seen, [true]);
});

test("not listening still takes the answer, so the syncs stop waiting", async () => {
  const seen: boolean[] = [];
  const source: PausedSource = { paused: async () => true, onPaused: () => Promise.reject(new Error("no listen")) };
  const off = await followPaused(source, (p) => seen.push(p));
  assert.deepEqual(seen, [true]);
  off();
});

test("unknown until Rust answers only where the state is followed", () => {
  // The notch on Windows waits; elsewhere (the Linux and Mac builds, the other windows) nothing is ever paused.
  assert.equal(startingPaused(true), null);
  assert.equal(startingPaused(false), false);
});
