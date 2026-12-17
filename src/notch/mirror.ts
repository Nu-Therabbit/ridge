import { useEffect, type RefObject } from "react";
import { noWinApis, isNative } from "../platform/native";
import { display } from "../platform/services";
import { settings } from "../settings/store";
import { monitors } from "./monitor";

/*
 * "All monitors": the other monitors show a copy of the closed notch (src-tauri/src/mirror.rs, page mirror.html). This window
 * stays the only one that runs the app; while the notch is closed it sends its markup, a few times a second while it changes
 * (an equalizer moves every frame), and the copies draw it with the same styles. Images go only when they change.
 */

const EVERY_MS = 250;
const snapshotDocument = document.createElement("template").content.ownerDocument;

/** The markup of `root` with its `data:` images taken out by index (mirror.rs Picture), so a cover is not sent four times a second. */
export function picture(root: Element): { html: string; images: string[] } {
  // Cloning an image in the live document starts a load before we can strip its src. In WebView2 the cancelled
  // load can retain the whole detached tree. A template's owner document is inert, so none of the copies load.
  const copy = snapshotDocument.importNode(root, true);
  // The copies keep the closed notch's colour: the live glass (src/notch/glass/live.ts) shows this screen, and its canvas comes over empty.
  copy.querySelectorAll("canvas").forEach((c) => c.remove());
  copy.querySelectorAll<HTMLElement>("[data-notch-shape]").forEach((s) => s.style.setProperty("--shape", "var(--notch-closed)"));
  const images: string[] = [];
  copy.querySelectorAll("img").forEach((img) => {
    const src = img.getAttribute("src");
    if (!src?.startsWith("data:")) return;
    img.setAttribute("data-mirror-img", String(images.push(src) - 1));
    img.removeAttribute("src");
  });
  return { html: copy.outerHTML, images };
}

/** Sends the closed notch under `root` to the copies while `closed` (closed, not peeking, and not changed by a window rule). */
export function useMirror(root: RefObject<HTMLElement | null>, closed: boolean) {
  // Nothing to draw for with one monitor (a laptop undocked while "All monitors" is saved).
  const several = monitors.use().length > 1;
  const all = settings.use().display.monitorMode === "all" && several;
  useEffect(() => {
    if (!isNative || noWinApis || !all || !closed) return;
    const el = root.current, hit = el?.querySelector("[data-notch-hit]");
    if (!el || !hit) return;
    let last = "";
    let sent: string[] | null = null;
    // Cloning and serializing every tick creates a whole detached tree even when the row hasn't changed.
    // Coalesce mutations until the next tick, including animation frames and changes to the document's theme.
    let dirty = true;
    const invalidate = () => { dirty = true; };
    const changes = new MutationObserver(invalidate);
    changes.observe(el, { subtree: true, childList: true, attributes: true, characterData: true });
    changes.observe(document.documentElement, { attributes: true, attributeFilter: ["style", "data-theme", "data-design", "lang", "dir"] });
    const resize = new ResizeObserver(invalidate);
    resize.observe(hit);
    window.addEventListener("resize", invalidate);

    const take = () => {
      if (!dirty) return;
      dirty = false;
      // Removing the fading panel marks the tree dirty again.
      if (el.querySelector("[data-open-panel]")) return;
      const doc = document.documentElement, css = doc.style.cssText, theme = doc.dataset.theme ?? "", { lang, dir } = doc;
      const design = doc.dataset.design ?? "crest";
      const r = hit.getBoundingClientRect(), rect = { x: r.x, y: r.y, w: r.width, h: r.height };
      const { html, images } = picture(el);
      const same = sent !== null && images.length === sent.length && images.every((src, i) => src === sent![i]);
      const key = `${theme}|${design}|${lang}|${dir}|${css}|${rect.x}|${rect.y}|${rect.w}|${rect.h}|${html}`;
      if (key === last && same) return;
      last = key;
      display.mirror({ html, root: css, theme, design, lang, dir, images: same ? null : images }, rect);
      sent = images;
    };
    take();
    const id = window.setInterval(take, EVERY_MS);
    return () => {
      window.clearInterval(id);
      changes.disconnect();
      resize.disconnect();
      window.removeEventListener("resize", invalidate);
    };
  }, [all, closed, root]);
}
