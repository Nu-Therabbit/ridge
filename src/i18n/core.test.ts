import { test } from "node:test";
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { backendText, localeFor, looksGerman, needsEnglish, translate, type Dict } from "./core.ts";

const en = JSON.parse(readFileSync(new URL("./en.json", import.meta.url), "utf8")) as Dict;
const tEn = (id: string, vars?: Record<string, string | number>) => translate(id, vars, en);

test("English is the only dictionary", () => {
  assert.deepEqual(readdirSync(new URL(".", import.meta.url)).filter((f) => f.endsWith(".json")), ["en.json"]);
});

test("the locale is the system's own when that is English, British otherwise", () => {
  assert.equal(localeFor("en-US"), "en-US");
  assert.equal(localeFor("en"), "en");
  assert.equal(localeFor("de-DE"), "en-GB");
  assert.equal(localeFor("th-TH"), "en-GB");
  assert.equal(localeFor(""), "en-GB");
  assert.equal(localeFor(undefined), "en-GB");
  assert.equal(localeFor("not a tag!"), "en-GB");
});

test("a German id becomes its English text, text written in English stays", () => {
  const dict: Dict = { Heute: "Today", Morgen: "", "vor {n} Min.": "{n} min ago" };
  assert.equal(translate("Heute", undefined, dict), "Today");
  assert.equal(translate("Morgen", undefined, dict), "Morgen", "an empty entry counts as missing");
  assert.equal(translate("vor {n} Min.", { n: 5 }, dict), "5 min ago");
  assert.equal(translate("Agent hooks", undefined, dict), "Agent hooks");
  assert.equal(translate("{a} {b}", { a: "{b}", b: "x" }, {}), "{b} x", "one pass, values are not replaced again");
  assert.equal(translate("{a} {zz}", { a: 1 }, {}), "1 {zz}");
});

test("no entry of the dictionary is empty or a placeholder for later", () => {
  assert.deepEqual(Object.entries(en).filter(([, v]) => !v || v === "TODO").map(([k]) => k), []);
});

test("Rust's German errors go through the dictionary, with their details", () => {
  for (const [msg, want] of [
    ["Schlüssel abgelehnt (401): x", "Key rejected (401): x"],
    ["Fehler 500: down\nnow", "Error 500: down\nnow"],
    ["Keine Verbindung: dns {x}", "No connection: dns {x}"],
    ["Datei nicht lesbar", en["Datei nicht lesbar"]],
  ]) assert.equal(backendText(msg, tEn), want);
  assert.equal(backendText("Something new", tEn), "Something new", "unknown texts stay as they are");
});

test("every German message the backend can return has its English", () => {
  const root = new URL("../../src-tauri/src/", import.meta.url);
  const files = readdirSync(root, { recursive: true, encoding: "utf8" }).filter((f) => f.endsWith(".rs"));
  const messages = new Set<string>();
  for (const file of files) {
    const code = readFileSync(new URL(file.replaceAll("\\", "/"), root), "utf8").split(/#\[cfg\(test\)\]\r?\nmod tests/)[0];
    for (const line of code.split("\n")) {
      if (line.trimStart().startsWith("//")) continue;
      for (const m of line.matchAll(/"([^"\\{}]+)"/g)) if (m[1].includes(" ") && looksGerman(m[1])) messages.add(m[1]);
    }
  }
  assert.ok(messages.size >= 7, "the backend's messages were not read");
  assert.deepEqual([...messages].filter((m) => !en[m]), []);
});

test("German text is told from English written in code", () => {
  for (const s of ["Öffnen", "Größe", "Datei nicht lesbar", "Keine Verbindung: {text}", "Zur Leiste hinzufügen", "Nicht angemeldet"]) assert.ok(looksGerman(s), s);
  for (const s of ["Agent hooks", "Turn off", "Allow", "Always allow", "Hand back to the agent", "9 am", "Warm", "{n} questions waiting", "Die roll"]) assert.ok(!looksGerman(s), s);
});

const germanIds = JSON.parse(readFileSync(new URL("../../scripts/german-ids.json", import.meta.url), "utf8")) as string[];

test("a German id without its English fails the check, however plain it is", () => {
  for (const id of ["Wetter", "Uhr", "Themen", "Helligkeit", "Kalender", "Abbrechen", "Glas", "Rosa", "Automatisch ausblenden"]) {
    const { [id]: _deleted, ...rest } = en;
    assert.ok(needsEnglish(germanIds, rest)(id), id);
  }
  // A new id made of words only German ids use.
  assert.ok(needsEnglish(germanIds, en)("Helligkeit automatisch"));
});

test("interface text written in English needs no entry", () => {
  const needs = needsEnglish(germanIds, en);
  for (const s of ["Agent hooks", "Always allow", "Hand back to the agent", "Allow this command?", "{n} questions waiting"]) assert.ok(!needs(s), s);
});
