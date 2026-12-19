import { isNotchWindow } from "../../lib/windowKind";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";

/** Is the frontend running in the Tauri app (rather than a regular browser)? */
export const isNative = "__TAURI_INTERNALS__" in window;

/** The settings window (settings_window.rs). In the browser every member does nothing: the demo keeps the settings in the panel. */
export const settingsWindow = {
  /** Opens it, or brings it forward, on `section` (an id of SettingsView's sections), or searching for `query` (the bar's search). */
  open: (section: string | null, query?: string): Promise<void> => (isNative ? invoke("settings_window_open", { section, query: query ?? null }) : Promise.resolve()),
  /** The text to search for that the window was opened with; the page asks once, when it loads. */
  takeQuery: (): Promise<string | null> => (isNative ? invoke<string | null>("settings_window_query") : Promise.resolve(null)),
  /** A search asked for while the window stays open. On this window only. */
  onQuery(handler: (query: string) => void): () => void {
    if (!isNative) return () => {};
    const off = getCurrentWebviewWindow().listen<string>("settings://query", (e) => handler(e.payload));
    return () => void off.then((f) => f());
  },
  /** The section asked for when the window opened; the page asks once, when it loads. */
  takeSection: (): Promise<string | null> => (isNative ? invoke<string | null>("settings_window_section") : Promise.resolve(null)),
  /** A section asked for while the window stays open. On this window only: another window's events do not reach it. */
  onSection(handler: (section: string) => void): () => void {
    if (!isNative) return () => {};
    const off = getCurrentWebviewWindow().listen<string>("settings://section", (e) => handler(e.payload));
    return () => void off.then((f) => f());
  },
  /** Opens the notch from another window, on a tool, as the tray does. */
  notchOpen: (tab: string | null): Promise<void> => (isNative ? invoke("notch_open", { tab }) : Promise.resolve()),
  /** The theme's background ("#rrggbb"), which the next settings window opens in instead of black. */
  background: (color: string): Promise<void> => (isNative ? invoke("settings_window_background", { color }) : Promise.resolve()),
};

/** Reports the hit zone in CSS px relative to the window to Rust (click-through). */
export function setHitRect(rect: { x: number; y: number; w: number; h: number }) {
  if (isNative) void invoke("set_hit_rect", { rect });
}

/** The page's last pointer in the browser, where the demo's eyes follow it over the page alone. */
let domPointer: { x: number; y: number } | null = null;

/**
 * The pointer anywhere on the desktop in the page's CSS px (as setHitRect's), for the eyes in the closed notch (#91); null where it
 * cannot be read or while the window is hidden. Ask it only while something shows it: each call reads the cursor once.
 */
export function notchPointer(): Promise<{ x: number; y: number } | null> {
  if (isNative) return invoke<[number, number] | null>("notch_pointer").then((p) => (p ? { x: p[0], y: p[1] } : null), () => null);
  if (!domPointer) {
    domPointer = { x: innerWidth / 2, y: innerHeight };
    addEventListener("pointermove", (e) => (domPointer = { x: e.clientX, y: e.clientY }), { passive: true });
  }
  return Promise.resolve(domPointer);
}

/** Keeps the window clickable even when the cursor is outside (e.g. while typing). */
export function setPinned(pinned: boolean) {
  if (isNative) void invoke("set_pinned", { pinned });
}

/** Cursor over the hit zone; comes from the Rust poll instead of DOM events. */
export function onNativeHover(handler: (inside: boolean) => void): () => void {
  if (!isNative) return () => {};
  const off = listen<boolean>("notch://hover", (e) => handler(e.payload));
  return () => void off.then((f) => f());
}

/** Where the pointer entered the hit zone, in the page's px; sent just before the hover. */
export function onNativeHoverAt(handler: (x: number, y: number) => void): () => void {
  if (!isNative) return () => {};
  const off = listen<[number, number]>("notch://hover-at", (e) => handler(e.payload[0], e.payload[1]));
  return () => void off.then((f) => f());
}

/** Window lost focus (click into another app). */
export function onNativeBlur(handler: () => void): () => void {
  if (!isNative) return () => {};
  const off = getCurrentWindow().onFocusChanged(({ payload: focused }) => !focused && handler());
  return () => void off.then((f) => f());
}

/** Global shortcut (Ctrl+Alt+Space) was pressed. */
export function onShortcut(handler: () => void): () => void {
  if (!isNative) return () => {};
  const off = listen("notch://shortcut", handler);
  return () => void off.then((f) => f());
}

const trayHandlers = new Set<(tab: string | null) => void>();

/** Browser demo: the host page opens the notch the way the tray does (src/dev/demo.ts). */
export const demoOpen = (tab: string | null) => (trayHandlers.size ? trayHandlers.forEach((h) => h(tab)) : (waiting = { tab }));
let waiting: { tab: string | null } | null = null;

/** Tray: left click / "Open" (tab = null) or "Settings" (tab = "settings"). */
export function onTrayOpen(handler: (tab: string | null) => void): () => void {
  if (!isNative) {
    trayHandlers.add(handler);
    // An open asked for before the notch was there (the demo's first message) happens now.
    if (waiting) {
      const tab = waiting.tab;
      waiting = null;
      queueMicrotask(() => handler(tab));
    }
    return () => void trayHandlers.delete(handler);
  }
  const off = listen<string | null>("notch://open", (e) => handler(e.payload));
  return () => void off.then((f) => f());
}

