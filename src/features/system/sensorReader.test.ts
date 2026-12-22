import assert from "node:assert/strict";
import { test } from "node:test";
import { readerHint } from "./sensorReader.ts";

const off = { available: true, on: false, outdated: false, driver: true, administrator: true, problem: null } as const;
const on = { ...off, on: true } as const;

test("the reader's line says what is under way, then what is missing, then what it does", () => {
  const all = [
    readerHint(off, "idle"),
    readerHint(on, "idle"),
    readerHint(off, "busy"),
    readerHint(off, "cancelled"),
    readerHint(off, "failed"),
    readerHint({ ...off, administrator: false }, "idle"),
    readerHint({ ...off, driver: false }, "idle"),
    readerHint({ ...on, outdated: true }, "idle"),
    readerHint({ ...on, problem: "rights" }, "idle"),
    readerHint({ ...on, problem: "silent" }, "idle"),
    readerHint({ ...on, problem: "empty" }, "idle"),
  ];
  assert.equal(new Set(all).size, all.length);
  // The driver was removed later: that explains the silence better than the silence itself.
  assert.equal(readerHint({ ...on, driver: false, problem: "empty" }, "idle"), readerHint({ ...off, driver: false }, "idle"));
  // Still on for an account that lost its rights: it can say why nothing is read.
  assert.equal(readerHint({ ...on, administrator: false, problem: "rights" }, "idle"), readerHint({ ...on, problem: "rights" }, "idle"));
});
