import { test } from "node:test";
import assert from "node:assert/strict";
import { asProvider, hostList, newProvider, normalizeCustomProviders } from "./model.ts";

const item = (label: string, percent: number | null) => ({ label, percent, value: "", suffix: "", note: "", reset: "", resetsAt: null, windowSecs: null });

test("saved providers keep only their own fields, one per id", () => {
  const out = normalizeCustomProviders([
    { id: "abc", name: "  Mine  ", script: "s", site: "https://x.test", hosts: ["a.test", 3, " "], allowLocal: "yes", approved: true, memory: { token: "t" } },
    { id: "abc", name: "twice" },
    { id: "Not Valid" },
    null,
  ]);
  assert.deepEqual(out, [{ id: "abc", name: "Mine", script: "s", site: "https://x.test", hosts: ["a.test"], allowLocal: false }]);
  assert.deepEqual(normalizeCustomProviders(undefined), []);
});

test("a new provider has an id the backend and Credential Manager accept, and may reach nothing extra", () => {
  const p = newProvider("code", new Uint8Array([0, 25, 26, 35, 36, 255, 1, 2, 3, 4, 5, 6]));
  assert.match(p.id, /^[a-z0-9]{12}$/);
  assert.deepEqual([p.script, p.hosts, p.allowLocal], ["code", [], false]);
});

test("hosts are read from one field", () => {
  assert.deepEqual(hostList(" a.test, b.test  a.test,"), ["a.test", "b.test"]);
  assert.deepEqual(hostList(""), []);
});

test("items with a percentage are also limit windows, each with a kind of its own", () => {
  const p = asProvider("abc", { plan: "Pro", items: [item("Week", 40), item("Balance", null), item("Week", 90)], error: null, message: null, updatedAt: 7 });
  assert.equal(p.id, "custom:abc");
  assert.deepEqual(p.windows.map((w) => [w.kind, w.usedPercent]), [["item:Week", 40], ["item:Week (2)", 90]]);
  assert.equal(p.items?.length, 3);
});
