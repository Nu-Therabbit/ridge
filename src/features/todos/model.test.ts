import { test } from "node:test";
import assert from "node:assert/strict";
import { DEFAULT_PROJECT, complete, completeNextTask, migrate, nextTask, removeTask, reopen, sortTasks, todoLine, withDue, withRepeat, type Task } from "./model.ts";
import { dueReminders, nextAlert } from "./schedule.ts";

test("old flat list moves into the default project, order kept", () => {
  const legacy = [
    { id: "a", text: "Newest", done: false, starred: false },
    { id: "b", text: "Older", done: true, starred: true },
    { id: "c", text: "  ", done: false, starred: false },
    "junk",
  ];
  const s = migrate(null, legacy, 1000);
  assert.deepEqual(s.projects, [DEFAULT_PROJECT]);
  assert.equal(s.active, DEFAULT_PROJECT.id);
  assert.deepEqual(s.tasks.map((t) => [t.id, t.projectId, t.done, t.color, t.due, t.alertAt]), [
    ["a", "personal", false, null, null, null],
    ["b", "personal", true, null, null, null],
  ]);
  assert.ok(s.tasks[0].createdAt > s.tasks[1].createdAt);
  assert.deepEqual(migrate(undefined, undefined, 0).tasks, []);
});

test("saved state is repaired", () => {
  const s = migrate(
    { projects: [{ id: "w", name: "Work" }, { bad: 1 }], active: "gone", tasks: [{ id: "x", projectId: "nope", text: "T", color: "pink", due: 50, done: false }] },
    [{ text: "ignored" }],
    0,
  );
  assert.deepEqual(s.projects, [{ id: "w", name: "Work" }]);
  assert.equal(s.active, "w");
  assert.equal(s.tasks.length, 1);
  assert.equal(s.tasks[0].projectId, "w");
  assert.equal(s.tasks[0].color, null);
  assert.equal(s.tasks[0].alertAt, 50); // no saved alertAt → rings at its due time
  assert.equal(migrate({ projects: [], tasks: [] }, null, 0).projects[0].id, DEFAULT_PROJECT.id);
  // A saved null alertAt (already handled) stays null.
  assert.equal(migrate({ projects: [DEFAULT_PROJECT], tasks: [{ text: "T", due: 50, alertAt: null }] }, null, 0).tasks[0].alertAt, null);
});

const tk = (id: string, p: Partial<Task> = {}): Task => ({ id, projectId: "p", text: id, done: false, starred: false, color: null, due: null, alertAt: null, createdAt: 0, doneAt: null, ...p });

test("order: starred, due soonest, newest; done last", () => {
  const list = [
    tk("plain-old", { createdAt: 1 }),
    tk("done-early", { done: true, doneAt: 1 }),
    tk("due-late", { due: 900 }),
    tk("plain-new", { createdAt: 5 }),
    tk("starred", { starred: true }),
    tk("due-soon", { due: 100 }),
    tk("done-late", { done: true, doneAt: 9 }),
  ];
  assert.deepEqual(sortTasks(list).map((t) => t.id), ["starred", "due-soon", "due-late", "plain-new", "plain-old", "done-late", "done-early"]);
  assert.equal(nextTask(list, "p")?.id, "starred");
  assert.equal(nextTask(list, "other"), null);
  assert.equal(nextTask([tk("d", { done: true })], "p"), null);
});

test("the bar's next to-do: the project's first open task and its share done, null without tasks", () => {
  const list = [tk("old", { createdAt: 1 }), tk("star", { starred: true }), tk("done", { done: true, doneAt: 3 }), tk("elsewhere", { projectId: "q" })];
  assert.deepEqual(todoLine(list, "p"), { id: "star", text: "star", done: 1, total: 3 });
  assert.deepEqual(todoLine(list, "q"), { id: "elsewhere", text: "elsewhere", done: 0, total: 1 });
  assert.equal(todoLine(list, "none"), null);
  assert.deepEqual(todoLine([tk("a", { done: true }), tk("b", { done: true })], "p"), { id: "", text: "", done: 2, total: 2 });
});

test("completeNextTask marks the current next open task done and leaves empty or all-done lists unchanged", () => {
  const list = [
    tk("old", { createdAt: 1, alertAt: 500 }),
    tk("star", { starred: true, alertAt: 900 }),
    tk("other", { projectId: "q" }),
  ];
  const after1 = completeNextTask(list, "p", 1234, "new");
  assert.notEqual(after1, list);
  assert.deepEqual(
    after1.find((t) => t.id === "star"),
    tk("star", { starred: true, done: true, doneAt: 1234, alertAt: null }),
  );
  assert.equal(nextTask(after1, "p")?.id, "old");

  const after2 = completeNextTask(after1, "p", 2000, "new");
  assert.equal(nextTask(after2, "p"), null);
  assert.deepEqual(todoLine(after2, "p"), { id: "", text: "", done: 2, total: 2 });

  const after3 = completeNextTask(after2, "p", 3000, "new");
  assert.equal(after3, after2);
});

