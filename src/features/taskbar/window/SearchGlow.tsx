import { motion } from "motion/react";
import { content } from "../../../design/motion";
import { GLOW_COLOURS, GLOW_OPACITY, RISE_FADE, pixelGrid, riseWaves } from "./glow";
import "./glow.css";

const MASK = `${pixelGrid()}, ${RISE_FADE}`;
const WAVES = riseWaves();

/**
 * Behind the search's field: Ridge's colours in small square pixels that stand still, lit by waves rising from the bottom and gone
 * before the top (glow.ts), so the text stays clear. SearchPanel puts it under the field's card; it fades in and out with the search.
 */
export function SearchGlow() {
  return (
    <motion.div
      aria-hidden
      className="pointer-events-none absolute inset-0 overflow-clip rounded-[inherit]"
      style={{ maskImage: MASK, maskComposite: "intersect" }}
      initial={{ opacity: 0 }}
      animate={{ opacity: GLOW_OPACITY, transition: content.enter }}
      exit={{ opacity: 0, transition: content.exit }}
    >
      {/* Twice the box's height, so moving up by half (glow.css) brings the next wave where the first was. */}
      <div className="search-glow-rise absolute inset-x-0 top-0 h-[200%]" style={{ background: GLOW_COLOURS, maskImage: WAVES }} />
    </motion.div>
  );
}
