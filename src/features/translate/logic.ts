// The Translate tool, the pure part: which language the text is in, which engine translates it, and the text cut into lines
// for the models. The models and the engine are the lyrics' own (now-playing/offline.ts, offlineEngine.ts).
import { OFFLINE_TARGETS, detectLanguage, modelCode, pairsFor } from "../now-playing/offline.ts";

/** The languages offered: every one of them has a model to and from English. */
export const LANGS: readonly string[] = OFFLINE_TARGETS;

/** Longer texts are not translated: the local engine would take long. */
export const MAX_CHARS = 5000;

/** The language to translate into: the tool's own pick, the one in Settings, Ridge's language, or English when none is offered. */
export function targetOf(picked: string, setting: string, lang: string): string {
  for (const code of [picked, setting, modelCode(lang)]) if (LANGS.includes(code)) return code;
  return "en";
}

/** The text's language: the one picked, or the one recognised ("auto"), null when it is unclear. */
export function sourceOf(picked: string, text: string): string | null {
  if (picked !== "auto") return LANGS.includes(picked) ? picked : null;
  // Two common words are enough for a sentence; a lyric needs five.
  const found = detectLanguage(text.split("\n"), 2);
  return found && LANGS.includes(found) ? found : null;
}

interface Status {
  engine: boolean;
  /** Downloaded pairs ("ja-en"), as translate_status gives them. */
  pairs: [string, number, boolean][];
}

export type Plan =
  | { kind: "empty" }
  | { kind: "too-long" }
  /** The text is already in the target language. */
  | { kind: "same" }
  /** The language is unclear: the user picks it. */
  | { kind: "pick" }
  | { kind: "local"; pairs: [string, string][] }
  /** DeepL API translation when enabled with a saved key (#207). `from` null: DeepL recognises the language itself. */
  | { kind: "deepl"; from: string | null }
  /** A model is missing: `missing` pairs to download, and the engine with them when it is not there yet. */
  | { kind: "download"; pairs: [string, string][]; missing: number };

/**
 * What translates the text: the models on this PC, so the text never leaves it, or DeepL once the user switched it on and saved a key.
 * A missing model is offered for download, never fetched by itself.
 */
export function plan(text: string, from: string | null, to: string, status: Status, deepl = false): Plan {
  if (!text.trim()) return { kind: "empty" };
  if (text.length > MAX_CHARS) return { kind: "too-long" };
  if (from === to) return { kind: "same" };
  if (deepl) return { kind: "deepl", from };
  if (from === null) return { kind: "pick" };
  const pairs = pairsFor(from, to);
  const missing = pairs.filter(([f, t]) => !status.pairs.some(([p]) => p === `${f}-${t}`)).length;
  if (status.engine && missing === 0) return { kind: "local", pairs };
  return { kind: "download", pairs, missing };
}

/** The lines worth sending to the models (no empty ones), with where each goes back. */
export function linesOf(text: string): { lines: string[]; at: number[] } {
  const all = text.split("\n");
  const at = all.flatMap((l, i) => (l.trim() ? [i] : []));
  return { lines: at.map((i) => all[i].trim()), at };
}

/** The translation with the source's line breaks: each translated line where its source line was, the empty ones kept. */
export function joinLines(text: string, at: number[], out: string[]): string {
  const all = text.split("\n").map(() => "");
  at.forEach((i, k) => (all[i] = out[k] ?? ""));
  return all.join("\n");
}
