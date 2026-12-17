/*
 * Ridge's saved data as one file, and back: every `notch:` entry of the web view's storage (settings, notes, to-dos and the
 * tools' data). API keys and passwords are not in it; they stay in the system's credential store. A restore is put aside
 * and applied at the next start, before any store reads the storage (src/lib/restorePending.ts), so nothing still running
 * can write the old data back over it. Pure: the storage is passed in, with no external imports so historical removed-module
 * IDs from Crest backups remain recognized even after those modules are removed.
 */

/** The file layout; a newer one is refused rather than half read. */
export const BACKUP_FORMAT = 1;
const PREFIX = "notch:";
/** Outside the prefix, so a backup never holds a pending restore. */
export const PENDING_KEY = "ridge-restore";
const ACCEPTED_APPS = new Set(["Ridge", "Crest"]);

export interface Backup {
  /** Marks the file as Ridge's. */
  app: "Ridge";
  format: number;
  /** The Ridge version that wrote it ("" when unknown). */
  version: string;
  /** When it was made, ISO 8601 ("" when unknown). */
  created: string;
  /** Storage key → its value. */
  data: Record<string, unknown>;
}

export type BackupError = "not-backup" | "newer" | "empty";

export type StorageLike = Pick<Storage, "length" | "key" | "getItem" | "setItem" | "removeItem">;

/** Ridge's own entries, without the copies of unreadable values set aside under `.bad` (src/lib/store.ts). */
const ours = (key: string) => key.startsWith(PREFIX) && !key.endsWith(".bad");
const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null && !Array.isArray(v);

const REMOVED_TOOLS = new Set([
  "ask",
  "trading",
  "discord",
  "vault",
  "water",
  "terminal",
  "github",
  "leetcode",
  "habits",
  "teleprompter",
  "screentime",
  "wallpapers",
  "files",
]);

const REMOVED_PARTS = new Set([
  "discord",
  "github",
  "leetcode",
  "downloads",
  "crypto",
  "screentime",
  "timeline",
  "wallpaper",
  "revenue",
  "cloudflare",
]);

const REMOVED_SETTINGS_KEYS = new Set([
  "ask",
  "trading",
  "discord",
  "terminal",
  "github",
  "leetcode",
  "cloudflare",
  "screenTime",
  "wallpapers",
  "files",
  "pomelo",
  "plugins",
  "scriptMemory",
  "scriptApprovals",
]);

const REMOVED_STORAGE_PREFIXES = [
  "ask",
  "vault",
  "terminal",
  "portfolio",
  "trading",
  "pomelo",
  "files",
  "plugin",
  "plugins",
  "screentime",
  "github",
  "leetcode",
  "wallpaper",
  "wallpapers",
  "habits",
  "water",
  "teleprompter",
  "quotes",
  "discord",
  "revenue",
  "stripe",
  "cloudflare",
  "downloads",
  "pet",
  "daily-count",
  "count-day",
  "count",
] as const;

const PROVIDER_SHAPE_KEYS = [
  "script",
  "site",
  "siteUrl",
  "allowedHosts",
  "approved",
  "approvedHash",
  "approvalHash",
  "approvedAt",
  "confirmed",
  "confirmedHash",
  "confirmedAt",
  "active",
  "enabled",
  "memory",
  "scriptMemory",
] as const;

const APPROVAL_FIELDS = [
  "approved",
  "approvedHash",
  "approvalHash",
  "approvedAt",
  "confirmed",
  "confirmedHash",
  "confirmedAt",
] as const;

const matchesPrefix = (suffix: string, prefix: string): boolean =>
  suffix === prefix || suffix.startsWith(`${prefix}-`) || suffix.startsWith(`${prefix}:`);

const isScriptMemoryKey = (key: string): boolean => {
  const suffix = key.slice(PREFIX.length);
  return /^(?:.*[-:])?(?:script|custom-providers?|usage)-memory(?:[-:].*)?$/.test(suffix);
};

