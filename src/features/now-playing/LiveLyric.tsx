import { AnimatePresence, motion } from "motion/react";
import { content } from "../../design/motion";
import { Marquee } from "../../notch/row/Marquee";

/** Widest a lyric line gets in the closed notch; longer lines scroll once and stay at their end. */
export const LIVE_LYRIC_MAX = 420;

/** The current lyric line in the closed notch: each new line fades in over the old one; one too long scrolls once and stays at its end until the next line (#54). Optional `sub` shows the original line smaller below the translation (#211). */
export function LiveLyric({ text, textWidth, sub, subWidth, width, paused }: { text: string; textWidth: number; sub?: string | null; subWidth?: number; width: number; paused: boolean }) {
  const key = sub ? `${text}\n${sub}` : text;
  return (
    <div className="relative h-full" style={{ width }}>
      <AnimatePresence initial={false}>
        <motion.div
          key={key}
          className={sub ? "absolute inset-0 flex flex-col items-center justify-center gap-[1px]" : "absolute inset-0 flex justify-center"}
          initial={{ opacity: 0, filter: "blur(4px)" }}
          animate={{ opacity: 1, filter: "blur(0px)", transition: content.enter }}
          exit={{ opacity: 0, filter: "blur(4px)", transition: content.exit }}
        >
          {sub ? (
            <>
              <div className="flex h-[14px] w-full justify-center">
                <Marquee text={text} textWidth={textWidth} width={Math.min(width, textWidth)} paused={paused} stay className="text-footnote font-medium leading-[14px] text-label" />
              </div>
              <div className="flex h-[13px] w-full justify-center">
                <Marquee text={sub} textWidth={subWidth ?? textWidth} width={Math.min(width, subWidth ?? textWidth)} paused={paused} stay className="text-caption font-medium leading-[13px] text-label-3" />
              </div>
            </>
          ) : (
            <Marquee text={text} textWidth={textWidth} width={Math.min(width, textWidth)} paused={paused} stay />
          )}
        </motion.div>
      </AnimatePresence>
    </div>
  );
}
