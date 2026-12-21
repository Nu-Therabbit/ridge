import { normalizeCustomProviders } from "../features/usage/custom/model.ts";
import { test } from "node:test";
import assert from "node:assert/strict";
import { applyPendingRestore, BACKUP_FORMAT, collectBackup, PENDING_KEY, readBackup, scheduleRestore, type StorageLike } from "./backup.ts";
import { normalizeClosed } from "../notch/row/parts.ts";
import { normalizeTaskbar } from "../features/taskbar/model.ts";
import { normalizeNotices } from "../features/notices/rules.ts";
import { normalizeWindow } from "../features/window/model.ts";

/** An in-memory storage; `full` says which writes a full localStorage would refuse. */
function memory(entries: Record<string, string> = {}, full: (key: string, value: string) => boolean = () => false): StorageLike & { dump(): Record<string, string> } {
  const map = new Map(Object.entries(entries));
  return {
    get length() {
      return map.size;
    },
    key: (i: number) => [...map.keys()][i] ?? null,
    getItem: (k: string) => map.get(k) ?? null,
    setItem(k: string, v: string) {
      if (full(k, v)) throw new DOMException("full", "QuotaExceededError");
      map.set(k, v);
    },
    removeItem: (k: string) => void map.delete(k),
    dump: () => Object.fromEntries(map),
  };
}

const now = new Date("2026-11-10T14:05:01Z");

test("a backup holds Ridge's own entries, parsed, and omits script memory", () => {
  const storage = memory({
    "notch:settings": JSON.stringify({
      lang: "it",
      scriptMemory: { x: 1 },
      customProviders: [{ id: "p1", name: "My API", script: "function fetchUsage(){}", memory: { cursor: 9 }, scriptMemory: "secret" }],
    }),
    "notch:note": '"Buy milk"',
    "notch:custom-providers": JSON.stringify([{ id: "p1", name: "My API", memory: { a: 1 }, scriptMemory: "x" }]),
    "notch:script-memory": '{"p1":{"a":1}}',
    "notch:custom-provider-memory": '{"p1":{"a":1}}',
    "notch:settings.bad": "{broken",
    "notch:weird": "not json",
    "other-app": "1",
    [PENDING_KEY]: "{}",
  });
  assert.deepEqual(collectBackup(storage, "1.1.0", now), {
    app: "Ridge",
    format: 1,
    version: "1.1.0",
    created: "2026-11-10T14:05:01.000Z",
    data: {
      "notch:custom-providers": [{ id: "p1", name: "My API" }],
      "notch:note": "Buy milk",
      "notch:settings": {
        lang: "it",
        customProviders: [{ id: "p1", name: "My API", script: "function fetchUsage(){}" }],
      },
    },
  });
});

test("reading a file: accepts Ridge and Crest labels, rejects bad formats and empty-after-filter backups", () => {
  const backup = collectBackup(memory({ "notch:note": '"x"' }), "1.1.0", now);
  assert.deepEqual(readBackup(JSON.stringify(backup)), { backup });
  assert.deepEqual(readBackup(JSON.stringify({ ...backup, app: "Crest" })), { backup });
  assert.deepEqual(readBackup("not json"), { error: "not-backup" });
  assert.deepEqual(readBackup("null"), { error: "not-backup" });
  assert.deepEqual(readBackup(JSON.stringify({ ...backup, app: "Other" })), { error: "not-backup" });
  assert.deepEqual(readBackup(JSON.stringify({ ...backup, format: 0 })), { error: "not-backup" });
  assert.deepEqual(readBackup(JSON.stringify({ ...backup, format: -1 })), { error: "not-backup" });
  assert.deepEqual(readBackup(JSON.stringify({ ...backup, data: [] })), { error: "not-backup" });
  assert.deepEqual(readBackup(JSON.stringify({ ...backup, format: 2 })), { error: "newer" });
  // Keys that are not Ridge's or belong only to removed modules / plugins / script memory are dropped.
  assert.deepEqual(readBackup(JSON.stringify({ ...backup, data: { "other-app": 1, "notch:x.bad": "y" } })), { error: "empty" });
  assert.deepEqual(
    readBackup(
      JSON.stringify({
        ...backup,
        data: {
          "notch:ask-chat": [],
          "notch:plugins": ["a"],
          "notch:plugin:demo": { count: 1 },
          "notch:script-memory": { p1: 1 },
        },
      }),
    ),
    { error: "empty" },
  );
  const read = readBackup(JSON.stringify({ ...backup, version: 3, data: { "notch:note": "x", evil: 1 } }));
  assert.deepEqual(read, { backup: { ...backup, version: "", data: { "notch:note": "x" } } });
});

