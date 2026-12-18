import { createStore } from "../../lib/store";
import { focusMode } from "../../notch/focus";
import { onSessionState } from "../../platform/native";
import { noticeSource, windowShell, type HookAnswer, type HookIn } from "../../platform/services";
import { settings } from "../../settings/store";
import { presentingNow, privacy } from "../privacy/store";
import { fullscreen } from "../system/gaming";
import { screen } from "../window/store";
import {
  addHookRequest,
  applyHookSession,
  canShowHookRequest,
  parseHookEvent,
  removeHookRequest,
  shouldHandBackHook,
  type HookNoticeItem,
  type HookRequest,
  type HookSession,
  type HookVisibility,
} from "./hooks";

const POP_MS = 6000;

/** Pending interactive hook approvals and questions, oldest first. */
export const hookRequests = createStore<HookRequest[]>([]);
/** Transient closed-notch notice from a hook (Stop, Notification, or notice_only). */
export const hookPop = createStore<HookNoticeItem | null>(null);
/** Live session states reported by agent hooks. */
export const hookSessions = createStore<HookSession[]>([]);

let windowHidden = false;
let locked = false;
let popTimer: number | undefined;
let started = false;

function visibility(): HookVisibility {
  const s = settings.get();
  return {
    hooksOn: s.notices.hooks,
    windowHidden,
    screenHide: screen.get() === "hide",
    focusLine: focusMode.get() && s.display.focusStyle === "line",
    fullscreen: fullscreen.get(),
    presenting: presentingNow(),
    screenSharing: privacy.get().screen,
    locked,
  };
}

function popHookNotice(n: HookNoticeItem) {
  hookPop.set(n);
  window.clearTimeout(popTimer);
  popTimer = window.setTimeout(() => hookPop.set(null), POP_MS);
}

export function dismissHookPop() {
  window.clearTimeout(popTimer);
  hookPop.set(null);
}

export async function answerHook(id: number, answer: HookAnswer | null): Promise<boolean> {
  if (answer === null) {
    hookRequests.set((list) => removeHookRequest(list, id));
    void noticeSource.answerHook(id, null);
    return true;
  }
  const ok = await noticeSource.answerHook(id, answer);
  if (ok) hookRequests.set((list) => removeHookRequest(list, id));
  return ok;
}

function receiveHook(raw: HookIn) {
  const parsed = parseHookEvent(raw);
  if (!parsed) return;
  const ctx = visibility();

  if (parsed.kind === "request") {
    if (!canShowHookRequest(ctx)) {
      void noticeSource.answerHook(parsed.request.id, null);
      return;
    }
    hookRequests.set((list) => addHookRequest(list, parsed.request));
    if (parsed.request.sessionId) {
      hookSessions.set((list) =>
        applyHookSession(list, {
          sessionId: parsed.request.sessionId!,
          agent: parsed.request.agent,
          cwd: parsed.request.cwd,
          phase: "waiting",
          tool: parsed.request.tool,
          updatedAt: parsed.request.at,
        }),
      );
    }
    return;
  }

  if (parsed.kind === "notice") {
    if (parsed.notice.sessionId && (parsed.notice.eventName === "Stop" || parsed.notice.eventName === "SubagentStop")) {
      hookSessions.set((list) =>
        applyHookSession(list, {
          sessionId: parsed.notice.sessionId!,
          agent: parsed.notice.agent,
          cwd: parsed.notice.cwd,
          phase: "done",
          tool: null,
          updatedAt: parsed.notice.at,
        }),
      );
    }
    if (!ctx.hooksOn || ctx.presenting || ctx.screenSharing || ctx.fullscreen || ctx.locked) return;
    popHookNotice(parsed.notice);
    return;
  }

  hookSessions.set((list) => applyHookSession(list, parsed.session));
}

function enforceHandBack() {
  const ctx = visibility();
  if (!ctx.hooksOn) {
    hookRequests.set([]);
    dismissHookPop();
    return;
  }
  if (shouldHandBackHook(ctx)) {
    for (const req of hookRequests.get()) {
      void answerHook(req.id, null);
    }
    dismissHookPop();
  }
}

export function startHookWatch() {
  if (started) return;
  started = true;
  noticeSource.onHook(receiveHook);
  noticeSource.onHookClosed((id) => hookRequests.set((list) => removeHookRequest(list, id)));
  windowShell.onHidden((hidden) => {
    windowHidden = hidden;
  });
  onSessionState((s) => {
    locked = s.locked || s.asleep;
    enforceHandBack();
  });
  privacy.subscribe(enforceHandBack);
  settings.subscribe(enforceHandBack);
  fullscreen.subscribe(enforceHandBack);
}
