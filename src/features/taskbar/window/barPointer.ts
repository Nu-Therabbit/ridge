import { useEffect, useState } from "react";
import { taskbar } from "../../../platform/services";

let hovered = false;
let users = 0;
let off: (() => void) | null = null;
const listeners = new Set<(v: boolean) => void>();

/** Shared taskbar pointer hover state (`taskbar://hover`), ref-counted so BarGlass and BarRest share one listener. */
export function useBarPointerHover(): boolean {
  const [state, setState] = useState(hovered);
  useEffect(() => {
    const on = (v: boolean) => setState(v);
    listeners.add(on);
    if (users++ === 0) {
      off = taskbar.onHover((v) => {
        hovered = v;
        listeners.forEach((l) => l(v));
      });
    }
    return () => {
      listeners.delete(on);
      if (--users === 0) {
        off?.();
        off = null;
      }
    };
  }, []);
  return state;
}
