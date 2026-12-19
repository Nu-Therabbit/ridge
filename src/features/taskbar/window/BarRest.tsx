import { useEffect } from "react";
import { liveFrame } from "../../../notch/glass/live";
import { setMemoryLow } from "../../../platform/native";
import { ensureSessionWatch, sessionState } from "../../../platform/session";
import { settings } from "../../../settings/store";
import { barRestWaitMs, type BarUse } from "../rest";
import { useBarPointerHover } from "./barPointer";

/**
 * Unused for a while, the bar lets WebView2 trim its memory, back to normal as the pointer comes (rest.ts). A component of its own: the
 * pointer's coming and going redraws only it, never the bar.
 */
export function BarRest(use: Omit<BarUse, "hovered" | "live">) {
  useEffect(() => ensureSessionWatch(), []);
  const hovered = useBarPointerHover();
  const live = liveFrame.use();
  const resourceMode = settings.use().resourceMode;
  const session = sessionState.use();
  const wait = barRestWaitMs({ ...use, hovered, live }, resourceMode, session);
  useEffect(() => {
    if (wait === null) return setMemoryLow(false);
    if (wait === 0) return setMemoryLow(true);
    const id = window.setTimeout(() => setMemoryLow(true), wait);
    return () => window.clearTimeout(id);
  }, [wait]);
  return null;
}
