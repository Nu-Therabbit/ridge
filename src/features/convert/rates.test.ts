import { test } from "node:test";
import assert from "node:assert/strict";
import { baseForRegion, effectiveBase, toBase, type Rates } from "./rates.ts";

const rates: Rates = { base: "EUR", crypto: {}, fx: { USD: 1.25, GBP: 0.8 }, failed: [] };

test("currency conversion", () => {
  assert.equal(toBase(100, "EUR", rates), 100);
  assert.equal(toBase(125, "usd", rates), 100);
  assert.equal(toBase(80, "GBP", rates), 100);
  assert.equal(toBase(1, "CHF", rates), null);
});

test("base currency from the region", () => {
  assert.equal(baseForRegion("GB"), "GBP");
  assert.equal(baseForRegion("us"), "USD");
  assert.equal(baseForRegion("IT"), "EUR");
});

test("a stored base wins over the region's", () => {
  assert.equal(effectiveBase("CHF"), "CHF");
});
