export interface PassthroughSettings {
  enabled: boolean;
  /** Single DOM `KeyboardEvent.code` watched without registering a global hotkey (so games keep receiving it). */
  holdKey: string;
  /** Whether a panel opened by a shortcut still accepts pointer clicks while pass-through is on. */
  panelClicks: boolean;
  /** Whether a panel opened by a shortcut still takes keyboard focus while pass-through is on. */
  panelKeyboard: boolean;
}

export const PASSTHROUGH_DEFAULTS: PassthroughSettings = {
  enabled: false,
  holdKey: "",
  panelClicks: true,
  panelKeyboard: true,
};

const HOLD_KEY_NAMED = new Set([
  "AltLeft", "AltRight", "Alt",
  "ControlLeft", "ControlRight", "Ctrl", "Control",
  "ShiftLeft", "ShiftRight", "Shift",
  "MetaLeft", "MetaRight", "WinLeft", "WinRight",
  "Space", "Tab", "CapsLock", "Backquote",
  "Minus", "Equal", "BracketLeft", "BracketRight", "Backslash",
  "Semicolon", "Quote", "Comma", "Period", "Slash",
  "Insert", "Delete", "Home", "End", "PageUp", "PageDown",
  "Pause", "ScrollLock", "NumLock",
  "NumpadMultiply", "NumpadAdd", "NumpadSubtract", "NumpadDecimal", "NumpadDivide",
]);

/** Whether `code` is a single key supported by the native `GetAsyncKeyState` hold watcher. */
export function isAllowedHoldKey(code: string): boolean {
  const c = code.trim();
  if (!c) return false;
  if (/^Key[A-Z]$/.test(c) || /^Digit\d$/.test(c) || /^Numpad\d$/.test(c)) return true;
  if (/^F([1-9]|1\d|2[0-4])$/.test(c)) return true;
  return HOLD_KEY_NAMED.has(c);
}

/** Human-readable label for a single watched hold key code. */
export function holdKeyLabel(code: string): string {
  const c = code.trim();
  if (!c) return "";
  if (c.startsWith("Key")) return c.slice(3);
  if (c.startsWith("Digit")) return c.slice(5);
  if (c.startsWith("Numpad")) return `Num ${c.slice(6)}`;
  const map: Record<string, string> = {
    AltLeft: "Left Alt",
    AltRight: "Right Alt",
    ControlLeft: "Left Ctrl",
    ControlRight: "Right Ctrl",
    ShiftLeft: "Left Shift",
    ShiftRight: "Right Shift",
    MetaLeft: "Left Win",
    MetaRight: "Right Win",
    Backquote: "`",
    CapsLock: "Caps Lock",
    PageUp: "Page Up",
    PageDown: "Page Down",
    ScrollLock: "Scroll Lock",
    NumLock: "Num Lock",
  };
  return map[c] ?? c;
}

export function normalizePassthrough(saved: unknown): PassthroughSettings {
  const d = PASSTHROUGH_DEFAULTS;
  if (!saved || typeof saved !== "object") return { ...d };
  const s = saved as Partial<Record<keyof PassthroughSettings, unknown>>;
  const holdKey = typeof s.holdKey === "string" && isAllowedHoldKey(s.holdKey) ? s.holdKey.trim() : d.holdKey;
  return {
    enabled: typeof s.enabled === "boolean" ? s.enabled : d.enabled,
    holdKey,
    panelClicks: typeof s.panelClicks === "boolean" ? s.panelClicks : d.panelClicks,
    panelKeyboard: typeof s.panelKeyboard === "boolean" ? s.panelKeyboard : d.panelKeyboard,
  };
}

export interface PassthroughInputs {
  userOn: boolean;
  ruleActive: boolean;
  ruleOverride: boolean;
  heldKey: boolean;
}

/** Whether pass-through is effectively active right now. */
export function effectivePassthrough(i: PassthroughInputs): boolean {
  const ruleEffective = i.ruleActive && !i.ruleOverride;
  return i.userOn || ruleEffective || i.heldKey;
}

/**
 * Toggles pass-through from the user's shortcut or tray menu:
 * - If currently active (via switch, rule, or both), a single toggle turns pass-through OFF:
 *   clears `userOn` and sets `ruleOverride = ruleActive` so even switch + rule together turn off in one click.
 * - If currently overridden off under an active rule, restores the rule (`ruleOverride = false`).
 * - Otherwise turns `userOn = true`.
 */
export function togglePassthrough(s: { userOn: boolean; ruleActive: boolean; ruleOverride: boolean }): {
  userOn: boolean;
  ruleOverride: boolean;
} {
  const activeWithoutHold = s.userOn || (s.ruleActive && !s.ruleOverride);
  if (activeWithoutHold) {
    return { userOn: false, ruleOverride: s.ruleActive };
  }
  if (s.ruleActive && s.ruleOverride) {
    return { userOn: false, ruleOverride: false };
  }
  return { userOn: true, ruleOverride: false };
}

/** Clears the temporary rule override as soon as the window rule stops applying, restoring the user's own choice. */
export function onRuleChange(_prevRuleActive: boolean, nextRuleActive: boolean, ruleOverride: boolean): boolean {
  return nextRuleActive ? ruleOverride : false;
}

/** What the native hit-test poll needs for click-through and triple-click Focus exit. */
export function hitTestConfig(args: {
  passthroughOn: boolean;
  focus: boolean;
  noticeTime: boolean;
  panelOpen: boolean;
  panelByShortcut: boolean;
  panelClicks: boolean;
}): { active: boolean; tripleClickExit: boolean } {
  if (args.passthroughOn) {
    const allowPanel = args.panelOpen && args.panelByShortcut && args.panelClicks;
    return { active: !allowPanel, tripleClickExit: false };
  }
  if (args.focus) {
    return { active: !args.noticeTime, tripleClickExit: true };
  }
  return { active: false, tripleClickExit: false };
}

/** Whether a shortcut-opened panel may take keyboard focus. */
export function panelTakesKeyboard(passthroughOn: boolean, panelKeyboard: boolean): boolean {
  return !passthroughOn || panelKeyboard;
}

/** Returns any Ridge or tool shortcut ids whose normalized binding is the same bare key as `holdKey`. */
export function holdKeyClashes(
  holdKey: string,
  hotkeys: Record<string, string>,
  toolHotkeys: readonly [string, string][] = [],
): string[] {
  const target = holdKey.trim();
  if (!target) return [];
  const clashes: string[] = [];
  for (const [k, v] of Object.entries(hotkeys)) {
    if (v.trim() === target) clashes.push(k);
  }
  for (const [id, v] of toolHotkeys) {
    if (v.trim() === target) clashes.push(`tool:${id}`);
  }
  return clashes;
}
