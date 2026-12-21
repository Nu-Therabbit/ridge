import { test } from "node:test";
import assert from "node:assert/strict";
import { gamingKeepsVisible, gamingLive, normalizeGamingMonitor } from "./gamingRules.ts";

test("gaming mode chooses fullscreen screen, other screen, or both in multi-monitor setups", () => {
  assert.equal(normalizeGamingMonitor("other"), "other");
  assert.equal(normalizeGamingMonitor("both"), "both");
  assert.equal(normalizeGamingMonitor("fullscreen"), "fullscreen");
  assert.equal(normalizeGamingMonitor(undefined), "fullscreen");
  assert.equal(normalizeGamingMonitor("bogus"), "fullscreen");

  // Always off or always on regardless of monitor target.
  assert.equal(gamingLive("off", true, "both", true), false);
  assert.equal(gamingLive("on", false, "fullscreen", false), true);

  // Fullscreen screen only (default): only active on the screen that has the fullscreen app.
  assert.equal(gamingLive("fullscreen", true, "fullscreen", true), true);
  assert.equal(gamingLive("fullscreen", false, "fullscreen", true), false);

  // Other screen only: active when another monitor has a fullscreen app, hidden on the fullscreen monitor itself.
  assert.equal(gamingLive("fullscreen", false, "other", true), true);
  assert.equal(gamingLive("fullscreen", true, "other", true), false);
  assert.equal(gamingLive("fullscreen", false, "other", false), false);

  // Both screens: active whenever any monitor has a fullscreen app.
  assert.equal(gamingLive("fullscreen", true, "both", true), true);
  assert.equal(gamingLive("fullscreen", false, "both", true), true);
  assert.equal(gamingLive("fullscreen", false, "both", false), false);

  // Full-screen visibility override hands the game screen back to window rules when set to "other".
  assert.equal(gamingKeepsVisible("off", "fullscreen"), false);
  assert.equal(gamingKeepsVisible("on", "other"), true);
  assert.equal(gamingKeepsVisible("fullscreen", "fullscreen"), true);
  assert.equal(gamingKeepsVisible("fullscreen", "both"), true);
  assert.equal(gamingKeepsVisible("fullscreen", "other"), false);
});
