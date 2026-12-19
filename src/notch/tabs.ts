import { lazy, type ComponentType } from "react";
import {
  ArrowsLeftRight,
  BellSimple,
  Calculator,
  CalendarBlank,
  CheckCircle,
  ClipboardText,
  CloudSun,
  Code,
  Cpu,
  Gauge,
  GearSix,
  Gift,
  HandWaving,
  MagnifyingGlass,
  RocketLaunch,
  SquaresFour,
  MusicNotesSimple,
  NotePencil,
  Timer,
  Tray,
  type Icon,
} from "../ui/iconset";
import type { Hue } from "../features/themes/hues";
import { OverviewView } from "../features/overview/OverviewView";
import { MIN_HEIGHT as MUSIC_MIN_H } from "../features/now-playing/coverSize";
import type { ToolSize } from "../features/window/panelSize";
import { SEARCH_LINE_H } from "../features/overview/SearchLine";
import { overviewHeight } from "../features/overview/parts";
import { settings } from "../settings/store";
import { Camera, VideoCamera, Waveform } from "../ui/iconset";
import { Eyedropper } from "../ui/iconset";
import { GlobeHemisphereWest } from "../ui/iconset";
import { Robot } from "../ui/iconset";
import { Translate } from "../ui/iconset";


/*
 * A tool's code loads the first time it opens; the Overview's is there from the start. Every place that draws `tab.View` has a
 * Suspense boundary around it. What other code needs from a tool lives beside its view, not in it, or the view loads with that code.
 */
const NowPlayingView = lazy(() => import("../features/now-playing/NowPlayingView").then((m) => ({ default: m.NowPlayingView })));
const TimerView = lazy(() => import("../features/timer/TimerView").then((m) => ({ default: m.TimerView })));
const TodosView = lazy(() => import("../features/todos/TodosView").then((m) => ({ default: m.TodosView })));
const NotesView = lazy(() => import("../features/notes/NotesView").then((m) => ({ default: m.NotesView })));
const ClipboardView = lazy(() => import("../features/clipboard/ClipboardView").then((m) => ({ default: m.ClipboardView })));
const ShelfView = lazy(() => import("../features/shelf/ShelfView").then((m) => ({ default: m.ShelfView })));
const ConvertView = lazy(() => import("../features/convert/ConvertView").then((m) => ({ default: m.ConvertView })));
const UsageView = lazy(() => import("../features/usage/UsageView").then((m) => ({ default: m.UsageView })));
const WeatherView = lazy(() => import("../features/weather/WeatherView").then((m) => ({ default: m.WeatherView })));
const SystemView = lazy(() => import("../features/system/SystemView").then((m) => ({ default: m.SystemView })));
const ScratchpadView = lazy(() => import("../features/scratchpad/ScratchpadView").then((m) => ({ default: m.ScratchpadView })));
const NoticesView = lazy(() => import("../features/notices/NoticesView").then((m) => ({ default: m.NoticesView })));
const SettingsView = lazy(() => import("../features/settings/SettingsView").then((m) => ({ default: m.SettingsView })));
const LauncherView = lazy(() => import("../features/launcher/LauncherView").then((m) => ({ default: m.LauncherView })));
const CalendarView = lazy(() => import("../features/calendar/CalendarView").then((m) => ({ default: m.CalendarView })));
const CaptureView = lazy(() => import("../features/capture/CaptureView").then((m) => ({ default: m.CaptureView })));
const SetupView = lazy(() => import("../features/setup/SetupView").then((m) => ({ default: m.SetupView })));
const WhatsNewView = lazy(() => import("../features/whatsnew/WhatsNewView").then((m) => ({ default: m.WhatsNewView })));
const RecorderView = lazy(() => import("../features/recorder/RecorderView").then((m) => ({ default: m.RecorderView })));
const CameraView = lazy(() => import("../features/camera/CameraView").then((m) => ({ default: m.CameraView })));
const FindView = lazy(() => import("../features/find/FindView").then((m) => ({ default: m.FindView })));
const HookRequestView = lazy(() => import("../features/notices/HookRequestView").then((m) => ({ default: m.HookRequestView })));
const ColourView = lazy(() => import("../features/colour/ColourView").then((m) => ({ default: m.ColourView })));
const ClocksView = lazy(() => import("../features/clocks/ClocksView").then((m) => ({ default: m.ClocksView })));
const AgentsView = lazy(() => import("../features/agents/AgentsView").then((m) => ({ default: m.AgentsView })));
const CalcView = lazy(() => import("../features/calc/CalcView").then((m) => ({ default: m.CalcView })));
const TranslateView = lazy(() => import("../features/translate/TranslateView").then((m) => ({ default: m.TranslateView })));


/**
 * Registry of all tools in the open notch. New tool = new entry here
 * + ID in `TOOL_IDS` (src/settings/tools.ts). Visibility and order
 * are up to the user in the settings.
 *
 * `size` is the open notch size for this tool (incl. header and dock);
 * the shape morphs there on tab switch. Max. 740 × 540 (window size).
 * Tools can grow it at runtime: `requestSize` (src/notch/size.ts).
 */
export interface NotchTab {
  id: string;
  label: string;
  icon: Icon;
  /** Its colour in the tool bar while coloured icons are on (Settings, Themes); the pages outside the tool bar have none. */
  hue?: Hue;
  size: ToolSize;
  View: ComponentType;
}

