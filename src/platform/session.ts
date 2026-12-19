import { createStore } from "../lib/store";
import { onSessionState } from "./native";

export interface SessionState {
  locked: boolean;
  remote: boolean;
  asleep: boolean;
}

const DEFAULT_SESSION: SessionState = { locked: false, remote: false, asleep: false };

/** Shared session state from sysevents.rs (`status://session`), independent of whether live Glass is enabled. */
export const sessionState = createStore<SessionState>(DEFAULT_SESSION);

let started = false;
export function ensureSessionWatch(): void {
  if (started) return;
  started = true;
  onSessionState((s) => sessionState.set(s));
}
