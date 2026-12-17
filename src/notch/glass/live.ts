// The live glass on the closed notch and the capsule (docs/themes.md, Glass; capture/glass_live.rs, Windows 11 24H2): a capture session
// around the closed shape, asked for from here one command at a time, its frames uploaded into the glass's second texture (GlassLayer.tsx).
// While Glass and "Also the closed notch and capsule" are on, the notch window stays out of every capture, running or not; with that
// switch off, also while a status alert is drawn as glass and a little after (Notch.tsx, liveForHud), and while the open panel's tool
// bar is drawn as the taskbar's Liquid Glass + over a session around it (liveForDock).

import { createStore } from "../../lib/store";
import { glassLive, noWinApis, isNative, onGlassLiveStop, onSessionState, type GlassLiveSupport, type GlassZone } from "../../platform/native";
import { settings } from "../../settings/store";
import { viewZoom } from "../viewZoom";
import { GLASS, LIVE_SETTLE_MS, liveAccepts, liveMetaOk, liveStep, liveZone, sameZone, zoneHolds, type LiveMeta, type LiveStep } from "./params";

/** Whether the live glass can run here; null until Rust answers (always on a Mac, and in the browser without ?glassLive). */
export const liveSupport = createStore<GlassLiveSupport | null>(null);
/** A live copy is in the glass's texture. */
export const liveFrame = createStore(false);
/** What stops the copy for the whole session (status://session): the lock, a remote client, the screen asleep or just back. */
export const liveSession = createStore({ locked: false, remote: false, asleep: false });

/** The glass layer's side (GlassLayer.tsx): `uploadLive` puts a frame in the second texture and says whether it can be drawn. */
export interface LiveRenderer { uploadLive(meta: LiveMeta, bytes: Uint8Array): boolean; freeLive(): void }
let renderer: LiveRenderer | null = null;

type Api = typeof glassLive;
let api: Api | null = isNative ? glassLive : null;

// The exclusion wanted, the one Rust has (null: not known yet, as at load) and a refusal of it.
let exclude = false, excluded: boolean | null = null, refused = false;
// The zone wanted, the one running and a refusal that waits for something to change. A session started by the page before a reload may
// still run, so `have` starts as one: the first step after the exclusion stops or replaces it.
let want: GlassZone | null = null, have: GlassZone | null = { x: 0, y: 0, w: 0, h: 0 }, blocked = false;
// The newest gen seen, the oldest whose frames count, the newest Rust stopped on its own, the last frame drawn.
let maxGen = 0, floor = 1, ended = 0, last = { gen: 0, seq: 0 };
// A command in flight, a restart asked for meanwhile, a zone change waiting, a restart that waits for that change, a start sent in
// this turn.
let busy = false, again = false, settle = 0, moved = false, fresh = false;

// A status alert and the open panel's tool bar want the live glass while "Also the closed notch and capsule" is off; `resync` asks for
// the exclusion they need.
let hudWants = false, dockWants = false, barWants = false, resync = () => {};

/** A status alert drawn as glass (Notch.tsx) wants the live copy, and so the exclusion, although the closed notch's own glass is off. */
export function liveForHud(on: boolean) {
  if (on === hudWants) return;
  hudWants = on;
  resync();
}

/** The open panel's tool bar under the taskbar's Liquid Glass + (Notch.tsx dockLive) wants the live copy, and so the exclusion, as liveForHud. */
export function liveForDock(on: boolean) {
  if (on === dockWants) return;
  dockWants = on;
  resync();
}

/** The browser demo draws Ridge's bar in the notch's page (src/dev/demoBar.tsx): its Liquid Glass wants the live copy there too. */
export function liveForBar(on: boolean) {
  if (on === barWants) return;
  barWants = on;
  resync();
}

/** The zone to run a session for: none while nothing can draw its frames (the canvas gone, its WebGL context lost). */
const zone = () => (renderer ? want : null);
/** Between two askings whether the live glass can run, when Rust could not tell. */
const SUPPORT_RETRY_MS = 5000;

