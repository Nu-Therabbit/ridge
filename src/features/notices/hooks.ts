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
  updatedAt: number;
}

export type ParsedHook =
  | { kind: "request"; request: HookRequest }
  | { kind: "notice"; notice: HookNoticeItem }
  | { kind: "state"; session: HookSession };

export interface HookVisibility {
  hooksOn: boolean;
  windowHidden: boolean;
  screenHide: boolean;
  focusLine: boolean;
  fullscreen: boolean;
  presenting: boolean;
  screenSharing: boolean;
  locked: boolean;
}

/** Strips ASCII control chars (keeping \n only when multiline) and Unicode bidi override chars. */
export function cleanHookText(value: unknown, multiline = false): string {
  if (typeof value !== "string") return "";
  let out = "";
  for (const ch of value) {
    const code = ch.codePointAt(0)!;
    if (ch === "\t" || (ch === "\n" && !multiline)) {
      out += " ";
    } else if (ch === "\n" && multiline) {
      out += ch;
    } else if (code < 0x20 || code === 0x7f) {
      continue;
    } else if ((code >= 0x202a && code <= 0x202e) || (code >= 0x2066 && code <= 0x2069)) {
      continue;
    } else {
      out += ch;
    }
  }
  return out.trim();
}

const optText = (v: unknown, multiline = false): string | null => {
  const s = cleanHookText(v, multiline);
  return s ? s : null;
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
    const tool = optText(e.tool);
    if (!tool) return null;
    const shortened = e.shortened === true;
    const paths = Array.isArray(e.paths) ? e.paths.map((p) => cleanHookText(p)).filter(Boolean) : [];
    const suggestions: HookSuggestion[] =
      !shortened && Array.isArray(e.suggestions)
        ? e.suggestions
            .filter(isObj)
            .map((s) => ({ id: cleanHookText(s.id), label: cleanHookText(s.label) || "Always allow" }))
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
        command: optText(e.command, true),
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
      const question = optText(q.question, true);
      if (!question) return null;
      const options: HookQuestionOption[] = Array.isArray(q.options)
        ? q.options
            .filter(isObj)
            .map((o) => ({ label: cleanHookText(o.label), description: optText(o.description, true) }))
            .filter((o) => o.label.length > 0)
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
        tool: optText(e.tool) ?? "AskUserQuestion",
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

/** Whether an already-displayed hook request must be handed back to the agent at once. */
export function shouldHandBackHook(ctx: HookVisibility): boolean {
  return !ctx.hooksOn || ctx.presenting || ctx.screenSharing || ctx.locked;
}

export function addHookRequest(list: HookRequest[], req: HookRequest): HookRequest[] {
  return [...list.filter((x) => x.id !== req.id), req].sort((a, b) => a.id - b.id);
}

export function removeHookRequest(list: HookRequest[], id: number): HookRequest[] {
  return list.filter((x) => x.id !== id);
}

export function applyHookSession(list: HookSession[], next: HookSession): HookSession[] {
  if (next.phase === "stopped") return list.filter((s) => s.sessionId !== next.sessionId);
  return [next, ...list.filter((s) => s.sessionId !== next.sessionId)].slice(0, 20);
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
