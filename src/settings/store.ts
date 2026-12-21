import { createStore, setAside } from "../lib/store";
import type { LinePeek } from "../notch/preview";
import type { AlarmDuration, AlarmSound } from "../lib/sound";
import { CLOSED_DEFAULTS, HIDE_WHEN_PAUSED_DEFAULTS, normalizeClosed, normalizeHideWhenPaused, type ClosedSettings, type HideWhenPaused } from "../notch/row/parts";
import { normalizeClockLook, normalizeLook, normalizeLookColor, type ClockLook, type LookColor, type TimerLook } from "../features/timer/looks";
import { normalizeFocusSound, type FocusSound } from "../features/timer/focusSound";
import { BRIGHTNESS_STEP_DEFAULT, normalizeBrightnessStep, type BrightnessStep } from "../features/overview/brightness";
import { normalizeOverviewPowerButtons, type OverviewPowerButton } from "../features/overview/powerActions";
import { OVERVIEW_PARTS_DEFAULT, normalizeOverviewParts, type OverviewParts } from "../features/overview/parts";
import { normalizeCards, USAGE_CARDS_DEFAULTS, type UsageCards } from "../features/usage/cards";
import { normalizeCustomProviders, type CustomProvider } from "../features/usage/custom/model.ts";
import { THEME_DEFAULTS, legacyIconColors, normalizeThemeSettings, type ThemeSettings } from "../features/themes/themes";
import type { ColorScheme } from "../features/system/levels";
import { normalizeInterval, normalizeRowInterval, type Interval, type RowInterval } from "../features/system/interval";
import { normalizeFavorites, normalizeIconSize, type Favorite, type LauncherIconSize } from "../features/launcher/apps";
import { NOTICE_DEFAULTS, normalizeNotices, type NoticeSettings } from "../features/notices/rules";
import { WINDOW_DEFAULTS, normalizeWindow, type WindowSettings } from "../features/window/model";
import { DOCK_DEFAULTS, dockBesideBar, normalizeDock, type Dock } from "../notch/edge";
import { normalizeMonitorBehavior, normalizeMonitorMode, type MonitorBehavior, type MonitorMode } from "../notch/follow";
import { FULLSCREEN_HOLD_MS, normalizeFullscreenHoldMs, normalizeFullscreenOpen, type FullscreenOpen } from "../notch/focusRules";
import { normalizeGamingMonitor, type GamingMonitor } from "../features/system/gamingRules";
import { CALENDAR_DEFAULTS, normalizeCalendar, type CalendarSettings } from "../features/calendar/model";
import { CLOSED_SIZE_DEFAULTS, fitCapsuleTop, normalizeClosedSize, normalizeLineColor, type ClosedSize, type LineColor } from "../notch/collapsed";
import { DEFAULT_OFF, TOOL_IDS } from "./tools";
import { normalizeRainRadius, type RainRadius } from "../features/weather/rain";
import { LYRIC_SOURCE_DEFAULTS, normalizeSources, type LyricSourceSetting } from "../features/now-playing/lyricSources";
import { normalizeSearch, type SearchSetting } from "../features/overview/search";
import { TASKBAR_DEFAULTS, normalizeTaskbar, type TaskbarSettings } from "../features/taskbar/model";
import { BASES } from "../features/convert/rates";
import { DEFAULT_RESOURCE_MODE, normalizeResourceMode, type ResourceMode } from "./resources";


