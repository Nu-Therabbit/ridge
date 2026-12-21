/** springs.morph (0.36 s) and the tail of its bounce. */
export const VISIT_SETTLE_MS = 500;

/**
 * True when switching tabs should arm `stayUntilVisit`: only when the notch was already open and
 * switching to another tool (`stay` is false while choosing the initial tab on open, since opening
 * only grows the panel and cannot shrink away from under the pointer).
 */
export function shouldArmVisitHold(notchOpen: boolean, currentTabId: string, nextTabId: string, stay: boolean): boolean {
  return stay && notchOpen && currentTabId !== nextTabId;
}

/** True when a pointer visit over the notch clears `awaitVisit` (only after the panel settles, #29). */
export function canClearVisitHoldOnVisit(waiting: boolean, from: number, now: number): boolean {
  return waiting && now - from >= VISIT_SETTLE_MS;
}

/**
 * True when leaving the notch may clear `awaitVisit`: the panel finished settling while the pointer
 * stayed inside it, so moving away now is a deliberate leave rather than a shrink (#29).
 */
export function canClearVisitHoldOnLeave(waiting: boolean, from: number, now: number, wasHovering: boolean): boolean {
  return waiting && wasHovering && now - from >= VISIT_SETTLE_MS;
}
