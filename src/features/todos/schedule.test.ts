import { test } from "node:test";
import assert from "node:assert/strict";
import { MAX_WAIT_MS, SNOOZE_MS, dayDiff, defaultDay, dueAt, dueReminders, nextAlert, nextDue, parseTime, snoozeAt, wait, type Repeat } from "./schedule.ts";

const at = (y: number, mo: number, d: number, h = 0, m = 0) => new Date(y, mo - 1, d, h, m).getTime();
const task = (alertAt: number | null, done = false) => ({ done, alertAt });

test("parse time", () => {
  assert.deepEqual(parseTime("9"), { h: 9, m: 0 });
  assert.deepEqual(parseTime("930"), { h: 9, m: 30 });
  assert.deepEqual(parseTime(" 09:30 "), { h: 9, m: 30 });
  assert.deepEqual(parseTime("21.05"), { h: 21, m: 5 });
  assert.deepEqual(parseTime("9pm"), { h: 21, m: 0 });
  assert.deepEqual(parseTime("9:15 PM"), { h: 21, m: 15 });
  assert.deepEqual(parseTime("12am"), { h: 0, m: 0 });
  assert.deepEqual(parseTime("12pm"), { h: 12, m: 0 });
  for (const bad of ["", "24", "9:60", "13pm", "0am", "abc", "9:5", "12:300"]) assert.equal(parseTime(bad), null, bad);
});

test("due at a wall-clock time, across month and year ends", () => {
  const now = at(2026, 12, 31, 22, 0);
  assert.equal(dueAt(now, 0, 23, 30), at(2026, 12, 31, 23, 30));
  assert.equal(dueAt(now, 1, 8, 0), at(2027, 1, 1, 8, 0));
  assert.equal(dayDiff(now, at(2027, 1, 1, 0, 5)), 1);
  assert.equal(dayDiff(now, at(2026, 12, 31, 0, 0)), 0);
  assert.equal(dayDiff(now, at(2026, 12, 30, 23, 59)), -1);
});

test("default day: today while ahead, else tomorrow (midnight edge)", () => {
  const now = at(2026, 10, 31, 14, 0);
  assert.equal(defaultDay(now, 15, 0), 0);
  assert.equal(defaultDay(now, 14, 0), 1);
  assert.equal(defaultDay(now, 9, 0), 1);
  assert.equal(defaultDay(at(2026, 10, 31, 23, 59), 0, 0), 1);
});

test("DST: tomorrow at 9 stays 9 local even when the day has 23 or 25 hours", () => {
  // Whatever the machine's zone, the result must read 9:00 on the next calendar day.
  for (const [mo, d] of [[3, 28], [3, 29], [10, 24], [10, 25], [11, 1]] as const) {
    const now = at(2026, mo, d, 20, 0);
    const r = new Date(dueAt(now, 1, 9, 0));
    assert.equal(r.getHours(), 9);
    assert.equal(r.getMinutes(), 0);
    assert.equal(dayDiff(now, r.getTime()), 1);
  }
});

test("a repeating to-do is next due at the first date of its schedule after its due time and now", () => {
  const tue = at(2026, 12, 29, 9); // a Tuesday
  const next = (every: Repeat, due: number, now: number) => nextDue(every, due, due, now);
  // On time, late on the same day, early.
  assert.equal(next("day", tue, at(2026, 12, 29, 9, 5)), at(2026, 12, 30, 9));
  assert.equal(next("day", tue, at(2026, 12, 29, 23, 59)), at(2026, 12, 30, 9));
  assert.equal(next("day", tue, at(2026, 12, 28, 7)), at(2026, 12, 30, 9));
  // Missed dates are skipped, and today still counts while its time is ahead. The very moment it is due has passed.
  assert.equal(next("day", tue, at(2027, 1, 5, 8, 59)), at(2027, 1, 5, 9));
  assert.equal(next("day", tue, at(2027, 1, 5, 9)), at(2027, 1, 6, 9));
  // Weekly keeps its weekday: due Monday, done Wednesday or three weeks later, or the day before.
  const mon = at(2026, 12, 21, 9);
  assert.equal(next("week", mon, at(2026, 12, 23, 12)), at(2026, 12, 28, 9));
  assert.equal(next("week", mon, at(2027, 1, 13, 12)), at(2027, 1, 18, 9));
  assert.equal(next("week", mon, at(2026, 12, 20, 12)), at(2026, 12, 28, 9));
  assert.equal(next("week", mon, at(2026, 12, 28, 9)), at(2027, 1, 4, 9));
});

