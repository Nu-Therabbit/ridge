import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";

const root = new URL("../", import.meta.url);
const read = (path: string) => readFileSync(new URL(path, root), "utf8").replace(/\r\n/g, "\n");
const readme = read("README.md");
const licences = readdirSync(new URL("licenses/", root));

test("the README's credits name every licence file, and only ones that are there", () => {
  const named = new Set([...readme.matchAll(/\(licenses\/([\w.-]+)\)/g)].map((m) => m[1]));
  assert.deepEqual([...named].sort(), [...licences].sort());
  for (const url of ["https://github.com/andrealo20/crest)", "https://github.com/Linux5Real/L4-Windows-NotchBar)", "https://github.com/MoFeng2223/BrimDeck)"]) {
    assert.ok(readme.slice(readme.indexOf("## Credits and licences")).includes(url), url);
  }
});

test("Ridge stays GPL-3.0-only", () => {
  assert.match(read("src-tauri/Cargo.toml"), /^license = "GPL-3\.0-only"$/m);
  assert.match(read("LICENSE"), /GNU GENERAL PUBLIC LICENSE\s+Version 3, 29 June 2007/);
});

test("every file taken from BrimDeck names its source file and BrimDeck's licence", () => {
  const files = ["src/", "src-tauri/src/", "scripts/"].flatMap((dir) =>
    readdirSync(new URL(dir, root), { recursive: true, encoding: "utf8" }).map((f) => dir + f.replaceAll("\\", "/")),
  );
  let found = 0;
  for (const file of files.filter((f) => /\.(rs|tsx?|css|ps1)$/.test(f) && f !== "src/licences.test.ts")) {
    const head = read(file).split("\n").slice(0, 12).join("\n");
    if (!/(translated|ported|adapted|follows?)[^.]*BrimDeck/is.test(head)) continue;
    found++;
    assert.match(head, /BrimDeck \(Apache-2\.0,\s*(\/\/!? )?github\.com\/MoFeng2223\/BrimDeck/, file);
    assert.match(head, /(src|tests|scripts)\/[\w./]*(BrimDeck|PortablePackage)/, file);
  }
  assert.ok(found > 50, `only ${found} files found`);
  for (const file of readdirSync(new URL("src-tauri/src/batteries/", root))) {
    if (file !== "mod.rs") assert.match(read(`src-tauri/src/batteries/${file}`).slice(0, 900), /BrimDeck[\s\S]*Copyright the BrimDeck authors/, file);
  }
});

test("each project behind the battery protocols keeps its notice", () => {
  const sections = read("licenses/DeviceBatteries-NOTICES.txt").split(/^-{100}$/m).slice(1);
  assert.equal(sections.length, 30);
  for (const section of sections) {
    const [name, url] = section.trim().split("\n");
    assert.ok(readme.includes(`[${name}](${url})`), name);
    assert.match(section, /Copyright/, name);
    assert.match(section, /AS[ -]IS|WHAT THE FUCK YOU WANT/i, name);
  }
});