const at = (y: number, mo: number, d: number, h = 9, m = 0) => new Date(y, mo - 1, d, h, m).getTime();
const mon = at(2026, 12, 21), wed = at(2026, 12, 23, 12), nextMon = at(2026, 12, 28);
const weekly = (p: Partial<Task> = {}) => tk("bins", { due: mon, alertAt: mon, repeat: { every: "week", start: mon }, ...p });

test("to-dos saved before repeats existed load with the same fields and do not repeat", () => {
  const old = { id: "x", projectId: "w", text: "T", done: false, starred: true, color: "red", due: 50, alertAt: 70, createdAt: 5, doneAt: null };
  const done = { ...old, id: "y", done: true, alertAt: null, doneAt: 60 };
  const saved = { projects: [{ id: "w", name: "Work" }], active: "w", tasks: [old, done] };
  assert.deepEqual(migrate(structuredClone(saved), null, 1000), saved);
  // The old flat list, field by field.
  assert.deepEqual(migrate(null, [{ id: "a", text: "Flat", done: false, starred: true }], 1000).tasks, [
    { id: "a", projectId: "personal", text: "Flat", done: false, starred: true, color: null, due: null, alertAt: null, createdAt: 1000, doneAt: null },
  ]);
});

test("a repeat and the link to the next one are kept over a save and a load", () => {
  const tasks = complete([weekly()], "bins", wed, "new");
  const state = { projects: [{ id: "p", name: "P" }], active: "p", tasks };
  assert.equal(tasks.length, 2);
  assert.deepEqual(migrate(JSON.parse(JSON.stringify(state)), null, wed), state);
});

test("an invalid saved repeat, or one without a usable due time, loads as not repeating", () => {
  const load = (p: object) => migrate({ projects: [{ id: "p", name: "P" }], tasks: [{ ...weekly(), ...p }] }, null, wed).tasks[0];
  assert.deepEqual(load({}).repeat, { every: "week", start: mon });
  const start = mon;
  for (const repeat of [null, "week", [], {}, { every: "year", start }, { every: "week" }, { every: "week", start: "x" }, { every: "week", start: 1e300 }]) {
    assert.ok(!("repeat" in load({ repeat })), JSON.stringify(repeat));
  }
  // 1e300 is a finite number and 8.64e15 the last date there is: neither has a next date to look for.
  for (const due of [null, "x", 1e300, 8.64e15]) assert.ok(!("repeat" in load({ due })), String(due));
  assert.equal(load({ due: 1e300 }).due, 1e300); // the due time itself loads as before
  assert.ok(!("nextId" in load({ nextId: "n" }))); // an open one has no next one
});

test("setting a repeat leaves the due time and the reminder alone, and needs a due time", () => {
  const snoozed = tk("a", { due: mon, alertAt: mon + 600_000 });
  assert.deepEqual(withRepeat(snoozed, "month"), { ...snoozed, repeat: { every: "month", start: mon } });
  assert.deepEqual(withRepeat(withRepeat(snoozed, "month"), null), snoozed);
  // Picking the same one again keeps the start: a 31st that is due on the 28th stays a 31st.
  const feb = tk("b", { due: at(2027, 2, 28), repeat: { every: "month", start: at(2027, 1, 31) } });
  assert.deepEqual(withRepeat(feb, "month"), feb);
  assert.deepEqual(withRepeat(feb, "day").repeat, { every: "day", start: at(2027, 2, 28) });
  for (const due of [null, 1e300]) assert.ok(!withRepeat(tk("c", { due }), "day").repeat);
});

test("another due time restarts the schedule, the same one keeps it, and none ends the repeat", () => {
  const moved = withDue(weekly({ alertAt: null }), wed);
  assert.deepEqual(moved, weekly({ due: wed, alertAt: wed, repeat: { every: "week", start: wed } }));
  const feb = tk("b", { due: at(2027, 2, 28), repeat: { every: "month", start: at(2027, 1, 31) } });
  assert.deepEqual(withDue(feb, feb.due), { ...feb, alertAt: feb.due });
  assert.deepEqual(withDue(weekly(), null), tk("bins"));
  assert.deepEqual(withDue(tk("a"), mon), tk("a", { due: mon, alertAt: mon }));
});

