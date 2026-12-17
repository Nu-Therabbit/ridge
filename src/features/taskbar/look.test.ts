import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import type { BarShape } from "./model.ts";
import { LOOK, barGap, barInner, cornerReach, barLook, cornerButtons, barNeed, barRadius, barVeil, glassArea, glassShapes, groupBoxes, hitBoxes, itemGap, labelRise, magnify, themeVeils, tilePlaces } from "./look.ts";
import { GLASS, liveZone } from "../../notch/glass/params.ts";

test("the surface's veil", () => {
  const v = (o: Partial<Parameters<typeof barVeil>[0]>) => barVeil({ transparency: 0, glass: false, reduced: false, safe: 0.75, clearest: 0.5, ...o });
  assert.equal(v({}), 1);
  assert.equal(v({ transparency: 100 }), 0);
  assert.equal(v({ transparency: 25 }), 0.75);
  assert.equal(v({ glass: true }), 0.75);
  assert.equal(v({ glass: true, transparency: 100 }), 0.5);
  assert.equal(v({ glass: true, transparency: 100, reduced: true }), 1);
  assert.equal(v({ transparency: 100, reduced: true }), 1);
});

test("a docked bar's end buttons reach the screen's corners", () => {
  // The first button on the left and the last on the right, as Windows' own Start and Show desktop take the corner's pixel.
  assert.deepEqual(cornerButtons("docked", ["start", "apps"], ["clock", "desktop"]), { left: "start", right: "desktop" });
  // A side with no buttons leaves its corner empty: a centred Start is far from it, as on Windows.
  assert.deepEqual(cornerButtons("docked", [], ["desktop"]), { left: undefined, right: "desktop" });
  // Off the edge the bar keeps its gap, and the corner is the desktop's.
  for (const shape of ["floating", "capsule", "tiles"] as const) assert.deepEqual(cornerButtons(shape, ["start"], ["desktop"]), {});
});

test("a theme's veils from its tokens", () => {
  assert.deepEqual(themeVeils({ "--glass-tint": "rgb(0 0 0 / 0.78)", "--glass-tint-clear": "rgb(0 0 0 / 0.59)" }), { safe: 0.78, clearest: 0.59 });
  assert.deepEqual(themeVeils({}), { safe: 1, clearest: 1 });
});

test("gaps by shape, and corners by shape and look", () => {
  const shapes: BarShape[] = ["docked", "floating", "capsule", "tiles"];
  assert.deepEqual(shapes.map((s) => barGap(s, 4)), [0, 4, 4, 4]);
  assert.deepEqual(shapes.map((s) => barGap(s, 0)), [0, 0, 0, 0]);
  assert.deepEqual(shapes.map((s) => barGap(s, 24)), [0, 24, 24, 24]);
  // Between the items in a zone: 6 px on every shape, the tiles' own gap on Tiles.
  assert.deepEqual(shapes.map((s) => itemGap(s)), [6, 6, 6, LOOK.tileGap]);
  assert.deepEqual(shapes.map((s) => barRadius(s, 44, "crest")), [0, 12, 22, 12]);
  // Material: M3's floating toolbar full round, its large shape (16) on tiles, at the default height and at HEIGHT's ends.
  assert.deepEqual(shapes.map((s) => barRadius(s, 44, "material")), [0, 22, 22, 16]);
  assert.deepEqual(shapes.map((s) => barRadius(s, 32, "material")), [0, 16, 16, 16]);
  assert.deepEqual(shapes.map((s) => barRadius(s, 64, "material")), [0, 32, 32, 16]);
});

test("the bar's look is the app's style", () => {
  assert.equal(barLook(), "crest");
  assert.equal(barLook("crest"), "crest");
  assert.equal(barLook("material"), "material");
});

test("the bar's corners and ink come from the chosen look, never from whether the glass shows this instant", () => {
  const src = readFileSync(new URL("./window/BarGlass.tsx", import.meta.url), "utf8");
  assert.match(src, /const appDesign = design\.use\(\);/);
  assert.match(src, /const look = barLook\(appDesign\);/);
  assert.match(src, /const ink = surface === "notch" \? closed : undefined;/);
  assert.match(src, /const radius = barRadius\(shape, height, look\);/);
});

test("the pointer's zones reach the window's bottom", () => {
  assert.deepEqual(hitBoxes([{ x: 10, y: 600, w: 300, h: 44 }, { x: 0, y: 0, w: 0, h: 44 }], 652), [{ x: 10, y: 600, w: 300, h: 52 }]);
});

test("the shapes the glass draws", () => {
  const box = { x: 0, y: 8, w: 1440, h: 44 };
  assert.deepEqual(glassShapes("docked", [box]).rects, [{ x: -4000, y: 8, w: 9440, h: 4044 }]);
  assert.deepEqual(glassShapes("floating", [box]), { rects: [box], plain: [] });
  const tiles = Array.from({ length: 30 }, (_, i) => ({ x: i * 46, y: 8, w: 40, h: 44 }));
  const t = glassShapes("tiles", tiles);
  assert.equal(t.rects.length, LOOK.maxTiles);
  assert.deepEqual(t.plain, tiles.slice(LOOK.maxTiles));
});

test("a tile's place, glass or plain, holds however often its part draws again", () => {
  const take = tilePlaces();
  const first = take(LOOK.maxTiles - 2);
  assert.equal(first(0), true);
  // Stato draws its tile in its own render, and again alone on each battery change: its place stays the 23rd.
  const status = take(1);
  for (let i = 0; i < 30; i++) assert.equal(status(0), true);
  const rest = take(3);
  assert.deepEqual([rest(0), rest(1), rest(2)], [true, false, false]);
});

