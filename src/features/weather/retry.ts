import { weatherCooldownRemainingMs, type ResourceMode } from "../../settings/resources.ts";

export interface ModeAwareRetryOpts<TTimer = ReturnType<typeof setTimeout>> {
  startedAt: () => number;
  isActive: () => boolean;
  run: () => void;
  baseRetryMs: number;
  getMode: () => ResourceMode;
  subscribeMode: (fn: () => void) => () => void;
  now?: () => number;
  setTimer?: (fn: () => void, ms: number) => TTimer;
  clearTimer?: (id: TTimer) => void;
}

/**
 * Schedules a weather retry that re-arms immediately when `resourceMode` changes
 * (so switching Saver -> Balanced/Smooth shortens a 30m wait to 30s, and Balanced -> Saver extends it).
 */
export function scheduleModeAwareRetry<TTimer = ReturnType<typeof setTimeout>>(opts: ModeAwareRetryOpts<TTimer>): () => void {
  const now = opts.now ?? Date.now;
  const setTimer = opts.setTimer ?? ((fn: () => void, ms: number) => setTimeout(fn, ms) as unknown as TTimer);
  const clearTimer = opts.clearTimer ?? ((id: TTimer) => clearTimeout(id as unknown as ReturnType<typeof setTimeout>));

  let active = true;
  let timer: TTimer | undefined;
  let lastMode = opts.getMode();
  let unsub: (() => void) | null = null;

  const clear = () => {
    if (timer !== undefined) {
      clearTimer(timer);
      timer = undefined;
    }
  };

  const stop = () => {
    if (!active) return;
    active = false;
    clear();
    unsub?.();
    unsub = null;
  };

  const arm = () => {
    clear();
    if (!active || !opts.isActive()) {
      stop();
      return;
    }
    const left = weatherCooldownRemainingMs(opts.startedAt(), now(), opts.baseRetryMs, opts.getMode());
    timer = setTimer(() => {
      timer = undefined;
      if (!active || !opts.isActive()) {
        stop();
        return;
      }
      const rem = weatherCooldownRemainingMs(opts.startedAt(), now(), opts.baseRetryMs, opts.getMode());
      if (rem > 0) {
        arm();
        return;
      }
      stop();
      opts.run();
    }, left);
  };

  unsub = opts.subscribeMode(() => {
    if (!active) return;
    const mode = opts.getMode();
    if (mode === lastMode) return;
    lastMode = mode;
    arm();
  });

  arm();
  return stop;
}

/** Deduplicates concurrent async operations keyed by location string (`"lat,lon"`). */
export function createInFlightDeduper<T>() {
  const pending = new Map<string, Promise<T>>();
  return {
    get(key: string): Promise<T> | undefined {
      return pending.get(key);
    },
    run(key: string, work: () => Promise<T>): Promise<T> {
      const existing = pending.get(key);
      if (existing) return existing;
      const p = work().finally(() => {
        if (pending.get(key) === p) pending.delete(key);
      });
      pending.set(key, p);
      return p;
    },
  };
}
