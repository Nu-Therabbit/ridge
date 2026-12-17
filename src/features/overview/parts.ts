// Overview's parts (OverviewView.tsx), each behind a switch in Settings > Tools, To-dos and Overview (#76), and the height they take. Pure.
// The web search line keeps its own setting (productivity.search).

export const OVERVIEW_PARTS = ["clock", "weather", "activity", "focus", "awake", "volume", "brightness", "controls", "recycle"] as const;
export type OverviewPart = (typeof OVERVIEW_PARTS)[number];
export type OverviewParts = Record<OverviewPart, boolean>;

/** The Recycle Bin's row (#123) is new and can empty the bin: off until switched on. */
export const OVERVIEW_PARTS_DEFAULT: OverviewParts = { clock: true, weather: true, activity: true, focus: true, awake: true, volume: true, brightness: true, controls: true, recycle: false };

/** The row of tiles, which a Mac does not show (no backend there yet). */
export const TILES = ["focus", "awake", "volume"] as const satisfies readonly OverviewPart[];
/** The parts a Mac or Linux never shows, nor lists in Settings: the tiles and the Recycle Bin (taskbar/recycle.rs is Windows' only). */
export const WINDOWS_ONLY: readonly OverviewPart[] = [...TILES, "recycle"];
/** The Recycle Bin's row (h-11) and the gap above it. */
export const RECYCLE_ROW = 54;

/** The parts that show whenever they are on, so one of them can keep Overview alone; brightness and the quick controls can be missing. */
const steady = (mac: boolean): readonly OverviewPart[] => (mac ? ["clock", "weather", "activity"] : ["clock", "weather", "activity", ...TILES]);

/** Saved parts repaired: a boolean stays, anything else takes its default; a file with none of the steady parts on keeps the clock. */
export function normalizeOverviewParts(saved: unknown, mac: boolean): OverviewParts {
  const s = saved && typeof saved === "object" && !Array.isArray(saved) ? (saved as Record<string, unknown>) : {};
  const out = { ...OVERVIEW_PARTS_DEFAULT };
  for (const id of OVERVIEW_PARTS) if (typeof s[id] === "boolean") out[id] = s[id];
  return steady(mac).some((id) => out[id]) ? out : { ...out, clock: true };
}

/** One part switched; the same object when nothing changes, or when it would turn off the last steady part (its switch stays on). */
export function setOverviewPart(parts: OverviewParts, id: OverviewPart, on: boolean, mac: boolean): OverviewParts {
  if (parts[id] === on) return parts;
  if (!on && steady(mac).includes(id) && steady(mac).filter((k) => parts[k]).length === 1) return parts;
  return { ...parts, [id]: on };
}

/**
 * Overview's default height with these parts: 252 with all of them, each row hidden giving back its height and the 10 px gap above
 * the next. The header row is 54 px with the standard clock (34 px, mt-1 and a 16 px footnote line; another clock look is 58 px, 4 px
 * over as before) and 42 px with the weather alone (its 22 px row, mt-1 and the footnote). Brightness and the quick controls are added
 * by OverviewView while they show, as the output list is. A Mac never shows the tiles, so their row is left out there. The Recycle
 * Bin's row, off by default, shows whenever it is on (before its count is read too), so it is counted here, on Windows only (`recycle`: Linux shows the tiles but no bin).
 */
export function overviewHeight(parts: OverviewParts, mac: boolean, recycle: boolean = !mac): number {
  let h = 252;
  if (parts.recycle && recycle) h += RECYCLE_ROW;
  if (!parts.clock && !parts.weather) h -= 64;
  else if (!parts.clock) h -= 12;
  if (!parts.activity) h -= 54;
  if (mac || !TILES.some((id) => parts[id])) h -= 50;
  return h;
}