test("a pending restore replaces all of Ridge's entries at the next start, once", () => {
  const storage = memory({ "notch:settings": '{"lang":"de"}', "notch:todo-projects": '{"tasks":[]}', "notch:settings.bad": "{x", "other-app": "1" });
  const backup = collectBackup(memory({ "notch:settings": '{"lang":"it"}', "notch:note": '"From the backup"' }), "1.1.0", now);
  scheduleRestore(storage, backup);
  const applied = applyPendingRestore(storage);
  assert.ok(applied && "restored" in applied);
  // Entries the backup lacks are gone; set-aside copies and other apps' entries stay.
  const { "notch:settings": settings, ...rest } = storage.dump();
  assert.deepEqual(rest, { "notch:settings.bad": "{x", "other-app": "1", "notch:note": '"From the backup"' });
  assert.equal(JSON.parse(settings).lang, "it");
  assert.equal(applyPendingRestore(storage), null);
});

test("a restore that does not fit leaves the old data, and does not try again", () => {
  const old = { "notch:settings": '{"lang":"de"}', "notch:note": '"Old note"' };
  const backup = collectBackup(memory({ "notch:settings": '{"lang":"it"}', "notch:note": '"New note"' }), "1.1.0", now);
  // The second restored entry finds the storage full.
  const storage = memory(old, (key, value) => key === "notch:note" && value === '"New note"');
  scheduleRestore(storage, backup);
  assert.deepEqual(applyPendingRestore(storage), { failed: true });
  assert.deepEqual(storage.dump(), old);
  assert.equal(applyPendingRestore(storage), null);
  // A broken pending entry is dropped too, and nothing else changes.
  storage.setItem(PENDING_KEY, "{");
  assert.deepEqual(applyPendingRestore(storage), { failed: true });
  assert.deepEqual(storage.dump(), old);
});

test("scheduling into a full storage throws and changes nothing", () => {
  const storage = memory({ "notch:note": '"Old"' }, (key) => key === PENDING_KEY);
  const backup = collectBackup(memory({ "notch:note": '"New"' }), "1.1.0", now);
  assert.throws(() => scheduleRestore(storage, backup));
  assert.deepEqual(storage.dump(), { "notch:note": '"Old"' });
});