export interface Settings {
  /** Open on hover or only on click. */
  openMode: "hover" | "click";
  hoverDelay: "fast" | "normal" | "patient";
  /** With Open on hover, how the notch opens while a full-screen app is in front: normal, hold, or click only (focusRules.ts, #213). Windows only. */
  fullscreenOpen: FullscreenOpen;
  /** How long (ms) to hold the pointer on the notch in full screen when `fullscreenOpen === "hold"` (500 to 3000, default 1500, #213). */
  fullscreenHoldMs: number;
  /** Order = order in the tool bar. */
  tools: { id: string; enabled: boolean }[];
  /** The base currency of the Converter, the Calculator and the bar's search ("" = not chosen yet: the region's, convert/rates.ts effectiveBase). */
  currency: { base: string };
  /** AI usage: which providers are shown (order = display order). */
  usage: { claude: boolean; codex: boolean; gemini: boolean; cursor: boolean; openrouter: boolean; deepseek: boolean; zai: boolean };
  /** AI usage cards: order, names typed by the user, model prices set by hand. */
  aiUsage: UsageCards;
  /** Quota sources the user wrote a script for. */
  customProviders: CustomProvider[];
  /** `auto` = detected via IP (again on every start); a picked location stays. */
  weather: { name: string; detail?: string; lat: number; lon: number; auto?: boolean } | null;
  /** How far Weather's rain map reaches from the place, in km (its own picker, RainMap.tsx). */
  rainRadius: RainRadius;
  /**
   * Display: always on top or hidden in fullscreen; monitor name (null = primary);
   * `offset` = horizontal offset from the center in CSS px (set by dragging).
   */
  display: {
    /** Replaced by `behavior.rules`; only read once to seed them for older installs. */
    visibility: "always" | "hide-fullscreen";
    monitor: string | null;
    /** "chosen": on `monitor`; "follow": where the pointer is while closed; "all": a closed copy on every other monitor (src/notch/monitor.ts). */
    monitorMode: MonitorMode;
    /** With "all": whether each monitor follows its own window rules ("independent") or mirrors the active notch's behavior ("same"). */
    monitorBehavior: MonitorBehavior;
    offset: number;
    /** Focus mode look: half transparent (as before) or shrunk to a thin line at the edge. */
    focusStyle: "dim" | "line";
    /** Three quick clicks on the notch turn focus mode on and off; off by default (src/notch/focusRules.ts). */
    focusClicks: boolean;
    /**
     * Closed look outside focus mode: the notch, the floating capsule, or a thin line (no
     * music etc.; only a finished timer opens it into the notch until dismissed). Hover and
     * click work as usual.
     */
    idleStyle: "notch" | "capsule" | "line";
    /** What the idle line shows while the pointer is on it: it grows a little, or the closed notch or capsule as a preview (notch/preview.ts, #162). */
    linePeek: LinePeek;
    /** The line's colour wherever it shows (closed, in focus mode, under a window rule): the closed notch's, white or the accent (#87). */
    lineColor: LineColor;
    /** The equalizer and the scrolling texts move even with the system's animations off (design/still.ts, #118). */
    keepMotion: boolean;
    /** The notch's shape overshoots a little and settles as it opens and changes tool; off, it stops where it lands (design/motion.ts, #172). */
    bounce: boolean;
    /** The brightness slider sets every screen to its level, not only the one it is used on; off by default (brightness.rs, #102). */
    brightnessAll: boolean;
    /** How far one wheel notch over the brightness slider moves it, in percent (overview/brightness.ts, #102). */
    brightnessStep: BrightnessStep;
    /** Distance of the capsule from the top edge of the monitor in CSS px at 100 % (set by dragging or in the settings, 0 to 8000). */
    y: number;
  };
  /** What the closed notch row shows: which parts, in which order, and their options. */
  closed: ClosedSettings;
  /** Size of the closed notch, capsule and line, and the line's distance from the edge (src/notch/collapsed.ts). */
  closedSize: ClosedSize;
  /** Gaming mode: FPS + load in the closed notch: off, only in fullscreen, or always; `monitor` chooses which screen shows it in multi-monitor setups. */
  gaming: { mode: "off" | "fullscreen" | "on"; monitor: GamingMonitor };
  /** Dots like on iPhone: mic/camera (green) or screen recording (red) in use. */
  privacyDots: boolean;
  alarm: { sound: AlarmSound; volume: number; duration: AlarmDuration };
  /** Temperature and clock format; picked from the Windows region on first start. */
  units: { temp: "c" | "f"; clock: "24" | "12" };
  /**
   * Presentation mode: hides clipboard previews and balances while sharing
   * the screen. `manual` = switched on by hand, `auto` = on while a recording is detected.
   * `hideFromCapture`: Ridge's windows stay out of other apps' screen sharing and recordings (src-tauri sharing.rs), off by default.
   */
  presentation: { manual: boolean; auto: boolean; hideFromCapture: boolean };
  /** Check for a new version every 4 hours (installs only on click). */
  updates: { auto: boolean };
  /** Look of the big countdown in the Timer tool and the detached timer window; background sound while a focus timer runs, volume 0 to 1. */
  timer: { look: TimerLook; clockLook: ClockLook; color: LookColor; clockColor: LookColor; focusSound: FocusSound; focusVolume: number; longBreak: boolean };
  /** To-do reminders (sound), dates in plain words in the new-task field, and Overview. */
  /** `search`: Overview's web search line and its engine, or "off". `overview`: which of Overview's other parts show (overview/parts.ts). */
  productivity: { reminderSound: boolean; nlDates: boolean; search: SearchSetting; overview: OverviewParts; overviewPowerButtons: OverviewPowerButton[] };
  /**
   * Music: the lyrics panel in Now Playing is open; the Song title part shows the current lyric line; the closed notch
   * shows only cover and line while synced lyrics play; the player shown whatever else plays (media app ID, null = automatic).
   * Lyrics: the sources in the order they are asked; word-by-word highlighting where the source times words; the source's
   * translation; romanisation of Japanese, Chinese and Korean.
   * Looks of the equalizer and the progress bar in the Music tool (the closed row keeps its four bars).
   */
  music: {
    lyricsOpen: boolean;
    titleLyrics: boolean;
    /** A title too wide for its part keeps scrolling while the song plays, instead of three laps (#53). */
    titleLoop: boolean;
    notchLyrics: boolean;
    /** The closed notch's lyrics only while the lyrics button in Music is on (`lyricsOpen`, row/parts.ts lyricsButtonAllows, #209). */
    closedFollowsButton: boolean;
    /** Hide non-music parts (clock, weather, etc.) in the closed notch while music is playing, leaving cover and lyrics (#208). */
    closedMusicOnly: boolean;
    /** Which music details are hidden in the closed notch while playback is paused (#210). */
    hideWhenPaused: HideWhenPaused;
    pinned: string | null;
    lyricSources: LyricSourceSetting[];
    lyricWords: boolean;
    lyricTranslation: boolean;
    lyricRoman: boolean;
    /** The closed notch's lyric line in Latin letters instead of as sung, where it has a romanisation (issue #10). */
    closedRoman: boolean;
    /** The Music tool's whole panel shows the cover behind it, blurred and darkened (NowPlayingView CoverBackdrop). */
    coverBackground: boolean;
    /** The closed notch's lyric line translated instead of as sung, where the song has a translation. */
    closedTranslation: boolean;
    /** Show the original line smaller directly under the translated line in the closed notch (#211). */
    closedTranslationOriginal: boolean;
    /** Lyrics translated on this computer into Ridge's language, with downloaded models (offline.ts). */
    offlineTranslation: boolean;
    /** The time right of the Music tool's progress bar: the song's whole length instead of what is left, switched by a click on it (#192). */
    timeTotal: boolean;
    /** The language to translate into ("" = Ridge's own, offline.ts `targetOf`). */
    offlineTarget: string;
    eqStyle: "bars" | "spectrum" | "wave";
    progressStyle: "line" | "wavy";
  };
  /** Panel theme, custom themes and the day and night switch (src/features/themes). */
  themes: ThemeSettings;
  /**
   * Hardware tool: colours of the readings, the GPU shown (adapter name, "" = automatic: the busiest; index among adapters of that name), process ranking,
   * and how many seconds apart it reads while shown.
   */
  system: { colors: ColorScheme; gpu: string; gpuIndex: number; sort: "cpu" | "mem"; interval: Interval; rowInterval: RowInterval; allGpus: boolean };
  /**
   * App launcher: pinned apps, `null` until the first app list arrives, which pins the detected
   * AI apps once. `hotkeys`: the first six on Alt+1 to Alt+6, opt-in (other apps lose those keys).
   * `hotkeyOffer`: the opt-in under the tiles, until its × hides it for good (the switch stays in Settings).
   */
  launcher: { favorites: Favorite[] | null; hotkeys: boolean; hotkeyOffer: boolean; iconSize: LauncherIconSize; names: boolean };
  /** Calendar: ICS links and CalDAV accounts (the link or app password is stored with the secrets), the notice before an event, the next-event part's horizon. */
  calendar: CalendarSettings;
  /** Live notices: Windows notifications and ridge-notify in the closed notch, with per-app rules and quiet hours. */
  notices: NoticeSettings;
  /** Window behaviour: full-screen and app rules, shortcuts, panel sizes and scale, close delay, mouse (src/features/window). */
  behavior: WindowSettings;
  /** The screen edge the notch and the line hang from, and whether from the screen's edge or the taskbar's (the capsule floats on the top frame). */
  dock: Dock;
  /**
   * Capture tool: what a screenshot takes ("all" or a monitor id), the recording source
   * (null = primary monitor), frame rate, microphone and system audio, and whether new
   * screenshots also go on the Shelf, and whether Windows' yellow frame marks what is recorded.
   */
  capture: { shotTarget: string; source: string | null; fps: 30 | 60; mic: boolean; system: boolean; shelf: boolean; border: boolean };
  /** Recorder tool: which inputs a sound-only recording takes, and whether its note on consent was read. */
  recorder: { mic: boolean; system: boolean; noted: boolean };
  /** Camera tool: the camera picked by its deviceId ("" = the first one) and whether the picture is mirrored. */
  camera: { deviceId: string; mirror: boolean };
  /** First-run setup (src/features/setup) finished or skipped. Settings saved without the field come from an older version, which counts as done. */
  setup: { done: boolean };
  /** Clipboard tool: the small chip that decodes a JWT, Unix time, Base64, UUID, JSON, colour or tracking link on an entry. Only visual, on by default. */
  clipChips: boolean;
  /** Clipboard tool: a click on an entry also pastes it into the app that had the keyboard before the notch opened (clipboard.rs). Off by default: it changes what a click does. */
  clipPaste: boolean;
  /** Note tool: lines that start with "- ", "1. " or "- [ ] " are drawn as bullets, numbers and checkboxes (ListNote in NotesView). Off by default: the note stays the plain text field. */
  noteLists: boolean;
  /** Translate tool: the target language ("" = Ridge's own) and whether DeepL translates, with a saved API key (#207). Off by default: the text would leave the PC. */
  translate: { target: string; deepl: boolean };
  /** Ridge's bar in place of Windows' taskbar (Windows only, off by default): its zones, size, background and pinned apps (src/features/taskbar). */
  taskbar: TaskbarSettings;
  /** Resource mode: Saver, Balanced (default), or Smooth. */
  resourceMode: ResourceMode;
}

