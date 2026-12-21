// The search box's pixels (SearchGlow.tsx): what is pure about them, so it runs under the tests.
import { RIDGE_ARTWORK } from "../../../ui/ridgeArtwork.ts";

/** Ridge's Glacier Blue colours (assets/logo/ridge-mark.svg) across the box. */
export const GLOW_COLOURS = `linear-gradient(to right, ${RIDGE_ARTWORK.bar.fill}, ${RIDGE_ARTWORK.ridge.fill}, ${RIDGE_ARTWORK.bar.fill})`;

/** One pixel, CSS px at 100 %: a square of 3 and the gap of 1 after it. */
export const GLOW_PIXEL = 4;

/** How strong the pixels show at their brightest: a hint of colour under the text. */
export const GLOW_OPACITY = 0.4;

/** The pixels show from the bottom of the box and are gone before its top, so the text over them stays clear. */
export const RISE_FADE = "linear-gradient(to top, #000, transparent 85%)";

/**
 * The waves of light that rise through the pixels: bright in the middle of each half of the rising layer, dark at its ends. The layer is
 * twice the box's height and moves up by half (glow.css), so the waves loop without a seam; only a transform runs.
 */
export const riseWaves = (): string => "repeating-linear-gradient(to top, transparent 0%, #000 25%, transparent 50%)";

/** The pixels themselves: squares on GLOW_PIXEL's grid with a gap between, the two directions intersected (mask-composite). */
export function pixelGrid(): string {
  const solid = GLOW_PIXEL - 1;
  return ["to right", "to bottom"].map((dir) => `repeating-linear-gradient(${dir}, #000 0 ${solid}px, transparent ${solid}px ${GLOW_PIXEL}px)`).join(", ");
}
