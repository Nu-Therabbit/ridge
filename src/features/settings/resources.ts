// Settings → Resources (ResourcesSettings.tsx): the options that cost the most, with an estimate each, and how the live figures read.
// The estimates were measured on one PC (crest-design 2026-11-25-memoria.md and 3/12, a Ryzen laptop at 200 %), as Task Manager's
// Memory column; they vary by PC. Pure, so it is tested without the app.

import type { ResourcesNow } from "../../platform/services";

export type ResourceId = "bar" | "barGlass" | "notchLive" | "genie" | "pomelo" | "fps";

/** One option: its label and estimate (keys for t()), and whether it is the bar's (gone where the bar is not offered). */
export interface ResourceRow { id: ResourceId; label: string; cost: string; bar: boolean }

const ROWS: ResourceRow[] = [
  { id: "bar", label: "Ridge-Taskleiste", cost: "Etwa 220 MB Arbeitsspeicher, dazu Grafikspeicher, solange die Leiste zeichnet", bar: true },
  { id: "barGlass", label: "Glas der Taskleiste", cost: "Etwa 20 bis 35 MB Arbeitsspeicher, dazu CPU und GPU, solange sich hinter der Leiste etwas bewegt", bar: true },
  { id: "notchLive", label: "Glas der geschlossenen Notch und Kapsel", cost: "Etwa 1,5 % eines Prozessorkerns, solange sich hinter der Notch etwas ändert; Arbeitsspeicher nicht gemessen", bar: false },
  { id: "genie", label: "Fensteranimation", cost: "Etwa 20 bis 40 MB Arbeitsspeicher, nur in der Minute nach dem Zeigen auf die Leiste", bar: true },
  { id: "pomelo", label: "Pomelo-Rad", cost: "Etwa 90 MB Arbeitsspeicher beim Start, als eigener Prozess", bar: false },
  { id: "fps", label: "Bilder pro Sekunde", cost: "Mehr CPU mit jeder Stufe über 10; wie viel, ist nicht gemessen", bar: false },
];

/** The rows this Ridge has: none of the bar's where the bar is not offered (the Store build), Pomelo's wheel only where it is. */
export function resourceRows(o: { barOffered: boolean; pomeloOffered: boolean }): ResourceRow[] {
  return ROWS.filter((r) => (o.barOffered || !r.bar) && (o.pomeloOffered || r.id !== "pomelo"));
}

const mb = (v: number) => `${Math.round(v)} MB`;
const pct = (v: number) => `${v.toFixed(1)} %`;

/** The live figures: whole MB, percents with one decimal. */
export function formatNow(n: ResourcesNow) {
  return { ram: mb(n.ramMb), cpu: pct(n.cpuPercent), gpu: pct(n.gpuPercent), crest: mb(n.crestMb), webview: mb(n.webviewMb), graphics: mb(n.graphicsMb), pomelo: mb(n.pomeloMb) };
}
