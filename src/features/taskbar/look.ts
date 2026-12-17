// The rules of the bar's look: gaps, corners, the surface's veil, the pointer's zones, the shapes the glass draws and the zone its
// live copy needs. Pure, so node --test runs them.

import type { BarEdge, BarShape, TaskbarSettings } from "./model.ts";
import { toEdge } from "./position.ts";
import type { Design } from "../../design/design.ts";
import type { GlassZone } from "../../platform/native";
import { glassVeilAt } from "../themes/themes.ts";
import { GLASS, parseTint } from "../../notch/glass/params.ts";

/** A box on the page, CSS px. */
export interface Box { x: number; y: number; w: number; h: number }

/** gap: the room under and beside a bar off the edge; tileGap: between tiles; radius: Ridge's corners of a floating bar and a tile; maxTiles: the tiles the shader draws as glass. */
export const LOOK = { gap: 4, tileGap: 6, radius: 12, maxTiles: 24 } as const;

/** The room between two items in a zone: 6 px, the tiles' own gap on Tiles. */
export function itemGap(shape: BarShape): number {
  return shape === "tiles" ? LOOK.tileGap : 6;
}

/** The room under and beside the bar: none for a docked bar. */
export function barGap(shape: BarShape): number {
  return shape === "docked" ? 0 : LOOK.gap;
}

/**
 * The buttons that take the screen's corners (#99): on a docked bar, which touches them, the first of the left zone and the last of
 * the right one, out over the bar's padding to the screen's side, as Windows' Start does; none off the edge, where the gap stays.
 * Left and right on the screen: the zones keep their sides in every language.
 */
export function cornerButtons<T>(shape: BarShape, left: readonly T[], right: readonly T[]): { left?: T; right?: T } {
  return shape === "docked" ? { left: left[0], right: right.at(-1) } : {};
}

/**
 * Whose look the bar's surface, corners and ink wear: Ridge's, Material's (`themes.design`, with its own corners) or Liquid
 * Glass + (`taskbar.glassLook`), which outranks Material on the bar's surface, its corners and its ink (the closed notch's ink,
 * `darkInk()`) only; marks, names, menus and panels keep `themes.design`'s style whatever it is.
 */
export type BarLook = "crest" | "material" | "plus";

/** The corners by look and shape, for a bar `height` tall: one row per look, each owned by its look's session. */
const CORNERS: Record<BarLook, Record<BarShape, (height: number) => number>> = {
  crest: { docked: () => 0, floating: () => LOOK.radius, capsule: (h) => h / 2, tiles: () => LOOK.radius },
  // M3's floating toolbar is fully round; tiles take M3's large shape, since a full round would make 40 px tiles circles.
  material: { docked: () => 0, floating: (h) => h / 2, capsule: (h) => h / 2, tiles: (h) => Math.min(16, h / 2) },
  // The widgets' pills and tiles (LiquidGlassWindows tiles.rs and battery.rs); they have no docked shape, so it stays square.
  plus: { docked: () => 0, floating: (h) => h / 2, capsule: (h) => h / 2, tiles: (h) => (0.9 * h) / 2 },
};

/** The radius of the bar's corners, or of each tile's, for a bar `height` tall in the given look. */
export function barRadius(shape: BarShape, height: number, look: BarLook): number {
  return CORNERS[look][shape](height);
}

/**
 * The bar's look: Liquid Glass + where it is chosen under Glass and the live copy can run here (`supported`: liveSupport), else
 * the app's style (`appDesign`), Material with its own row; never whether the glass shows this instant (a slide, energy saver, the
 * first frame, the lock, a WebGL failure), which changes only the surface.
 */
export function barLook(t: Pick<TaskbarSettings, "glass" | "glassLook">, supported: boolean, appDesign: Design = "crest"): BarLook {
  if (t.glass && t.glassLook === "plus" && supported) return "plus";
  return appDesign === "material" ? "material" : "crest";
}

/** The open notch's tool bar drawn as the taskbar's Liquid Glass + (Notch.tsx plusDock): with the bar on, its look +, its switch on and the notch's Glass on. */
export function dockLook(t: Pick<TaskbarSettings, "enabled" | "glass" | "glassLook" | "plusDock">, notchGlass: boolean, supported: boolean): boolean {
  return t.enabled && t.plusDock && notchGlass && barLook(t, supported) === "plus";
}

/**
 * The surface's opacity. `reduced` (reduced transparency, more contrast or forced colours) keeps it opaque; without the glass it is
 * 1 - transparency %, with it glassVeilAt from the theme's `safe` to its `clearest` veil. Glass switched on but not showing counts as on.
 */
export function barVeil(i: { transparency: number; glass: boolean; reduced: boolean; safe: number; clearest: number }): number {
  if (i.reduced) return 1;
  return i.glass ? glassVeilAt(i.safe, i.transparency, i.clearest) : 1 - i.transparency / 100;
}

/** A box with a size: a hidden element's is 0 x 0 at 0, 0, and would stretch a union to the window's corner. */
const sized = (boxes: Box[]) => boxes.filter((b) => b.w > 0 && b.h > 0);

/** A theme's veils as barVeil takes them: --glass-tint's opacity and --glass-tint-clear's; opaque where one does not read as a colour. */
export function themeVeils(vars: Record<string, string>): { safe: number; clearest: number } {
  return { safe: parseTint(vars["--glass-tint"])?.[3] ?? 1, clearest: parseTint(vars["--glass-tint-clear"])?.[3] ?? 1 };
}

