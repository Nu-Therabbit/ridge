// Custom providers as the settings keep them, and a script's answer as the cards, rings and notices read it. Pure.
import type { CustomReading, CustomUsageId, UsageProvider } from "../../../platform/services";

/** One Custom provider. Its key and the user's confirmation are not here: both stay in Credential Manager on this PC. */
export interface CustomProvider {
  id: string;
  name: string;
  script: string;
  site: string;
  /** Hosts the script may reach besides the site's own. */
  hosts: string[];
  /** Whether the script may reach addresses on this PC and its network. */
  allowLocal: boolean;
}

export const NAME_MAX = 32;
export const cleanName = (name: string): string => name.trim().slice(0, NAME_MAX);
const isId = (v: unknown): v is string => typeof v === "string" && /^[a-z0-9]{1,24}$/.test(v);
const str = (v: unknown) => (typeof v === "string" ? v : "");

/** Whatever was saved, or came in a backup, as valid providers: one per id, only the fields above. */
export function normalizeCustomProviders(v: unknown): CustomProvider[] {
  if (!Array.isArray(v)) return [];
  const out: CustomProvider[] = [];
  for (const raw of v) {
    if (typeof raw !== "object" || raw === null) continue;
    const p = raw as Record<string, unknown>;
    if (!isId(p.id) || out.some((x) => x.id === p.id)) continue;
    out.push({
      id: p.id,
      name: cleanName(str(p.name)),
      script: str(p.script),
      site: str(p.site),
      hosts: Array.isArray(p.hosts) ? p.hosts.filter((h): h is string => typeof h === "string" && h.trim() !== "") : [],
      allowLocal: p.allowLocal === true,
    });
  }
  return out;
}

const randomId = (random: ArrayLike<number> = crypto.getRandomValues(new Uint8Array(12))): string =>
  Array.from(random, (b) => "abcdefghijklmnopqrstuvwxyz0123456789"[b % 36]).join("");

export const newProvider = (script: string, random?: ArrayLike<number>, existing: readonly string[] = []): CustomProvider => {
  let id = randomId(random);
  if (!random) {
    while (existing.includes(id)) id = randomId();
  }
  return { id, name: "", script, site: "", hosts: [], allowLocal: false };
};

export const renameProvider = (list: readonly CustomProvider[], id: string, name: string): CustomProvider[] => {
  const clean = cleanName(name);
  return list.map((p) => (p.id === id ? { ...p, name: clean } : p));
};

export const moveProvider = (list: readonly CustomProvider[], id: string, by: number): CustomProvider[] => {
  const i = list.findIndex((p) => p.id === id);
  const j = i + by;
  if (i < 0 || j < 0 || j >= list.length) return [...list];
  const next = [...list];
  [next[i], next[j]] = [next[j], next[i]];
  return next;
};

export const reorderProviders = (list: readonly CustomProvider[], ids: readonly string[]): CustomProvider[] => {
  const byId = new Map(list.map((p) => [p.id, p]));
  const ordered: CustomProvider[] = [];
  for (const id of ids) {
    const p = byId.get(id);
    if (!p) continue;
    ordered.push(p);
    byId.delete(id);
  }
  return [...ordered, ...byId.values()];
};

export const removeProvider = (list: readonly CustomProvider[], id: string): CustomProvider[] => list.filter((p) => p.id !== id);

export const usageIdOf = (id: string): CustomUsageId => `custom:${id}`;
export const isCustomId = (id: string): id is CustomUsageId => id.startsWith("custom:");

/** Hosts as typed into one field: separated by commas or spaces. */
export const hostList = (text: string): string[] => [...new Set(text.split(/[\s,]+/).filter(Boolean))];

/** A script's answer as a provider's data. Items with a percentage double as limit windows, for the rings and the notices. */
export function asProvider(id: string, reading: CustomReading): UsageProvider {
  const kinds = new Set<string>();
  const windows = reading.items.flatMap((item) => {
    if (item.percent === null) return [];
    let kind = `item:${item.label}`;
    for (let n = 2; kinds.has(kind); n++) kind = `item:${item.label} (${n})`;
    kinds.add(kind);
    return [{ kind, usedPercent: item.percent, resetsAt: item.resetsAt, windowSecs: item.windowSecs }];
  });
  return { id: usageIdOf(id), plan: reading.plan, windows, items: reading.items, error: reading.error, message: reading.message, updatedAt: reading.updatedAt };
}
