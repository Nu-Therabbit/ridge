/** Where gaming mode (FPS & load) activates when a full-screen app runs on a multi-monitor setup. */
export type GamingMonitor = "fullscreen" | "other" | "both";

export const normalizeGamingMonitor = (v: unknown): GamingMonitor => (v === "other" || v === "both" ? v : "fullscreen");

/** Gaming mode is live: always, or while an app is fullscreen on the chosen monitor target. */
export function gamingLive(
  mode: "off" | "fullscreen" | "on",
  full: boolean,
  monitor: GamingMonitor,
  fullAny: boolean,
): boolean {
  if (mode === "on") return true;
  if (mode !== "fullscreen") return false;
  if (monitor === "other") return fullAny && !full;
  if (monitor === "both") return fullAny;
  return full;
}

/** Whether gaming mode keeps Ridge visible over a full-screen app on the notch's own monitor (handing it back to window rules when set to "other"). */
export function gamingKeepsVisible(mode: "off" | "fullscreen" | "on", monitor: GamingMonitor): boolean {
  return mode === "on" || (mode === "fullscreen" && monitor !== "other");
}
