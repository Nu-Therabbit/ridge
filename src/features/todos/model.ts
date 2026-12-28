// Data model of the to-dos: projects, tasks, order and the migration from the old flat list. Pure.

import { REPEATS, nextDue, type Repeat } from "./schedule.ts";

export const TASK_COLORS = ["red", "orange", "yellow", "green", "blue"] as const;
export type TaskColor = (typeof TASK_COLORS)[number];

export interface Project { id: string; name: string }
export interface Task {
  id: string;
  projectId: string;
  text: string;
  done: boolean;
  starred: boolean;
  color: TaskColor | null;
  /** When it is due (local time chosen by the user), null = no time. */
  due: number | null;
  /** When the reminder rings next: `due` at first, later after a snooze; null = no reminder pending. */
  alertAt: number | null;
  createdAt: number;
  doneAt: number | null;
  /** How often it comes back, only with a due time. `start` is the due time it was set for, which the later dates follow (nextDue). */
  repeat?: { every: Repeat; start: number };
  /** On a done repeating to-do: the id of the one its tick added, which undoing the tick removes again. */
  nextId?: string;
}
export interface TodoState { projects: Project[]; active: string; tasks: Task[] }

export const DEFAULT_PROJECT: Project = { id: "personal", name: "Personal" };

const isObj = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null && !Array.isArray(v);
const num = (v: unknown): number | null => (typeof v === "number" && Number.isFinite(v) ? v : null);

/** A due time that has a next date: nextDue would search forever from 1e300 or from the last date there is. */
export const canRepeat = (due: number | null): due is number => due !== null && new Date(due).getFullYear() < 10_000;

/** A saved repeat, or null unless both it and the due time are usable. */
function savedRepeat(raw: unknown, due: number | null): Task["repeat"] | null {
  if (!isObj(raw) || !REPEATS.includes(raw.every as Repeat) || !canRepeat(due)) return null;
  const start = num(raw.start);
  return canRepeat(start) ? { every: raw.every as Repeat, start } : null;
}

/** One saved task (old flat to-do or new task) → a valid task, or null if it has no text. */
function task(raw: unknown, projectId: string, i: number, now: number): Task | null {
  if (!isObj(raw) || typeof raw.text !== "string" || !raw.text.trim()) return null;
  const done = raw.done === true;
  const due = num(raw.due);
  const repeat = savedRepeat(raw.repeat, due);
  return {
    id: typeof raw.id === "string" && raw.id ? raw.id : `t${now}-${i}`,
    projectId: typeof raw.projectId === "string" ? raw.projectId : projectId,
    text: raw.text,
    done,
    starred: raw.starred === true,
    color: TASK_COLORS.includes(raw.color as TaskColor) ? (raw.color as TaskColor) : null,
    due,
    alertAt: done ? null : "alertAt" in raw ? num(raw.alertAt) : due,
    // Old items had no time: keep their order (newest first) by counting down from now.
    createdAt: num(raw.createdAt) ?? now - i,
    doneAt: done ? (num(raw.doneAt) ?? now) : null,
    ...(repeat && { repeat }),
    // The link goes with a repeat that is not usable: undoing the tick must not remove a to-do on its word.
    ...(done && typeof raw.nextId === "string" && (repeat || raw.repeat === undefined) && { nextId: raw.nextId }),
  };
}

/**
 * Whatever is saved becomes a valid state. `saved` is the new store (null on first start), `legacy` the old flat
 * list (`notch:todos`), which moves into the default project once. Tasks of unknown projects go to the first one.
 */
export function migrate(saved: unknown, legacy: unknown, now: number): TodoState {
  if (isObj(saved) && Array.isArray(saved.projects)) {
    const projects = saved.projects.filter((p): p is Project => isObj(p) && typeof p.id === "string" && typeof p.name === "string");
    if (!projects.length) projects.push(DEFAULT_PROJECT);
    const ids = new Set(projects.map((p) => p.id));
    const tasks = (Array.isArray(saved.tasks) ? saved.tasks : [])
      .map((t, i) => task(t, projects[0].id, i, now))
      .filter((t): t is Task => !!t)
      .map((t) => (ids.has(t.projectId) ? t : { ...t, projectId: projects[0].id }));
    const active = typeof saved.active === "string" && ids.has(saved.active) ? saved.active : projects[0].id;
    return { projects, active, tasks };
  }
  const tasks = (Array.isArray(legacy) ? legacy : []).map((t, i) => task(t, DEFAULT_PROJECT.id, i, now)).filter((t): t is Task => !!t);
  return { projects: [DEFAULT_PROJECT], active: DEFAULT_PROJECT.id, tasks };
}