const isScriptApprovalKey = (key: string): boolean => {
  const suffix = key.slice(PREFIX.length);
  return /^(?:.*[-:])?(?:script|custom-providers?)-approvals?(?:[-:].*)?$/.test(suffix);
};

const isRemovedToolId = (id: string): boolean => REMOVED_TOOLS.has(id) || id.startsWith("plugin:");
const isRemovedPartId = (id: string): boolean => REMOVED_PARTS.has(id) || id.startsWith("plugin:");
const isRemovedBarItem = (id: string): boolean =>
  isRemovedPartId(id) || (id.startsWith("tool:") && isRemovedToolId(id.slice(5)));

const isDroppedImportKey = (key: string): boolean => {
  const suffix = key.slice(PREFIX.length);
  return (
    isScriptMemoryKey(key) ||
    isScriptApprovalKey(key) ||
    REMOVED_STORAGE_PREFIXES.some((p) => matchesPrefix(suffix, p))
  );
};

function omitKeys(obj: Record<string, unknown>, shouldDrop: (key: string) => boolean): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (const [k, v] of Object.entries(obj)) {
    if (!shouldDrop(k)) out[k] = v;
  }
  return out;
}

// Ticket 18 completes the custom-provider side and should align its storage key/field names with this sanitizer.
function sanitizeCustomProvider(raw: Record<string, unknown>, stripApproval: boolean): Record<string, unknown> {
  const out: Record<string, unknown> = { ...raw };
  delete out.memory;
  delete out.scriptMemory;
  if (stripApproval) {
    for (const field of APPROVAL_FIELDS) delete out[field];
    if ("active" in out) out.active = false;
    if ("enabled" in out) out.enabled = false;
  }
  return out;
}

function sanitizeCustomProviders(value: unknown, stripApproval: boolean): unknown {
  if (Array.isArray(value)) {
    return value.map((item) => (isRecord(item) ? sanitizeCustomProvider(item, stripApproval) : item));
  }
  if (isRecord(value)) {
    if (PROVIDER_SHAPE_KEYS.some((k) => k in value)) {
      return sanitizeCustomProvider(value, stripApproval);
    }
    const out: Record<string, unknown> = {};
    for (const [k, v] of Object.entries(value)) {
      out[k] = isRecord(v) ? sanitizeCustomProvider(v, stripApproval) : v;
    }
    return out;
  }
  return value;
}

function stripSettingsScriptMemory(raw: Record<string, unknown>): Record<string, unknown> {
  const hasTop = "scriptMemory" in raw || "customProviders" in raw || "customProvider" in raw;
  const hasAiUsage =
    isRecord(raw.aiUsage) && ("customProviders" in raw.aiUsage || "customProvider" in raw.aiUsage);
  if (!hasTop && !hasAiUsage) return raw;
  const out: Record<string, unknown> = { ...raw };
  delete out.scriptMemory;
  if ("customProviders" in out) out.customProviders = sanitizeCustomProviders(out.customProviders, false);
  if ("customProvider" in out) out.customProvider = sanitizeCustomProviders(out.customProvider, false);
  if (isRecord(out.aiUsage) && ("customProviders" in out.aiUsage || "customProvider" in out.aiUsage)) {
    const aiUsage: Record<string, unknown> = { ...out.aiUsage };
    if ("customProviders" in aiUsage) aiUsage.customProviders = sanitizeCustomProviders(aiUsage.customProviders, false);
    if ("customProvider" in aiUsage) aiUsage.customProvider = sanitizeCustomProviders(aiUsage.customProvider, false);
    out.aiUsage = aiUsage;
  }
  return out;
}

