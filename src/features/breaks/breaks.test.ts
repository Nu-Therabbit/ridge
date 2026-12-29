import { test } from "node:test";
import assert from "node:assert/strict";
import {
  BREAKS_DEFAULTS,
  IDLE_BREAK_SEC,
  MICRO_SEC,
  SLEEP_GAP_MS,
  SNOOZE_MIN,
  activePause,
  advance,
  canStart,
  dueKind,
  formatLeft,
  fresh,
  fullscreenHolds,
  normalizeBreaks,
  pauseEnd,
  secondsLeft,
  skip,
  snooze,
  start,
  suspend,
  type BreakState,
  type BreaksConfig,
} from "./breaks.ts";

const MIN = 60_000;
const SEC = 1000;
const on: BreaksConfig = { ...BREAKS_DEFAULTS, on: true }; // eye break every 20 min, long every 60, 5 min long

type Opts = { step?: number; idle?: number | null; blocked?: boolean; cfg?: BreaksConfig };

/** What the scheduler does on each poll: advance, then start a due break unless held back. Ticks from `from` to `to`, both included. */
function run(s: BreakState, from: number, to: number, { step = 15 * SEC, idle = 0, blocked = false, cfg = on }: Opts = {}): BreakState {
  for (let t = from; t <= to; t += step) s = start(advance(s, t, idle, cfg), t, cfg, blocked);
  return s;
}

test("an eye break shows after 20 minutes of work and not before", () => {
  let s = run(fresh(), 0, 20 * MIN - 15 * SEC);
  assert.equal(s.shown, null);
  s = run(s, 20 * MIN, 20 * MIN);
  assert.equal(s.shown?.kind, "micro");
  assert.equal(s.shown?.endsAt, 20 * MIN + MICRO_SEC * SEC);
});

test("an eye break ends by itself, the 20 minutes start over and the long counter keeps running", () => {
  let s = run(fresh(), 0, 20 * MIN);
  const end = s.shown!.endsAt;
  s = advance(s, end - SEC, 0, on);
  assert.equal(s.shown?.kind, "micro"); // still counting down
  s = advance(s, end, 0, on);
  assert.equal(s.shown, null);
  assert.equal(s.sinceBreak, 0);
  assert.equal(s.sinceLong, 20 * MIN);
  assert.equal(dueKind(s, on), null);
});

test("work does not add up while a break is showing", () => {
  let s = run(fresh(), 0, 20 * MIN);
  s = advance(s, 20 * MIN + 10 * SEC, 0, on);
  assert.equal(s.sinceLong, 20 * MIN);
});

test("eye breaks at 20 and 40 minutes, then the long break takes the hour's place", () => {
  const seen: string[] = [];
  let s = fresh();
  let last: unknown = null;
  for (let t = 0; t <= 62 * MIN; t += 5 * SEC) {
    s = start(advance(s, t, 0, on), t, on, false);
    if (s.shown && s.shown !== last) seen.push(s.shown.kind);
    last = s.shown;
  }
  assert.deepEqual(seen, ["micro", "micro", "long"]);
});

test("a long break lasts as long as set and starts everything over", () => {
  const cfg = { ...on, microEveryMin: 20, longEveryMin: 20, longMin: 3 };
  let s = run(fresh(), 0, 20 * MIN, { cfg });
  assert.equal(s.shown?.kind, "long"); // both due: the long one
  assert.equal(s.shown?.endsAt, 20 * MIN + 3 * MIN);
  s = advance(s, 23 * MIN, 0, cfg);
  assert.equal(s.shown, null);
  assert.equal(s.sinceBreak + s.sinceLong, 0);
});

test("the long break's suggestion moves on with each one", () => {
  const cfg = { ...on, microEveryMin: 20, longEveryMin: 20, longMin: 1 };
  let s = run(fresh(), 0, 20 * MIN, { cfg });
  const first = s.shown!.tip;
  s = advance(s, 21 * MIN, 0, cfg); // over
  s = run(s, 21 * MIN + 15 * SEC, 41 * MIN + 30 * SEC, { cfg });
  assert.equal(s.shown?.kind, "long");
  assert.equal(s.shown!.tip, first + 1);
});

