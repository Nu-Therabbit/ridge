import { createStore } from "../../lib/store";
import { focusMode } from "../../notch/focus";
import { passthroughActive } from "../../notch/passthroughStore";
import { onSessionState } from "../../platform/native";
import { t } from "../../i18n";
import { noticeSource, windowShell, hooksInstaller, type HookAnswer, type HookIn, type HookRestorePrompt } from "../../platform/services";
import { settings, updateSettings } from "../../settings/store";
import { presentingNow, privacy } from "../privacy/store";
import { fullscreen } from "../system/gaming";
import { screen } from "../window/store";
import {
  addHookRequest,
  applyHookSession,
  canShowHookRequestFor,
  clearSessionWaiting,
  collectHandBackIds,
  parseHookEvent,
  pruneStaleHookSessions,
  removeHookRequest,
  shouldDismissHookPop,
  shouldSuppressHookNotice,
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
/** One-time prompt to restore agent hooks after a previous uninstall that kept app data. */
export const hookRestorePrompt = createStore<HookRestorePrompt | null>(null);

let windowHidden = false;
let locked = false;
let popTimer: number | undefined;
let started = false;

function visibility(): HookVisibility {
  const s = settings.get();
  return {
    hooksOn: s.notices.hooks,
    codexApprovals: s.notices.codexApprovals,
    windowHidden,
    screenHide: screen.get() === "hide",
    focusLine: focusMode.get() && s.display.focusStyle === "line",
    passthrough: passthroughActive.get(),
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

function dropHookRequest(id: number) {
  const target = hookRequests.get().find((x) => x.id === id);
  const next = removeHookRequest(hookRequests.get(), id);
  hookRequests.set(next);
  if (target?.sessionId) {
    hookSessions.set((sessions) => clearSessionWaiting(sessions, next, target.sessionId, Date.now()));
  }
  const pop = hookPop.get();
  if (pop && pop.eventName === "Notification" && (pop.notificationType === "permission_prompt" || /needs your permission/i.test(pop.body))) {
    if (!pop.sessionId || pop.sessionId === target?.sessionId) {
      dismissHookPop();
    }
  }
}

export async function answerHook(id: number, answer: HookAnswer | null): Promise<boolean> {
  if (answer === null) {
    dropHookRequest(id);
    void noticeSource.answerHook(id, null);
    return true;
  }
  const ok = await noticeSource.answerHook(id, answer);
  if (ok) dropHookRequest(id);
  return ok;
}

function receiveHook(raw: HookIn) {
  const parsed = parseHookEvent(raw);
  if (!parsed) {
    if (raw.id > 0) void noticeSource.answerHook(raw.id, null);
    return;
  }
  if (parsed.kind !== "request" && raw.id > 0) {
    void noticeSource.answerHook(raw.id, null);
  }
  const ctx = visibility();

  if (parsed.kind === "request") {
    if (!canShowHookRequestFor(ctx, parsed.request)) {
      void noticeSource.answerHook(parsed.request.id, null);
      return;
    }
    hookRequests.set((list) => addHookRequest(list, parsed.request));
    void noticeSource.ackHook(parsed.request.id);
    if (parsed.request.sessionId) {
      hookSessions.set((list) =>
        pruneStaleHookSessions(
          applyHookSession(
            list,
            {
              sessionId: parsed.request.sessionId!,
              agent: parsed.request.agent,
              cwd: parsed.request.cwd,
              phase: "waiting",
              tool: parsed.request.tool,
              startedAt: parsed.request.at,
              updatedAt: parsed.request.at,
            },
            hookRequests.get(),
          ),
          hookRequests.get(),
          Date.now(),
        ),
      );
    }
    return;
  }

  if (parsed.kind === "notice") {
    // A turn that failed is over too.
    if (parsed.notice.sessionId && ["Stop", "SubagentStop", "StopFailure"].includes(parsed.notice.eventName)) {
      hookSessions.set((list) =>
        applyHookSession(
          list,
          {
            sessionId: parsed.notice.sessionId!,
            agent: parsed.notice.agent,
            cwd: parsed.notice.cwd,
            phase: "done",
            tool: null,
            startedAt: parsed.notice.at,
            updatedAt: parsed.notice.at,
          },
          hookRequests.get(),
        ),
      );
    }
    if (shouldDismissHookPop(ctx)) return;
    if (shouldSuppressHookNotice(parsed.notice, hookRequests.get())) return;
    popHookNotice(parsed.notice);
    return;
  }

  hookSessions.set((list) => pruneStaleHookSessions(applyHookSession(list, parsed.session, hookRequests.get()), hookRequests.get(), Date.now()));
}

function enforceHandBack() {
  const ctx = visibility();
  const { clearAll, handBackIds } = collectHandBackIds(ctx, hookRequests.get());
  if (clearAll) {
    const prev = hookRequests.get();
    hookRequests.set([]);
    for (const r of prev) {
      if (r.sessionId) {
        hookSessions.set((sessions) => clearSessionWaiting(sessions, [], r.sessionId, Date.now()));
      }
    }
    dismissHookPop();
    return;
  }
  if (handBackIds.length > 0) {
    for (const id of handBackIds) {
      void answerHook(id, null);
    }
  }
  if (shouldDismissHookPop(ctx)) {
    dismissHookPop();
  }
}

/** The name an agent is shown by. */
export function agentLabel(agent: string): string {
  switch (agent) {
    case "claude-code":
    case "claude":
      return "Claude Code";
    case "codex":
      return "Codex";
    case "antigravity":
      return "Antigravity";
    case "cursor":
      return "Cursor";
    default:
      return agent || t("Agent");
  }
}

export async function answerHookRestore(restore: boolean): Promise<void> {
  hookRestorePrompt.set(null);
  try {
    const res = await hooksInstaller.answerRestore(restore, settings.get().notices.codexApprovals);
    if (restore && res.codexApprovals && !settings.get().notices.codexApprovals) {
      updateSettings((cur) => ({ notices: { ...cur.notices, codexApprovals: true } }));
    }
  } catch {
    // Best-effort; lifecycle record is cleared on answer.
  }
}

export function startHookWatch() {
  if (started) return;
  started = true;
  hooksInstaller.onRestorePrompt((prompt) => {
    hookRestorePrompt.set(prompt ?? null);
  });
  void hooksInstaller
    .syncPaths(settings.get().notices.codexApprovals)
    .then((res) => {
      hookRestorePrompt.set(res.prompt ?? null);
      if (res.codexApprovals && !settings.get().notices.codexApprovals) {
        updateSettings((cur) => ({ notices: { ...cur.notices, codexApprovals: true } }));
      }
    })
    .catch(() => {});
  noticeSource.onHook(receiveHook);
  noticeSource.onHookClosed(dropHookRequest);
  window.setInterval(() => {
    hookSessions.set((list) => pruneStaleHookSessions(list, hookRequests.get(), Date.now()));
  }, 60_000);
  windowShell.onHidden((hidden) => {
    windowHidden = hidden;
    enforceHandBack();
  });
  onSessionState((s) => {
    locked = s.locked || s.asleep;
    enforceHandBack();
  });
  privacy.subscribe(enforceHandBack);
  settings.subscribe(enforceHandBack);
  fullscreen.subscribe(enforceHandBack);
  screen.subscribe(enforceHandBack);
  focusMode.subscribe(enforceHandBack);
  passthroughActive.subscribe(enforceHandBack);
}