function sanitizeSettings(raw: Record<string, unknown>): Record<string, unknown> {
  const s: Record<string, unknown> = { ...raw };
  for (const key of REMOVED_SETTINGS_KEYS) delete s[key];

  if (Array.isArray(s.tools)) {
    s.tools = s.tools.filter((t) => !(isRecord(t) && typeof t.id === "string" && isRemovedToolId(t.id)));
  }

  if (isRecord(s.closed)) {
    const closed: Record<string, unknown> = { ...s.closed };
    delete closed.pet;
    delete closed.downloadAlerts;
    if (Array.isArray(closed.order)) {
      closed.order = closed.order.filter((id) => !(typeof id === "string" && isRemovedPartId(id)));
    }
    if (isRecord(closed.parts)) {
      closed.parts = omitKeys(closed.parts, isRemovedPartId);
    }
    if (isRecord(closed.statusAlerts) && "hideOsd" in closed.statusAlerts) {
      closed.statusAlerts = { ...closed.statusAlerts, hideOsd: false };
    }
    s.closed = closed;
  }

  if (isRecord(s.taskbar)) {
    const taskbar: Record<string, unknown> = { ...s.taskbar };
    if ("enabled" in taskbar) taskbar.enabled = false;
    if ("winKeys" in taskbar) taskbar.winKeys = false;
    delete taskbar.windowAnimation;
    delete taskbar.glassLook;
    delete taskbar.plusDock;
    delete taskbar.coin;
    delete taskbar.stock;
    delete taskbar.marketRange;
    if (isRecord(taskbar.zones)) {
      const zones: Record<string, unknown> = { ...taskbar.zones };
      for (const [z, list] of Object.entries(zones)) {
        if (Array.isArray(list)) {
          zones[z] = list.filter((item) => !(typeof item === "string" && isRemovedBarItem(item)));
        }
      }
      taskbar.zones = zones;
    }
    if (isRecord(taskbar.variants)) {
      taskbar.variants = omitKeys(taskbar.variants, isRemovedPartId);
    }
    s.taskbar = taskbar;
  }

  if (isRecord(s.notices)) {
    const notices: Record<string, unknown> = { ...s.notices };
    if ("hideBanners" in notices) notices.hideBanners = false;
    if ("sound" in notices) notices.sound = "off";
    s.notices = notices;
  }

  if (isRecord(s.behavior)) {
    const behavior: Record<string, unknown> = { ...s.behavior };
    if ("keepRoom" in behavior) behavior.keepRoom = false;
    for (const mapKey of ["toolHotkeys", "sizes", "textSizes"] as const) {
      const map = behavior[mapKey];
      if (isRecord(map)) behavior[mapKey] = omitKeys(map, isRemovedToolId);
    }
    if (typeof behavior.openOn === "string" && isRemovedToolId(behavior.openOn)) {
      delete behavior.openOn;
    }
    s.behavior = behavior;
  }

  if (isRecord(s.productivity)) {
    const productivity: Record<string, unknown> = { ...s.productivity };
    delete productivity.water;
    delete productivity.quotes;
    s.productivity = productivity;
  }

  if (isRecord(s.updates)) {
    const updates: Record<string, unknown> = { ...s.updates };
    delete updates.count;
    s.updates = updates;
  }

  if (isRecord(s.translate)) {
    const translate: Record<string, unknown> = { ...s.translate };
    delete translate.provider;
    s.translate = translate;
  }

  if ("customProviders" in s) s.customProviders = sanitizeCustomProviders(s.customProviders, true);
  if ("customProvider" in s) s.customProvider = sanitizeCustomProviders(s.customProvider, true);
  if (isRecord(s.aiUsage) && ("customProviders" in s.aiUsage || "customProvider" in s.aiUsage)) {
    const aiUsage: Record<string, unknown> = { ...s.aiUsage };
    if ("customProviders" in aiUsage) aiUsage.customProviders = sanitizeCustomProviders(aiUsage.customProviders, true);
    if ("customProvider" in aiUsage) aiUsage.customProvider = sanitizeCustomProviders(aiUsage.customProvider, true);
    s.aiUsage = aiUsage;
  }

  return s;
}

