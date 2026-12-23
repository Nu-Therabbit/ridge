import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { isSessionUuid } from "../agents/sessions.ts";
import {
  addHookRequest,
  applyHookSession,
  canShowHookRequest,
  canShowHookRequestFor,
  cleanHookText,
  clearSessionWaiting,
  collectHandBackIds,
  formatHookKeyText,
  formatHookPath,
  parseHookEvent,
  pruneStaleHookSessions,
  removeHookRequest,
  shouldDismissHookPop,
  shouldSuppressHookNotice,
  type HookVisibility,
} from "./hooks.ts";

const clearCtx: HookVisibility = {
  hooksOn: true,
  codexApprovals: false,
  windowHidden: false,
  screenHide: false,
  focusLine: false,
  passthrough: false,
  fullscreen: false,
  presenting: false,
  screenSharing: false,
  locked: false,
};

test("cleanHookText strips control, zero-width, line separator, and bidi override characters", () => {
  assert.equal(cleanHookText("  hi\x07\u202Eworld\nline2  ", false), "hiworld line2");
  assert.equal(cleanHookText("line1\nline2\u2066\x00\u200B\uFEFF\u061C\u2028\x85", true), "line1\nline2");
});

test("formatHookKeyText and parseHookEvent reveal invisible/control characters in key fields", () => {
  assert.equal(formatHookKeyText("echo \x1b[31mhi\r\u200B\u202E", true), "echo ␛[31mhi␍\\u{200B}\\u{202E}");
  const parsed = parseHookEvent({
    id: 4,
    agent: "claude-code",
    at: 200,
    event: {
      kind: "question",
      questions: [{ question: "Run\u2028now?", options: [{ label: "Yes\u200B" }] }],
    },
  });
  assert.equal(parsed?.kind, "request");
  if (parsed?.kind === "request" && parsed.request.kind === "question") {
    assert.equal(parsed.request.questions[0].question, "Run\\u{2028}now?");
    assert.equal(parsed.request.questions[0].options[0].label, "Yes\\u{200B}");
    assert.equal(parsed.request.questions[0].options[0].value, "Yes\u200B");
  }
});

test("everything unseen in approval text shows as its code", () => {
  assert.equal(formatHookKeyText("a\u00ADb\u3164c\u{E0041}d\u2800e\u00A0f\u3000g h"), "a\\u{00AD}b\\u{3164}c\\u{E0041}d\\u{2800}e\\u{00A0}f\\u{3000}g h");
  // An emoji's own variation selector is no secret; one anywhere else is.
  assert.equal(formatHookKeyText("\u26A0\uFE0F a\uFE0F"), "\u26A0\uFE0F a\\u{FE0F}");
  assert.equal(formatHookKeyText("สวัสดี ครับ café"), "สวัสดี ครับ café");
  assert.equal(formatHookKeyText("a\tb\r\nc\rd", true, true), "a\tb\nc␍d");
  assert.equal(formatHookKeyText("a\tb\r\nc", true), "a␉b␍\nc");
  assert.equal(cleanHookText("a\u00ADb\u3164 \u26A0\uFE0F"), "ab \u26A0\uFE0F");
});

test("the preview hides nothing and paths keep their role", () => {
  const parsed = parseHookEvent({
    id: 5,
    agent: "claude-code",
    at: 1,
    event: { kind: "approval", tool: "mcp__files__move", preview: "x\u200B\u202Ey", paths: ["", "C:\\a", "C:\\b", "C:\\c"], pathRoles: [null, "source", "destination", "other"] },
  });
  assert.ok(parsed?.kind === "request" && parsed.request.kind === "approval");
  assert.equal(parsed.request.preview, "x\\u{200B}\\u{202E}y");
  assert.deepEqual(parsed.request.paths, [{ path: "C:\\a", role: "source" }, { path: "C:\\b", role: "destination" }, { path: "C:\\c", role: null }]);
});