function richBackupPayload(app: "Crest" | "Ridge") {
  return {
    app,
    format: 1,
    version: "1.4.4",
    created: "2026-11-10T14:05:01.000Z",
    data: {
      "notch:note": "Keep this note",
      "notch:todo-projects": { projects: [{ id: "inbox", name: "Inbox" }], active: "inbox", tasks: [{ id: "t1", title: "Ship Ridge" }] },
      "notch:shelf": [{ kind: "text", text: "snippet" }],
      "notch:scratchpad": { lang: "typescript", texts: { typescript: "const x = 1;" } },
      "notch:timer": { remaining: 60 },
      // Removed-module & plugin storage keys
      "notch:ask-chat": [{ role: "user", text: "hi" }],
      "notch:vault-generator": { length: 24 },
      "notch:portfolio-manual": [{ ticker: "AAPL" }],
      "notch:trading-range": "1w",
      "notch:wallpaper-show": { at: 123 },
      "notch:habits": { habits: [{ id: "h1" }] },
      "notch:water": { log: [{ ml: 250 }] },
      "notch:teleprompter": { text: "hello" },
      "notch:daily-count": "2026-11-10",
      "notch:plugins": [{ id: "demo" }],
      "notch:plugin:demo": { count: 42 },
      // Script memory & approval keys
      "notch:script-memory": { p1: { token: "abc" } },
      "notch:custom-provider-memory": { p1: { token: "abc" } },
      "notch:script-approvals": { p1: true },
      "notch:custom-providers": [
        {
          id: "p1",
          name: "Acme AI",
          script: "export function fetchUsage(ctx) { return []; }",
          site: "https://api.acme.example",
          allowedHosts: ["api.acme.example"],
          approved: true,
          approvedHash: "deadbeef",
          confirmed: true,
          active: true,
          enabled: true,
          memory: { lastCursor: "99" },
          scriptMemory: "leaked",
        },
      ],
      "notch:settings": {
        openMode: "click",
        tools: [
          { id: "overview", enabled: true },
          { id: "notes", enabled: true },
          { id: "ask", enabled: true },
          { id: "vault", enabled: true },
          { id: "plugin:demo", enabled: true },
        ],
        ask: { provider: "openai" },
        trading: { env: "live", base: "USD" },
        terminal: { shell: "pwsh" },
        github: { user: "alice", repo: "r" },
        leetcode: { user: "alice" },
        discord: { clientId: "123" },
        cloudflare: { zone: "z" },
        screenTime: { on: true },
        wallpapers: { source: "bing" },
        files: { outDir: "C:\\tmp" },
        pomelo: { wheel: true },
        plugins: { installed: ["demo"] },
        scriptMemory: { p1: 1 },
        scriptApprovals: { p1: true },
        closed: {
          order: ["timer", "discord", "rings", "github", "plugin:demo", "clock"],
          parts: { timer: true, discord: true, rings: true, github: true, "plugin:demo": true, clock: false },
          downloadAlerts: true,
          pet: { id: "cat", size: 48, side: "right" },
          statusAlerts: { volume: true, brightness: true, hideOsd: true },
        },
        taskbar: {
          enabled: true,
          winKeys: true,
          height: 48,
          windowAnimation: "genie",
          glassLook: "plus",
          plusDock: true,
          coin: "ETH",
          stock: "MSFT",
          marketRange: "1m",
          zones: {
            left: ["start", "apps"],
            center: ["tool:notes", "tool:ask", "tool:plugin:demo", "github"],
            right: ["weather", "crypto", "revenue", "tray", "crest"],
          },
          variants: { weather: "hours", github: "overview", crypto: "stock", revenue: "mrr" },
        },
        notices: {
          enabled: true,
          hideBanners: true,
          sound: "chime",
          rules: { "app.example": "mute" },
        },
        behavior: {
          scale: 110,
          keepRoom: true,
          openOn: "ask",
          toolHotkeys: { notes: "Ctrl+Alt+KeyN", ask: "Ctrl+Alt+KeyA", "plugin:demo": "F9" },
          sizes: { notes: { w: 400, h: 300 }, vault: { w: 400, h: 300 }, "plugin:demo": { w: 300, h: 200 } },
          textSizes: { notes: 110, terminal: 120 },
        },
        productivity: {
          reminderSound: true,
          quotes: true,
          water: { goal: 2000 },
        },
        updates: { auto: true, count: true },
        translate: { target: "en", provider: true, deepl: true },
        customProviders: {
          p2: {
            name: "Second",
            script: "export function fetchUsage() { return []; }",
            site: "https://second.example",
            allowedHosts: ["second.example"],
            approved: true,
            confirmed: true,
            active: true,
            enabled: true,
            memory: { count: 2 },
          },
        },
      },
    },
  };
}

