import { test } from "node:test";
import assert from "node:assert/strict";
import { quotaLevel, newQuotaTracker, detectRise, armTrack, observeTrack, topNotice } from "./notices.ts";

const p = (used: number, error: string | null = null) => [{ id: "claude" as const, plan: null, error, updatedAt: 0, windows: [{ kind: "session", usedPercent: used, resetsAt: null, windowSecs: null }] }];

test("levels", () => { assert.equal(quotaLevel(69.9), 0); assert.equal(quotaLevel(70), 1); assert.equal(quotaLevel(90), 2); });

test("no alert on first read, alert on rise, none on stay or fall", () => {
  const t = newQuotaTracker();
  assert.equal(detectRise(t, p(95)), null);
  assert.equal(detectRise(t, p(96)), null);
  const u = newQuotaTracker(); detectRise(u, p(50));
  assert.deepEqual(detectRise(u, p(72)), { provider: "claude", kind: "session", used: 72, resetsAt: null });
  assert.equal(detectRise(u, p(75)), null);
  assert.equal(detectRise(u, p(91))?.used, 91);
  assert.equal(detectRise(u, p(40)), null);
  assert.equal(detectRise(u, p(80, "offline")), null);
});

test("track gate", () => {
  const g = { until: null };
  armTrack(g, 0, true); assert.equal(observeTrack(g, false, 1000), false); assert.equal(observeTrack(g, true, 4000), true);
  assert.equal(observeTrack(g, true, 4100), false);
  armTrack(g, 0, true); assert.equal(observeTrack(g, true, 6000), false);
  armTrack(g, 0, false); assert.equal(observeTrack(g, true, 100), false);
});

test("priority", () => {
  const none = { recording: false, timer: false, hook: false, ask: false, saved: false, status: false, hookPop: false, hookRestore: false, notice: false, quota: false, track: false, calendar: false, reminder: false, breaks: false, whatsnew: false };
  const all = { recording: true, timer: true, hook: true, ask: true, saved: true, status: true, hookPop: true, hookRestore: true, notice: true, quota: true, track: true, calendar: true, reminder: true, breaks: true, whatsnew: true };
  assert.equal(topNotice(all), "recording");
  assert.equal(topNotice({ ...all, recording: false }), "timer");
  assert.equal(topNotice({ ...all, recording: false, timer: false }), "hook");
  assert.equal(topNotice({ ...all, recording: false, timer: false, hook: false }), "ask");
  assert.equal(topNotice({ ...all, recording: false, timer: false, hook: false, ask: false }), "saved");
  assert.equal(topNotice({ ...all, recording: false, timer: false, hook: false, ask: false, saved: false }), "status");
  assert.equal(topNotice({ ...none, timer: true, status: true, notice: true, quota: true, track: true, reminder: true }), "timer");
  assert.equal(topNotice({ ...none, status: true, hookPop: true, notice: true, quota: true, track: true, reminder: true }), "status");
  assert.equal(topNotice({ ...none, hookPop: true, hookRestore: true, notice: true, quota: true, track: true, reminder: true }), "hookPop");
  assert.equal(topNotice({ ...none, hookRestore: true, notice: true, quota: true, track: true, reminder: true }), "hookRestore");
  assert.equal(topNotice({ ...none, notice: true, quota: true, track: true, reminder: true }), "notice");
  assert.equal(topNotice({ ...none, quota: true, track: true, reminder: true }), "quota");
  assert.equal(topNotice({ ...none, track: true, calendar: true, reminder: true }), "track");
  assert.equal(topNotice({ ...none, calendar: true, reminder: true }), "calendar");
  assert.equal(topNotice({ ...none, reminder: true }), "reminder");
  assert.equal(topNotice({ ...none, breaks: true, whatsnew: true }), "breaks");
  assert.equal(topNotice({ ...none, reminder: true, breaks: true }), "reminder");
  assert.equal(topNotice({ ...none, whatsnew: true }), "whatsnew");
  assert.equal(topNotice({ ...none, whatsnew: true }), "whatsnew");
  assert.equal(topNotice(none), null);
});
