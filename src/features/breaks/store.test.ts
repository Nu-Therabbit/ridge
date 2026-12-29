// store.ts on a clock of its own: the poll and the card as a pause is saved, ends and is read again after a restart. Node cannot load
// what store.ts imports (the notch, the settings, Tauri), so the hook hands it this file's fakes instead, as in themes/store.test.ts;
// the rules (breaks.ts) and the saved stores (lib/storeCore.ts) are the real ones.

import { afterEach, mock, test } from "node:test";
import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { makeStore } from "../../lib/storeCore.ts";
import type { ShownBreak } from "./breaks.ts";

const STORE = new URL("./store.ts", import.meta.url).href;
registerHooks({
  resolve(specifier, context, nextResolve) {
    if (!context.parentURL?.startsWith(STORE)) return nextResolve(specifier, context);
    return specifier === "./breaks" ? nextResolve("./breaks.ts", context) : { url: import.meta.url, shortCircuit: true };
  },
});

// ---------- What store.ts imports ----------

/** What is on disk, as text by key, and the page's listeners for another window's writes. */
let disk = new Map<string, string>();
let page = new EventTarget();

export function createStore<T>(initial: T, opts: { persist?: string } = {}) {
  if (!opts.persist) return makeStore(initial, null);
  const storage = { getItem: (k: string) => disk.get(k) ?? null, setItem: (k: string, v: string) => void disk.set(k, v) };
  return makeStore(initial, { key: `notch:${opts.persist}`, storage, target: page as unknown as Window });
}
const off = makeStore<boolean>(false, null);
export const settings = makeStore({ display: { idleStyle: "notch" }, dock: { edge: "top" }, notices: { quiet: { on: false, from: 0, to: 0 } } }, null);
export const notchOpen = off, closedEdit = off, focusMode = off, fullscreen = off, privacy = off;
export const screen = makeStore("normal", null);
export const recording = makeStore({ phase: "idle" }, null);
export const timer = makeStore({ finished: false }, null);
export const asks = makeStore<unknown[]>([], null), dueTasks = asks;
export const calendarDue = makeStore<unknown>(null, null);
export const presentingNow = () => false;
export const inQuiet = () => false;
export const across = () => false;
export const reveal = () => {};
export const idleSeconds = async () => 0;
/** Reads Do Not Disturb: off, unless a test makes it wait. */
let readFocus = async () => ({ active: false });
export const systemControls = { focus: () => readFocus() };

// ---------- The app ----------

const SEC = 1000, MIN = 60 * SEC;
const START = new Date(2026, 11, 30, 14, 0).getTime();
/** Break settings as every version before the pause saved them. */
const SAVED = '{"on":true,"microEveryMin":20,"longEveryMin":60,"longMin":5,"fullscreen":false}';
const PAUSE = "notch:breaks-pause";

type Breaks = typeof import("./store");
let loads = 0;

/** Starts the app at `at` with what is on disk. */
async function open(at = START): Promise<Breaks> {
  mock.timers.reset();
  mock.timers.enable({ apis: ["setTimeout", "setInterval", "Date"], now: at });
  Object.assign(globalThis, { window: globalThis });
  Object.defineProperty(globalThis, "localStorage", { configurable: true, value: { getItem: (k: string) => disk.get(k) ?? null } });
  page = new EventTarget();
  const app = (await import(`${STORE}?${loads++}`)) as Breaks;
  app.startBreaks();
  await settle();
  return app;
}
const settle = () => new Promise((done) => setImmediate(done));

/** Lets time pass, a second at a time; the card seen first on the way, and when. */
async function pass(app: Breaks, ms: number): Promise<{ card: ShownBreak; at: number } | null> {
  let seen: { card: ShownBreak; at: number } | null = null;
  for (let t = 0; t < ms; t += SEC) {
    mock.timers.tick(SEC);
    await settle();
    const card = app.breakShown.get();
    if (card) seen ??= { card, at: Date.now() };
  }
  return seen;
}

/** Another window saves a pause (null ends it). */
function otherWindow(pause: { until: number } | null) {
  disk.set(PAUSE, JSON.stringify(pause));
  hear();
}
/** The storage event of another window's write reaches this one. */
const hear = () => page.dispatchEvent(Object.assign(new Event("storage"), { key: PAUSE }));

const fresh = () => {
  disk = new Map([["notch:breaks", SAVED]]);
  readFocus = async () => ({ active: false });
};
afterEach(() => mock.timers.reset());

test("without a pause the first card comes after 20 minutes", async () => {
  fresh();
  const app = await open();
  assert.equal((await pass(app, 21 * MIN))?.at, START + 20 * MIN);
});

