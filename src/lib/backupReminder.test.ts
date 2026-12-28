import { mock, test } from "node:test";
import assert from "node:assert/strict";
import { backupDue, latestLine, settingsDot, watchBackups, type BackupState } from "./backupReminder.ts";

// Local times, as in a backup's file name.
const made = (iso: string) => ({ made: iso });
const now = new Date(2026, 11, 28, 12, 0, 0);
const HOUR = 60 * 60 * 1000;
const DAY = 24 * HOUR;
const after = (iso: string, ms: number) => new Date(new Date(iso).getTime() + ms);

test("a backup is due from exactly 30 days on, not a minute before", () => {
  const iso = "2026-11-10T14:05:01";
  assert.equal(backupDue(made(iso), after(iso, 0)), null);
  assert.equal(backupDue(made(iso), after(iso, 30 * DAY - 60_000)), null);
  assert.equal(backupDue(made(iso), after(iso, 30 * DAY)), "old");
  assert.equal(backupDue(made(iso), after(iso, 400 * DAY)), "old");
});

test("a backup dated in the future is not due", () => {
  assert.equal(backupDue(made("2027-06-01T09:00:00"), now), null);
});

test("without any backup one is due at once", () => {
  assert.equal(backupDue(null, now), "none");
});

test("an unknown latest backup gives no reminder", () => {
  assert.equal(backupDue(undefined, now), null);
  assert.equal(backupDue(made(""), now), null);
});

type Made = { made: string };
/** Lets the answers of the lookups so far arrive. */
const settle = () => new Promise((done) => setImmediate(done));

/** A watch over a stand-in for the backup files, with the clock at `iso`; `seen.shown` is what it told last. */
async function watching(iso: string, find: () => Promise<Made | null>, run: (watch: ReturnType<typeof watchBackups>, seen: { shown: BackupState<Made> | null }) => Promise<void>) {
  mock.timers.enable({ apis: ["setInterval", "Date"], now: new Date(iso) });
  const seen: { shown: BackupState<Made> | null } = { shown: null };
  try {
    await run(watchBackups(find, (state) => (seen.shown = state)), seen);
  } finally {
    mock.timers.reset();
  }
}

test("it looks at the start and each hour, so a backup that turns old or is deleted is noticed", async () => {
  let file: Made | null = made("2026-11-10T12:30:00");
  await watching("2026-12-10T12:00:00", async () => file, async (watch, seen) => {
    watch.start();
    await settle();
    assert.deepEqual(seen.shown, { latest: file, due: null });
    mock.timers.tick(HOUR);
    await settle();
    assert.deepEqual(seen.shown, { latest: file, due: "old" });
    file = null;
    mock.timers.tick(HOUR);
    await settle();
    assert.deepEqual(seen.shown, { latest: null, due: "none" });
  });
});

test("a look after a save clears the reminder at once", async () => {
  let file: Made | null = null;
  await watching("2026-12-10T12:00:00", async () => file, async (watch, seen) => {
    watch.start();
    await settle();
    assert.deepEqual(seen.shown, { latest: null, due: "none" });
    file = made("2026-12-10T12:00:00");
    await watch.look();
    assert.deepEqual(seen.shown, { latest: file, due: null });
  });
});

test("a slow look from before a save does not bring the reminder back", async () => {
  const answers: ((found: Made | null) => void)[] = [];
  const file = made("2026-12-10T12:00:00");
  await watching("2026-12-10T12:00:00", () => new Promise((done) => answers.push(done)), async (watch, seen) => {
    const before = watch.look();
    const afterSave = watch.look();
    answers[1]?.(file);
    await afterSave;
    answers[0]?.(null);
    await before;
    assert.deepEqual(seen.shown, { latest: file, due: null });
  });
});

test("a folder that cannot be read ends the reminder", async () => {
  let readable = true;
  const find = async () => {
    if (!readable) throw "unreadable";
    return null;
  };
  await watching("2026-12-10T12:00:00", find, async (watch, seen) => {
    await watch.look();
    assert.deepEqual(seen.shown, { latest: null, due: "none" });
    readable = false;
    await watch.look();
    assert.deepEqual(seen.shown, { latest: undefined, due: null });
  });
});

test("the settings button's dot leads to the updates first, then to the backup", () => {
  assert.equal(settingsDot(false, null), null);
  assert.equal(settingsDot(true, null), "updates");
  assert.equal(settingsDot(true, "old"), "updates");
  assert.equal(settingsDot(false, "old"), "backup");
  assert.equal(settingsDot(false, "none"), "backup");
});

test("the Backup row's line asks for a new backup only while one is due", () => {
  const t = (id: string, vars: Record<string, string> = {}) => id.replace("{date}", vars.date);
  const file = made("2026-11-10T14:05:01");
  assert.equal(latestLine(t, { latest: file, due: null }, "10 Nov"), "Latest backup: 10 Nov");
  assert.equal(latestLine(t, { latest: file, due: "old" }, "10 Nov"), "Latest backup: 10 Nov. Time for a new one");
  assert.equal(latestLine(t, { latest: null, due: "none" }, null), "No backup yet. Time to make one");
  assert.equal(latestLine(t, { latest: undefined, due: null }, null), null);
});
