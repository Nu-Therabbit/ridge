import assert from "node:assert/strict";
import test from "node:test";
import { GLOW_COLOURS, GLOW_PIXEL, RISE_FADE, pixelGrid, riseWaves } from "./glow.ts";

/** A CSS list's entries: commas inside a function's parentheses do not count. */
const entries = (list: string) => {
  let depth = 0;
  let n = 1;
  for (const c of list) {
    if (c === "(") depth++;
    else if (c === ")") depth--;
    else if (c === "," && depth === 0) n++;
  }
  return n;
};

test("the pixels show from the bottom of the box and are gone before its top", () => {
  assert.equal(RISE_FADE, "linear-gradient(to top, #000, transparent 85%)");
});

test("the waves of light repeat every half of the rising layer, so moving it up by half loops without a seam", () => {
  const w = riseWaves();
  assert.equal(entries(w), 1);
  assert.equal(w, "repeating-linear-gradient(to top, transparent 0%, #000 25%, transparent 50%)");
  assert.equal(GLOW_PIXEL, 4);
});

test("the pixels are squares a pixel apart, on the same grid as the band's rows", () => {
  const g = pixelGrid();
  assert.equal(entries(g), 2);
  assert.match(g, /repeating-linear-gradient\(to right, #000 0 3px, transparent 3px 4px\)/);
  assert.match(g, /repeating-linear-gradient\(to bottom, #000 0 3px, transparent 3px 4px\)/);
});

test("the pixels take Ridge's own colours, the mark's, across the box", () => {
  assert.equal(GLOW_COLOURS, "linear-gradient(to right, #ffc75f, #ff9a4d, #ff6b6b, #e0559e, #7b61ff)");
});
