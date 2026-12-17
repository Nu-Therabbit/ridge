// Each tool a button on Ridge's bar can open (model.ts TOOL_BUTTONS): its name (a key for t()), icon and hue as the notch's tool
// list (tabs.ts) has them. The bar's page cannot read that list, which pulls in every tool's code (ToolPanel.tsx loads it only once a
// tool opens in the panel); toolInfo.test.ts holds the two together. The settings use it too.

import {
  ArrowsLeftRight,
  BellSimple,
  Calculator,
  Camera,
  CheckCircle,
  ClipboardText,
  Code,
  Cpu,
  Eyedropper,
  Gauge,
  GlobeHemisphereWest,
  MagnifyingGlass,
  MusicNotesSimple,
  NotePencil,
  Robot,
  RocketLaunch,
  SquaresFour,
  Translate,
  Tray,
  VideoCamera,
  Waveform,
  type Icon,
} from "../../ui/iconset";
import type { Hue } from "../themes/hues";

export const toolInfo: Record<string, { label: string; icon: Icon; hue?: Hue }> = {
  overview: { label: "Übersicht", icon: SquaresFour, hue: "blue" },
  media: { label: "Wiedergabe", icon: MusicNotesSimple, hue: "pink" },
  todos: { label: "To-Dos", icon: CheckCircle, hue: "green" },
  notes: { label: "Notiz", icon: NotePencil, hue: "yellow" },
  clipboard: { label: "Zwischenablage", icon: ClipboardText, hue: "teal" },
  shelf: { label: "Ablage", icon: Tray, hue: "amber" },
  convert: { label: "Converter", icon: ArrowsLeftRight, hue: "rose" },
  usage: { label: "AI-Nutzung", icon: Gauge, hue: "purple" },
  system: { label: "Hardware", icon: Cpu, hue: "red" },
  scratchpad: { label: "Code-Notizblock", icon: Code, hue: "lime" },
  launcher: { label: "Launcher", icon: RocketLaunch, hue: "orange" },
  notices: { label: "Mitteilungen", icon: BellSimple, hue: "amber" },
  capture: { label: "Erfassen", icon: Camera, hue: "cyan" },
  recorder: { label: "Rekorder", icon: Waveform, hue: "rose" },
  camera: { label: "Kamera", icon: VideoCamera, hue: "pink" },
  colour: { label: "Farbe", icon: Eyedropper, hue: "purple" },
  clocks: { label: "Uhren", icon: GlobeHemisphereWest, hue: "indigo" },
  agents: { label: "Agents", icon: Robot, hue: "indigo" },
  calc: { label: "Rechner", icon: Calculator, hue: "indigo" },
  translate: { label: "Übersetzen", icon: Translate, hue: "cyan" },
  find: { label: "Auf dem Bildschirm suchen", icon: MagnifyingGlass },
};