test("a repeating to-do marked done stays as done and adds one open one with the next due time", () => {
  const task = weekly({ starred: true, color: "red", projectId: "q", createdAt: 3, text: "Bins out" });
  const done = { ...task, done: true, doneAt: wed, alertAt: null, nextId: "new" };
  const added = { ...task, id: "new", due: nextMon, alertAt: nextMon, createdAt: wed };
  const other = tk("other", { projectId: "q" });
  const after = complete([task, other], "bins", wed, "new");
  assert.deepEqual(after, [added, done, other]);
  // Already done, or gone: nothing is added.
  assert.equal(complete(after, "bins", wed + 1, "again"), after);
  assert.equal(complete(after, "gone", wed, "again"), after);
  // The shortcut's way gives the same.
  assert.deepEqual(completeNextTask([task, other], "q", wed, "new"), after);
  // A snoozed one keeps its schedule.
  assert.deepEqual(complete([{ ...task, alertAt: wed + 600_000 }, other], "bins", wed, "new"), after);
  // Without a repeat there is no new one.
  assert.equal(complete([other], "other", wed, "new").length, 1);
});

test("a 31st stays a 31st from one to-do to the next", () => {
  const jan = at(2027, 1, 31);
  let list = [tk("m0", { due: jan, alertAt: jan, repeat: { every: "month", start: jan } })];
  for (let i = 1; i <= 3; i++) list = complete(list, `m${i - 1}`, list[0].due!, `m${i}`);
  assert.deepEqual(list.map((t) => t.due), [at(2027, 4, 30), at(2027, 3, 31), at(2027, 2, 28), jan]);
});

test("undoing the tick removes the one it added and brings the first back", () => {
  const before = [weekly(), tk("other")];
  const after = complete(before, "bins", wed, "new");
  assert.deepEqual(reopen(after, "bins", wed), [weekly({ alertAt: null }), tk("other")]); // its time has passed, so no reminder
  // Done early and undone: the reminder is armed again, as for any other to-do.
  assert.deepEqual(reopen(complete(before, "bins", mon - 1, "new"), "bins", mon - 1), before);
  // Ticked again it adds a new one again.
  assert.equal(complete(reopen(after, "bins", wed), "bins", wed, "n2").length, 3);
});

test("undoing a tick whose next to-do is already done or deleted leaves no second open repeat", () => {
  const first = tk("bins", { due: mon });
  const after = complete([weekly()], "bins", wed, "new");
  // Deleted.
  assert.deepEqual(reopen(after.filter((t) => t.id !== "new"), "bins", wed), [first]);
  // Done, which has added a third.
  const undone = reopen(complete(after, "new", nextMon, "third"), "bins", nextMon);
  assert.deepEqual(undone.map((t) => [t.id, t.done, !!t.repeat]), [["third", false, true], ["new", true, true], ["bins", false, false]]);
  assert.deepEqual(undone[2], first);
});

test("undoing a tick leaves a to-do alone that an invalid repeat or another project's link names", () => {
  const projects = [{ id: "p", name: "A" }, { id: "q", name: "B" }];
  const done = weekly({ done: true, doneAt: wed, alertAt: null, nextId: "plain" });
  const undo = (first: object, plain: Task) => {
    const { tasks } = migrate({ projects, active: "p", tasks: [first, plain] }, null, wed);
    return reopen(tasks, "bins", wed);
  };
  const back = tk("bins", { due: mon });
  const elsewhere = tk("plain", { projectId: "q" }), beside = tk("plain");
  // A saved repeat that is not valid takes its link along, whichever project the other to-do is in.
  for (const plain of [elsewhere, beside]) assert.deepEqual(undo({ ...done, repeat: { every: "year", start: mon } }, plain), [back, plain]);
  // A valid repeat adds its next one to its own project only.
  assert.deepEqual(undo(done, elsewhere), [back, elsewhere]);
});

test("deleting a repeating to-do leaves no next one and no reminder", () => {
  const later = at(2027, 6, 1);
  const quiet = (tasks: Task[]) => nextAlert(tasks, mon - 1) === null && dueReminders(tasks, later).length === 0;
  const other = tk("other");
  assert.ok(!quiet([weekly(), other])); // its reminder is pending before
  const gone = removeTask([weekly(), other], "bins");
  assert.deepEqual(gone, [other]);
  assert.ok(quiet(gone));
  // The one a tick added, deleted: only the done one stays.
  const after = removeTask(complete([weekly()], "bins", wed, "new"), "new");
  assert.deepEqual(after.map((t) => [t.id, t.done]), [["bins", true]]);
  assert.ok(quiet(after));
});

test("undoing older ticks one after the other leaves the newest to-do as the only one that repeats", () => {
  let list = complete([weekly()], "bins", wed, "b");
  list = complete(list, "b", nextMon, "c");
  list = complete(list, "c", nextMon, "d");
  list = reopen(list, "b", nextMon); // back without its repeat, so it no longer is the one that "bins" added
  list = reopen(list, "bins", nextMon);
  assert.deepEqual(list.map((t) => [t.id, t.done, !!t.repeat]), [["d", false, true], ["c", true, true], ["b", false, false], ["bins", false, false]]);
});
