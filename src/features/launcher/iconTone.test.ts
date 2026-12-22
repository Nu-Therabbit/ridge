import { test } from "node:test";
import assert from "node:assert/strict";
import { nearBlack } from "./iconTone.ts";

const px = (...p: number[][]) => p.flat();
const times = (n: number, p: number[]) => Array.from({ length: n }, () => p);
const clear = [0, 0, 0, 0], black = [0, 0, 0, 255], white = [255, 255, 255, 255];

test("a black glyph is near black, its faint edges and shadows aside", () => {
  assert.equal(nearBlack(px(clear, black, [13, 13, 13, 255], [255, 255, 255, 90], [120, 120, 120, 40])), true);
});

test("a dark icon whose light parts draw its shape is not, as Cursor's and Orca's", () => {
  assert.equal(nearBlack(px(...times(76, black), ...times(24, white))), false);
  assert.equal(nearBlack(px(...times(95, black), ...times(5, white))), true);
});

test("a coloured or white icon is not, nor an empty picture", () => {
  assert.equal(nearBlack(px([0, 0, 200, 255], [180, 20, 20, 255])), false);
  assert.equal(nearBlack(px(white, white)), false);
  assert.equal(nearBlack(px(clear, clear)), false);
  assert.equal(nearBlack([]), false);
});