/**
 * true: the window takes keyboard focus (after opening via shortcut).
 * false: focus goes back to the previous app if we still have it.
 */
export function keyboardFocus(focus: boolean) {
  // The notch's focus only: another window (a field in the settings) already has the keyboard.
  if (isNative && isNotchWindow) void invoke("keyboard_focus", { focus });
}

/** WebView2 memory target: low while the notch sits closed, normal otherwise. */
export function setMemoryLow(low: boolean) {
  if (isNative) void invoke("memory_low", { low });
}

/** A copy of the screen behind the window for the glass (capture/backdrop.rs); it comes back as a shared buffer, see onSharedBuffer. */
export function glassBackdrop(seq: number): Promise<void> {
  return isNative ? invoke("glass_backdrop", { seq }) : Promise.reject(new Error("not native"));
}

/** Whether the live glass can run on this PC (capture/glass_live.rs), and if not why: old-windows, arm64, store, unsupported. */
export interface GlassLiveSupport { supported: boolean; reason: string | null }
/** An area of the notch window in whole physical px, the space of the glass's copies (src/notch/glass/params.ts). */
export interface GlassZone { x: number; y: number; w: number; h: number }

/** The live glass's commands (capture/glass_live.rs, src/notch/glass/live.ts); each rejects with a short code. */
export const glassLive = {
  supported: (): Promise<GlassLiveSupport> => invoke("glass_live_supported"),
  exclude: (on: boolean): Promise<void> => invoke("glass_live_exclude", { on }),
  start: (zone: GlassZone, fps?: number): Promise<GlassZone & { gen: number }> => invoke("glass_live_start", { zone, fps }),
  stop: (): Promise<void> => invoke("glass_live_stop"),
};

/** Rust stopped this window's live copy on its own (`glass://live`): that session's gen, and why. Another window's are left out:
 *  the global `listen` hears them too. */
export function onGlassLiveStop(handler: (e: { gen: number; reason: string }) => void): () => void {
  if (!isNative) return () => {};
  const label = getCurrentWebviewWindow().label;
  const off = listen<{ label: string; gen: number; reason: string }>("glass://live", (e) => {
    if (e.payload.label === label) handler(e.payload);
  });
  return () => void off.then((f) => f());
}

/** The session locked, away on a remote client, or the screen asleep or just back (`status://session`), sent when one changes. */
export function onSessionState(handler: (s: { locked: boolean; remote: boolean; asleep: boolean }) => void): () => void {
  if (!isNative) return () => {};
  const off = listen<{ locked: boolean; remote: boolean; asleep: boolean }>("status://session", (e) => handler(e.payload));
  return () => void off.then((f) => f());
}

interface SharedBufferEvent { additionalData: unknown; getBuffer(): ArrayBuffer }
interface SharedBufferHost {
  addEventListener(type: "sharedbufferreceived", listener: (e: SharedBufferEvent) => void): void;
  removeEventListener(type: "sharedbufferreceived", listener: (e: SharedBufferEvent) => void): void;
  releaseBuffer(buffer: ArrayBuffer): void;
}

/** WebView2's shared buffers: `use` gets the buffer's description and its bytes, and the buffer is released right after. */
export function onSharedBuffer(use: (meta: unknown, data: ArrayBuffer) => void): () => void {
  const host = (window as unknown as { chrome?: { webview?: SharedBufferHost } }).chrome?.webview;
  if (!host) return () => {};
  const listener = (e: SharedBufferEvent) => {
    const data = e.getBuffer();
    try {
      use(e.additionalData, data);
    } finally {
      host.releaseBuffer(data);
    }
  };
  host.addEventListener("sharedbufferreceived", listener);
  return () => host.removeEventListener("sharedbufferreceived", listener);
}

/** Focus mode: the window is fully click-through (Rust only counts the clicks that leave it). */
export function setPassthrough(on: boolean) {
  if (isNative) void invoke("set_passthrough", { on });
}

/** Pass-through and Focus mode hit-test config, plus the watched single hold key. */
export function setPassthroughConfig(active: boolean, tripleClickExit: boolean, holdKey: string, blockKeyboard = false) {
  if (isNative) void invoke("set_passthrough_config", { active, tripleClickExit, holdKey, blockKeyboard });
}

/** Updates the tray menu's Mouse pass-through checkmark. */
export function setTrayPassthrough(on: boolean) {
  if (isNative) void invoke("tray_set_passthrough", { on });
}

/** Tray menu "Mouse pass-through" clicked. */
export function onTrayPassthrough(handler: () => void): () => void {
  if (!isNative) return () => {};
  const off = listen("notch://tray-passthrough", handler);
  return () => void off.then((f) => f());
}

/** Watched single hold key pressed or released (`GetAsyncKeyState` in hit_test.rs). */
export function onPassthroughHold(handler: (held: boolean) => void): () => void {
  if (!isNative) return () => {};
  const off = listen<boolean>("notch://passthrough-hold", (e) => handler(e.payload));
  return () => void off.then((f) => f());
}

/** The tray menu's texts in the interface language (Rust starts in English). */
export function setTrayTexts(texts: { open: string; settings: string; passthrough?: string; autostart: string; quit: string }) {
  if (isNative) void invoke("tray_texts", { texts });
}

/** Three quick clicks on the notch in focus mode. */
export function onFocusExit(handler: () => void): () => void {
  if (!isNative) return () => {};
  const off = listen("notch://focus-exit", handler);
  return () => void off.then((f) => f());
}