test("a top bar's glass bleeds up past the screen's edge and its canvas runs from the window's top", () => {
  const box = { x: 0, y: 4, w: 1440, h: 44 };
  assert.deepEqual(glassShapes("docked", [box], "top").rects, [{ x: -4000, y: -3996, w: 9440, h: 4044 }]);
  assert.deepEqual(hitBoxes([box], 632, "top"), [{ x: 0, y: 0, w: 1440, h: 48 }]);
  assert.deepEqual(glassArea("top", [box], 632, 16), { top: 0, h: 64 });
  assert.deepEqual(glassArea("bottom", [{ ...box, y: 584 }], 632, 16), { top: 568, h: 64 });
});

test("an empty box (a hidden element's at 0, 0) counts nowhere", () => {
  const box = { x: 100, y: 600, w: 40, h: 44 }, empty = { x: 0, y: 0, w: 0, h: 0 };
  assert.deepEqual(glassShapes("docked", [box, empty]), glassShapes("docked", [box]));
  assert.deepEqual(glassShapes("tiles", [empty, box]), { rects: [box], plain: [] });
  assert.deepEqual(glassShapes("floating", [box, empty]), { rects: [box], plain: [] });
  assert.deepEqual(barNeed([box, empty], 2), barNeed([box], 2));
  assert.equal(barNeed([empty], 2), null);
});

test("the zone the bar's copy needs", () => {
  assert.equal(barNeed([], 2), null);
  const m = GLASS.zoneMargin;
  assert.deepEqual(barNeed([{ x: 100, y: 600, w: 40, h: 44 }, { x: 900, y: 600, w: 40, h: 44 }], 2), { x: (100 - m) * 2, y: (600 - m) * 2, w: (840 + 2 * m) * 2, h: (44 + 2 * m) * 2 });
  // A capsule a few px wider stays inside the running zone: no new session.
  const win = { w: 2880, h: 1300 };
  const run = liveZone(barNeed([{ x: 600, y: 600, w: 240, h: 44 }], 2)!, null, 48, win);
  assert.deepEqual(liveZone(barNeed([{ x: 596, y: 600, w: 248, h: 44 }], 2)!, run, 48, win), run);
});

test("one box per group of tiles, empty groups dropped", () => {
  const a = { x: 10, y: 600, w: 40, h: 44 }, b = { x: 56, y: 600, w: 40, h: 44 }, c = { x: 900, y: 600, w: 40, h: 44 }, empty = { x: 0, y: 0, w: 0, h: 0 };
  assert.deepEqual(groupBoxes([[a, b], [], [c, empty]]), [{ x: 10, y: 600, w: 86, h: 44 }, c]);
  assert.deepEqual(groupBoxes([[empty]]), []);
});

test("the icon under the pointer grows by half at the defaults, its neighbours less, and from two and a half places on not at all", () => {
  const near = (a: number, b: number) => assert.ok(Math.abs(a - b) < 0.001, `${a} is not about ${b}`);
  const at = (d: number) => magnify(d, 42, 1.5, 2.5);
  assert.equal(at(0), 1.5);
  near(at(42), 1.327);
  near(at(-42), 1.327);
  near(at(84), 1.048);
  assert.equal(at(105), 1);
  assert.equal(at(400), 1);
  assert.equal(at(Infinity), 1);
  assert.equal(at(NaN), 1);
});

test("the curve takes its height from the scale and its width from the spread", () => {
  const unit = 40;
  for (const scale of [1.1, 1.5, 1.75, 2]) {
    for (const spread of [1.5, 2.5, 3.5]) {
      const tag = `${scale} over ${spread}`;
      const expected = (places: number) => (places < spread ? 1 + (scale - 1) * Math.cos((Math.PI * places) / (2 * spread)) ** 2 : 1);
      for (const places of [0, 1, 2]) assert.ok(Math.abs(magnify(places * unit, unit, scale, spread) - expected(places)) < 1e-9, `${tag} at ${places}`);
      assert.equal(magnify(0, unit, scale, spread), scale, tag);
      assert.equal(magnify(spread * unit, unit, scale, spread), 1, tag);
      assert.ok(magnify(spread * unit - 1, unit, scale, spread) > 1, tag);
    }
  }
});

test("a name rises by as much as its icon grows past the bar's top", () => {
  assert.equal(labelRise(24, 44, 1.5), 2);
  assert.equal(labelRise(20, 32, 1.5), 4);
  assert.equal(labelRise(40, 64, 1.5), 8);
  assert.equal(labelRise(16, 44, 1.5), 0);
  assert.equal(labelRise(40, 64, 1.1), 0);
});

test("a name clears the icon at the largest scale, the 80 px icon included", () => {
  assert.equal(labelRise(40, 64, 2), 28);
  assert.equal(labelRise(40, 48, 2), 36);
  assert.equal(labelRise(24, 44, 2), 14);
  assert.equal(labelRise(16, 32, 2), 8);
  assert.equal(labelRise(25, 44, 2), 16);
});

test("the room for the bar's items is the window less each shape's gaps and both paddings", () => {
  const shapes = ["docked", "floating", "capsule", "tiles"] as const;
  assert.deepEqual(shapes.map((s) => barInner(1920, s, 4, 4, 4)), [1912, 1904, 1904, 1904]);
  assert.deepEqual(shapes.map((s) => barInner(1920, s, 0, 0, 0)), [1920, 1920, 1920, 1920]);
  assert.deepEqual(shapes.map((s) => barInner(1920, s, 24, 48, 12)), [1860, 1812, 1812, 1812]);
});

test("a corner button reaches past the padding at any padding", () => {
  assert.equal(cornerReach(4), 8);
  for (let p = 0; p <= 48; p++) assert.ok(cornerReach(p) > p && cornerReach(p) >= 8, String(p));
  assert.equal(cornerReach(48), 52);
});