/** One command at a time: a start in flight never crosses a stop or the exclusion. */
function pump() {
  if (busy || !api || !liveSupport.get()) return;
  const step = liveStep({ exclude: exclude && !refused, excluded, want: zone(), have, blocked });
  if (!step) return;
  busy = true;
  if (step.do === "start") {
    fresh = true;
    queueMicrotask(() => (fresh = false));
  }
  void run(api, step).finally(() => {
    busy = false;
    // A new session only for a zone still wanted; with none, the session just started must still be stopped. Nor without the
    // exclusion: then the one a page before may have left is still to stop.
    if (again && zone() && excluded) {
      have = null;
      blocked = false;
    }
    again = false;
    pump();
  });
}

/** No session runs and none starts until something changes; the closed shapes take their colour. */
function gone() {
  have = null;
  blocked = true;
  dropLive();
}

async function run(call: Api, step: NonNullable<LiveStep>) {
  if (step.do === "exclude") {
    // Off stops the session in Rust too: a frame it posted before that is not drawn.
    if (!step.on) floor = maxGen + 1;
    const ok = await call.exclude(step.on).then(() => true, () => false);
    excluded = step.on && ok;
    // Refused (exclude-failed): the flag stays as it was, and nothing more is asked until the switches change.
    refused = step.on && !ok;
    if (!step.on) {
      have = null;
      dropLive();
    }
  } else if (step.do === "start") {
    floor = maxGen + 1;
    // Whole: Rust reads no other, and the other windows adopt a hand edit as saved.
    await call.start(step.zone, Math.round(settings.get().themes.glassFps)).then(
      (r) => {
        maxGen = Math.max(maxGen, r.gen);
        floor = Math.max(floor, r.gen);
        // Stopped by Rust already (glass://live can come before this answer).
        if (r.gen <= ended) return gone();
        // The zone asked for, not the one cut to the monitor: compared with the next one wanted.
        have = step.zone;
        if (import.meta.env.DEV) console.debug("glass live", r.gen, step.zone);
      },
      (code: unknown) => {
        // The session before is gone too.
        gone();
        // The flag was put back meanwhile: the exclusion first, then a start again.
        if (code === "not-excluded") {
          excluded = null;
          blocked = false;
        }
        if (import.meta.env.DEV) console.debug("glass live", code);
      },
    );
  } else {
    floor = maxGen + 1;
    have = null;
    await call.stop().catch(() => {});
  }
}

/** The zone the closed shape needs (params.ts liveNeed) or the open tool bar (dockNeed), or null: a session for it, moved once the shape has settled, or none. */
export function wantLive(need: GlassZone | null) {
  window.clearTimeout(settle);
  settle = 0;
  const win = { w: Math.round(innerWidth * devicePixelRatio), h: Math.round(innerHeight * devicePixelRatio) };
  const next = need && liveZone(need, want, Math.round(GLASS.zoneSlack * viewZoom() * devicePixelRatio), win);
  if (sameZone(next, want)) {
    // The window moved while a zone change waited, and the change came to nothing.
    if (moved) restartLive();
    return;
  }
  const apply = () => {
    settle = 0;
    moved = false;
    want = next;
    blocked = false;
    pump();
  };
  // A first session, a stop and a zone the shape has outgrown, at once: past the running zone the glass shows its veil alone. A
  // running one moves to a zone inside its own once nothing changed for LIVE_SETTLE_MS.
  if (next && want && zoneHolds(want, next)) settle = window.setTimeout(apply, LIVE_SETTLE_MS);
  else apply();
}

/** A new session for the zone wanted, whose first frame comes even on a still screen: the window moved, the texture was lost. */
export function restartLive() {
  if (!zone()) return;
  // A zone change on its way opens a new session anyway.
  if (settle) return void (moved = true);
  moved = false;
  // A start sent in this same turn (one commit that changes the zone and moves the window) is for the window where it is now.
  if (busy) again ||= !fresh;
  else {
    have = null;
    blocked = false;
    pump();
  }
}