export const tabs: NotchTab[] = ([
  {
    id: "overview",
    hue: "blue",
    label: "Übersicht",
    icon: SquaresFour,
    // Taller while the search line is on, shorter for each part switched off; read on every render, so the shape
    // follows the settings.
    get size() {
      const { search, overview } = settings.get().productivity;
      return { w: 520, h: overviewHeight(overview) + (search !== "off" ? SEARCH_LINE_H : 0) };
    },
    View: OverviewView,
  },
  { id: "media", hue: "pink", label: "Wiedergabe", icon: MusicNotesSimple, size: { w: 520, h: 232, minH: MUSIC_MIN_H }, View: NowPlayingView },
  { id: "timer", hue: "orange", label: "Timer", icon: Timer, size: { w: 520, h: 192 }, View: TimerView },
  { id: "todos", hue: "green", label: "To-Dos", icon: CheckCircle, size: { w: 600, h: 276 }, View: TodosView },
  { id: "notes", hue: "yellow", label: "Notiz", icon: NotePencil, size: { w: 520, h: 260 }, View: NotesView },
  { id: "clipboard", hue: "teal", label: "Zwischenablage", icon: ClipboardText, size: { w: 600, h: 236 }, View: ClipboardView },
  { id: "shelf", hue: "amber", label: "Ablage", icon: Tray, size: { w: 560, h: 236 }, View: ShelfView },
  { id: "convert", hue: "rose", label: "Converter", icon: ArrowsLeftRight, size: { w: 520, h: 210 }, View: ConvertView },
  { id: "usage", hue: "purple", label: "AI-Nutzung", icon: Gauge, size: { w: 600, h: 320 }, View: UsageView },
  { id: "weather", hue: "sky", label: "Wetter", icon: CloudSun, size: { w: 640, h: 330 }, View: WeatherView },
  { id: "system", hue: "red", label: "Hardware", icon: Cpu, size: { w: 720, h: 380 }, View: SystemView },
  { id: "scratchpad", hue: "lime", label: "Code-Notizblock", icon: Code, size: { w: 600, h: 320 }, View: ScratchpadView },
  { id: "launcher", hue: "orange", label: "Launcher", icon: RocketLaunch, size: { w: 520, h: 210 }, View: LauncherView },
  // Its size is the bar clock's Calendar half too (CLOCK_CALENDAR, taskbar/panelModel.ts): change both.
  { id: "calendar", hue: "red", label: "Kalender", icon: CalendarBlank, size: { w: 560, h: 340 }, View: CalendarView },
  { id: "notices", hue: "amber", label: "Mitteilungen", icon: BellSimple, size: { w: 560, h: 320 }, View: NoticesView },
  { id: "capture", hue: "cyan", label: "Erfassen", icon: Camera, size: { w: 620, h: 336 }, View: CaptureView },
  { id: "recorder", hue: "rose", label: "Rekorder", icon: Waveform, size: { w: 520, h: 280 }, View: RecorderView },
  { id: "camera", hue: "pink", label: "Kamera", icon: VideoCamera, size: { w: 520, h: 330 }, View: CameraView },
  { id: "colour", hue: "purple", label: "Farbe", icon: Eyedropper, size: { w: 620, h: 420 }, View: ColourView },
  { id: "clocks", hue: "indigo", label: "Uhren", icon: GlobeHemisphereWest, size: { w: 620, h: 372 }, View: ClocksView },
  { id: "agents", hue: "indigo", label: "Agents", icon: Robot, size: { w: 560, h: 320 }, View: AgentsView },
  { id: "calc", hue: "indigo", label: "Rechner", icon: Calculator, size: { w: 600, h: 320 }, View: CalcView },
  { id: "translate", hue: "cyan", label: "Übersetzen", icon: Translate, size: { w: 640, h: 340 }, View: TranslateView },
] satisfies NotchTab[]);

/** Settings: reached via the gear, not in the tool bar. */
export const settingsTab: NotchTab = { id: "settings", label: "Einstellungen", icon: GearSix, size: { w: 660, h: 460 }, View: SettingsView };

/** First-run setup: opens by itself until finished or skipped, and again from Settings, General. Not in the tool bar either. */
export const setupTab: NotchTab = { id: "setup", label: "Einrichtung", icon: HandWaving, size: { w: 600, h: 400 }, View: SetupView };

/** Pages reached outside the tool bar; they show whether or not a tool is enabled. */
/** What's new: opened from its notice in the closed notch (src/features/whatsnew/). Not in the tool bar. */
export const whatsNewTab: NotchTab = { id: "whatsnew", label: "Neuerungen", icon: Gift, size: { w: 560, h: 360 }, View: WhatsNewView };

/** Find on screen: opened by its shortcut (Settings, Window), reads the screens with OCR (src/features/find/). */
export const findOnScreenTab: NotchTab = { id: "find", label: "Auf dem Bildschirm suchen", icon: MagnifyingGlass, size: { w: 600, h: 320 }, View: FindView };

export const hookTab: NotchTab = { id: "hook", label: "Agent request", icon: Robot, size: { w: 600, h: 380 }, View: HookRequestView };

export const pageTabs = [settingsTab, setupTab, whatsNewTab, findOnScreenTab, hookTab];

/** A built-in tool or a page. */
export function findTab(id: string): NotchTab | undefined {
  return pageTabs.find((t) => t.id === id) ?? tabs.find((t) => t.id === id);
}