test("importing a Crest backup drops removed modules/plugins, turns off Windows-changing features, and strips script memory & approvals", () => {
  const crestText = JSON.stringify(richBackupPayload("Crest"));
  const read = readBackup(crestText);
  assert.ok("backup" in read);
  assert.equal(read.backup.app, "Ridge");

  const storage = memory({ "notch:note": '"Old"', "other-app": "keep" });
  scheduleRestore(storage, read.backup);
  const applied = applyPendingRestore(storage);
  assert.ok(applied && "restored" in applied);

  const dump = storage.dump();
  assert.equal(dump["other-app"], "keep");
  assert.equal(JSON.parse(dump["notch:note"]), "Keep this note");
  assert.deepEqual(JSON.parse(dump["notch:todo-projects"]), {
    projects: [{ id: "inbox", name: "Inbox" }],
    active: "inbox",
    tasks: [{ id: "t1", title: "Ship Ridge" }],
  });
  assert.deepEqual(JSON.parse(dump["notch:shelf"]), [{ kind: "text", text: "snippet" }]);
  assert.deepEqual(JSON.parse(dump["notch:scratchpad"]), { lang: "typescript", texts: { typescript: "const x = 1;" } });
  assert.deepEqual(JSON.parse(dump["notch:timer"]), { remaining: 60 });

  for (const dropped of [
    "notch:ask-chat",
    "notch:vault-generator",
    "notch:portfolio-manual",
    "notch:trading-range",
    "notch:wallpaper-show",
    "notch:habits",
    "notch:water",
    "notch:teleprompter",
    "notch:daily-count",
    "notch:plugins",
    "notch:plugin:demo",
    "notch:script-memory",
    "notch:custom-provider-memory",
    "notch:script-approvals",
  ]) {
    assert.equal(dump[dropped], undefined, `expected ${dropped} to be dropped`);
  }

  assert.deepEqual(JSON.parse(dump["notch:custom-providers"]), [
    {
      id: "p1",
      name: "Acme AI",
      script: "export function fetchUsage(ctx) { return []; }",
      site: "https://api.acme.example",
      allowedHosts: ["api.acme.example"],
      active: false,
      enabled: false,
    },
  ]);

  const settings = JSON.parse(dump["notch:settings"]);
  assert.equal(settings.openMode, "click");
  // Removed tools stay listed but off until their modules are gone, so the settings cannot add them back switched on.
  assert.deepEqual(settings.tools.slice(0, 2), [
    { id: "overview", enabled: true },
    { id: "notes", enabled: true },
  ]);
  assert.deepEqual(
    settings.tools.slice(2).filter((t: { enabled: boolean }) => t.enabled),
    [],
  );
  assert.ok(settings.tools.some((t: { id: string }) => t.id === "ask"));
  assert.ok(!settings.tools.some((t: { id: string }) => t.id.startsWith("plugin:")));
  for (const k of ["ask", "trading", "terminal", "github", "leetcode", "discord", "cloudflare", "screenTime", "wallpapers", "files", "pomelo", "plugins", "scriptMemory", "scriptApprovals"]) {
    assert.equal(settings[k], undefined, `expected settings.${k} to be dropped`);
  }

  // Six Windows-changing features forced off, non-Windows settings kept
  assert.equal(settings.taskbar.enabled, false);
  assert.equal(settings.taskbar.winKeys, false);
  assert.equal(settings.taskbar.height, 48);
  assert.equal(settings.closed.statusAlerts.hideOsd, false);
  assert.equal(settings.closed.statusAlerts.volume, true);
  assert.equal(settings.notices.hideBanners, false);
  assert.equal(settings.notices.sound, "off");
  assert.equal(settings.notices.enabled, true);
  assert.deepEqual(settings.notices.rules, { "app.example": "mute" });
  assert.equal(settings.behavior.keepRoom, false);
  assert.equal(settings.behavior.scale, 110);

  // Removed items inside kept settings objects are cleaned
  assert.deepEqual(settings.closed.order, ["timer", "rings", "clock"]);
  assert.deepEqual(settings.closed.parts, {
    timer: true,
    rings: true,
    clock: false,
    discord: false,
    github: false,
    leetcode: false,
    downloads: false,
    crypto: false,
    screentime: false,
    timeline: false,
    wallpaper: false,
    revenue: false,
    cloudflare: false,
  });
  assert.equal(settings.closed.pet, undefined);
  assert.equal(settings.closed.downloadAlerts, undefined);
  assert.deepEqual(settings.taskbar.zones, {
    left: ["start", "apps"],
    center: ["tool:notes"],
    right: ["weather", "tray", "crest"],
  });
  assert.deepEqual(settings.taskbar.variants, { weather: "hours" });
  assert.equal(settings.behavior.openOn, undefined);
  assert.deepEqual(settings.behavior.toolHotkeys, { notes: "Ctrl+Alt+KeyN" });
  assert.deepEqual(settings.behavior.sizes, { notes: { w: 400, h: 300 } });
  assert.deepEqual(settings.behavior.textSizes, { notes: 110 });
  assert.deepEqual(settings.productivity, { reminderSound: true });
  assert.deepEqual(settings.updates, { auto: true });
  assert.deepEqual(settings.translate, { target: "en", deepl: false }, "a restore never turns DeepL on");
  assert.deepEqual(settings.customProviders, {
    p2: {
      name: "Second",
      script: "export function fetchUsage() { return []; }",
      site: "https://second.example",
      allowedHosts: ["second.example"],
      active: false,
      enabled: false,
    },
  });
});

