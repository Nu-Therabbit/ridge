import { useEffect, useLayoutEffect, useReducer, useRef, useState, type RefObject } from "react";
import { taskbar } from "../../../platform/services";

/** How long the room stays after the last menu, panel or preview closed, for its exit animation, ms. */
const LINGER = 300;
/** How long a menu, panel or preview waits for the window to take its new height before it opens anyway, ms. */
const GIVE_UP = 400;
/** How long after a change of height a resize or a move of the window still counts as that change, ms. */
const SETTLE = 300;

/**
 * Proof of concept for a smaller bar window (bar.rs `taskbar_room`). `ready`: a menu, a panel or a preview may draw now. Always
 * true with the switch off. With it on, true only once the window has grown, as they measure the window while they open.
 * `resizing`: a resize or a move of the window now is this hook's own, which must not close the preview card.
 */
export function useBarRoom(need: boolean): { ready: boolean; resizing: RefObject<boolean> } {
  const [small, setSmall] = useState(false);
  const [grown, setGrown] = useState(false);
  const resizing = useRef(false);
  // The bar draws again after each change of height, so what it reports in window coordinates (its buttons' boxes) is sent again.
  const [, redraw] = useReducer((n: number) => n + 1, 0);
  useEffect(() => {
    if (!small) return;
    window.addEventListener("resize", redraw);
    return () => window.removeEventListener("resize", redraw);
  }, [small]);
  const settle = useRef<number | undefined>(undefined);
  // One call at a time, in order: a shrink overtaking the grow asked after it would leave a short window under an open panel.
  const queue = useRef(Promise.resolve());

  useEffect(() => {
    let live = true;
    void taskbar.room(false).then(
      (height) => live && setSmall(height !== null),
      () => {},
    );
    return () => {
      live = false;
    };
  }, []);

  useLayoutEffect(() => {
    if (!small) return;
    const ask = (full: boolean) => {
      resizing.current = true;
      window.clearTimeout(settle.current);
      const answer = queue.current.then(() => taskbar.room(full));
      const settled = () => {
        window.clearTimeout(settle.current);
        settle.current = window.setTimeout(() => (resizing.current = false), SETTLE);
      };
      queue.current = answer.then(settled, settled);
      return answer;
    };
    if (!need) {
      const id = window.setTimeout(() => {
        setGrown(false);
        void ask(false).catch(() => {});
      }, LINGER);
      return () => window.clearTimeout(id);
    }
    let live = true;
    let stop = () => {};
    const show = () => {
      stop();
      if (live) setGrown(true);
    };
    const giveUp = window.setTimeout(show, GIVE_UP);
    stop = () => window.clearTimeout(giveUp);
    ask(true).then((height) => {
      if (!live) return;
      const check = () => {
        if (height === null || Math.abs(window.innerHeight - height) <= 2) show();
      };
      window.addEventListener("resize", check);
      stop = () => {
        window.clearTimeout(giveUp);
        window.removeEventListener("resize", check);
      };
      check();
    }, show);
    return () => {
      live = false;
      stop();
    };
  }, [need, small]);

  return { ready: !small || grown, resizing };
}
