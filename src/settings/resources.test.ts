import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import {
  DEFAULT_RESOURCE_MODE,
  advanceFrame,
  animationCapMs,
  barLivePauses,
  cappedFrameMs,
  normalizeResourceMode,
  pollIntervalMs,
  resourcePolicy,
  restWaitMs,
  spinTransition,
  weatherCooldownRemainingMs,
  weatherFreshMs,
  weatherIntervalMs,
  weatherRetryMs,
} from "./resources.ts";

test("normalizeResourceMode defaults unknown or missing values to balanced", () => {
  assert.equal(DEFAULT_RESOURCE_MODE, "balanced");
  assert.equal(normalizeResourceMode("saver"), "saver");
  assert.equal(normalizeResourceMode("balanced"), "balanced");
  assert.equal(normalizeResourceMode("smooth"), "smooth");
  assert.equal(normalizeResourceMode("turbo"), "balanced");
  assert.equal(normalizeResourceMode(undefined), "balanced");
  assert.equal(normalizeResourceMode(null), "balanced");
});

test("resourcePolicy maps Saver, Balanced and Smooth delays, fps, and polling", () => {
  const saver = resourcePolicy("saver");
  assert.equal(saver.restDelayMs, 5_000);
  assert.equal(saver.animationFps, 20);
  assert.equal(saver.pollScale, 2);
  assert.equal(saver.keepReadingsWarm, false);
  assert.equal(saver.pauseBarGlassIdle, true);

  const balanced = resourcePolicy("balanced");
  assert.equal(balanced.restDelayMs, 20_000);
  assert.equal(balanced.animationFps, 30);
  assert.equal(balanced.pollScale, 1);
  assert.equal(balanced.keepReadingsWarm, false);
  assert.equal(balanced.pauseBarGlassIdle, false);

  const smooth = resourcePolicy("smooth");
  assert.equal(smooth.restDelayMs, null);
  assert.equal(smooth.animationFps, 60);
  assert.equal(smooth.pollScale, 1);
  assert.equal(smooth.keepReadingsWarm, true);
  assert.equal(smooth.pauseBarGlassIdle, false);
});

test("polling intervals double in Saver with weather at least 30 minutes apart", () => {
  assert.equal(pollIntervalMs(2000, "balanced"), 2000);
  assert.equal(pollIntervalMs(2000, "smooth"), 2000);
  assert.equal(pollIntervalMs(2000, "saver"), 4000);

  assert.equal(weatherIntervalMs(15 * 60_000, "balanced"), 15 * 60_000);
  assert.equal(weatherIntervalMs(15 * 60_000, "smooth"), 15 * 60_000);
  assert.equal(weatherIntervalMs(15 * 60_000, "saver"), 30 * 60_000);
  assert.equal(weatherIntervalMs(5 * 60_000, "saver"), 30 * 60_000);
});

test("animation frame caps scale across modes and high refresh rates", () => {
  assert.equal(cappedFrameMs("saver", 13), 49);
  assert.equal(cappedFrameMs("balanced", 13), 32);
  assert.equal(cappedFrameMs("smooth", 13), 16);

  assert.equal(animationCapMs(20), 49);
  assert.equal(animationCapMs(30), 32);
  assert.equal(animationCapMs(60), 16);

  // Every mode quantizes spinner steps so high-refresh displays stay capped at 20 / 30 / 60 fps.
  assert.equal(typeof spinTransition("saver").ease, "function");
  assert.equal(typeof spinTransition("balanced").ease, "function");
  assert.equal(typeof spinTransition("smooth").ease, "function");
});

test("weatherFreshMs enforces at least 30 min cache in Saver", () => {
  assert.equal(weatherFreshMs(10 * 60_000, "balanced"), 10 * 60_000);
  assert.equal(weatherFreshMs(10 * 60_000, "smooth"), 10 * 60_000);
  assert.equal(weatherFreshMs(10 * 60_000, "saver"), 30 * 60_000);
});

test("restWaitMs trims immediately on screen off or lock in every mode", () => {
  for (const mode of ["saver", "balanced", "smooth"] as const) {
    assert.equal(restWaitMs(mode, false, { locked: true, asleep: false }), 0);
    assert.equal(restWaitMs(mode, true, { locked: true, asleep: false }), 0);
    assert.equal(restWaitMs(mode, false, { locked: false, asleep: true }), 0);
    assert.equal(restWaitMs(mode, true, { locked: false, asleep: true }), 0);
  }
  const awake = { locked: false, asleep: false };
  assert.equal(restWaitMs("saver", false, awake), 5_000);
  assert.equal(restWaitMs("balanced", false, awake), 20_000);
  assert.equal(restWaitMs("smooth", false, awake), null);
  assert.equal(restWaitMs("saver", true, awake), null);
});

test("barLivePauses pauses Glass only in Saver when not hovered", () => {
  assert.equal(barLivePauses("saver", false), true);
  assert.equal(barLivePauses("saver", true), false);
  assert.equal(barLivePauses("balanced", false), false);
  assert.equal(barLivePauses("balanced", true), false);
  assert.equal(barLivePauses("smooth", false), false);
  assert.equal(barLivePauses("smooth", true), false);
});

test("weatherRetryMs enforces at least 30 min in Saver", () => {
  assert.equal(weatherRetryMs(30_000, "saver"), 30 * 60_000);
  assert.equal(weatherRetryMs(30_000, "balanced"), 30_000);
  assert.equal(weatherRetryMs(30_000, "smooth"), 30_000);

  assert.equal(weatherCooldownRemainingMs(undefined, 1000, 30_000, "saver"), 0);
  assert.equal(weatherCooldownRemainingMs(1000, 11_000, 30_000, "balanced"), 20_000);
  assert.equal(weatherCooldownRemainingMs(1000, 31_000, 30_000, "balanced"), 0);
  assert.equal(weatherCooldownRemainingMs(1000, 31_000, 30_000, "saver"), 30 * 60_000 - 30_000);
  assert.equal(weatherCooldownRemainingMs(1000, 1000 + 30 * 60_000, 30_000, "saver"), 0);

  const weatherStoreSrc = readFileSync(new URL("../features/weather/store.ts", import.meta.url), "utf8");
  assert.ok(!weatherStoreSrc.includes("window.setTimeout(loadForBars, 30_000)"));
  assert.ok(!weatherStoreSrc.includes("window.setTimeout(load, 30_000)"));
  assert.ok(weatherStoreSrc.includes("scheduleWeatherRetry("));
});

test("advanceFrame caps frame rate across high-refresh displays", () => {
  const stepFor = (fps: 20 | 30 | 60) => 1000 / fps;
  for (const hz of [60, 66, 75, 100, 120, 144, 165, 200, 240, 360]) {
    for (const [fps, maxDraws] of [
      [20, 201],
      [30, 301],
      [60, 601],
    ] as const) {
      let last = -Infinity;
      let count = 0;
      const step = stepFor(fps);
      for (let i = 0; ; i++) {
        const now = (i * 1000) / hz;
        if (now >= 10_000) break;
        const r = advanceFrame(now, last, step);
        last = r.last;
        if (r.draw) count++;
      }
      assert.ok(count <= maxDraws, `${hz} Hz at ${fps} fps: drew ${count} > ${maxDraws}`);
    }
  }
});
