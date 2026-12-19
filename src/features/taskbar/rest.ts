// When the bar may let WebView2 trim its memory (memory.rs, MemoryUsageTargetLevel Low), as the closed notch does (Notch.tsx): measured on
// 25/11 from about 265 to about 90 MB in Task Manager. Pure, so it is tested without the app (window/TaskbarWindow.tsx follows it).

import { barLivePauses, restWaitMs, type ResourceMode } from "../../settings/resources.ts";

/** What keeps the bar in use: the pointer over it, the panel above it, a menu, a preview card, a drag, and its live glass, whose frames
 * upload and draw up to 30 times a second and would page everything back in. */
export interface BarUse { hovered: boolean; panel: boolean; menu: boolean; card: boolean; dragging: boolean; live: boolean }

/** How long the bar stays unused before it rests: the closed notch's wait. */
export const BAR_REST_MS = 20_000;

export function barRests(u: BarUse): boolean {
  return !(u.hovered || u.panel || u.menu || u.card || u.dragging || u.live);
}

/**
 * Delay before the bar enters low-memory mode:
 * - In Saver, live Glass pauses when the bar isn't hovered, so `live` no longer blocks resting.
 * - On screen off or session lock, rests immediately (`0`) in every mode.
 */
export function barRestWaitMs(
  u: BarUse,
  mode: ResourceMode,
  session: { locked: boolean; asleep: boolean } = { locked: false, asleep: false },
): number | null {
  const effectiveLive = u.live && !barLivePauses(mode, u.hovered);
  return restWaitMs(mode, !barRests({ ...u, live: effectiveLive }), session);
}
