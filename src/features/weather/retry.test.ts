import { test } from "node:test";
import assert from "node:assert/strict";
import { createInFlightDeduper, scheduleModeAwareRetry } from "./retry.ts";
import type { ResourceMode } from "../../settings/resources.ts";

function fakeClockAndTimers(start = 0) {
  let time = start;
  let nextId = 1;
  const timers = new Map<number, { fireAt: number; fn: () => void }>();

  const setTimer = (fn: () => void, ms: number) => {
    const id = nextId++;
    timers.set(id, { fireAt: time + Math.max(0, ms), fn });
    return id;
  };
  const clearTimer = (id: number) => {
    timers.delete(id);
  };
  const advanceBy = (ms: number) => {
    const target = time + ms;
    while (true) {
      let earliest: { id: number; fireAt: number; fn: () => void } | null = null;
      for (const [id, t] of timers) {
        if (t.fireAt <= target && (!earliest || t.fireAt < earliest.fireAt)) {
          earliest = { id, ...t };
        }
      }
      if (!earliest) break;
      time = Math.max(time, earliest.fireAt);
      timers.delete(earliest.id);
      earliest.fn();
    }
    time = target;
  };
  return {
    now: () => time,
    setTimer,
    clearTimer,
    advanceBy,
    pendingCount: () => timers.size,
  };
}

function fakeModeStore(initial: ResourceMode) {
  let mode = initial;
  const subs = new Set<() => void>();
  return {
    getMode: () => mode,
    subscribeMode: (fn: () => void) => {
      subs.add(fn);
      return () => subs.delete(fn);
    },
    setMode: (next: ResourceMode) => {
      mode = next;
      for (const fn of [...subs]) fn();
    },
    notifyUnrelated: () => {
      for (const fn of [...subs]) fn();
    },
    subscriberCount: () => subs.size,
  };
}

test("switching Saver -> Balanced after failure shortens the 30m timer to remaining 30s cooldown", () => {
  const clock = fakeClockAndTimers(1_000);
  const store = fakeModeStore("saver");
  const failedAt = clock.now();
  let runs = 0;

  scheduleModeAwareRetry<number>({
    startedAt: () => failedAt,
    isActive: () => true,
    run: () => runs++,
    baseRetryMs: 30_000,
    getMode: store.getMode,
    subscribeMode: store.subscribeMode,
    now: clock.now,
    setTimer: clock.setTimer,
    clearTimer: clock.clearTimer,
  });

  assert.equal(clock.pendingCount(), 1);
  clock.advanceBy(10_000);
  assert.equal(runs, 0);

  // Switch from Saver -> Balanced: remaining cooldown is 20s, should fire at t = 30s (not 30m).
  store.setMode("balanced");
  assert.equal(clock.pendingCount(), 1);
  clock.advanceBy(19_999);
  assert.equal(runs, 0);
  clock.advanceBy(1);
  assert.equal(runs, 1);
  assert.equal(store.subscriberCount(), 0);
});

test("switching Saver -> Balanced after >30s elapsed fires immediately", () => {
  const clock = fakeClockAndTimers(1_000);
  const store = fakeModeStore("saver");
  const failedAt = clock.now();
  let runs = 0;

  scheduleModeAwareRetry<number>({
    startedAt: () => failedAt,
    isActive: () => true,
    run: () => runs++,
    baseRetryMs: 30_000,
    getMode: store.getMode,
    subscribeMode: store.subscribeMode,
    now: clock.now,
    setTimer: clock.setTimer,
    clearTimer: clock.clearTimer,
  });

  clock.advanceBy(45_000);
  assert.equal(runs, 0);
  store.setMode("balanced");
  clock.advanceBy(0);
  assert.equal(runs, 1);
});

test("switching Balanced -> Saver after failure extends the 30s timer to 30m", () => {
  const clock = fakeClockAndTimers(1_000);
  const store = fakeModeStore("balanced");
  const failedAt = clock.now();
  let runs = 0;

  scheduleModeAwareRetry<number>({
    startedAt: () => failedAt,
    isActive: () => true,
    run: () => runs++,
    baseRetryMs: 30_000,
    getMode: store.getMode,
    subscribeMode: store.subscribeMode,
    now: clock.now,
    setTimer: clock.setTimer,
    clearTimer: clock.clearTimer,
  });

  clock.advanceBy(5_000);
  store.setMode("saver");
  clock.advanceBy(25_000);
  assert.equal(runs, 0, "must not fire at 30s after switching to Saver");
  clock.advanceBy(30 * 60_000 - 30_000 - 1);
  assert.equal(runs, 0);
  clock.advanceBy(1);
  assert.equal(runs, 1);
});

test("unrelated notifications preserve timer and cancel cleans up timer + subscription", () => {
  const clock = fakeClockAndTimers(1_000);
  const store = fakeModeStore("balanced");
  const failedAt = clock.now();
  let runs = 0;

  const cancel = scheduleModeAwareRetry<number>({
    startedAt: () => failedAt,
    isActive: () => true,
    run: () => runs++,
    baseRetryMs: 30_000,
    getMode: store.getMode,
    subscribeMode: store.subscribeMode,
    now: clock.now,
    setTimer: clock.setTimer,
    clearTimer: clock.clearTimer,
  });

  clock.advanceBy(10_000);
  store.notifyUnrelated();
  assert.equal(clock.pendingCount(), 1);
  cancel();
  assert.equal(clock.pendingCount(), 0);
  assert.equal(store.subscriberCount(), 0);
  clock.advanceBy(60_000);
  assert.equal(runs, 0);
});

test("createInFlightDeduper shares pending request per location and clears after settlement", async () => {
  const deduper = createInFlightDeduper<string>();
  let calls = 0;
  let resolveFirst!: (v: string) => void;
  const firstWork = () => {
    calls++;
    return new Promise<string>((r) => {
      resolveFirst = r;
    });
  };

  // Concurrent notch + taskbar loads for the same location share one HTTP request.
  const p1 = deduper.run("13.75,100.5", firstWork);
  const p2 = deduper.run("13.75,100.5", firstWork);
  assert.equal(calls, 1);
  assert.equal(p1, p2);

  // Different location runs independently.
  const pOther = deduper.run("35.68,139.76", async () => {
    calls++;
    return "tokyo";
  });
  assert.equal(calls, 2);
  assert.equal(await pOther, "tokyo");

  resolveFirst("bangkok");
  assert.deepEqual(await Promise.all([p1, p2]), ["bangkok", "bangkok"]);

  // After settlement, a subsequent retry runs again.
  const p3 = deduper.run("13.75,100.5", async () => {
    calls++;
    return "bangkok-2";
  });
  assert.equal(calls, 3);
  assert.equal(await p3, "bangkok-2");
});
