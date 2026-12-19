import { createStore } from "../lib/store";
import { isTaskbarWindow } from "../lib/windowKind";
import { isNative, noWinApis } from "../platform/native";
import { settings } from "../settings/store";

const DPI_HANDOFF_MS = 150;

/**
 * The panel scale as the page sees it. Natively Rust zooms the notch's whole WebView (display.rs), so CSS px, pointer positions and the
 * monitor all scale together and this is 1. In the browser the notch's layer is drawn with CSS zoom instead, and so is the panel above
 * the bar in the bar's window, whose bar stays at 100 %: pointer moves and viewport sizes come in unzoomed px and are divided by this to
 * reach the layer's px.
 */
export const viewZoom = (): number => (isNative && !isTaskbarWindow ? 1 : settings.get().behavior.scale / 100);

/**
 * The page's scale and size as a store: what a render works out in physical px (the live glass's zone, Notch.tsx) is worked out again
 * when the window moves to a monitor with another scale, the panel scale changes or the window is resized; none of them renders by itself.
 */
type ViewMetrics = { dpr: number; width: number; height: number; dpiHandoff?: true };

export const viewMetrics = createStore<ViewMetrics>({ dpr: devicePixelRatio, width: innerWidth, height: innerHeight });
let handoff: { from: number; timer: ReturnType<typeof setTimeout> } | undefined;
const readMetrics = () => {
  const v = viewMetrics.get();
  const dprChanged = v.dpr !== devicePixelRatio;
  if (!dprChanged && v.width === innerWidth && v.height === innerHeight) return;

  // During a WebView2 monitor switch the scale and width can change together, then the width comes back a frame later.
  // A genuine resize may never come back. Stop waiting even if there is no further resize event.
  const from = handoff?.from ?? v.width;
  if (handoff && (dprChanged || innerWidth === from)) {
    clearTimeout(handoff.timer);
    handoff = undefined;
  }
  if (isNative && !noWinApis && !isTaskbarWindow && dprChanged && innerWidth !== from) {
    const timer = setTimeout(() => {
      handoff = undefined;
      const { dpr, width, height } = viewMetrics.get();
      viewMetrics.set({ dpr, width, height });
    }, DPI_HANDOFF_MS);
    handoff = { from, timer };
  }
  viewMetrics.set({ dpr: devicePixelRatio, width: innerWidth, height: innerHeight, ...(handoff && { dpiHandoff: true }) });
};
// A query for the scale as it is now changes once, when the scale does: asked again for each new one.
const watchScale = () =>
  matchMedia(`(resolution: ${devicePixelRatio}dppx)`).addEventListener("change", () => (readMetrics(), watchScale()), { once: true });
watchScale();
addEventListener("resize", readMetrics);