test("no input for five minutes counts as a break taken", () => {
  let s = run(fresh(), 0, 15 * MIN);
  const now = 15 * MIN + 15 * SEC;
  const still = advance(s, now, IDLE_BREAK_SEC - 1, on);
  assert.equal(still.sinceBreak, 15 * MIN + 15 * SEC); // four minutes and a bit of quiet: still at work
  s = advance(s, now, IDLE_BREAK_SEC, on);
  assert.equal(s.sinceBreak, 0);
  assert.equal(s.sinceLong, 0);
  assert.equal(s.last, now);
});

test("coming back from idle ends a break that was showing and does not start another", () => {
  let s = run(fresh(), 0, 20 * MIN);
  assert.ok(s.shown);
  s = advance(s, 20 * MIN + 5 * SEC, IDLE_BREAK_SEC + 1, on);
  assert.equal(s.shown, null);
  s = start(s, 20 * MIN + 5 * SEC, on, false);
  assert.equal(s.shown, null);
});

test("a tick that did not ask for the idle time leaves it alone", () => {
  const s = run(fresh(), 0, 5 * MIN);
  const next = advance(s, 5 * MIN + 10 * SEC, null, on);
  assert.equal(next.sinceBreak, 5 * MIN + 10 * SEC);
});

test("a computer that slept counts as a break: nothing added up, no burst of reminders after waking", () => {
  const s = run(fresh(), 0, 19 * MIN);
  assert.equal(s.sinceBreak, 19 * MIN);
  const wake = 19 * MIN + 3 * 60 * MIN; // three hours later
  let after = start(advance(s, wake, 0, on), wake, on, false);
  assert.equal(after.shown, null);
  assert.equal(after.sinceBreak, 0);
  assert.equal(after.sinceLong, 0);
  // The cycle starts over from the wake-up: the first eye break is 20 minutes later, not at once.
  after = run(after, wake + 15 * SEC, wake + 19 * MIN);
  assert.equal(after.shown, null);
  after = run(after, wake + 19 * MIN + 15 * SEC, wake + 20 * MIN);
  assert.equal(after.shown?.kind, "micro");
});

test("sleep wipes what was waiting too: a break that was held back does not come after waking", () => {
  let s = run(fresh(), 0, 90 * MIN, { blocked: true });
  assert.equal(dueKind(s, on), "long");
  const wake = 90 * MIN + 10 * MIN;
  s = start(advance(s, wake, 0, on), wake, on, false);
  assert.equal(s.shown, null);
});

test("a gap of exactly two minutes is still work, a bit more is sleep", () => {
  const s = run(fresh(), 0, 5 * MIN);
  assert.equal(advance(s, 5 * MIN + SLEEP_GAP_MS, 0, on).sinceBreak, 5 * MIN + SLEEP_GAP_MS);
  assert.equal(advance(s, 5 * MIN + SLEEP_GAP_MS + 1, 0, on).sinceBreak, 0);
});

test("a clock set back adds nothing and breaks nothing", () => {
  const s = run(fresh(), 0, 5 * MIN);
  const back = advance(s, 5 * MIN - 30 * SEC, 0, on);
  assert.equal(back.sinceBreak, 5 * MIN);
  assert.equal(back.last, 5 * MIN - 30 * SEC);
});

test("snooze puts the break off for five minutes, then it comes back", () => {
  let s = run(fresh(), 0, 20 * MIN);
  s = snooze(s, 20 * MIN + 2 * SEC);
  assert.equal(s.shown, null);
  const until = 20 * MIN + 2 * SEC + SNOOZE_MIN * MIN;
  // Held back for the whole time, though it is still due.
  s = run(s, 20 * MIN + 15 * SEC, until - SEC);
  assert.equal(dueKind(s, on), "micro");
  assert.equal(s.shown, null);
  assert.equal(canStart(s, until - SEC, on), false);
  s = run(s, until, until);
  assert.equal(s.shown?.kind, "micro");
  assert.equal(s.shown?.startedAt, until);
});

test("snooze with nothing showing does nothing; so does skip", () => {
  const s = run(fresh(), 0, MIN);
  assert.equal(snooze(s, MIN), s);
  assert.equal(skip(s), s);
});

test("skipping an eye break counts as taken for it only; skipping a long break, for both", () => {
  let s = run(fresh(), 0, 20 * MIN);
  s = skip(s);
  assert.equal(s.shown, null);
  assert.equal(s.sinceBreak, 0);
  assert.equal(s.sinceLong, 20 * MIN);
  const cfg = { ...on, longEveryMin: 20 };
  s = skip(run(fresh(), 0, 20 * MIN, { cfg }));
  assert.equal(s.sinceBreak + s.sinceLong, 0);
  assert.equal(dueKind(s, cfg), null);
});