const defaults: Settings = {
  openMode: "hover",
  hoverDelay: "normal",
  fullscreenOpen: "normal",
  fullscreenHoldMs: FULLSCREEN_HOLD_MS,
  tools: TOOL_IDS.map((id) => ({ id, enabled: !DEFAULT_OFF.has(id) })),
  currency: { base: "" },
  usage: { claude: true, codex: true, gemini: true, cursor: false, openrouter: false, deepseek: false, zai: false },
  aiUsage: USAGE_CARDS_DEFAULTS,
  customProviders: [],
  weather: null,
  rainRadius: 15,
  display: { visibility: "always", monitor: null, monitorMode: "chosen", monitorBehavior: "independent", offset: 0, focusStyle: "dim", focusClicks: false, idleStyle: "notch", linePeek: "line", lineColor: "notch", keepMotion: false, bounce: true, brightnessAll: false, brightnessStep: BRIGHTNESS_STEP_DEFAULT, y: 5 },
  closed: CLOSED_DEFAULTS,
  closedSize: CLOSED_SIZE_DEFAULTS,
  gaming: { mode: "off", monitor: "fullscreen" },
  privacyDots: false,
  alarm: { sound: "chime", volume: 0.7, duration: 5 },
  units: regionUnits(),
  presentation: { manual: false, auto: true, hideFromCapture: false },
  updates: { auto: true },
  timer: { look: "clean", clockLook: "standard", color: "orange", clockColor: "white", focusSound: "off", focusVolume: 0.3, longBreak: false },
  productivity: { reminderSound: true, nlDates: true, search: "off", overview: OVERVIEW_PARTS_DEFAULT, overviewPowerButtons: normalizeOverviewPowerButtons(undefined) },
  music: {
    lyricsOpen: false,
    titleLyrics: false,
    titleLoop: false,
    notchLyrics: false,
    closedFollowsButton: false,
    closedMusicOnly: false,
    hideWhenPaused: HIDE_WHEN_PAUSED_DEFAULTS,
    pinned: null,
    lyricSources: LYRIC_SOURCE_DEFAULTS,
    lyricWords: true,
    lyricTranslation: true,
    lyricRoman: false,
    closedRoman: false,
    coverBackground: false,
    closedTranslation: false,
    closedTranslationOriginal: false,
    offlineTranslation: false,
    timeTotal: false,
    offlineTarget: "",
    eqStyle: "bars",
    progressStyle: "line",
  },
  themes: THEME_DEFAULTS,
  system: { colors: "calm", gpu: "", gpuIndex: 0, sort: "cpu", interval: 1, rowInterval: "auto", allGpus: false },
  launcher: { favorites: null, hotkeys: false, hotkeyOffer: true, iconSize: "medium", names: true },
  calendar: CALENDAR_DEFAULTS,
  notices: NOTICE_DEFAULTS,
  behavior: WINDOW_DEFAULTS,
  dock: DOCK_DEFAULTS,
  capture: { shotTarget: "all", source: null, fps: 30, mic: false, system: true, shelf: false, border: true },
  recorder: { mic: true, system: true, noted: false },
  camera: { deviceId: "", mirror: true },
  setup: { done: false },
  clipChips: true,
  clipPaste: false,
  noteLists: false,
  translate: { target: "", deepl: false },
  taskbar: TASKBAR_DEFAULTS,
  resourceMode: DEFAULT_RESOURCE_MODE,
};

