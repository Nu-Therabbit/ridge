import { test } from "node:test";
import assert from "node:assert/strict";
import { asProvider, hostList, moveProvider, newProvider, normalizeCustomProviders, removeProvider, renameProvider, reorderProviders, type CustomProvider } from "./model.ts";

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

const mk = (id: string, name: string): CustomProvider => ({ id, name, script: "function fetchUsage() {}", site: `https://${id}.example.com`, hosts: [], allowLocal: false });

test("several valid providers keep their order while duplicates and invalid entries are dropped", () => {
  const out = normalizeCustomProviders([
    { id: "p1", name: "First", script: "a", site: "https://a.test", approved: true, memory: { n: 1 } },
    { id: "bad!" },
    { id: "p2", name: "Second", script: "b", site: "https://b.test", hosts: ["cdn.b.test"], allowLocal: true },
    { id: "p1", name: "Duplicate" },
  ]);
  assert.deepEqual(out, [
    { id: "p1", name: "First", script: "a", site: "https://a.test", hosts: [], allowLocal: false },
    { id: "p2", name: "Second", script: "b", site: "https://b.test", hosts: ["cdn.b.test"], allowLocal: true },
  ]);
});

test("providers can be renamed, moved, reordered and removed without losing or mixing entries", () => {
  const list = [mk("p1", "One"), mk("p2", "Two"), mk("p3", "Three")];

  const renamed = renameProvider(list, "p2", `  ${"x".repeat(50)}  `);
  assert.equal(renamed[1].name, "x".repeat(32));
  assert.equal(renamed[0].name, "One");

  assert.deepEqual(moveProvider(list, "p1", -1).map((p) => p.id), ["p1", "p2", "p3"]);
  assert.deepEqual(moveProvider(list, "p3", 1).map((p) => p.id), ["p1", "p2", "p3"]);
  assert.deepEqual(moveProvider(list, "p2", -1).map((p) => p.id), ["p2", "p1", "p3"]);
  assert.deepEqual(moveProvider(list, "missing", 1).map((p) => p.id), ["p1", "p2", "p3"]);

  // Partial or stale ids never drop a provider.
  assert.deepEqual(reorderProviders(list, ["p3", "unknown", "p1"]).map((p) => p.id), ["p3", "p1", "p2"]);

  assert.deepEqual(removeProvider(list, "p2").map((p) => p.id), ["p1", "p3"]);
});
