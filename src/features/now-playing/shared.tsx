// What the Overview's media row shares with the Music tool, whose view loads only when the tool opens.
import { AnimatePresence, motion } from "motion/react";
import { Pause, Play } from "../../ui/iconset";

/** Clicking the Overview's activity flies the cover into the Music tool. */
export const ARTWORK_LAYOUT_ID = "now-playing-artwork";

/** Pause while playing, play while paused, swapped with a quick scale (here and in the Overview's row). */
export function PlayPauseIcon({ playing, size }: { playing: boolean; size: number }) {
  return (
    <AnimatePresence mode="popLayout" initial={false}>
      <motion.span
        key={playing ? "pause" : "play"}
        className="flex"
        initial={{ opacity: 0, transform: "scale(0.6)", filter: "blur(3px)" }}
        animate={{ opacity: 1, transform: "scale(1)", filter: "blur(0px)" }}
        exit={{ opacity: 0, transform: "scale(0.6)", filter: "blur(3px)" }}
        transition={{ duration: 0.16, ease: [0.23, 1, 0.32, 1] }}
      >
        {playing ? <Pause size={size} weight="fill" /> : <Play size={size} weight="fill" />}
      </motion.span>
    </AnimatePresence>
  );
}