test("every weekday skips Saturday and Sunday, also when it starts on one", () => {
  const next = (due: number, now = due) => nextDue("weekday", due, due, now);
  assert.equal(next(at(2026, 12, 31, 9)), at(2027, 1, 1, 9)); // Thursday, over the year end
  for (const d of [1, 2, 3]) assert.equal(next(at(2027, 1, d, 9)), at(2027, 1, 4, 9)); // Friday, Saturday, Sunday
  assert.equal(next(at(2026, 12, 31, 9), at(2027, 1, 2, 12)), at(2027, 1, 4, 9)); // done on a Saturday
});

test("every month on a day the month lacks is its last day, and the day comes back", () => {
  const start = at(2027, 1, 31, 9);
  const dues = [start];
  for (let i = 0; i < 4; i++) dues.push(nextDue("month", start, dues[i], dues[i]));
  assert.deepEqual(dues, [start, at(2027, 2, 28, 9), at(2027, 3, 31, 9), at(2027, 4, 30, 9), at(2027, 5, 31, 9)]);
  // A leap year, the year end, missed months, and a month whose date has already passed.
  const jan30 = at(2028, 1, 30, 9);
  assert.equal(nextDue("month", jan30, jan30, jan30), at(2028, 2, 29, 9));
  const dec15 = at(2026, 12, 15, 9);
  assert.equal(nextDue("month", dec15, dec15, dec15), at(2027, 1, 15, 9));
  assert.equal(nextDue("month", dec15, dec15, at(2027, 3, 20, 9)), at(2027, 4, 15, 9));
  assert.equal(nextDue("month", start, start, at(2027, 2, 28, 10)), at(2027, 3, 31, 9));
});

test("a repeat keeps its wall-clock time over both clock changes", () => {
  const zone = Intl.DateTimeFormat().resolvedOptions().timeZone;
  // New York skips 02:00 to 03:00 on 14 March 2027 and repeats 01:00 to 02:00 on 7 November 2027.
  process.env.TZ = "America/New_York";
  try {
    const hours = (a: number, b: number) => (b - a) / 3_600_000;
    const spring = at(2027, 3, 13, 9), autumn = at(2027, 11, 6, 9);
    assert.equal(hours(spring, nextDue("day", spring, spring, spring)), 23);
    assert.equal(hours(autumn, nextDue("day", autumn, autumn, autumn)), 25);
    // 02:30 does not exist on the 14th: that day it is 03:30, and the day after it is 02:30 again.
    const start = at(2027, 3, 13, 2, 30);
    const skipped = nextDue("day", start, start, start);
    assert.equal(skipped, at(2027, 3, 14, 3, 30));
    assert.equal(nextDue("day", start, skipped, skipped), at(2027, 3, 15, 2, 30));
  } finally {
    process.env.TZ = zone;
  }
});

test("due reminders, oldest first; done and future ignored", () => {
  const list = [task(300), task(100), task(200, true), task(null), task(900)];
  assert.deepEqual(dueReminders(list, 500).map((t) => t.alertAt), [100, 300]);
  assert.equal(nextAlert(list, 500), 900);
  assert.equal(nextAlert([task(100), task(null)], 500), null);
});

test("snooze and wait", () => {
  assert.equal(snoozeAt(1000), 1000 + SNOOZE_MS);
  const list = [task(snoozeAt(1000))];
  assert.deepEqual(dueReminders(list, 1000 + SNOOZE_MS - 1), []);
  assert.equal(dueReminders(list, 1000 + SNOOZE_MS).length, 1);
  assert.equal(wait(null, 0), null);
  assert.equal(wait(5000, 1000), 4000);
  assert.equal(wait(10 * 86_400_000, 0), MAX_WAIT_MS);
  assert.equal(wait(0, 1000), 0);
});