test("a Ridge backup and a Crest backup edited to carry the Ridge label are sanitized identically", () => {
  const fromCrest = readBackup(JSON.stringify(richBackupPayload("Crest")));
  const editedToRidge = readBackup(JSON.stringify(richBackupPayload("Ridge")));
  assert.ok("backup" in fromCrest && "backup" in editedToRidge);
  assert.deepEqual(editedToRidge.backup, fromCrest.backup);

  const crestStorage = memory();
  scheduleRestore(crestStorage, fromCrest.backup);
  applyPendingRestore(crestStorage);

  const ridgeStorage = memory();
  scheduleRestore(ridgeStorage, editedToRidge.backup);
  applyPendingRestore(ridgeStorage);

  assert.deepEqual(ridgeStorage.dump(), crestStorage.dump());
});

test("applyPendingRestore still sanitizes an unsanitized Crest backup written directly to PENDING_KEY", () => {
  const storage = memory({
    [PENDING_KEY]: JSON.stringify(richBackupPayload("Crest")),
    "notch:note": '"Before"',
  });
  const res = applyPendingRestore(storage);
  assert.ok(res && "restored" in res);
  const dump = storage.dump();
  assert.equal(dump["notch:ask-chat"], undefined);
  assert.equal(dump["notch:script-memory"], undefined);
  const settings = JSON.parse(dump["notch:settings"]);
  assert.equal(settings.taskbar.enabled, false);
  assert.equal(settings.taskbar.winKeys, false);
  assert.equal(settings.closed.statusAlerts.hideOsd, false);
  assert.equal(settings.notices.hideBanners, false);
  assert.equal(settings.notices.sound, "off");
  assert.equal(settings.behavior.keepRoom, false);
});

/** The restored settings as the app loads them: each section through the normalizer the settings store uses. */
function loaded(settings: Record<string, unknown>) {
  const display = settings.display as { visibility?: string } | undefined;
  return {
    closed: normalizeClosed(settings.closed),
    taskbar: normalizeTaskbar(settings.taskbar),
    notices: normalizeNotices(settings.notices),
    behavior: normalizeWindow(settings.behavior, display?.visibility),
  };
}

function importedSettings(settings: unknown): Record<string, unknown> {
  const read = readBackup(JSON.stringify({ app: "Crest", format: 1, data: { "notch:settings": settings } }));
  assert.ok("backup" in read);
  return read.backup.data["notch:settings"] as Record<string, unknown>;
}

test("the features that change Windows load off from any imported settings, whatever shape their sections have", () => {
  const shapes: unknown[] = [
    {},
    { taskbar: "on", closed: 1, notices: null, behavior: [] },
    { taskbar: { enabled: "true", winKeys: 1 }, closed: { statusAlerts: "x" }, notices: { hideBanners: "yes", sound: 5 }, behavior: { keepRoom: "true" } },
    { taskbar: { enabled: true, winKeys: true }, closed: { statusAlerts: { hideOsd: true } }, notices: { hideBanners: true, sound: "chime" }, behavior: { keepRoom: true } },
    { display: { visibility: "hide-fullscreen" }, behavior: "legacy" },
  ];
  for (const shape of shapes) {
    const s = loaded(importedSettings(shape));
    const label = JSON.stringify(shape);
    assert.equal(s.taskbar.enabled, false, label);
    assert.equal(s.taskbar.winKeys, false, label);
    assert.equal(s.closed.statusAlerts.hideOsd, false, label);
    assert.equal(s.notices.hideBanners, false, label);
    assert.equal(s.notices.sound, "off", label);
    assert.equal(s.behavior.keepRoom, false, label);
  }
});

