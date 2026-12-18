// Translated in part from BrimDeck (Apache-2.0, github.com/MoFeng2223/BrimDeck, v1.4.2 commit 8a7ba429),
// src/BrimDeck/Services/MemoryModes.cs. Copyright the BrimDeck authors; modified for Ridge.

export const RESOURCE_MODES = ["saver", "balanced", "smooth"] as const;
export type ResourceMode = (typeof RESOURCE_MODES)[number];
export const DEFAULT_RESOURCE_MODE: ResourceMode = "balanced";

export interface ResourcePolicy {
  /** Idle delay before requesting WebView2 low memory while the screen is on (`null` = never trim while screen is on). */
  restDelayMs: number | null;
  /** Cap for long-running animations (equalizer, progress sweep, contours, spinners). */
  animationFps: 20 | 30 | 60;
  /** Multiplier applied to background polling intervals. */
  pollScale: number;
  /** Minimum weather polling interval in ms. */
  weatherMinMs: number;
  /** Smooth keeps background hardware readings warm at Balanced's cadence. */
  keepReadingsWarm: boolean;
  /** Saver pauses live Glass capture on the taskbar while the bar isn't hovered so it can rest. */
  pauseBarGlassIdle: boolean;
}

export const RESOURCE_POLICY: Record<ResourceMode, ResourcePolicy> = {
  saver: {
    restDelayMs: 5_000,
    animationFps: 20,
    pollScale: 2,
    weatherMinMs: 30 * 60_000,
    keepReadingsWarm: false,
    pauseBarGlassIdle: true,
  },
  balanced: {
    restDelayMs: 20_000,
    animationFps: 30,
    pollScale: 1,
    weatherMinMs: 15 * 60_000,
    keepReadingsWarm: false,
    pauseBarGlassIdle: false,
  },
  smooth: {
    restDelayMs: null,
    animationFps: 60,
    pollScale: 1,
    weatherMinMs: 15 * 60_000,
    keepReadingsWarm: true,
    pauseBarGlassIdle: false,
  },
};

export function normalizeResourceMode(value: unknown): ResourceMode {
  return value === "saver" || value === "balanced" || value === "smooth" ? value : DEFAULT_RESOURCE_MODE;
}

export function resourcePolicy(mode: ResourceMode): ResourcePolicy {
  return RESOURCE_POLICY[mode];
}

export function pollIntervalMs(baseMs: number, mode: ResourceMode): number {
  return baseMs * RESOURCE_POLICY[mode].pollScale;
}

export function weatherIntervalMs(baseMs: number, mode: ResourceMode): number {
  const p = RESOURCE_POLICY[mode];
  return Math.max(baseMs * p.pollScale, p.weatherMinMs);
}

export function animationCapMs(fps: 20 | 30 | 60): number {
  return fps === 20 ? 49 : fps === 30 ? 32 : 16;
}

export function cappedFrameMs(mode: ResourceMode, desiredMs = 16): number {
  return Math.max(desiredMs, animationCapMs(RESOURCE_POLICY[mode].animationFps));
}

/** Phase-locked frame gate: draws at most once per `stepMs` over time at any monitor refresh rate. */
export function advanceFrame(now: number, last: number, stepMs: number): { draw: boolean; last: number } {
  const gap = now - last;
  if (stepMs <= 0 || gap > 2 * stepMs) return { draw: true, last: now };
  if (gap < stepMs - 1) return { draw: false, last };
  return { draw: true, last: last + stepMs };
}

export function weatherFreshMs(baseFreshMs: number, mode: ResourceMode): number {
  return mode === "saver" ? Math.max(baseFreshMs, RESOURCE_POLICY.saver.weatherMinMs) : baseFreshMs;
}

export function weatherRetryMs(baseRetryMs: number, mode: ResourceMode): number {
  return mode === "saver" ? Math.max(baseRetryMs, RESOURCE_POLICY.saver.weatherMinMs) : baseRetryMs;
}

export function weatherCooldownRemainingMs(
  failedAt: number | undefined,
  now: number,
  baseRetryMs: number,
  mode: ResourceMode,
): number {
  if (failedAt === undefined) return 0;
  const needed = weatherRetryMs(baseRetryMs, mode);
  return Math.max(0, needed - (now - failedAt));
}

/** Continuous spin transition capped to the active resource mode's animation frame rate (even on > 60 Hz displays). */
export function spinTransition(mode: ResourceMode) {
  const steps = Math.max(1, Math.round(0.9 * RESOURCE_POLICY[mode].animationFps));
  return { repeat: Infinity, duration: 0.9, ease: (t: number) => Math.floor(t * steps) / steps };
}

export function barLivePauses(mode: ResourceMode, hovered: boolean): boolean {
  return RESOURCE_POLICY[mode].pauseBarGlassIdle && !hovered;
}

/**
 * Delay before requesting `MemoryUsageTargetLevel = Low`:
 * - `0`: trim immediately when the screen is off or the session is locked, in every mode.
 * - `null`: stay normal (actively in use, or Smooth mode while screen is on and unlocked).
 * - `> 0`: trim after idle delay.
 */
export function restWaitMs(mode: ResourceMode, active: boolean, session: { locked: boolean; asleep: boolean }): number | null {
  if (session.locked || session.asleep) return 0;
  if (active) return null;
  return RESOURCE_POLICY[mode].restDelayMs;
}
