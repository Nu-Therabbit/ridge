// Pure parsing, sanitization, visibility and session-tracking logic for agent hook events.
import type { HookIn } from "../../platform/services";

export interface HookSuggestion {
  id: string;
  label: string;
}

export interface HookApproval {
  kind: "approval";
  id: number;
  agent: string;
  at: number;
  sessionId: string | null;
  cwd: string | null;
  tool: string;
  command: string | null;
  paths: string[];
  preview: string | null;
  shortened: boolean;
  suggestions: HookSuggestion[];
}

export interface HookQuestionOption {
  value: string;
  label: string;
  description: string | null;
}

export interface HookQuestionItem {
  question: string;
  header: string | null;
  multiSelect: boolean;
  options: HookQuestionOption[];
}

export interface HookQuestion {
  kind: "question";
  id: number;
  agent: string;
  at: number;
  sessionId: string | null;
  cwd: string | null;
  tool: string;
  questions: HookQuestionItem[];
  shortened: boolean;
}

export type HookRequest = HookApproval | HookQuestion;

export interface HookNoticeItem {
  kind: "notice" | "notice_only";
  id: string;
  agent: string;
  at: number;
  eventName: string;
  notificationType: string | null;
  sessionId: string | null;
  cwd: string | null;
  tool: string | null;
  title: string;
  body: string;
}

export interface HookSession {
  sessionId: string;
  agent: string;
  cwd: string | null;
  phase: "idle" | "working" | "waiting" | "done" | "stopped";
  tool: string | null;
  startedAt: number;
  updatedAt: number;
}

export type ParsedHook =
  | { kind: "request"; request: HookRequest }
  | { kind: "notice"; notice: HookNoticeItem }
  | { kind: "state"; session: HookSession };

export interface HookVisibility {
  hooksOn: boolean;
  codexApprovals: boolean;
  windowHidden: boolean;
  screenHide: boolean;
  focusLine: boolean;
  fullscreen: boolean;
  presenting: boolean;
  screenSharing: boolean;
  locked: boolean;
}

function isInvisibleOrControl(code: number): boolean {
  return (
    code < 0x20 ||
    code === 0x7f ||
    (code >= 0x80 && code <= 0x9f) ||
    code === 0x061c ||
    (code >= 0x200b && code <= 0x200f) ||
    code === 0x2028 ||
    code === 0x2029 ||
    (code >= 0x202a && code <= 0x202e) ||
    code === 0x2060 ||
    (code >= 0x2066 && code <= 0x2069) ||
    code === 0xfeff
  );
}

/** Strips ASCII/C1 control chars, zero-width chars, line separators, and bidi override chars. */
export function cleanHookText(value: unknown, multiline = false): string {
  if (typeof value !== "string") return "";
  let out = "";
  for (const ch of value) {
    const code = ch.codePointAt(0)!;
    if (ch === "\t" || (ch === "\n" && !multiline)) {
      out += " ";
    } else if (ch === "\n" && multiline) {
      out += ch;
    } else if (isInvisibleOrControl(code)) {
      continue;
    } else {
      out += ch;
    }
  }
  return out.trim();
}

/** Reveals control, zero-width, line-separator, and bidi characters in key fields instead of silently dropping them. */
export function formatHookKeyText(value: unknown, multiline = false): string {
  if (typeof value !== "string") return "";
  let out = "";
  for (const ch of value) {
    const code = ch.codePointAt(0)!;
    if (ch === "\n" && multiline) {
      out += "\n";
    } else if (ch === "\n") {
      out += "␊";
    } else if (ch === "\r") {
      out += "␍";
    } else if (ch === "\t") {
      out += "␉";
    } else if (code === 0x1b) {
      out += "␛";
    } else if (code === 0x00) {
      out += "␀";
    } else if (isInvisibleOrControl(code)) {
      out += `\\u{${code.toString(16).toUpperCase().padStart(4, "0")}}`;
    } else {
      out += ch;
    }
  }
  return out;
}

