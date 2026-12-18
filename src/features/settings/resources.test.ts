import { test } from "node:test";
import assert from "node:assert/strict";
import { formatNow, resourceRows } from "./resources.ts";

test("the options that cost the most, each only where it exists", () => {
  assert.deepEqual(resourceRows({ barOffered: true, pomeloOffered: true }).map((r) => r.id), ["bar", "barGlass", "notchLive", "pomelo", "fps"]);
  // The Store build has no bar: its rows go with it.
  assert.deepEqual(resourceRows({ barOffered: false, pomeloOffered: true }).map((r) => r.id), ["notchLive", "pomelo", "fps"]);
  assert.deepEqual(resourceRows({ barOffered: true, pomeloOffered: false }).map((r) => r.id), ["bar", "barGlass", "notchLive", "fps"]);
});

test("every cost is an estimate or says it was not measured, never a bare number", () => {
  for (const row of resourceRows({ barOffered: true, pomeloOffered: true })) assert.match(row.cost, /^Etwa |nicht gemessen/, row.id);
});

test("the live figures read as Task Manager writes them", () => {
  const now = { ramMb: 261.6, cpuPercent: 3.04, gpuPercent: 0, crestMb: 85.2, webviewMb: 150.1, graphicsMb: 66.4, pomeloMb: 26.3 };
  assert.deepEqual(formatNow(now), { ram: "262 MB", cpu: "3.0 %", gpu: "0.0 %", crest: "85 MB", webview: "150 MB", graphics: "66 MB", pomelo: "26 MB" });
});