test("a pause saved by another window takes the card away at once, and none comes until a full interval after its end", async () => {
  fresh();
  const app = await open();
  await pass(app, 20 * MIN + 5 * SEC);
  assert.ok(app.breakShown.get());
  const until = Date.now() + 30 * MIN;
  otherWindow({ until });
  assert.equal(app.breakShown.get(), null);
  const next = await pass(app, 51 * MIN);
  assert.ok(next, "the reminders come back by themselves");
  assert.equal(next.card.kind, "micro");
  assert.ok(next.at >= until + 20 * MIN && next.at <= until + 20 * MIN + 15 * SEC, `${(next.at - until) / MIN} min after the end`);
});

test("a pause ended early starts the counts over from that moment", async () => {
  fresh();
  const app = await open();
  await pass(app, 15 * MIN);
  otherWindow({ until: Date.now() + 120 * MIN });
  await pass(app, 7 * MIN + 5 * SEC);
  otherWindow(null);
  const ended = Date.now();
  const next = await pass(app, 21 * MIN);
  assert.ok(next && next.at >= ended + 20 * MIN && next.at <= ended + 20 * MIN + 15 * SEC);
});

test("a pause chosen while Do Not Disturb is being read keeps the due card away", async () => {
  fresh();
  const app = await open();
  let answer = () => {};
  readFocus = () => new Promise((done) => (answer = () => done({ active: false })));
  await pass(app, 20 * MIN);
  otherWindow({ until: Date.now() + 30 * MIN });
  answer();
  await settle();
  assert.equal(app.breakShown.get(), null);
});

test("a change of the intervals during a pause keeps the pause", async () => {
  fresh();
  const app = await open();
  otherWindow({ until: Date.now() + 60 * MIN });
  app.breaksActions.setConfig({ microEveryMin: 10 });
  assert.equal(await pass(app, 60 * MIN), null);
});

test("a pause holds after a restart until its end time; one that ended meanwhile, or is broken, is not applied", async () => {
  const until = START + 30 * MIN;
  for (const [saved, first] of [
    [JSON.stringify({ until }), until + 20 * MIN],
    [JSON.stringify({ until: START - 1 }), START + 20 * MIN],
    [JSON.stringify({ until: START + 48 * 60 * MIN }), START + 20 * MIN],
    ['{"until":', START + 20 * MIN],
  ] as const) {
    fresh();
    disk.set(PAUSE, saved);
    const app = await open();
    const at = (await pass(app, 51 * MIN))?.at ?? 0;
    assert.ok(at >= first && at <= first + 15 * SEC, `${saved}: ${(at - START) / MIN} min`);
  }
});

test("a saved pause that did not hold once does not come back when a later day's until tomorrow reaches as far", async () => {
  for (const on of [true, false]) {
    fresh();
    disk.set(PAUSE, JSON.stringify({ until: START + 48 * 60 * MIN }));
    disk.set("notch:breaks", SAVED.replace("true", String(on)));
    await pass(await open(), 15 * SEC);
    disk.set("notch:breaks", SAVED);
    const later = new Date(2027, 0, 1, 7, 0).getTime();
    const at = (await pass(await open(later), 21 * MIN))?.at;
    assert.equal(at, later + 20 * MIN, `reminders ${on ? "on" : "off"} at first`);
  }
});

test("clearing a pause that ended keeps a new one another window saved, though its storage event comes late", async () => {
  fresh();
  const app = await open();
  otherWindow({ until: START + 30 * MIN });
  await pass(app, 30 * MIN - SEC);
  // Saved just before the end; the poll at the end runs before the event arrives.
  const until = START + 90 * MIN;
  disk.set(PAUSE, JSON.stringify({ until }));
  await pass(app, 25 * MIN);
  assert.deepEqual(JSON.parse(disk.get(PAUSE)!), { until });
  assert.deepEqual(app.breaksPause.get(), { until });
  hear();
  const next = await pass(app, 57 * MIN);
  assert.ok(next && next.at >= until + 20 * MIN && next.at <= until + 20 * MIN + 15 * SEC);
  assert.equal(JSON.parse(disk.get(PAUSE)!), null, "the new one is cleared at its own end");
});

test("a choice is saved under a key of its own, and ending it saves none; the saved break settings stay as they were", async () => {
  fresh();
  const app = await open();
  assert.equal(disk.get("notch:breaks"), SAVED);
  assert.equal(disk.has(PAUSE), false);
  app.breaksActions.pause(30);
  assert.deepEqual(JSON.parse(disk.get(PAUSE)!), { until: START + 30 * MIN });
  app.breaksActions.pause("tomorrow");
  assert.deepEqual(JSON.parse(disk.get(PAUSE)!), { until: new Date(2026, 11, 31, 6, 0).getTime() });
  app.breaksActions.resume();
  assert.equal(JSON.parse(disk.get(PAUSE)!), null);
  assert.equal(disk.get("notch:breaks"), SAVED);
});
