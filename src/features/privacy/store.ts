import { askNotch } from "../../lib/tauriTransport";
import { isNotchWindow } from "../../lib/windowKind";
import { createStore } from "../../lib/store";
import { fetchPrivacy, type PrivacyState } from "../../platform/services";
import { settings, updateSettings } from "../../settings/store";
import { pollIntervalMs } from "../../settings/resources";
import { privacyOnBar } from "../taskbar/widgets";

/*
 * Mic/camera/screen use, polled once for the privacy dots and the presentation mode.
 * Only runs while one of them needs it.
 */
const POLL_MS = 1500;

const NONE: PrivacyState = { mic: false, camera: false, screen: false, location: false };
export const privacy = createStore<PrivacyState>(NONE);

/** "Off for now" during an auto-detected recording; resets when the recording ends. */
export const snoozed = createStore(false);

let poll: number | undefined;
let pollEvery = 0;

function syncPolling() {
  const s = settings.get();
  const needed = s.privacyDots || s.presentation.auto || s.notices.hooks || privacyOnBar(s.taskbar);
  const everyMs = pollIntervalMs(POLL_MS, s.resourceMode);
  if (needed && (poll === undefined || pollEvery !== everyMs)) {
    if (poll !== undefined) window.clearInterval(poll);
    const load = () =>
      void fetchPrivacy().then((next) => {
        const prev = privacy.get();
        if (prev.mic === next.mic && prev.camera === next.camera && prev.screen === next.screen && prev.location === next.location) return;
        if (!next.screen) snoozed.set(false);
        privacy.set(next);
      });
    load();
    poll = window.setInterval(load, everyMs);
    pollEvery = everyMs;
  } else if (!needed && poll !== undefined) {
    window.clearInterval(poll);
    poll = undefined;
    pollEvery = 0;
    snoozed.set(false);
    privacy.set(NONE);
  }
}
// The notch alone polls; the settings window gets the result through the bridge (src/features/settings/window/shared.ts).
if (isNotchWindow) {
  settings.subscribe(syncPolling);
  syncPolling();
}

function isPresenting(manual: boolean, auto: boolean, screen: boolean, off: boolean): boolean {
  return manual || (auto && screen && !off);
}

/**
 * Presentation mode: hides clipboard previews and balances.
 * On by hand, or automatically while the screen is recorded or shared.
 */
export function usePresenting(): boolean {
  const { manual, auto } = settings.use().presentation;
  const { screen } = privacy.use();
  const off = snoozed.use();
  return isPresenting(manual, auto, screen, off);
}

/** usePresenting outside React (live notices check it as each one arrives). */
export function presentingNow(): boolean {
  const { manual, auto } = settings.get().presentation;
  return isPresenting(manual, auto, privacy.get().screen, snoozed.get());
}

/** One switch for both cases: during an auto-detected recording "off" only lasts until it ends. */
export function togglePresentation() {
  // The notch knows the recording and the snooze: the settings window asks it.
  if (!isNotchWindow) return askNotch({ kind: "presentation" });
  const { manual, auto } = settings.get().presentation;
  const { screen } = privacy.get();
  if (isPresenting(manual, auto, screen, snoozed.get())) {
    if (manual) updateSettings((s) => ({ presentation: { ...s.presentation, manual: false } }));
    if (auto && screen) snoozed.set(true);
  } else {
    snoozed.set(false);
    updateSettings((s) => ({ presentation: { ...s.presentation, manual: true } }));
  }
}