/** °F and 12 h where the Windows region uses them (US & co.), otherwise °C and 24 h. */
function regionUnits(): Settings["units"] {
  const loc = navigator.language || "en-US";
  let region = "";
  let cycle: string | undefined;
  try {
    region = new Intl.Locale(loc).maximize().region ?? "";
    cycle = new Intl.DateTimeFormat(loc, { hour: "numeric" }).resolvedOptions().hourCycle;
  } catch {
    // Unknown locale → metric, 24 h.
  }
  return {
    temp: ["US", "LR", "MM", "BS", "BZ", "KY", "PW", "FM", "MH"].includes(region) ? "f" : "c",
    clock: cycle === "h12" || cycle === "h11" ? "12" : "24",
  };
}

export const hoverDelayMs: Record<Settings["hoverDelay"], number> = { fast: 90, normal: 220, patient: 480 };

/** No settings saved yet = fresh install (read before the store writes its defaults). */
export const firstRun = (() => {
  try {
    return localStorage.getItem("notch:settings") === null;
  } catch {
    return false;
  }
})();

export const settings = createStore<Settings>(defaults, { persist: "settings" });

// Fill in settings from older versions: new fields + append new tools.
try {
  settings.set(migrate);
} catch {
  // A saved value of the wrong shape must not stop the app from loading: keep it aside and start from the defaults.
  setAside("notch:settings", localStorage.getItem("notch:settings"));
  settings.set(defaults);
}

