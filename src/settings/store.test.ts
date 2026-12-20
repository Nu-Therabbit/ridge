// The settings as a start of the app loads them: store.ts reads what was saved and brings it up to date while the module itself is
// still loading, so a const or let it needs that is declared further down fails there, and the user is back on the defaults.
// Everything store.ts imports is the real one but the demo's storage, which only the browser demo uses; the hook also adds the ".ts"
// or "/index.ts" node needs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { registerHooks } from "node:module";

registerHooks({
  resolve(specifier, context, nextResolve) {
    if (specifier === "../dev/demoStorage") return { url: "data:text/javascript,", shortCircuit: true };
    if (specifier.startsWith(".")) {
      const file = [`${specifier}.ts`, `${specifier}/index.ts`].find((f) => existsSync(new URL(f, context.parentURL)));
      if (file) return nextResolve(file, context);
    }
    return nextResolve(specifier, context);
  },
});

/** What the last run of the app left in localStorage. */
const saved = new Map([["notch:settings", JSON.stringify({ openMode: "click", hoverDelay: "patient", tools: [{ id: "overview", enabled: true }], currency: { base: "EUR" } })]]);
Object.assign(globalThis, {
  localStorage: {
    getItem: (key: string) => saved.get(key) ?? null,
    setItem: (key: string, value: string) => void saved.set(key, value),
    removeItem: (key: string) => void saved.delete(key),
  },
});

const { settings } = await import("./store.ts");

test("saved settings survive a start: they are brought up to date, not set aside for the defaults", () => {
  const s = settings.get();
  assert.equal(saved.has("notch:settings.bad"), false);
  assert.equal(s.openMode, "click");
  assert.equal(s.hoverDelay, "patient");
  assert.equal(s.currency.base, "EUR");
  // Brought up to date: the tools this version has that the saved list did not.
  assert.ok(s.tools.length > 1);
});
