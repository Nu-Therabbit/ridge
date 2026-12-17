import { useEffect, useRef } from "react";
import { createStore } from "../../lib/store";
import { activeTool } from "../../notch/header";
import { holdOpen } from "../../notch/useNotchState";
import { monitor, monitorMetrics } from "../../notch/monitor";
import { viewZoom } from "../../notch/viewZoom";
import { settings } from "../../settings/store";
import { t } from "../../i18n";
import { textStep } from "./hotkeys";
import { dragSize, fromShown, limits, sizeFor, stepSize, stepTextSize, type Direction, type Edge, type Size } from "./panelSize";
import { stripScroll } from "./model";
import { updateBehavior } from "./store";

/** The size while an edge is being dragged; saved on release. */
const live = createStore<({ tabId: string } & Size) | null>(null);
/** An edge of the open panel is being dragged. */
export const useResizing = () => live.use() !== null;

/** The open size of a tool: dragging, else saved, else its default, within its limits on this monitor. */
export function useToolSize(id: string, def: Size): Size {
  const saved = settings.use().behavior.sizes[id];
  const dragging = live.use();
  monitor.use();
  if (dragging?.tabId === id) return dragging;
  return sizeFor(def, saved, monitorMetrics().height);
}

/**
 * A tool's text size as a factor (1 = 100 %): Ctrl + and Ctrl - step it, Ctrl 0 resets it. Heard on the window, not the tool's own
 * elements, so it works wherever the focus is: a tool opened from the dock or a shortcut has none inside it yet. Only the tool shown
 * answers (activeTool), not one fading out after a switch.
 */
export function useToolText(id: string): number {
  const size = settings.use().behavior.textSizes[id] ?? 100;
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented || activeTool.get() !== id) return;
      const step = textStep(e);
      if (step === null) return;
      e.preventDefault();
      updateBehavior((b) => ({ textSizes: stepTextSize(b.textSizes, id, step) }));
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [id]);
  return size / 100;
}

function save(id: string, size: Size | null) {
  updateBehavior((b) => {
    const sizes = { ...b.sizes };
    if (size) sizes[id] = size;
    else delete sizes[id];
    return { sizes };
  });
}

/** One press of the resize shortcut on the open tool, from the width on screen (`shownW`, which the tool bar can hold wider: fromShown). */
export function stepToolSize(id: string, def: Size, dir: Direction, shownW: number) {
  const own = sizeFor(def, settings.get().behavior.sizes[id], monitorMetrics().height);
  save(id, fromShown(stepSize({ ...own, w: shownW }, dir, limits(def, monitorMetrics().height)), own, shownW));
}

type Grip = { edge: Edge; className: string; cursor: string };

/** By the side the panel is attached to: the notch's and a bar's at the top hang down, a panel on a bar at the bottom stands up from it. */
const GRIPS: Record<"top" | "bottom", Grip[]> = {
  top: [
    { edge: "left", className: "left-0 top-9 bottom-8 w-1.5", cursor: "ew-resize" },
    { edge: "right", className: "right-0 top-9 bottom-8 w-1.5", cursor: "ew-resize" },
    { edge: "bottom", className: "bottom-0 left-8 right-8 h-1.5", cursor: "ns-resize" },
    { edge: "bottom-left", className: "bottom-0 left-0 size-5", cursor: "nesw-resize" },
    { edge: "bottom-right", className: "bottom-0 right-0 size-5", cursor: "nwse-resize" },
  ],
  bottom: [
    { edge: "left", className: "left-0 top-8 bottom-8 w-1.5", cursor: "ew-resize" },
    { edge: "right", className: "right-0 top-8 bottom-8 w-1.5", cursor: "ew-resize" },
    { edge: "top", className: "top-0 left-8 right-8 h-1.5", cursor: "ns-resize" },
    { edge: "top-left", className: "top-0 left-0 size-5", cursor: "nwse-resize" },
    { edge: "top-right", className: "top-0 right-0 size-5", cursor: "nesw-resize" },
  ],
};