/** Ridge's bar is on. */
export function barOn(s: Settings): boolean {
  return s.taskbar.enabled;
}

/** The screen edge Ridge's bar takes while it is on, null while it is off. */
export function barEdge(s: Settings): "bottom" | "top" | null {
  return barOn(s) ? s.taskbar.position : null;
}

/** The notch leaves the bar's edge to Ridge's bar (edge.ts dockBesideBar), as the settings load (a restored backup too) and on every update (the bar turned on or moved). */
function besideBar(s: Settings): Settings {
  return { ...s, dock: dockBesideBar(s.dock, barEdge(s)) };
}

/** The settings of removed tools and features, dropped as they load. `trading` still hands its base currency to `currency`. */
interface Removed {
  language?: unknown;
  lang?: unknown;
  ask?: unknown;
  terminal?: unknown;
  trading?: { base?: unknown };
  wallpapers?: unknown;
  files?: unknown;
  pomelo?: unknown;
  discord?: unknown;
  github?: unknown;
  leetcode?: unknown;
  cloudflare?: unknown;
  screenTime?: unknown;
}

/** A base currency Ridge offers, or "" for the region's. */
// A function, not a const: `migrate` runs above, as the module loads.
function normalizeBase(b: unknown): string {
  return typeof b === "string" && (BASES as readonly string[]).includes(b) ? b : "";
}

