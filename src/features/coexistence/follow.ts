/** Where the paused state comes from: Rust's answer now, and each change after that. */
export type PausedSource = {
  paused: () => Promise<boolean>;
  /** Resolves once listening, so no change made after that is missed. */
  onPaused: (handler: (paused: boolean) => void) => Promise<() => void>;
};

/** The state before Rust has answered: unknown (null) where it is followed, else never paused. */
export function startingPaused(watches: boolean): boolean | null {
  return watches ? null : false;
}

/**
 * Follows Rust's paused state into `set`. Listens first and asks after, so a change between the two is never lost; a change
 * heard before the answer came is newer than it or equal, so the answer then counts for nothing.
 */
export async function followPaused(source: PausedSource, set: (paused: boolean) => void): Promise<() => void> {
  let heard = false;
  let off = () => {};
  try {
    off = await source.onPaused((p) => {
      heard = true;
      set(p);
    });
  } catch {
    // Not listening: the answer still ends the wait.
  }
  let now = false;
  try {
    now = await source.paused();
  } catch {
    // No answer: Rust's watcher did not start, so nothing is paused, and the syncs must not wait for ever.
  }
  if (!heard) set(now);
  return off;
}