test("turning it off in the middle of a break clears everything", () => {
  let s = run(fresh(), 0, 20 * MIN);
  assert.ok(s.shown);
  s = advance(s, 20 * MIN + 5 * SEC, 0, { ...on, on: false });
  assert.equal(s.shown, null);
  assert.equal(s.snoozed, null);
  assert.equal(s.last, null);
  assert.equal(start(s, 20 * MIN + 10 * SEC, { ...on, on: false }, false).shown, null);
  assert.equal(dueKind(s, { ...on, on: false }), null);
});

test("held back by a presentation, full screen or quiet hours, the break waits and then comes once", () => {
  let s = run(fresh(), 0, 45 * MIN, { blocked: true });
  assert.equal(s.shown, null);
  assert.equal(dueKind(s, on), "micro");
  s = run(s, 45 * MIN + 15 * SEC, 45 * MIN + 15 * SEC);
  assert.equal(s.shown?.kind, "micro");
  // And only one: nothing else is queued behind it.
  const end = s.shown!.endsAt;
  s = run(s, end, end + 5 * MIN);
  assert.equal(s.shown, null);
});

test("a break that a presentation interrupts goes off the screen and stays due", () => {
  let s = run(fresh(), 0, 20 * MIN);
  assert.ok(s.shown);
  s = suspend(s);
  assert.equal(s.shown, null);
  assert.equal(dueKind(s, on), "micro");
  s = run(s, 20 * MIN + 15 * SEC, 20 * MIN + 15 * SEC);
  assert.equal(s.shown?.kind, "micro");
  assert.equal(suspend(fresh()).shown, null);
});

/**
 * The poll as store.ts runs it when a persistent notice (a reminder, an event, a question, a finished timer, a recording) can cover the
 * card: that is `blocked` for a break about to start, and `suspend` for one already on screen. Returns each break that came on screen.
 */
function runCovered(s: BreakState, from: number, to: number, covered: (t: number) => boolean, step = 15 * SEC) {
  const shown: number[] = [];
  for (let t = from; t <= to; t += step) {
    const before = s.shown;
    s = advance(s, t, 0, on);
    s = covered(t) ? suspend(s) : start(s, t, on, false);
    if (s.shown && s.shown !== before && !shown.includes(s.shown.startedAt)) shown.push(s.shown.startedAt);
  }
  return { s, shown };
}

test("a break that comes due under a notice that covers it is not taken: it stays due and shows once the notice is gone", () => {
  // A reminder rings from minute 19 to minute 24; the eye break falls due at 20.
  const covered = (t: number) => t >= 19 * MIN && t < 24 * MIN;
  let { s, shown } = runCovered(fresh(), 0, 23 * MIN + 45 * SEC, covered);
  assert.deepEqual(shown, []);
  assert.equal(s.shown, null);
  assert.equal(dueKind(s, on), "micro");
  assert.ok(s.sinceBreak >= 23 * MIN); // nothing counted as a break meanwhile
  ({ s, shown } = runCovered(s, 24 * MIN, 24 * MIN + 2 * MIN, covered));
  assert.deepEqual(shown, [24 * MIN]); // once, with its whole time
  // It ran its 20 seconds and counted as taken then, not before.
  assert.equal(s.shown, null);
  assert.ok(s.sinceBreak < 2 * MIN);
  assert.equal(dueKind(s, on), null);
});

test("a break on screen steps back when a notice takes the row, and is not lost: it shows again in full afterwards", () => {
  // The break starts at 20:00; a question arrives at 20:15 and is answered at 21:00.
  const covered = (t: number) => t >= 20 * MIN + 15 * SEC && t < 21 * MIN;
  let { s, shown } = runCovered(fresh(), 0, 20 * MIN + 15 * SEC, covered);
  assert.deepEqual(shown, [20 * MIN]);
  assert.equal(s.shown, null); // taken off the screen, not run out under the notice
  // Past the original end (20:20) and still covered: it did not count as taken.
  ({ s, shown } = runCovered(s, 20 * MIN + 30 * SEC, 21 * MIN - 15 * SEC, covered));
  assert.deepEqual(shown, []);
  assert.equal(dueKind(s, on), "micro");
  ({ s, shown } = runCovered(s, 21 * MIN, 21 * MIN + 45 * SEC, covered));
  assert.deepEqual(shown, [21 * MIN]);
  assert.equal(dueKind(s, on), null);
});

