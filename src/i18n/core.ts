/*
 * The pure part of the translation (no dictionary, no DOM), so tests and scripts can run it:
 * the lookup, the Intl locale, the patterns for Rust's German error texts and the test for German text.
 */

export type Dict = Record<string, string>;

/** The Intl locale (numbers, dates, weekdays): the system's own when it is English, so its region's formats stay (en-US), otherwise British. */
export function localeFor(systemTag: string | undefined): string {
  try {
    if (systemTag && new Intl.Locale(systemTag).language === "en") return systemTag;
  } catch {
    // Not a language tag.
  }
  return "en-GB";
}

/** One entry: the dictionary's text, else the id itself, which is already English in newer code. An empty entry counts as missing. */
export function translate(id: string, vars: Record<string, string | number> | undefined, dict: Dict): string {
  const s = dict[id] || id;
  // One pass, so a value that contains "{x}" is never replaced again.
  return vars ? s.replace(/\{(\w+)\}/g, (m, k: string) => (k in vars ? String(vars[k]) : m)) : s;
}

/**
 * Rust's error texts (files, sign-ins, web requests) arrive in German. Fixed ones are dictionary ids
 * themselves; these carry a detail and map to an id with named placeholders.
 */
const backendPatterns: [RegExp, string][] = [
  [/^Schlüssel abgelehnt \((\d+)\): (.*)$/s, "Schlüssel abgelehnt ({code}): {text}"],
  [/^Fehler (\d+): (.*)$/s, "Fehler {code}: {text}"],
  [/^Keine Verbindung: (.*)$/s, "Keine Verbindung: {text}"],
  [/^Verbindung abgebrochen: (.*)$/s, "Verbindung abgebrochen: {text}"],
  [/^Limit erreicht \(429\): (.*)$/s, "Limit erreicht (429): {text}"],
];

export function backendText(msg: string, t: (id: string, vars?: Record<string, string>) => string): string {
  for (const [re, id] of backendPatterns) {
    const m = re.exec(msg);
    if (!m) continue;
    const names = [...id.matchAll(/\{(\w+)\}/g)].map((x) => x[1]);
    return t(id, Object.fromEntries(names.map((n, i) => [n, m[i + 1]])));
  }
  return t(msg);
}

// Words that are German and not also English ("die", "war", "am" are left out).
const GERMAN_WORDS = new RegExp(
  "(?<![\\p{L}])(" +
    "der|das|den|dem|des|und|oder|nicht|kein|keine|keinen|keiner|ein|eine|einen|einem|einer|mit|von|zum|zur|auf|bei|nach|ist|sind|wird|werden|" +
    "kann|konnte|noch|nur|schon|wie|wenn|beim|vom|ohne|mehr|alle|sich|auch|bitte|gerade|jetzt|heute|morgen|gestern|neu|neue|neuer|suchen|" +
    "zu|wenig|gilt|einstellungen|datei|dateien|woche|ziehen|fehler|leiste|taskleiste|bildschirm|ordner|gefunden|verbindung" +
    ")(?![\\p{L}])",
  "iu",
);

/** Whether a text reads as German. A German id needs its English in en.json; English written in code is shown as it is. */
export function looksGerman(text: string): boolean {
  return /[äöüÄÖÜß]/.test(text) || GERMAN_WORDS.test(text);
}

const words = (text: string): string[] => text.toLowerCase().match(/\p{L}{3,}/gu) ?? [];

/**
 * A test for ids that need their English in the dictionary, for `npm run i18n`: the German ids there were when the interface
 * became English only (scripts/german-ids.json, so a deleted entry or a plain noun like "Wetter" is caught), text with a word
 * only those ids use, and text that reads as German.
 */
export function needsEnglish(germanIds: readonly string[], dict: Dict): (text: string) => boolean {
  const known = new Set(germanIds);
  const english = new Set(Object.values(dict).flatMap(words));
  const german = new Set(germanIds.flatMap(words).filter((w) => !english.has(w)));
  return (text) => known.has(text) || looksGerman(text) || words(text.replace(/\{\w+\}/g, " ")).some((w) => german.has(w));
}
