import type { UsageWindow } from "../../../platform/services";

const fullest = (ws: UsageWindow[]) => ws.reduce((a, b) => (b.usedPercent > a.usedPercent ? b : a));

/** A limit on a part of the plan only: one model or one family of them. */
const scoped = (w: UsageWindow) => w.kind.startsWith("model:") || w.kind.startsWith("weekly-");

/** The limits on the whole plan, longest first: their place does not change as one overtakes another. */
const LONGEST = ["monthly", "weekly", "daily", "key-limit"];
const place = (w: UsageWindow) => {
  const at = LONGEST.findIndex((k) => w.kind.startsWith(k));
  return at < 0 ? LONGEST.length : at;
};

/**
 * Which windows a provider's rings show, outermost first, three at most: the longest limit on the whole plan outside, then the
 * fullest limit on one model, the session inside. With no model's limit the next longest takes the middle, and with no plan's
 * limit the fullest models' take its place. A provider with only session windows gets one ring, its fullest.
 */
export function ringWindows(windows: UsageWindow[]): UsageWindow[] {
  if (windows.length === 0) return [];
  const session = windows.filter((w) => w.kind.startsWith("session"));
  const longer = windows.filter((w) => !w.kind.startsWith("session"));
  if (longer.length === 0) return [fullest(session)];
  const plan = longer.filter((w) => !scoped(w)).sort((a, b) => place(a) - place(b));
  const models = longer.filter(scoped).sort((a, b) => b.usedPercent - a.usedPercent);
  const inside = session.length ? [fullest(session)] : [];
  const room = 3 - inside.length;
  // A model's limit keeps a ring even when the plan has limits enough to fill them all.
  const kept = models.length ? [...plan.slice(0, room - 1), ...models] : plan;
  return [...kept.slice(0, room), ...inside];
}
