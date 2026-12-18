import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const read = (path: string) => readFileSync(new URL(path, import.meta.url), "utf8").replace(/\r\n/g, "\n");
const registry = read("tabs.ts");

test("only the Overview's view is imported with the registry; every other tool and page loads when it opens", () => {
  assert.deepEqual([...registry.matchAll(/^import \{ (\w+View) \}/gm)].map((m) => m[1]), ["OverviewView"]);
  const drawn = [...registry.matchAll(/View: (\w+View)\b/g)].map((m) => m[1]);
  const lazy = [...registry.matchAll(/^const (\w+View) = lazy\(/gm)].map((m) => m[1]);
  assert.ok(lazy.length > 20);
  assert.deepEqual(drawn.filter((view) => view !== "OverviewView").sort(), [...lazy].sort());
});

test("every place a tool is drawn has a Suspense boundary around it", () => {
  for (const [file, places] of [["Notch.tsx", 1], ["../features/taskbar/window/ToolPanel.tsx", 2]] as const) {
    const src = read(file);
    assert.equal(src.match(/<tab\.View \/>/g)?.length, places, file);
    assert.equal(src.match(/<Suspense fallback=\{null\}>\n\s*<tab\.View \/>\n\s*<\/Suspense>/g)?.length, places, file);
  }
});