const optText = (v: unknown, multiline = false): string | null => {
  const s = cleanHookText(v, multiline);
  return s ? s : null;
};

const optKeyText = (v: unknown, multiline = false): string | null => {
  if (typeof v !== "string" || !v.trim()) return null;
  return formatHookKeyText(v, multiline);
};

const isObj = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null && !Array.isArray(v);

export function parseHookEvent(raw: HookIn): ParsedHook | null {
  if (!isObj(raw.event)) return null;
  const e = raw.event;
  const kind = optText(e.kind);
  if (!kind) return null;
  const sessionId = optText(e.sessionId);
  const cwd = optText(e.cwd);
  const agent = cleanHookText(raw.agent) || "claude-code";

  if (kind === "approval") {
    const tool = optKeyText(e.tool)?.trim();
    if (!tool) return null;
    const shortened = e.shortened === true;
    const paths = Array.isArray(e.paths)
      ? e.paths.map((p) => (typeof p === "string" && p.trim() ? formatHookKeyText(p).trim() : "")).filter(Boolean)
      : [];
    const suggestions: HookSuggestion[] =
      !shortened && Array.isArray(e.suggestions)
        ? e.suggestions
            .filter(isObj)
            .map((s) => ({ id: cleanHookText(s.id), label: formatHookKeyText(s.label).trim() || "Always allow" }))
            .filter((s) => s.id.length > 0)
        : [];
    return {
      kind: "request",
      request: {
        kind: "approval",
        id: raw.id,
        agent,
        at: raw.at,
        sessionId,
        cwd,
        tool,
        command: optKeyText(e.command, true),
        paths,
        preview: optText(e.preview, true),
        shortened,
        suggestions,
      },
    };
  }

  if (kind === "question") {
    if (!Array.isArray(e.questions) || e.questions.length === 0) return null;
    const questions: HookQuestionItem[] = [];
    for (const q of e.questions) {
      if (!isObj(q)) return null;
      const question = optKeyText(q.question, true);
      if (!question) return null;
      const options: HookQuestionOption[] = Array.isArray(q.options)
        ? q.options
            .filter(isObj)
            .filter((o) => typeof o.label === "string" && o.label.trim().length > 0)
            .map((o) => ({
              value: o.label as string,
              label: formatHookKeyText(o.label),
              description: optText(o.description, true),
            }))
        : [];
      questions.push({
        question,
        header: optText(q.header),
        multiSelect: q.multiSelect === true,
        options,
      });
    }
    return {
      kind: "request",
      request: {
        kind: "question",
        id: raw.id,
        agent,
        at: raw.at,
        sessionId,
        cwd,
        tool: optKeyText(e.tool)?.trim() ?? "AskUserQuestion",
        questions,
        shortened: e.shortened === true,
      },
    };
  }

  if (kind === "notice" || kind === "notice_only") {
    const title = optText(e.title) ?? "Claude Code";
    const body = cleanHookText(e.body, true);
    const eventName = optText(e.event) ?? kind;
    return {
      kind: "notice",
      notice: {
        kind,
        id: `${raw.agent}:${raw.at}:${eventName}:${raw.id}`,
        agent,
        at: raw.at,
        eventName,
        notificationType: optText(e.notificationType),
        sessionId,
        cwd,
        tool: optText(e.tool),
        title,
        body,
      },
    };
  }

  if (kind === "state" && sessionId) {
    const phase = optText(e.phase);
    if (phase !== "idle" && phase !== "working" && phase !== "waiting" && phase !== "done" && phase !== "stopped") return null;
    return {
      kind: "state",
      session: {
        sessionId,
        agent,
        cwd,
        phase,
        tool: optText(e.tool),
        startedAt: raw.at,
        updatedAt: raw.at,
      },
    };
  }

  return null;
}

