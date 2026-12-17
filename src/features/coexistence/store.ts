import { createStore } from "../../lib/store";
import { isNotchWindow } from "../../lib/windowKind";
import { isNative, noWinApis } from "../../platform/native";
import { coexistence } from "../../platform/services";
import { followPaused, startingPaused } from "./follow";

const watches = isNative && !noWinApis && isNotchWindow;

/**
 * True while another notch app (Crest) runs and Ridge pauses the features that change Windows (Rust coexistence.rs); null in the
 * notch until Rust has answered. The taskbar, notices and status syncs send nothing to Windows while it is null: what they sent
 * then, Rust may have turned off, and a first answer equal to their guess would never send it again.
 */
export const coexistencePaused = createStore<boolean | null>(startingPaused(watches));

/** The notch's: follows Rust. Each sync reads the state and resyncs when it changes. */
export function startCoexistenceWatch() {
  if (!watches) return;
  void followPaused(coexistence, (p) => coexistencePaused.set(p));
}
