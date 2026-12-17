import { createStore } from "../../lib/store";
import { probeFiles } from "../../platform/services";
import { addFiles, normalizeItems, type ShelfItem } from "./model";

export const shelf = createStore<ShelfItem[]>([], { persist: "shelf" });
shelf.set(normalizeItems);

/** Puts files at the front of the Shelf (also used by Capture for new screenshots). Apart from the view, which loads with the tool. */
export function addToShelf(paths: string[]) {
  void probeFiles(paths).then(({ files }) => shelf.set((list) => addFiles(list, files, Date.now())));
}