/** The live copy goes from the texture; the closed shapes take their colour again. */
export function dropLive() {
  renderer?.freeLive();
  if (liveFrame.get()) liveFrame.set(false);
}

/** The glass layer comes and goes, also with its WebGL context: without one the session stops, with one a new session starts. */
export function setLiveRenderer(r: LiveRenderer | null) {
  renderer = r;
  if (!r) {
    if (liveFrame.get()) liveFrame.set(false);
    pump();
  } else restartLive();
}

/** A frame from Rust; snapshot.ts hands over the `glass-live` ones. Never write into it (snapshot.ts receive says why). */
export function receiveLive(meta: unknown, data: ArrayBuffer) {
  if (!liveMetaOk(meta, data.byteLength)) return;
  maxGen = Math.max(maxGen, meta.gen);
  const win = [Math.round(innerWidth * devicePixelRatio), Math.round(innerHeight * devicePixelRatio)] as const;
  if (!renderer || !liveAccepts({ want: want !== null, floor, last }, meta, win, data.byteLength)) return;
  if (!renderer.uploadLive(meta, new Uint8Array(data, 0, meta.w * meta.h * 4))) return;
  last = { gen: meta.gen, seq: meta.seq };
  if (!liveFrame.get()) liveFrame.set(true);
}

/** The notch's exclusion: Glass and "Also the closed notch and capsule" on, or a status alert drawn as glass, or the open panel's tool bar. */
const notchWants = () => {
  const t = settings.get().themes;
  return (t.glass && (t.glassLive || hudWants || dockWants)) || barWants;
};

/**
 * At start (main.tsx, and the bar's window with its own switch): asks whether the live glass can run, keeps the exclusion while
 * `wants` holds, listens to Rust.
 */
export function startGlassLive(wants: () => boolean = notchWants) {
  if (noWinApis) return;
  if (!isNative) {
    if (!new URLSearchParams(location.search).has("glassLive")) return;
    void import("../../dev/glassBackdrop").then(({ fakeLive }) => {
      api = fakeLive(receiveLive);
      liveSupport.set({ supported: true, reason: null });
    });
  } else {
    // Rust answers "failed" when it could not tell this time (WinRT failing as Ridge starts): asked again a few times, or the
    // switch would be gone until Ridge restarts with the setting saved on.
    const ask = (left: number) =>
      void glassLive.supported().then(
        (s) => {
          liveSupport.set(s);
          if (!s.supported && s.reason === "failed" && left > 0) window.setTimeout(() => ask(left - 1), SUPPORT_RETRY_MS);
        },
        () => liveSupport.set({ supported: false, reason: "failed" }),
      );
    ask(3);
    onGlassLiveStop(({ gen, reason }) => {
      maxGen = Math.max(maxGen, gen);
      // An older session's end, while a newer one starts, changes nothing; the end of one whose start has not answered yet does.
      if (gen < floor) return;
      ended = Math.max(ended, gen);
      // A frame Rust posted before it stopped may come after this.
      floor = Math.max(floor, gen + 1);
      gone();
      if (import.meta.env.DEV) console.debug("glass live stopped", reason);
    });
    onSessionState((s) => {
      liveSession.set(s);
      if (!s.locked && !s.remote && !s.asleep) {
        blocked = false;
        pump();
      }
    });
  }
  // Asked at load with the state as it is, once Rust has said whether it can run, and again on every change.
  const sync = () => {
    const on = wants() && liveSupport.get()?.supported === true;
    if (on === exclude && excluded !== null) return;
    exclude = on;
    // Also when the refusal came after the switch went off (its command was still out): on again, the exclusion is asked for again.
    refused = false;
    pump();
  };
  resync = sync;
  settings.subscribe(sync);
  liveSupport.subscribe(sync);
  sync();
  // A new rate is a new session, as a new zone is.
  let fps = settings.get().themes.glassFps;
  settings.subscribe(() => {
    if (settings.get().themes.glassFps === fps) return;
    fps = settings.get().themes.glassFps;
    restartLive();
  });
}
