import { en } from "./en";
import { backendText, localeFor, translate } from "./core";

/*
 * The interface is English. Older text is written in the code as a German id, which `en.json` turns into English;
 * new text is written in English and needs no entry. Placeholders: t("{n} min ago", { n: 5 }).
 */

/** The interface's language, for what takes a language code (web requests, default targets). */
export function lang(): "en" {
  return "en";
}

export function t(id: string, vars?: Record<string, string | number>): string {
  return translate(id, vars, en);
}

/** Locale for Intl (numbers, dates, weekdays). */
export function locale(): string {
  return localeFor(navigator.language);
}

/** Error texts from Rust arrive in German; translated like any other id. */
export function tBackend(msg: string): string {
  return backendText(msg, t);
}
