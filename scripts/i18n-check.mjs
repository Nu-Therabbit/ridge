// Checks interface text: a German t("…") id needs its English in src/i18n/en.json (English written in t() is shown as it
// is and needs no entry), and German text outside of t() is flagged.
// `npm run i18n` (--fix adds missing German ids as "TODO" and sorts alphabetically; nothing is deleted).
import { readFileSync, readdirSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { needsEnglish } from "../src/i18n/core.ts";

const root = new URL("../src/", import.meta.url).pathname.replace(/^\/(\w:)/, "$1");
const dictPath = join(root, "i18n", "en.json");
const dict = JSON.parse(readFileSync(dictPath, "utf8"));
const german = needsEnglish(JSON.parse(readFileSync(new URL("./german-ids.json", import.meta.url), "utf8")), dict);
const fix = process.argv.includes("--fix");

const files = [];
const walk = (dir) => {
  for (const f of readdirSync(dir)) {
    const p = join(dir, f);
    if (statSync(p).isDirectory()) walk(p);
    else if (/\.(tsx?|ts)$/.test(f)) files.push(p);
  }
};
walk(root);

const used = new Set();
const suspicious = [];
// t("…"), t('…'), t(`…`).
const callRe = /\bt\(\s*(["'`])((?:\\.|(?!\1).)*)\1/g;
const germanRe = /["'`]([^"'`\n]*(?:[äöüÄÖÜß]|\b(?:und|oder|nicht|keine?|Einstellungen|Datei|Dateien|Woche|Heute|Ziehen|Öffnen|Schließen|Löschen)\b)[^"'`\n]*)["'`]/g;

for (const file of files) {
  if (file.includes(`${join("i18n", "")}`) || file.includes(`${join("dev", "")}`)) continue;
  const text = readFileSync(file, "utf8");
  for (const m of text.matchAll(callRe)) used.add(m[2].replace(/\\(["'`\\])/g, "$1"));
  // A regex on "ß" and the test fixtures are not interface text.
  if (/\.test\.tsx?$/.test(file) || file.endsWith(join("settings", "search.ts"))) continue;
  text.split("\n").forEach((line, i) => {
    const code = line.replace(/\/\/.*$/, "").trim();
    if (code.startsWith("*") || code.startsWith("/*")) return;
    for (const m of code.matchAll(germanRe)) {
      const s = m[1];
      if (dict[s] !== undefined || used.has(s)) continue;
      if (/^[\w.:/-]+$/.test(s) && !/[äöüß]/.test(s)) continue;
      suspicious.push(`${file.slice(root.length)}:${i + 1}  ${s}`);
    }
  });
}

const missing = [...used].filter((k) => dict[k] === undefined && german(k)).sort();
const unused = Object.keys(dict).filter((k) => !used.has(k)).sort();

console.log(`German ids missing in en.json (${missing.length}):\n  ${missing.join("\n  ")}`);
console.log(`\nGerman without t() (${suspicious.length}):\n  ${suspicious.join("\n  ")}`);
// Usually used indirectly (label lists that only go through t() at render time).
if (process.argv.includes("--unused")) console.log(`\nNot found via t() directly (${unused.length}):\n  ${unused.join("\n  ")}`);

// A translation must keep the {placeholders} of its id, where the id names them.
const holes = (s) => (s.match(/\{\w+\}/g) ?? []).sort().join();
const wrong = Object.keys(dict).filter((k) => holes(k) && holes(k) !== holes(dict[k]));
console.log(`\nWrong placeholders (${wrong.length}):\n  ${wrong.join("\n  ")}`);

if (fix) {
  const next = {};
  for (const k of [...Object.keys(dict), ...missing].sort((a, b) => a.localeCompare(b, "de")))
    next[k] = dict[k] ?? "TODO";
  writeFileSync(dictPath, JSON.stringify(next, null, 1) + "\n");
  console.log("\nen.json updated.");
}
process.exitCode = missing.length > 0 || wrong.length > 0 ? 1 : 0;