test("parseHookEvent sanitizes fields and strips suggestions when shortened", () => {
  const parsed = parseHookEvent({
    id: 3,
    agent: "claude-code",
    at: 100,
    event: {
      kind: "approval",
      tool: "Write\u202E",
      command: null,
      paths: ["C:\\a\x07.txt"],
      preview: "line1\nline2",
      shortened: true,
      suggestions: [{ id: "suggestion-0", label: "Always allow" }],
    },
  });
  assert.equal(parsed?.kind, "request");
  if (parsed?.kind === "request" && parsed.request.kind === "approval") {
    assert.equal(parsed.request.tool, "Write\\u{202E}");
    assert.deepEqual(parsed.request.paths, [{ path: "C:\\a\\u{0007}.txt", role: null }]);
    assert.equal(parsed.request.shortened, true);
    assert.deepEqual(parsed.request.suggestions, []);
  }
});

test("visibility and hand-back rules cover lock, screen sharing, fullscreen, hidden, and hooks off", () => {
  assert.equal(canShowHookRequest(clearCtx), true);
  assert.equal(shouldDismissHookPop(clearCtx), false);

  for (const key of ["windowHidden", "screenHide", "focusLine", "passthrough", "fullscreen", "presenting", "screenSharing", "locked"] as const) {
    assert.equal(canShowHookRequest({ ...clearCtx, [key]: true }), false, key);
    assert.equal(shouldDismissHookPop({ ...clearCtx, [key]: true }), true, key);
  }
  assert.equal(canShowHookRequest({ ...clearCtx, hooksOn: false }), false);
  assert.equal(shouldDismissHookPop({ ...clearCtx, hooksOn: false }), true);
});

test("hook request queue and session state updates", () => {
  const r1 = parseHookEvent({ id: 2, agent: "claude-code", at: 20, event: { kind: "approval", tool: "Bash", command: "ls" } });
  const r2 = parseHookEvent({ id: 1, agent: "claude-code", at: 10, event: { kind: "approval", tool: "Read" } });
  assert.ok(r1?.kind === "request" && r2?.kind === "request");
  const q = addHookRequest(addHookRequest([], r1.request), r2.request);
  assert.deepEqual(q.map((x) => x.id), [1, 2]);
  assert.deepEqual(removeHookRequest(q, 1).map((x) => x.id), [2]);

  const s1 = applyHookSession([], { sessionId: "s1", agent: "claude-code", cwd: "E:\\Dev", phase: "working", tool: "Bash", startedAt: 1, updatedAt: 1 });
  assert.equal(s1.length, 1);
  const s2 = applyHookSession(s1, { sessionId: "s1", agent: "claude-code", cwd: "E:\\Dev", phase: "stopped", tool: null, startedAt: 2, updatedAt: 2 });
  assert.equal(s2.length, 0);
});

test("clearSessionWaiting transitions waiting session to working only when no requests remain", () => {
  const r1 = parseHookEvent({ id: 1, agent: "claude-code", at: 10, event: { kind: "approval", sessionId: "s1", tool: "Bash" } });
  const r2 = parseHookEvent({ id: 2, agent: "claude-code", at: 20, event: { kind: "approval", sessionId: "s1", tool: "Read" } });
  assert.ok(r1?.kind === "request" && r2?.kind === "request");

  const sessions = applyHookSession(
    applyHookSession([], { sessionId: "s1", agent: "claude-code", cwd: null, phase: "waiting", tool: "Bash", startedAt: 10, updatedAt: 10 }),
    { sessionId: "s2", agent: "claude-code", cwd: null, phase: "done", tool: null, startedAt: 11, updatedAt: 11 },
  );

  // Still has a pending request for s1 -> remains waiting.
  const kept = clearSessionWaiting(sessions, [r2.request], "s1", 30);
  assert.equal(kept.find((s) => s.sessionId === "s1")?.phase, "waiting");

  // No pending requests left for s1 -> becomes working with tool: null.
  const cleared = clearSessionWaiting(sessions, [], "s1", 40);
  const s1 = cleared.find((s) => s.sessionId === "s1");
  assert.equal(s1?.phase, "working");
  assert.equal(s1?.tool, null);
  assert.equal(s1?.startedAt, 10);
  assert.equal(s1?.updatedAt, 40);

  // Non-waiting session s2 is untouched.
  const untouched = clearSessionWaiting(cleared, [], "s2", 50);
  assert.equal(untouched.find((s) => s.sessionId === "s2")?.phase, "done");
});