test("changing the intervals is read at once", () => {
  const s = run(fresh(), 0, 10 * MIN);
  assert.equal(dueKind(s, { ...on, microEveryMin: 10 }), "micro");
  assert.equal(dueKind(s, { ...on, microEveryMin: 20 }), null);
});

test("a saved config becomes a valid one", () => {
  assert.deepEqual(normalizeBreaks(undefined), BREAKS_DEFAULTS);
  assert.deepEqual(normalizeBreaks("x"), BREAKS_DEFAULTS);
  assert.deepEqual(normalizeBreaks({ on: true, microEveryMin: 15, longEveryMin: 90, longMin: 10, fullscreen: true }), { on: true, microEveryMin: 15, longEveryMin: 90, longMin: 10, fullscreen: true });
  assert.equal(BREAKS_DEFAULTS.fullscreen, false);
  const wild = normalizeBreaks({ on: "yes", microEveryMin: 0, longEveryMin: 1e9, longMin: Number.NaN });
  assert.equal(wild.on, false);
  assert.equal(wild.microEveryMin, 5);
  assert.equal(wild.longEveryMin, 240);
  assert.equal(wild.longMin, BREAKS_DEFAULTS.longMin);
  assert.equal(normalizeBreaks({ fullscreen: "yes" }).fullscreen, false);
});

test("a fullscreen app holds breaks back unless they may show over it; a window rule still does (#177)", () => {
  assert.equal(fullscreenHolds(false, false, "normal"), false);
  assert.equal(fullscreenHolds(false, true, "normal"), true);
  assert.equal(fullscreenHolds(false, true, "hide"), true);
  assert.equal(fullscreenHolds(true, true, "hide"), false);
  assert.equal(fullscreenHolds(true, true, "normal"), false);
  // The line has no room for the card, and a rule that hides the notch over an app that is not fullscreen still holds.
  assert.equal(fullscreenHolds(true, true, "line"), true);
  assert.equal(fullscreenHolds(true, false, "hide"), true);
});

/** Runs `check` in a time zone, whatever the machine's own. */
function inZone(zone: string, check: () => void) {
  const own = process.env.TZ;
  process.env.TZ = zone;
  try {
    check();
  } finally {
    if (own === undefined) delete process.env.TZ;
    else process.env.TZ = own;
  }
}

test("a timed pause ends exactly that long after it was chosen", () => {
  const now = Date.UTC(2026, 11, 30, 12, 34, 56);
  assert.equal(pauseEnd(30, now), now + 30 * MIN);
  assert.equal(pauseEnd(60, now), now + 60 * MIN);
  assert.equal(pauseEnd(120, now), now + 120 * MIN);
});

test("a pause until tomorrow ends at the next 06:00", () => {
  const ends = (d: number, h: number, m: number) => {
    const end = new Date(pauseEnd("tomorrow", new Date(2026, 11, d, h, m).getTime()));
    return [end.getMonth(), end.getDate(), end.getHours(), end.getMinutes(), end.getSeconds()];
  };
  assert.deepEqual(ends(29, 14, 0), [11, 30, 6, 0, 0]);
  assert.deepEqual(ends(29, 23, 50), [11, 30, 6, 0, 0]);
  assert.deepEqual(ends(30, 1, 0), [11, 30, 6, 0, 0]); // past midnight: the coming morning, not the one after
  assert.deepEqual(ends(30, 5, 59), [11, 30, 6, 0, 0]);
  assert.deepEqual(ends(30, 6, 0), [11, 31, 6, 0, 0]);
  assert.deepEqual(ends(31, 14, 0), [0, 1, 6, 0, 0]);
});

test("a pause until tomorrow ends at 06:00 on the clock when the clocks change that night", () => {
  inZone("Europe/Berlin", () => {
    // Forward on 28 March 2027 (the night is an hour shorter), back on 31 October 2027 (an hour longer).
    assert.equal(pauseEnd("tomorrow", Date.UTC(2027, 2, 27, 22, 50)), Date.UTC(2027, 2, 28, 4, 0));
    assert.equal(pauseEnd("tomorrow", Date.UTC(2027, 9, 30, 21, 50)), Date.UTC(2027, 9, 31, 5, 0));
  });
});

test("a saved pause holds until its end time and not at it", () => {
  const now = new Date(2026, 11, 30, 14, 0).getTime();
  const until = now + 30 * MIN;
  assert.deepEqual(activePause({ until }, now), { until });
  assert.deepEqual(activePause({ until }, until - 1), { until });
  assert.equal(activePause({ until }, until), null);
  assert.equal(activePause({ until }, until + 60 * MIN), null); // it ended while Ridge was closed
});