function migrate({ language: _old, lang: _lang, ask: _ask, terminal: _terminal, trading, wallpapers: _wallpapers, files: _files, pomelo: _pomelo, discord: _discord, github: _github, leetcode: _leetcode, cloudflare: _cloudflare, screenTime: _screenTime, fullscreenClick: legacyFullscreenClick, ...s }: Settings & Removed & { fullscreenClick?: unknown }): Settings {
  const known = new Set<string>(TOOL_IDS);
  // Tools Ridge no longer has go, plugins' (`plugin:<id>`) among them.
  const tools = (s.tools ?? []).filter((t) => known.has(t.id));
  for (const id of TOOL_IDS) {
    if (tools.some((t) => t.id === id)) continue;
    // Overview is the start page, so put it first for existing installs.
    if (id === "overview") tools.unshift({ id, enabled: true });
    else tools.push({ id, enabled: !DEFAULT_OFF.has(id) });
  }
  return besideBar({
    ...defaults,
    ...s,
    fullscreenOpen: normalizeFullscreenOpen(s.fullscreenOpen, legacyFullscreenClick),
    fullscreenHoldMs: normalizeFullscreenHoldMs(s.fullscreenHoldMs),
    tools,
    // Until it moved here, the base currency was the Depot's.
    currency: { base: normalizeBase(s.currency ? s.currency.base : trading?.base) },
    usage: { ...defaults.usage, ...s.usage },
    aiUsage: normalizeCards(s.aiUsage),
    customProviders: normalizeCustomProviders(s.customProviders),
    // A saved y that is not a finite number (null, a string) would place the capsule nowhere.
    display: {
      ...defaults.display,
      ...s.display,
      focusStyle: s.display?.focusStyle === "line" ? "line" : "dim",
      focusClicks: s.display?.focusClicks === true,
      lineColor: normalizeLineColor(s.display?.lineColor),
      linePeek: s.display?.linePeek === "notch" || s.display?.linePeek === "capsule" ? s.display.linePeek : "line",
      keepMotion: s.display?.keepMotion === true,
      bounce: s.display?.bounce !== false,
      brightnessAll: s.display?.brightnessAll === true,
      brightnessStep: normalizeBrightnessStep(s.display?.brightnessStep),
      y: fitCapsuleTop(s.display?.y), monitorMode: normalizeMonitorMode(s.display?.monitorMode), monitorBehavior: normalizeMonitorBehavior(s.display?.monitorBehavior) },
    gaming: { ...defaults.gaming, ...s.gaming, monitor: normalizeGamingMonitor(s.gaming?.monitor) },
    alarm: { ...defaults.alarm, ...s.alarm },
    units: { ...defaults.units, ...s.units },
    rainRadius: normalizeRainRadius(s.rainRadius),
    presentation: { ...defaults.presentation, ...s.presentation },
    updates: { auto: s.updates?.auto ?? defaults.updates.auto },
    timer: {
      ...defaults.timer,
      ...s.timer,
      look: normalizeLook(s.timer?.look),
      clockLook: normalizeClockLook(s.timer?.clockLook),
      color: normalizeLookColor(s.timer?.color, "orange"),
      clockColor: normalizeLookColor(s.timer?.clockColor, "white"),
      focusSound: normalizeFocusSound(s.timer?.focusSound),
      longBreak: s.timer?.longBreak === true,
    },
    productivity: {
      reminderSound: s.productivity?.reminderSound ?? defaults.productivity.reminderSound,
      nlDates: s.productivity?.nlDates ?? defaults.productivity.nlDates,
      search: normalizeSearch(s.productivity?.search),
      overview: normalizeOverviewParts(s.productivity?.overview),
      overviewPowerButtons: normalizeOverviewPowerButtons(s.productivity?.overviewPowerButtons),
    },
    music: { ...defaults.music, ...s.music, lyricSources: normalizeSources(s.music?.lyricSources), hideWhenPaused: normalizeHideWhenPaused(s.music?.hideWhenPaused) },
    // Coloured icons moved from Hardware (closed-row readings only) to Themes (the whole app).
    themes: normalizeThemeSettings(s.themes, legacyIconColors(s.system)),
    system: (({ iconColors: _moved, ...rest }: Partial<Settings["system"]> & { iconColors?: unknown }) => ({ ...defaults.system, ...rest, interval: normalizeInterval(rest.interval), rowInterval: normalizeRowInterval(rest.rowInterval) }))(s.system ?? {}),
    // Only an explicit opt-in turns the keys on; an older saved `shortcuts: true` does not.
    launcher: {
      favorites: normalizeFavorites(s.launcher?.favorites),
      hotkeys: s.launcher?.hotkeys === true,
      hotkeyOffer: s.launcher?.hotkeyOffer !== false,
      iconSize: normalizeIconSize(s.launcher?.iconSize),
      names: s.launcher?.names !== false,
    },
    calendar: normalizeCalendar(s.calendar),
    capture: { ...defaults.capture, ...s.capture },
    recorder: { ...defaults.recorder, ...s.recorder },
    camera: { ...defaults.camera, ...s.camera },
    closed: normalizeClosed(s.closed),
    closedSize: normalizeClosedSize(s.closedSize),
    notices: normalizeNotices(s.notices),
    // Only an explicit true sends text to DeepL.
    translate: { target: typeof s.translate?.target === "string" ? s.translate.target : "", deepl: s.translate?.deepl === true },
    behavior: normalizeWindow(s.behavior, s.display?.visibility),
    dock: normalizeDock(s.dock),
    // Only a fresh install starts from the defaults (done: false); settings saved by 0.2.x have no `setup` and never see it.
    setup: { done: s.setup ? s.setup.done === true : true },
    taskbar: normalizeTaskbar(s.taskbar),
    resourceMode: normalizeResourceMode(s.resourceMode),
    // Only an explicit true records: the switch is the consent.
  });
}

export function updateSettings(patch: Partial<Settings> | ((s: Settings) => Partial<Settings>)) {
  settings.set((s) => besideBar({ ...s, ...(typeof patch === "function" ? patch(s) : patch) }));
}
