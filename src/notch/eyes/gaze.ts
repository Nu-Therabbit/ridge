// The eyes in the closed notch (#91): where the pupils look, when they blink, when the pointer is read. Pure, so it is tested without the app.

/** One eye at the row's designed size (30 px high, drawn `scale` times as big with the rest): a glowing pill, the pupil inside it. */
export const EYE = { w: 9, h: 13, gap: 7, pupil: 4 } as const;
/** The row's room for the pair. */
export const EYES_WIDTH = EYE.w * 2 + EYE.gap;
/** How far a pupil moves from the eye's centre, in px: an ellipse that keeps it inside the eye. */
export const REACH = { x: (EYE.w - EYE.pupil) / 2 - 0.5, y: (EYE.h - EYE.pupil) / 2 - 1 } as const;
/** From this far (CSS px) the pupils look as far as they go; nearer they move less, so a pointer on the notch does not make them squint. */
export const NEAR = 160;
/** About 16 reads a second: enough for a spring to follow, and the pointer is read only while the eyes are seen. */
export const POLL_MS = 60;
/** The wait before the next blink, in ms. */
export const BLINK = { min: 2600, max: 6200, ms: 150 } as const;

export interface Point { x: number; y: number }

/** The pupils' offset from the eye's centre for a pointer at `pointer` (null: none to follow), both in the page's CSS px. */
export function gaze(pointer: Point | null, eye: Point): Point {
  if (!pointer) return { x: 0, y: 0 };
  const dx = pointer.x - eye.x, dy = pointer.y - eye.y, d = Math.hypot(dx, dy);
  if (!Number.isFinite(d) || d < 1e-6) return { x: 0, y: 0 };
  const k = Math.min(1, d / NEAR) / d;
  // The unit direction scaled onto the ellipse of the reach, so a diagonal look stays inside the eye.
  return { x: dx * k * REACH.x, y: dy * k * REACH.y };
}

/** The wait before the next blink for a random `r` in [0, 1): every few seconds, never on a beat. */
export const blinkDelay = (r: number): number => BLINK.min + (Number.isFinite(r) ? Math.min(1, Math.max(0, r)) : 0.5) * (BLINK.max - BLINK.min);

/**
 * Whether the pointer is read: the eyes are mounted only while the closed row shows with the option on (CompactRow), and of that
 * time only while they can follow it. Not while motion stands still, under a notice, or with the window hidden (shortcut or a rule).
 */
export const pollsPointer = (s: { still: boolean; covered: boolean; hidden: boolean }): boolean => !s.still && !s.covered && !s.hidden;