/** Whether a newly arrived hook request can be shown on the notch right now. */
export function canShowHookRequest(ctx: HookVisibility): boolean {
  return ctx.hooksOn && !ctx.windowHidden && !ctx.screenHide && !ctx.focusLine && !ctx.fullscreen && !ctx.presenting && !ctx.screenSharing && !ctx.locked;
}

/** Whether a specific hook request (e.g. Codex approval gated by `codexApprovals`) can be shown on the notch. */
export function canShowHookRequestFor(ctx: HookVisibility, req: Pick<HookRequest, "agent" | "kind">): boolean {
  if (!canShowHookRequest(ctx)) return false;
  if (req.agent === "codex" && req.kind === "approval" && !ctx.codexApprovals) return false;
  return true;
}

/** Whether an already-displayed hook request must be handed back to the agent at once. */
export function shouldHandBackHook(ctx: HookVisibility): boolean {
  return !canShowHookRequest(ctx);
}

/** Whether a transient hook notice (`hookPop`) must be hidden or dismissed. */
export function shouldDismissHookPop(ctx: HookVisibility): boolean {
  return !canShowHookRequest(ctx);
}

export function addHookRequest(list: HookRequest[], req: HookRequest): HookRequest[] {
  return [...list.filter((x) => x.id !== req.id), req].sort((a, b) => a.id - b.id);
}

export function removeHookRequest(list: HookRequest[], id: number): HookRequest[] {
  return list.filter((x) => x.id !== id);
}

export function applyHookSession(list: HookSession[], next: HookSession, pendingRequests: HookRequest[] = []): HookSession[] {
  if (next.phase === "stopped") return list.filter((s) => s.sessionId !== next.sessionId);
  const prev = list.find((s) => s.sessionId === next.sessionId);
  const hasPending = pendingRequests.some((r) => r.sessionId === next.sessionId);
  const merged: HookSession = {
    ...next,
    startedAt: prev?.startedAt ?? next.startedAt,
    phase: next.phase !== "waiting" && hasPending ? "waiting" : next.phase,
    tool: next.phase !== "waiting" && hasPending && prev?.phase === "waiting" ? prev.tool : next.tool,
  };
  return [merged, ...list.filter((s) => s.sessionId !== next.sessionId)].slice(0, 20);
}

/** Transitions a waiting session back to working once its last pending hook request is answered or closed. */
export function clearSessionWaiting(
  sessions: HookSession[],
  requests: HookRequest[],
  sessionId: string | null,
  now: number,
): HookSession[] {
  if (!sessionId || requests.some((r) => r.sessionId === sessionId)) return sessions;
  return sessions.map((s) =>
    s.sessionId === sessionId && s.phase === "waiting" ? { ...s, phase: "working", tool: null, updatedAt: now } : s,
  );
}

/** Drops stale sessions (e.g. crashed CLI without SessionEnd) unless they still have a pending request. */
export function pruneStaleHookSessions(
  sessions: HookSession[],
  requests: HookRequest[],
  now: number,
  maxAgeMs = 30 * 60_000,
): HookSession[] {
  return sessions.filter((s) => now - s.updatedAt <= maxAgeMs || requests.some((r) => r.sessionId === s.sessionId));
}

/** Suppresses redundant permission-prompt Notification popups when an interactive request is already queued. */
export function shouldSuppressHookNotice(notice: HookNoticeItem, requests: HookRequest[]): boolean {
  if (notice.eventName !== "Notification") return false;
  const isPerm = notice.notificationType === "permission_prompt" || /needs your permission/i.test(notice.body);
  if (!isPerm) return false;
  return requests.some((r) => !notice.sessionId || r.sessionId === notice.sessionId);
}

/** Computes which requests to hand back when visibility/privacy rules change. */
export function collectHandBackIds(ctx: HookVisibility, requests: HookRequest[]): { clearAll: boolean; handBackIds: number[] } {
  if (!ctx.hooksOn) return { clearAll: true, handBackIds: [] };
  return { clearAll: false, handBackIds: requests.filter((r) => !canShowHookRequestFor(ctx, r)).map((r) => r.id) };
}
