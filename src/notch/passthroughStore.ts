import { createStore } from "../lib/store";

/** Live state of the watched single hold key (from Rust `notch://passthrough-hold`). */
export const passthroughHeld = createStore(false);
/** Temporary override when the user toggles pass-through off while a window rule is active. */
export const passthroughRuleOverride = createStore(false);
/** Effective mouse pass-through state (switch, window rule, or held key). */
export const passthroughActive = createStore(false);
