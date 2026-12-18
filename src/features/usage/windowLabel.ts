import { t } from "../../i18n";

const windowLabels: Record<string, string> = {
  session: "Session",
  weekly: "Woche",
  "weekly-opus": "Woche · Opus",
  "weekly-sonnet": "Woche · Sonnet",
  "session-3p": "Session · Claude/GPT",
  "weekly-3p": "Woche · Claude/GPT",
  daily: "Heute",
  monthly: "Monat",
  "key-limit": "Schlüssellimit",
  "monthly-tools": "Tool-Aufrufe im Monat",
};

/** The limit window's name, translated ("model:Opus" is just "Opus"). */
export function windowLabel(kind: string): string {
  if (kind.startsWith("model:") || kind.startsWith("item:")) return kind.slice(kind.indexOf(":") + 1);
  return t(windowLabels[kind] ?? kind);
}
