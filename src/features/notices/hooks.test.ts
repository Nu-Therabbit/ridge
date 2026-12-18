import { test } from "node:test";
import assert from "node:assert/strict";
import {
  addHookRequest,
  applyHookSession,
  canShowHookRequest,
  cleanHookText,
  clearSessionWaiting,
  parseHookEvent,
  removeHookRequest,
  shouldHandBackHook,
  type HookVisibility,
} from "./hooks.ts";

const clearCtx: HookVisibility = {
  hooksOn: true,
  windowHidden: false,
  screenHide: false,
  focusLine: false,
  fullscreen: false,
  presenting: false,
  screenSharing: false,
  locked: false,
};

test("cleanHookText strips control and bidi override characters", () => {
  assert.equal(cleanHookText("  hi\x07\u202Eworld\nline2  ", false), "hiworld line2");
  assert.equal(cleanHookText("line1\nline2\u2066\x00", true), "line1\nline2");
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
    assert.equal(parsed.request.tool, "Write");
    assert.deepEqual(parsed.request.paths, ["C:\\a.txt"]);
    assert.equal(parsed.request.shortened, true);
    assert.deepEqual(parsed.request.suggestions, []);
  }
});

test("visibility and hand-back rules cover lock, screen sharing, fullscreen, hidden, and hooks off", () => {
  assert.equal(canShowHookRequest(clearCtx), true);
  assert.equal(shouldHandBackHook(clearCtx), false);

  for (const key of ["windowHidden", "screenHide", "focusLine", "fullscreen", "presenting", "screenSharing", "locked"] as const) {
    assert.equal(canShowHookRequest({ ...clearCtx, [key]: true }), false, key);
  }
  assert.equal(canShowHookRequest({ ...clearCtx, hooksOn: false }), false);

  for (const key of ["presenting", "screenSharing", "locked"] as const) {
    assert.equal(shouldHandBackHook({ ...clearCtx, [key]: true }), true, key);
  }
  assert.equal(shouldHandBackHook({ ...clearCtx, hooksOn: false }), true);
});

test("hook request queue and session state updates", () => {
  const r1 = parseHookEvent({ id: 2, agent: "claude-code", at: 20, event: { kind: "approval", tool: "Bash", command: "ls" } });
  const r2 = parseHookEvent({ id: 1, agent: "claude-code", at: 10, event: { kind: "approval", tool: "Read" } });
  assert.ok(r1?.kind === "request" && r2?.kind === "request");
  const q = addHookRequest(addHookRequest([], r1.request), r2.request);
  assert.deepEqual(q.map((x) => x.id), [1, 2]);
  assert.deepEqual(removeHookRequest(q, 1).map((x) => x.id), [2]);

  const s1 = applyHookSession([], { sessionId: "s1", agent: "claude-code", cwd: "E:\\Dev", phase: "working", tool: "Bash", updatedAt: 1 });
  assert.equal(s1.length, 1);
  const s2 = applyHookSession(s1, { sessionId: "s1", agent: "claude-code", cwd: "E:\\Dev", phase: "stopped", tool: null, updatedAt: 2 });
  assert.equal(s2.length, 0);
});

test("clearSessionWaiting transitions waiting session to working only when no requests remain", () => {
  const r1 = parseHookEvent({ id: 1, agent: "claude-code", at: 10, event: { kind: "approval", sessionId: "s1", tool: "Bash" } });
  const r2 = parseHookEvent({ id: 2, agent: "claude-code", at: 20, event: { kind: "approval", sessionId: "s1", tool: "Read" } });
  assert.ok(r1?.kind === "request" && r2?.kind === "request");

  const sessions = applyHookSession(
    applyHookSession([], { sessionId: "s1", agent: "claude-code", cwd: null, phase: "waiting", tool: "Bash", updatedAt: 10 }),
    { sessionId: "s2", agent: "claude-code", cwd: null, phase: "done", tool: null, updatedAt: 11 },
  );

  // Still has a pending request for s1 -> remains waiting.
  const kept = clearSessionWaiting(sessions, [r2.request], "s1", 30);
  assert.equal(kept.find((s) => s.sessionId === "s1")?.phase, "waiting");

  // No pending requests left for s1 -> becomes working with tool: null.
  const cleared = clearSessionWaiting(sessions, [], "s1", 40);
  const s1 = cleared.find((s) => s.sessionId === "s1");
  assert.equal(s1?.phase, "working");
  assert.equal(s1?.tool, null);
  assert.equal(s1?.updatedAt, 40);

  // Non-waiting session s2 is untouched.
  const untouched = clearSessionWaiting(cleared, [], "s2", 50);
  assert.equal(untouched.find((s) => s.sessionId === "s2")?.phase, "done");
});