/** Starred first, then the earliest due, then the newest; done at the bottom, last done first. */
export function sortTasks(tasks: Task[]): Task[] {
  return [...tasks].sort((a, b) => {
    if (a.done !== b.done) return a.done ? 1 : -1;
    if (a.done) return (b.doneAt ?? 0) - (a.doneAt ?? 0);
    if (a.starred !== b.starred) return a.starred ? -1 : 1;
    if (a.due !== b.due) return a.due === null ? 1 : b.due === null ? -1 : a.due - b.due;
    return b.createdAt - a.createdAt;
  });
}

/** The task a project shows under its name: the first open one in list order. */
export function nextTask(tasks: Task[], projectId: string): Task | null {
  return sortTasks(tasks.filter((t) => t.projectId === projectId && !t.done))[0] ?? null;
}

/** `t` coming back `every` so often from its due time on, or no longer (null). Without a usable due time it cannot repeat. */
export function withRepeat(t: Task, every: Repeat | null): Task {
  if (every && t.repeat?.every === every) return t;
  const { repeat: _, ...once } = t;
  return every && canRepeat(t.due) ? { ...once, repeat: { every, start: t.due } } : once;
}

/** `t` with another due time, which also re-arms the reminder and restarts a repeat; null removes all three. */
export function withDue(t: Task, due: number | null): Task {
  const next = { ...t, due, alertAt: due };
  // The same time again only re-arms the reminder: a 31st that is due on the 28th stays a 31st.
  return !t.repeat || due === t.due ? next : withRepeat({ ...next, repeat: undefined }, t.repeat.every);
}

/**
 * Marks an open task done at `now`: the one way for the list, the notice, the bar and the shortcut. A repeating one stays as done
 * and adds an open copy with the next due time and the id `newId`. Returns `tasks` unchanged when there is nothing to mark.
 */
export function complete(tasks: Task[], id: string, now: number, newId: string): Task[] {
  const task = tasks.find((t) => t.id === id);
  if (!task || task.done) return tasks;
  const done: Task = { ...task, done: true, doneAt: now, alertAt: null };
  if (!task.repeat || task.due === null) return tasks.map((t) => (t === task ? done : t));
  const due = nextDue(task.repeat.every, task.repeat.start, task.due, now);
  return [{ ...task, id: newId, due, alertAt: due, createdAt: now }, ...tasks.map((t) => (t === task ? { ...done, nextId: newId } : t))];
}

/**
 * Undoes the tick at `now`. The open copy that a repeating task added goes again. If that one is already done or deleted, the
 * task comes back without its repeat, so that there are never two open copies. It then no longer counts as the copy of the task
 * before it either: undoing that one too must not remove it and start the repeat a second time.
 */
export function reopen(tasks: Task[], id: string, now: number): Task[] {
  const task = tasks.find((t) => t.id === id);
  if (!task || !task.done) return tasks;
  // A tick adds to the task's own project, so a link that leads elsewhere is not one a tick made.
  const added = tasks.find((t) => t.id === task.nextId && t.projectId === task.projectId && !t.done);
  const open: Task = { ...unlinked(task), done: false, doneAt: null, alertAt: task.due !== null && task.due > now ? task.due : null };
  if (added) return tasks.filter((t) => t !== added).map((t) => (t === task ? open : t));
  return tasks.map((t) => (t === task ? withRepeat(open, null) : t.nextId === id ? unlinked(t) : t));
}

/** Deletes a task. A repeating one ends with it: no next one is added. */
export const removeTask = (tasks: Task[], id: string): Task[] => tasks.filter((t) => t.id !== id);

function unlinked(t: Task): Task {
  const { nextId: _, ...rest } = t;
  return rest;
}

/** Marks `projectId`'s current next open task as done at `now` (see complete), or returns `tasks` unchanged when none is open. */
export function completeNextTask(tasks: Task[], projectId: string, now: number, newId: string): Task[] {
  const next = nextTask(tasks, projectId);
  return next ? complete(tasks, next.id, now, newId) : tasks;
}

/** What the bar's Next to-do shows: the project's next task (id and text empty once all are done) and how many of its tasks are done. */
export type TodoLine = { id: string; text: string; done: number; total: number };

/** The bar's line for `projectId`, null while it has no tasks. Done tasks count until Clear done removes them. */
export function todoLine(tasks: Task[], projectId: string): TodoLine | null {
  const own = tasks.filter((t) => t.projectId === projectId);
  if (!own.length) return null;
  const next = nextTask(own, projectId);
  return { id: next?.id ?? "", text: next?.text ?? "", done: own.filter((t) => t.done).length, total: own.length };
}