test("applyHookSession keeps waiting phase while request is pending, prunes stale sessions, suppresses permission popups, and collects hand-back ids", () => {
  const r1 = parseHookEvent({ id: 1, agent: "claude-code", at: 10, event: { kind: "approval", sessionId: "s1", tool: "Bash" } });
  assert.ok(r1?.kind === "request");

  const waiting = applyHookSession([], { sessionId: "s1", agent: "claude-code", cwd: null, phase: "waiting", tool: "Bash", startedAt: 10, updatedAt: 10 }, [r1.request]);
  const afterPreTool = applyHookSession(waiting, { sessionId: "s1", agent: "claude-code", cwd: null, phase: "working", tool: "Read", startedAt: 20, updatedAt: 20 }, [r1.request]);
  assert.equal(afterPreTool[0].phase, "waiting");
  assert.equal(afterPreTool[0].tool, "Bash");
  assert.equal(afterPreTool[0].startedAt, 10);

  const stale = applyHookSession(afterPreTool, { sessionId: "s2", agent: "claude-code", cwd: null, phase: "done", tool: null, startedAt: 1, updatedAt: 1 });
  const pruned = pruneStaleHookSessions(stale, [r1.request], 40 * 60_000, 30 * 60_000);
  assert.deepEqual(pruned.map((s) => s.sessionId), ["s1"]);

  const permNotice = parseHookEvent({
    id: 0,
    agent: "claude-code",
    at: 30,
    event: { kind: "notice", event: "Notification", notificationType: "permission_prompt", sessionId: "s1", title: "Claude Code", body: "Claude needs your permission to use Bash" },
  });
  assert.ok(permNotice?.kind === "notice");
  assert.equal(shouldSuppressHookNotice(permNotice.notice, [r1.request]), true);
  assert.equal(shouldSuppressHookNotice(permNotice.notice, []), false);

  assert.deepEqual(collectHandBackIds({ ...clearCtx, locked: true }, [r1.request]), { clearAll: false, handBackIds: [1] });
  assert.deepEqual(collectHandBackIds({ ...clearCtx, windowHidden: true }, [r1.request]), { clearAll: false, handBackIds: [1] });
  assert.deepEqual(collectHandBackIds({ ...clearCtx, hooksOn: false }, [r1.request]), { clearAll: true, handBackIds: [] });

  // Codex approvals are blocked and handed back unless codexApprovals is enabled.
  const codexReq = parseHookEvent({ id: 9, agent: "codex", at: 30, event: { kind: "approval", tool: "Bash", command: "ls" } });
  assert.ok(codexReq?.kind === "request");
  assert.equal(canShowHookRequestFor(clearCtx, codexReq.request), false);
  assert.equal(canShowHookRequestFor(clearCtx, r1.request), true);
  assert.equal(canShowHookRequestFor({ ...clearCtx, codexApprovals: true }, codexReq.request), true);
  assert.deepEqual(collectHandBackIds(clearCtx, [r1.request, codexReq.request]), { clearAll: false, handBackIds: [9] });
  assert.deepEqual(collectHandBackIds({ ...clearCtx, codexApprovals: true }, [r1.request, codexReq.request]), { clearAll: false, handBackIds: [] });

  const storeSrc = readFileSync(new URL("./hooksStore.ts", import.meta.url), "utf8");
  assert.match(storeSrc, /windowShell\.onHidden\(\(hidden\) => \{\s*windowHidden = hidden;\s*enforceHandBack\(\);/);
  assert.ok(storeSrc.includes("screen.subscribe(enforceHandBack)"));
  assert.ok(storeSrc.includes("focusMode.subscribe(enforceHandBack)"));
  assert.ok(storeSrc.includes("shouldDismissHookPop(ctx)"));

  const colSrc = readFileSync(new URL("../../notch/row/CompactColumn.tsx", import.meta.url), "utf8");
  assert.ok(colSrc.includes('kind === "hookPop"') && colSrc.includes("hookPopColumn("));

  assert.equal(isSessionUuid("550e8400-e29b-41d4-a716-446655440000"), true);
  assert.equal(isSessionUuid("x & calc"), false);
});

test("spaces at the ends of a path show", () => {
  assert.equal(formatHookPath(" C:\\a b\u00A0"), "␠C:\\a b\\u{00A0}");
  assert.equal(formatHookPath("\u3000/etc/x  "), "\\u{3000}/etc/x␠␠");
  assert.equal(formatHookPath("C:\\a b"), "C:\\a b");
});