/** The pointer's zones: each box out to the window's edge on the bar's side (the strip there takes clicks at the edge), empty boxes dropped. */
export function hitBoxes(boxes: Box[], windowHeight: number, edge: BarEdge = "bottom"): Box[] {
  return sized(boxes).map((b) => toEdge(edge, b, windowHeight));
}

/** One box per group (the bar, the capsule, or a zone's tiles): the union of its boxes, a group with none dropped. */
export function groupBoxes(groups: Box[][]): Box[] {
  return groups.flatMap((g) => union(g) ?? []);
}

/** Room past the screen's edges for a docked bar's glass, CSS px. */
const BLEED = 4000;

/**
 * The rectangles the shader draws, in the coordinates they come in. Docked: one box stretched BLEED px left, right and past the screen's
 * edge (down, or up for a top bar), so only its inner side has the rim that bends (the hanging notch's trick). Tiles: the first
 * LOOK.maxTiles as glass, the rest plain.
 */
export function glassShapes(shape: BarShape, all: Box[], edge: BarEdge = "bottom"): { rects: Box[]; plain: Box[] } {
  const boxes = sized(all);
  if (shape === "docked") {
    const u = union(boxes);
    return { rects: u ? [{ x: u.x - BLEED, y: edge === "top" ? u.y - BLEED : u.y, w: u.w + 2 * BLEED, h: u.h + BLEED }] : [], plain: [] };
  }
  if (shape === "tiles") return { rects: boxes.slice(0, LOOK.maxTiles), plain: boxes.slice(LOOK.maxTiles) };
  return { rects: boxes, plain: [] };
}

/**
 * The tiles' places in the order they are drawn, glass among the first LOOK.maxTiles (as glassShapes draws them) and plain past them:
 * `take(n)` reserves the next n places and answers for each by its index, the same on every call, so a part that draws its tiles in
 * its own render, and again alone (Stato on a battery change, the tray), keeps its places instead of counting on past the glass.
 */
export function tilePlaces(): (n: number) => (i: number) => boolean {
  let next = 0;
  return (n) => {
    const at = next;
    next += n;
    return (i) => at + i < LOOK.maxTiles;
  };
}

/**
 * The rectangles Liquid Glass + draws: as `glassShapes`, but a docked bar is its real box with only its inner edge bending (`dock`: 1
 * its top, on a bottom bar; -1 its bottom, on a top bar; 0 every edge): the lens reaches across the shape, and the BLEED box's centre
 * would sit 2000 px off.
 */
export function plusShapes(shape: BarShape, all: Box[], edge: BarEdge = "bottom"): { rects: Box[]; dock: number } {
  if (shape !== "docked") return { rects: glassShapes(shape, all).rects, dock: 0 };
  const u = union(all);
  return { rects: u ? [u] : [], dock: edge === "top" ? -1 : 1 };
}

/**
 * The canvas's top and height, CSS px, for the glass's `shapes` in a window `height` tall: from the shapes' top less `margin` down to
 * the window's bottom, or for a top bar from the window's top down to the shapes' bottom plus `margin`.
 */
export function glassArea(edge: BarEdge, shapes: Box[], height: number, margin: number): { top: number; h: number } {
  if (edge === "top") return { top: 0, h: Math.min(height, Math.max(...shapes.map((r) => r.y + r.h)) + margin) };
  const top = Math.max(0, Math.min(...shapes.map((r) => r.y)) - margin);
  return { top, h: height - top };
}

/** The zone the bar's live copy needs: the boxes' union with GLASS.zoneMargin around it, physical px at `dpr`, rounded outwards; null without boxes. */
export function barNeed(boxes: Box[], dpr: number): GlassZone | null {
  const u = union(boxes);
  if (!u) return null;
  const m = GLASS.zoneMargin, x = Math.floor((u.x - m) * dpr), y = Math.floor((u.y - m) * dpr);
  return { x, y, w: Math.ceil((u.x + u.w + m) * dpr) - x, h: Math.ceil((u.y + u.h + m) * dpr) - y };
}

function union(all: Box[]): Box | null {
  const boxes = sized(all);
  if (!boxes.length) return null;
  const x = Math.min(...boxes.map((b) => b.x)), y = Math.min(...boxes.map((b) => b.y));
  return { x, y, w: Math.max(...boxes.map((b) => b.x + b.w)) - x, h: Math.max(...boxes.map((b) => b.y + b.h)) - y };
}

/** How much the icon under the pointer grows, as a dock's. */
export const MAGNIFY = 1.5;

/**
 * An icon's scale with the pointer `d` px from its centre, `unit` the pitch from one button to the next: MAGNIFY right under it,
 * about 1.33 one place away, about 1.05 two away, and 1 from two and a half on (also for a pointer off the bar, Infinity or NaN).
 */
export function magnify(d: number, unit: number): number {
  const r = 2.5 * unit;
  if (!(Math.abs(d) < r)) return 1;
  return 1 + (MAGNIFY - 1) * Math.cos((Math.PI / 2) * (Math.abs(d) / r)) ** 2;
}

/** How far a name over an icon of `size` rises in a bar `height` tall: past the bar's top, the icon grown to MAGNIFY from its bottom. */
export const labelRise = (size: number, height: number) => Math.max(0, Math.ceil(MAGNIFY * size - (height + size) / 2));