/**
 * Grips at the open panel's free edges and corners, all but the side it is attached to (`from`): dragging sets this tool's size (both
 * sides move, the panel stays centred), a double click goes back to the default. Held open while dragging. A drag starts from the
 * width on screen (`shownW`, which the tool bar can hold wider than the tool's `size`: fromShown). The size is the tool's own, the
 * same in the notch and in a bar's panel.
 */
export function ResizeHandles({ id, def, size, shownW, from = "top" }: { id: string; def: Size; size: Size; shownW: number; from?: "top" | "bottom" }) {
  // Ends a drag in progress; also on unmount (tab switch, panel closed), so the hold can't stick.
  const end = useRef<(() => void) | null>(null);
  useEffect(() => () => end.current?.(), []);

  const onPointerDown = (edge: Edge) => (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    e.preventDefault();
    e.stopPropagation();
    end.current?.();
    const el = e.currentTarget, pointer = e.pointerId;
    el.setPointerCapture(pointer);
    holdOpen(true);
    const own = size, start = { ...size, w: shownW }, x0 = e.clientX, y0 = e.clientY, lim = limits(def, monitorMetrics().height);
    let current = start;
    const onMove = (ev: PointerEvent) => {
      if (ev.pointerId !== pointer) return;
      const z = viewZoom();
      current = dragSize(start, edge, (ev.clientX - x0) / z, (ev.clientY - y0) / z, lim);
      live.set({ tabId: id, ...current });
    };
    const onUp = (ev: PointerEvent) => ev.pointerId === pointer && end.current?.();
    end.current = () => {
      end.current = null;
      el.removeEventListener("pointermove", onMove);
      el.removeEventListener("pointerup", onUp);
      el.removeEventListener("pointercancel", onUp);
      el.removeEventListener("lostpointercapture", onUp);
      holdOpen(false);
      if (current !== start) save(id, fromShown(current, own, shownW));
      live.set(null);
    };
    el.addEventListener("pointermove", onMove);
    el.addEventListener("pointerup", onUp);
    el.addEventListener("pointercancel", onUp);
    el.addEventListener("lostpointercapture", onUp);
  };

  return (
    <>
      {GRIPS[from].map((g) => (
        <div
          key={g.edge}
          data-no-drag
          aria-hidden
          title={t("Ziehen ändert die Größe, Doppelklick setzt sie zurück")}
          className={`absolute z-10 rounded-full transition-colors duration-150 hover:bg-fill-2 ${g.className}`}
          style={{ cursor: g.cursor }}
          onPointerDown={onPointerDown(g.edge)}
          onDoubleClick={() => save(id, null)}
        />
      ))}
    </>
  );
}

/** Whether something under the pointer uses the wheel itself: a slider, a field, or a box that can scroll that way. */
export function wheelTaken(target: EventTarget | null, root: Element, dx: number, dy: number): boolean {
  if (!(target instanceof Element)) return false;
  if (target.closest("[role=slider], input, textarea, select, [data-wheel]")) return true;
  const vertical = Math.abs(dy) >= Math.abs(dx);
  for (let el: Element | null = target; el && el !== root; el = el.parentElement) {
    const style = getComputedStyle(el);
    const overflow = vertical ? style.overflowY : style.overflowX;
    if (overflow !== "auto" && overflow !== "scroll") continue;
    if (vertical ? el.scrollHeight > el.clientHeight + 1 : el.scrollWidth > el.clientWidth + 1) return true;
  }
  return false;
}

/** A horizontal strip's ref (or call it from an effect): the vertical wheel scrolls it sideways. Returns the cleanup. */
export function wheelSideways(el: HTMLElement | null) {
  if (!el) return;
  const onWheel = (e: WheelEvent) => {
    if (wheelTaken(e.target, el, e.deltaX, e.deltaY)) return;
    const dx = stripScroll(e.deltaX, e.deltaY, el.scrollWidth - el.clientWidth, getComputedStyle(el).direction === "rtl");
    if (!dx) return;
    // Also keeps the notch from switching tools with this wheel (Notch.tsx reads defaultPrevented).
    e.preventDefault();
    el.scrollLeft += dx;
  };
  el.addEventListener("wheel", onWheel, { passive: false });
  return () => el.removeEventListener("wheel", onWheel);
}
