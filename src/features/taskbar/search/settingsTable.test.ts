import { test } from "node:test";
import assert from "node:assert/strict";
import { SETTINGS, clampSetting, isColourQuery, nudged, settingHits, type NamesContext } from "./settingsTable.ts";

const EN: Record<string, string> = { Desktopsymbole: "Desktop icons", Höhe: "Height", Taskleiste: "Taskbar", Transparenz: "Transparency", Lautstärke: "Volume", Helligkeit: "Brightness", Glas: "Glass", "Automatisch ausblenden": "Auto-hide", Themen: "Themes", Rosa: "Pink" };
const tr = (key: string, values?: Record<string, string | number>) => (EN[key] ?? key).replace(/\{(\w+)\}/g, (_, k: string) => String(values?.[k] ?? ""));
const ctx: NamesContext = { tr, themes: [{ id: "dracula", name: "Dracula" }, { id: "dark", name: "Dark" }] };
const spec = (id: string) => {
  const s = SETTINGS.find((x) => x.id === id);
  assert.ok(s && s.kind === "number", id);
  return s;
};
const actions = (query: string) => settingHits(query, ctx).map((h) => h.action);

test("a setting by name with a number sets it, held to its limits", () => {
  assert.deepEqual(actions("height 48")[0], { do: "set", id: "height", to: 48 });
  assert.deepEqual(actions("taskbar height 48")[0], { do: "set", id: "height", to: 48 });
  assert.deepEqual(actions("height 999")[0], { do: "set", id: "height", to: 64 });
  assert.deepEqual(actions("transparency -5")[0], { do: "set", id: "transparency", to: 0 });
  assert.deepEqual(actions("volume 150")[0], { do: "set", id: "volume", to: 100 });
  assert.deepEqual(actions("volume 30%")[0], { do: "set", id: "volume", to: 30 });
  assert.equal(clampSetting(spec("height"), 47.6), 48);
});

test("a setting is found by its English name, not by its German id or another language's word", () => {
  assert.deepEqual(actions("brightness 50")[0], { do: "set", id: "brightness", to: 50 });
  for (const q of ["helligkeit 50", "luminosità 50", "höhe 40", "altezza 40"]) assert.deepEqual(actions(q), [], q);
});

test("without a number a setting goes up or down a step, or opens where it lives", () => {
  assert.deepEqual(actions("height"), [
    { do: "nudge", id: "height", by: 1 },
    { do: "nudge", id: "height", by: -1 },
    { do: "settings", section: "taskbar-look" },
  ]);
  assert.deepEqual(actions("volume"), [
    { do: "nudge", id: "volume", by: 1 },
    { do: "nudge", id: "volume", by: -1 },
  ]);
  assert.equal(nudged(spec("height"), 63, 1), 64);
  assert.equal(nudged(spec("height"), 40, -1), 38);
  assert.equal(nudged(spec("transparency"), 0, -1), 0);
});

test("a switch flips", () => {
  assert.deepEqual(actions("auto-hide"), [{ do: "toggle", id: "autoHide" }]);
  assert.deepEqual(actions("glass"), [{ do: "toggle", id: "glass" }]);
});

test("a choice lists its options, or the one named", () => {
  assert.deepEqual(actions("themes dracula"), [{ do: "set", id: "theme", to: "dracula" }]);
  assert.deepEqual(actions("themes"), [{ do: "settings", section: "themes" }]);
});

test("a colour by name or by code opens Themes and nothing else", () => {
  for (const q of ["pink", "#ff69b4"]) assert.deepEqual(actions(q), [{ do: "settings", section: "themes" }], q);
  assert.equal(isColourQuery("holiday", ctx), false);
});

test("words that name no setting, or a number alone, give nothing", () => {
  assert.deepEqual(actions("holiday"), []);
  assert.deepEqual(actions("48"), []);
});

test("a setting is found by the start of its name's words; the bar's own name alone finds none", () => {
  for (const q of ["bar", "task", "ask", "taskbar"]) assert.deepEqual(actions(q), [], q);
  assert.deepEqual(actions("height taskbar 48")[0], { do: "set", id: "height", to: 48 });
  assert.equal(settingHits("height taskbar 48", ctx)[0]?.weak, undefined);
});

test("part of a name is a weak guess, which never takes Enter; the whole name is not", () => {
  const rows = (q: string) => settingHits(q, ctx).map((h) => [h.action.do, h.weak === true]);
  assert.deepEqual(rows("desktop"), [["toggle", true]]);
  assert.deepEqual(rows("auto"), [["toggle", true]]);
  assert.deepEqual(rows("desktop icons"), [["toggle", false]]);
  assert.deepEqual(rows("height 48"), [["set", false]]);
});
