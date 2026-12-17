import { createStore } from "../../lib/store";
import { isNotchWindow } from "../../lib/windowKind";
import { isNative, noWinApis } from "../../platform/native";
import { coexistence } from "../../platform/services";

/** True while another notch app (Crest) runs and Ridge pauses Windows-changing features. */
export const coexistencePaused = createStore<boolean>(false);

export function startCoexistenceWatch() {
  if (!isNative || noWinApis || !isNotchWindow) return;
  void coexistence.paused().then((p) => coexistencePaused.set(p), () => {});
  coexistence.onPaused((p) => coexistencePaused.set(p));
}
