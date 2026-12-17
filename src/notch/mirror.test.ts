import { test } from "node:test";
import assert from "node:assert/strict";
import { registerHooks } from "node:module";

// Stand in for the page and native bridge, like row/measure.test.ts. In WebView2 a live-document
// clone of an image followed by removing its src can keep the entire detached notch alive.
const moduleUrl = new URL("./mirror.ts", import.meta.url).href;
registerHooks({
  resolve(specifier, context, next) {
    return context.parentURL === moduleUrl ? { url: import.meta.url, shortCircuit: true } : next(specifier, context);
  },
});

export const isNative = true, noWinApis = false;
export const monitors = { use: () => ["primary", "secondary"] };
export const settings = { use: () => ({ display: { monitorMode: "all" } }) };
let stop = () => {}, tick = () => {}, changed = () => {}, resized = () => {};
export function useEffect(start: () => () => void) { stop = start(); }
const sent: { html: string; images: string[] | null }[] = [];
export const display = { mirror: (picture: typeof sent[number]) => sent.push(picture) };

const cover = "data:image/png;base64,AA==";
let copies = 0, x = 300, panel = false;
const hit = { getBoundingClientRect: () => ({ x, y: 0, width: 160, height: 30 }) };
const root = {
  querySelector: (selector: string) => selector === "[data-notch-hit]" ? hit : panel,
  cloneNode: () => assert.fail("Images must never start loading in the live document"),
};
const inert = {
  importNode(source: unknown, deep: boolean) {
    assert.equal(source, root);
    assert.equal(deep, true);
    copies++;
    const attrs = new Map([["src", cover]]);
    const image = {
      getAttribute: (name: string) => attrs.get(name),
      setAttribute: (name: string, value: string) => attrs.set(name, value),
      removeAttribute: (name: string) => attrs.delete(name),
    };
    return {
      querySelectorAll: (selector: string) => selector === "img" ? [image] : [],
      get outerHTML() { return JSON.stringify([...attrs]); },
    };
  },
};

test("mirror snapshots use an inert document, skip idle ticks and keep changed hit zones and images in sync", async () => {
  let disconnected = 0, cleared = false;
  Object.assign(globalThis, {
    document: {
      createElement(tag: string) {
        assert.equal(tag, "template");
        return { content: { ownerDocument: inert } };
      },
      documentElement: { style: { cssText: "" }, dataset: {}, lang: "en", dir: "ltr" },
    },
    window: {
      addEventListener() {}, removeEventListener() {},
      setInterval(run: () => void, ms: number) { tick = run; assert.equal(ms, 250); return 1; },
      clearInterval(id: number) { cleared = id === 1; },
    },
    MutationObserver: class {
      constructor(onChange: () => void) { changed = onChange; }
      observe() {}
      disconnect() { disconnected++; }
    },
    ResizeObserver: class {
      constructor(onResize: () => void) { resized = onResize; }
      observe() {}
      disconnect() { disconnected++; }
    },
  });
  const { useMirror } = await import("./mirror.ts");
  useMirror({ current: root as unknown as HTMLElement }, true);
  assert.deepEqual(sent[0].images, [cover]);
  assert.equal(sent[0].html, JSON.stringify([["data-mirror-img", "0"]]));
  for (let i = 0; i < 100; i++) tick();
  assert.equal(copies, 1);
  changed(); changed(); tick();
  assert.equal(copies, 2);
  assert.equal(sent.length, 1);
  panel = true; changed(); tick();
  assert.equal(copies, 2);
  panel = false; changed(); tick();
  assert.equal(copies, 3);
  x++; resized(); tick();
  assert.equal(sent.length, 2);
  assert.equal(sent[1].images, null);
  stop();
  assert.equal(disconnected, 2);
  assert.ok(cleared);
});