test("a saved pause that is broken or ends later than any choice allows is no pause", () => {
  const afternoon = new Date(2026, 11, 30, 14, 0).getTime();
  for (const broken of [null, undefined, "x", 5, [], {}, { until: null }, { until: String(afternoon + MIN) }, { until: Number.NaN }, { until: Infinity }]) {
    assert.equal(activePause(broken, afternoon), null);
  }
  // In the afternoon until tomorrow is the longest choice, at 05:00 two hours are.
  const tomorrow = new Date(2026, 11, 31, 6, 0).getTime();
  assert.deepEqual(activePause({ until: tomorrow }, afternoon), { until: tomorrow });
  assert.equal(activePause({ until: tomorrow + 1 }, afternoon), null);
  const early = new Date(2026, 11, 30, 5, 0).getTime();
  assert.deepEqual(activePause({ until: early + 120 * MIN }, early), { until: early + 120 * MIN });
  assert.equal(activePause({ until: early + 120 * MIN + 1 }, early), null);
});

/** The poll with a pause: `advance` is told of it while it holds, then a due break starts. */
function runPaused(s: BreakState, from: number, to: number, until: number, step = 15 * SEC): BreakState {
  for (let t = from; t <= to; t += step) s = start(advance(s, t, 0, on, t < until ? { until } : null), t, on, false);
  return s;
}

test("no break starts during a pause, however much work adds up", () => {
  const until = 10 * MIN + 120 * MIN;
  let s = run(fresh(), 0, 10 * MIN);
  for (let t = 10 * MIN; t < until; t += 15 * SEC) {
    s = runPaused(s, t, t, until);
    assert.equal(s.shown, null);
    assert.equal(dueKind(s, on), null);
  }
});

test("a pause takes the break on screen away, and a snoozed one with it", () => {
  const shown = run(fresh(), 0, 20 * MIN);
  assert.ok(shown.shown);
  const now = 20 * MIN + 5 * SEC;
  assert.equal(advance(shown, now, null, on, { until: now + 30 * MIN }).shown, null);
  assert.equal(advance(snooze(shown, now), now, null, on, { until: now + 30 * MIN }).snoozed, null);
});

test("after a pause both counts start over: the first break comes a full interval after its end, not sooner", () => {
  // It ends between two polls, five seconds after one.
  const until = 85 * MIN + 5 * SEC;
  let s = run(fresh(), 0, 55 * MIN, { blocked: true }); // an eye break is due, the long one nearly
  s = runPaused(s, 55 * MIN + 15 * SEC, 105 * MIN, until);
  assert.equal(s.shown, null);
  s = runPaused(s, 105 * MIN + 15 * SEC, 105 * MIN + 15 * SEC, until);
  assert.equal(s.shown?.kind, "micro"); // the long count began again too
  assert.equal(s.shown?.startedAt, 105 * MIN + 15 * SEC); // the first poll past the 20 minutes
  assert.equal(s.sinceLong, 20 * MIN + 10 * SEC);
});

test("a pause ended early starts the counts over from then", () => {
  let s = run(fresh(), 0, 15 * MIN);
  s = runPaused(s, 15 * MIN, 30 * MIN, 135 * MIN);
  s = run(s, 30 * MIN + 15 * SEC, 50 * MIN);
  assert.equal(s.shown, null);
  s = run(s, 50 * MIN + 15 * SEC, 50 * MIN + 15 * SEC);
  assert.equal(s.shown?.kind, "micro");
});

test("a pause keeps the turn of the long break's suggestion", () => {
  const s = { ...fresh(3), sinceBreak: 5 * MIN };
  const paused = advance(s, MIN, 0, on, { until: 31 * MIN });
  assert.equal(paused.longs, 3);
  assert.equal(paused.sinceBreak, 0);
});

test("the countdown rounds up and reads as minutes and seconds", () => {
  assert.equal(secondsLeft(20_000, 0), 20);
  assert.equal(secondsLeft(20_000, 100), 20);
  assert.equal(secondsLeft(20_000, 19_001), 1);
  assert.equal(secondsLeft(20_000, 25_000), 0);
  assert.equal(formatLeft(20), "0:20");
  assert.equal(formatLeft(300), "5:00");
  assert.equal(formatLeft(725), "12:05");
});