function sanitizeImportData(raw: Record<string, unknown>): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (const [key, value] of Object.entries(raw)) {
    if (!ours(key) || isDroppedImportKey(key)) continue;
    if (key === "notch:settings") {
      if (!isRecord(value)) continue;
      out[key] = sanitizeSettings(value);
    } else if (key === "notch:custom-providers" || key === "notch:custom-provider") {
      out[key] = sanitizeCustomProviders(value, true);
    } else {
      out[key] = value;
    }
  }
  return out;
}

function keys(storage: StorageLike): string[] {
  const out: string[] = [];
  for (let i = 0; i < storage.length; i++) {
    const key = storage.key(i);
    if (key !== null) out.push(key);
  }
  return out;
}

export function collectBackup(storage: StorageLike, version: string, now = new Date()): Backup {
  const data: Record<string, unknown> = {};
  for (const key of keys(storage).filter(ours).sort()) {
    if (isScriptMemoryKey(key)) continue;
    const raw = storage.getItem(key);
    if (raw === null) continue;
    try {
      const parsed: unknown = JSON.parse(raw);
      if (key === "notch:custom-providers" || key === "notch:custom-provider") {
        data[key] = sanitizeCustomProviders(parsed, false);
      } else if (key === "notch:settings" && isRecord(parsed)) {
        data[key] = stripSettingsScriptMemory(parsed);
      } else {
        data[key] = parsed;
      }
    } catch {
      // Not JSON: no store wrote it, so it is not data a restore could give back.
    }
  }
  return { app: "Ridge", format: BACKUP_FORMAT, version, created: now.toISOString(), data };
}

/** A file's text as a backup, with only kept Ridge entries sanitized; or why it is none. */
export function readBackup(text: string): { backup: Backup } | { error: BackupError } {
  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch {
    return { error: "not-backup" };
  }
  const b = parsed as Partial<Record<keyof Backup, unknown>> | null;
  if (
    !b ||
    typeof b !== "object" ||
    typeof b.app !== "string" ||
    !ACCEPTED_APPS.has(b.app) ||
    typeof b.format !== "number" ||
    !Number.isFinite(b.format) ||
    b.format < 1
  ) {
    return { error: "not-backup" };
  }
  if (b.format > BACKUP_FORMAT) return { error: "newer" };
  if (!b.data || typeof b.data !== "object" || Array.isArray(b.data)) return { error: "not-backup" };
  const data = sanitizeImportData(b.data as Record<string, unknown>);
  if (Object.keys(data).length === 0) return { error: "empty" };
  return {
    backup: {
      app: "Ridge",
      format: b.format,
      version: typeof b.version === "string" ? b.version : "",
      created: typeof b.created === "string" ? b.created : "",
      data,
    },
  };
}

/** Puts `backup` aside for the next start. Throws when the storage is full, and then nothing has changed. */
export function scheduleRestore(storage: StorageLike, backup: Backup) {
  storage.setItem(PENDING_KEY, JSON.stringify(backup));
}

export type RestoreResult = { restored: Backup } | { failed: true } | null;

/**
 * At start, before any store reads the storage: replaces all of Ridge's entries with a pending backup's, all or nothing.
 * `restored` when it did, `failed` when it could not (a full storage puts the old entries back), null without one.
 */
export function applyPendingRestore(storage: StorageLike): RestoreResult {
  const raw = storage.getItem(PENDING_KEY);
  if (raw === null) return null;
  // Taken out first: it frees its room, and a restore that fails must not run again on every start.
  storage.removeItem(PENDING_KEY);
  const read = readBackup(raw);
  if ("error" in read) return { failed: true };
  const before = keys(storage).filter(ours).map((key) => [key, storage.getItem(key)] as const);
  try {
    for (const [key] of before) storage.removeItem(key);
    for (const [key, value] of Object.entries(read.backup.data)) storage.setItem(key, JSON.stringify(value));
    return { restored: read.backup };
  } catch {
    for (const key of keys(storage).filter(ours)) storage.removeItem(key);
    for (const [key, value] of before) if (value !== null) storage.setItem(key, value);
    return { failed: true };
  }
}
