// Pure parsing, sanitization, visibility and session-tracking logic for agent hook events.
import type { HookIn } from "../../platform/services";

export interface HookSuggestion {
  id: string;
  label: string;
}

export interface HookPath {
  path: string;
  /** Which end of a move or copy it is, when the tool says so. */
  role: "source" | "destination" | null;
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
  paths: HookPath[];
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
  passthrough: boolean;
  fullscreen: boolean;
  presenting: boolean;
  screenSharing: boolean;
  locked: boolean;
}

// Control characters, everything Unicode says to draw as nothing (zero-width and direction marks, soft hyphens, tags, fillers),
// line separators, interlinear marks.
const UNSEEN = /[\p{Cc}\p{Default_Ignorable_Code_Point}\u2028\u2029\ufff9-\ufffb]/u;
// Blank, but not the space it looks like: the braille blank and every other space.
const FALSE_SPACE = /[\p{Zs}\u2800]/u;
const EMOJI = /\p{Extended_Pictographic}/u;

/** Leaves out what cannot be seen (except U+FE0F, which only makes an emoji colourful). For text nobody approves. */
export function cleanHookText(value: unknown, multiline = false): string {
  if (typeof value !== "string") return "";
  let out = "";
  for (const ch of value) {
    if (ch === "\t" || (ch === "\n" && !multiline)) {
      out += " ";
    } else if (ch === "\n" && multiline) {
      out += ch;
    } else if (UNSEEN.test(ch) && ch !== "\ufe0f") {
      continue;
    } else {
      out += ch;
    }
  }
  return out.trim();
}

/**
 * For text the user approves: what cannot be seen, or looks like a plain space and is none, shows as its code. `file` is for the
 * content of files, whose tabs and Windows line ends are layout.
 */
export function formatHookKeyText(value: unknown, multiline = false, file = false): string {
  if (typeof value !== "string") return "";
  if (file) value = value.replace(/\r\n/g, "\n");
  let out = "";
  let last = "";
  for (const ch of value as string) {
    const code = ch.codePointAt(0)!;
    if ((ch === "\n" && multiline) || (ch === "\t" && file) || (ch === "\ufe0f" && EMOJI.test(last))) {
      out += ch;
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
    } else if (ch !== " " && (UNSEEN.test(ch) || FALSE_SPACE.test(ch))) {
      out += `\\u{${code.toString(16).toUpperCase().padStart(4, "0")}}`;
    } else {
      out += ch;
    }
    last = ch;
  }
  return out;
}

/** A path the user approves: a space at either end belongs to it and shows. */
export const formatHookPath = (path: string): string => formatHookKeyText(path).replace(/^ +| +$/g, (s) => "␠".repeat(s.length));

const optText = (v: unknown, multiline = false): string | null => {
  const s = cleanHookText(v, multiline);
  return s ? s : null;
};

const optKeyText = (v: unknown, multiline = false, file = false): string | null => {
  if (typeof v !== "string" || !v.trim()) return null;
  return formatHookKeyText(v, multiline, file);
};

const isObj = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null && !Array.isArray(v);

export function parseHookEvent(raw: HookIn): ParsedHook | null {
  if (!isObj(raw.event)) return null;
  const e = raw.event;
  const kind = optText(e.kind);
  if (!kind) return null;
  const sessionId = optText(e.sessionId);
  const cwd = optKeyText(e.cwd);
  const agent = cleanHookText(raw.agent) || "claude-code";

  if (kind === "approval") {
    const tool = optKeyText(e.tool)?.trim();
    if (!tool) return null;
    const shortened = e.shortened === true;
    const roles: unknown[] = Array.isArray(e.pathRoles) ? e.pathRoles : [];
    const paths = (Array.isArray(e.paths) ? e.paths : []).flatMap((p, i): HookPath[] => {
      const role = roles[i];
      return typeof p === "string" && formatHookKeyText(p).trim() ? [{ path: formatHookPath(p), role: role === "source" || role === "destination" ? role : null }] : [];
    });
    const suggestions: HookSuggestion[] =
      !shortened && Array.isArray(e.suggestions)
        ? e.suggestions
            .filter(isObj)
            .map((s) => ({ id: cleanHookText(s.id), label: formatHookPath(typeof s.label === "string" ? s.label : "") || "Always allow" }))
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
        preview: optKeyText(e.preview, true, true),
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
              description: optKeyText(o.description, true, true),
            }))
        : [];
      questions.push({
        question,
        header: optKeyText(q.header),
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
  return ctx.hooksOn && !ctx.windowHidden && !ctx.screenHide && !ctx.focusLine && !ctx.passthrough && !ctx.fullscreen && !ctx.presenting && !ctx.screenSharing && !ctx.locked;
}

/** Whether a specific hook request (e.g. Codex approval gated by `codexApprovals`) can be shown on the notch. */
export function canShowHookRequestFor(ctx: HookVisibility, req: Pick<HookRequest, "agent" | "kind">): boolean {
  if (!canShowHookRequest(ctx)) return false;
  if (req.agent === "codex" && req.kind === "approval" && !ctx.codexApprovals) return false;
  return true;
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