test("a removed module's parts and download alerts are gone from an import", () => {
  for (const shape of [{}, { closed: { parts: { discord: true, downloads: true, timer: false }, downloadAlerts: true } }]) {
    const { closed } = loaded(importedSettings(shape));
    assert.equal("discord" in closed.parts, false);
    assert.equal("downloads" in closed.parts, false);
    assert.equal("downloadAlerts" in closed, false);
  }
  assert.equal(loaded(importedSettings({ closed: { parts: { timer: false } } })).closed.parts.timer, false);
  // Ask is on by default: an import that never mentions it still lists it off.
  const tools = importedSettings({ tools: "broken" }).tools as { id: string; enabled: boolean }[];
  assert.deepEqual(tools.find((t) => t.id === "ask"), { id: "ask", enabled: false });
  // Entries the settings could not load are left out, so the rest of the restore is not reset to the defaults.
  const kept = importedSettings({ tools: [null, 3, { enabled: true }, { id: 7 }, { id: "notes", enabled: true }] }).tools as unknown[];
  assert.deepEqual(kept[0], { id: "notes", enabled: true });
  assert.ok(kept.every((t) => typeof t === "object" && t !== null && typeof (t as { id: unknown }).id === "string"));
});

test("a backup from before the base currency left the Depot's settings keeps the currency", () => {
  const read = (settings: object) => {
    const r = readBackup(JSON.stringify({ app: "Ridge", format: BACKUP_FORMAT, version: "1.0.0", created: new Date(0).toISOString(), data: { "notch:settings": settings } }));
    assert.ok("backup" in r);
    return r.backup.data["notch:settings"] as Record<string, unknown>;
  };
  const old = read({ trading: { env: "live", base: "USD" } });
  assert.deepEqual(old.currency, { base: "USD" });
  assert.equal("trading" in old, false);
  assert.deepEqual(read({ trading: { base: "USD" }, currency: { base: "GBP" } }).currency, { base: "GBP" });
});

test("a backup carrying a Custom provider's script brings the script and nothing that would let it run", () => {
  const saved = ({ customProviders: [{ id: "abc", name: "Mine", script: "function fetchUsage() {}", site: "https://api.example.com", hosts: [], allowLocal: false, approved: true, confirmedHash: "x", memory: { token: "t" } }] });
  const read = readBackup(JSON.stringify({ app: "Ridge", format: BACKUP_FORMAT, data: { "notch:settings": saved, "notch:script-approvals": { abc: true }, "notch:script-memory": { abc: { token: "t" } } } }));
  assert.ok("backup" in read);
  const settings = read.backup.data["notch:settings"] as { customProviders: unknown };
  const [provider] = normalizeCustomProviders(settings.customProviders);
  // Whether it may run is asked of Credential Manager on this PC (src-tauri/src/custom/mod.rs), never read from the file.
  assert.deepEqual(provider, { id: "abc", name: "Mine", script: "function fetchUsage() {}", site: "https://api.example.com", hosts: [], allowLocal: false });
  assert.deepEqual(Object.keys(read.backup.data), ["notch:settings"]);
});

test("a backup carrying several Custom providers preserves their order and strips approval and memory from every one", () => {
  const saved = {
    customProviders: [
      { id: "p1", name: "Alpha", script: "function fetchUsage() {}", site: "https://a.test", hosts: [], allowLocal: false, approved: true, confirmedHash: "h1", memory: { n: 1 } },
      { id: "p2", name: "Beta", script: "function fetchUsage() {}", site: "https://b.test", hosts: ["cdn.b.test"], allowLocal: true, approved: true, confirmedHash: "h2", scriptMemory: { n: 2 } },
    ],
  };
  const read = readBackup(JSON.stringify({ app: "Ridge", format: BACKUP_FORMAT, data: { "notch:settings": saved } }));
  assert.ok("backup" in read);
  const settings = read.backup.data["notch:settings"] as { customProviders: unknown };
  assert.deepEqual(normalizeCustomProviders(settings.customProviders), [
    { id: "p1", name: "Alpha", script: "function fetchUsage() {}", site: "https://a.test", hosts: [], allowLocal: false },
    { id: "p2", name: "Beta", script: "function fetchUsage() {}", site: "https://b.test", hosts: ["cdn.b.test"], allowLocal: true },
  ]);
});
