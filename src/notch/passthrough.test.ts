import assert from "node:assert/strict";
import test from "node:test";
import {
  effectivePassthrough,
  hitTestConfig,
  holdKeyClashes,
  holdKeyLabel,
  isAllowedHoldKey,
  normalizePassthrough,
  onRuleChange,
  panelTakesKeyboard,
  PASSTHROUGH_DEFAULTS,
  togglePassthrough,
} from "./passthrough.ts";

test("normalizePassthrough repairs bad values and validates holdKey", () => {
  assert.deepEqual(normalizePassthrough(null), PASSTHROUGH_DEFAULTS);
  assert.deepEqual(
    normalizePassthrough({ enabled: true, holdKey: "KeyG", panelClicks: false, panelKeyboard: false }),
    { enabled: true, holdKey: "KeyG", panelClicks: false, panelKeyboard: false },
  );
  assert.equal(normalizePassthrough({ holdKey: "BogusKey" }).holdKey, "");
  assert.equal(isAllowedHoldKey("AltLeft"), true);
  assert.equal(isAllowedHoldKey("F12"), true);
  assert.equal(isAllowedHoldKey("Enter"), false);
  assert.equal(holdKeyLabel("KeyG"), "G");
  assert.equal(holdKeyLabel("AltLeft"), "Left Alt");
});

test("effectivePassthrough combines switch, window rule, rule override, and held key", () => {
  assert.equal(effectivePassthrough({ userOn: false, ruleActive: false, ruleOverride: false, heldKey: false }), false);
  assert.equal(effectivePassthrough({ userOn: true, ruleActive: false, ruleOverride: false, heldKey: false }), true);
  assert.equal(effectivePassthrough({ userOn: false, ruleActive: true, ruleOverride: false, heldKey: false }), true);
  assert.equal(effectivePassthrough({ userOn: false, ruleActive: true, ruleOverride: true, heldKey: false }), false);
  assert.equal(effectivePassthrough({ userOn: false, ruleActive: false, ruleOverride: false, heldKey: true }), true);
  // Held key still activates pass-through even if rule was overridden
  assert.equal(effectivePassthrough({ userOn: false, ruleActive: true, ruleOverride: true, heldKey: true }), true);
});

test("window rule restores user's own choice when rule stops applying", () => {
  // User had switch OFF; rule turns on -> active
  let userOn = false;
  let ruleOverride = false;
  assert.equal(effectivePassthrough({ userOn, ruleActive: true, ruleOverride, heldKey: false }), true);

  // User manually toggles off during the rule -> overridden, userOn stays false
  ({ userOn, ruleOverride } = togglePassthrough({ userOn, ruleActive: true, ruleOverride }));
  assert.equal(userOn, false);
  assert.equal(ruleOverride, true);
  assert.equal(effectivePassthrough({ userOn, ruleActive: true, ruleOverride, heldKey: false }), false);

  // Rule stops applying -> override clears, user's OFF choice is restored
  ruleOverride = onRuleChange(true, false, ruleOverride);
  assert.equal(ruleOverride, false);
  assert.equal(effectivePassthrough({ userOn, ruleActive: false, ruleOverride, heldKey: false }), false);

  // User had switch ON; rule starts and then stops -> user's ON choice remains
  userOn = true;
  assert.equal(effectivePassthrough({ userOn, ruleActive: true, ruleOverride: false, heldKey: false }), true);
  ruleOverride = onRuleChange(true, false, false);
  assert.equal(effectivePassthrough({ userOn, ruleActive: false, ruleOverride, heldKey: false }), true);

  // Switch AND rule both active -> single toggle turns pass-through OFF immediately
  ({ userOn, ruleOverride } = togglePassthrough({ userOn: true, ruleActive: true, ruleOverride: false }));
  assert.equal(userOn, false);
  assert.equal(ruleOverride, true);
  assert.equal(effectivePassthrough({ userOn, ruleActive: true, ruleOverride, heldKey: false }), false);
  // When rule stops afterwards, user's OFF choice remains
  ruleOverride = onRuleChange(true, false, ruleOverride);
  assert.equal(effectivePassthrough({ userOn, ruleActive: false, ruleOverride, heldKey: false }), false);
});

test("hitTestConfig ignores triple-click exit during pass-through and honors Focus mode otherwise", () => {
  // Focus mode without pass-through: active when no notice, tripleClickExit = true
  assert.deepEqual(
    hitTestConfig({ passthroughOn: false, focus: true, noticeTime: false, panelOpen: false, panelByShortcut: false, panelClicks: true }),
    { active: true, tripleClickExit: true },
  );
  assert.deepEqual(
    hitTestConfig({ passthroughOn: false, focus: true, noticeTime: true, panelOpen: false, panelByShortcut: false, panelClicks: true }),
    { active: false, tripleClickExit: true },
  );

  // Pass-through + Focus mode: tripleClickExit MUST be false, even with a notice showing
  assert.deepEqual(
    hitTestConfig({ passthroughOn: true, focus: true, noticeTime: true, panelOpen: false, panelByShortcut: false, panelClicks: true }),
    { active: true, tripleClickExit: false },
  );

  // Shortcut-opened panel with panelClicks enabled allows clicks on the open panel
  assert.deepEqual(
    hitTestConfig({ passthroughOn: true, focus: false, noticeTime: false, panelOpen: true, panelByShortcut: true, panelClicks: true }),
    { active: false, tripleClickExit: false },
  );
  // Shortcut-opened panel with panelClicks disabled stays click-through
  assert.deepEqual(
    hitTestConfig({ passthroughOn: true, focus: false, noticeTime: false, panelOpen: true, panelByShortcut: true, panelClicks: false }),
    { active: true, tripleClickExit: false },
  );
  // Non-shortcut open while pass-through is on stays click-through
  assert.deepEqual(
    hitTestConfig({ passthroughOn: true, focus: false, noticeTime: false, panelOpen: true, panelByShortcut: false, panelClicks: true }),
    { active: true, tripleClickExit: false },
  );
});

test("panelTakesKeyboard respects panelKeyboard option when pass-through is active", () => {
  assert.equal(panelTakesKeyboard(false, false), true);
  assert.equal(panelTakesKeyboard(true, true), true);
  assert.equal(panelTakesKeyboard(true, false), false);
});

test("holdKeyClashes detects bare global shortcuts that overlap with holdKey", () => {
  assert.deepEqual(
    holdKeyClashes("F9", { open: "Ctrl+Alt+Space", hide: "F9", mic: "F10" }, [["timer", "F9"]]),
    ["hide", "tool:timer"],
  );
  assert.deepEqual(holdKeyClashes("", { hide: "F9" }), []);
});
