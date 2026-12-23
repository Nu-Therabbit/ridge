// Asks the OSV database (osv.dev) about every package that goes into Ridge: `npm run audit`. Only public package names and
// versions are sent. Ends with an error for an advisory that is not excepted in scripts/audit-exceptions.json, for an
// exception that ran out, and for one that no longer matches anything.
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { join } from "node:path";

const root = fileURLToPath(new URL("..", import.meta.url));
const json = (path) => JSON.parse(readFileSync(join(root, path), "utf8"));

/** The crates in the Windows builds, build scripts and macros included. The lockfile alone also names those of Linux and macOS. */
function crates() {
  const targets = ["x86_64-pc-windows-msvc", "aarch64-pc-windows-msvc"].flatMap((t) => ["--target", t]);
  const args = ["tree", "--locked", "--edges", "normal,build", "--prefix", "none", "--format", "{p}", ...targets];
  const text = execFileSync("cargo", args, { cwd: join(root, "src-tauri"), encoding: "utf8", maxBuffer: 1 << 26 });
  // Ridge itself is named with its folder. A crate from a git address stays: it can have advisories too.
  return [...text.matchAll(/^(\S+) v(\S+)(.*)$/gm)].filter(([, , , rest]) => !/[\\/]/.test(rest) || rest.includes("://")).map(([, name, version]) => ({ ecosystem: "crates.io", name, version }));
}

const npm = () =>
  Object.entries(json("package-lock.json").packages)
    .filter(([path, p]) => path && p.version && !p.link)
    .map(([path, p]) => ({ ecosystem: "npm", name: p.name ?? path.split("node_modules/").pop(), version: p.version }));

const nuget = () =>
  Object.values(json("src-tauri/sensors/packages.lock.json").dependencies)
    .flatMap((group) => Object.entries(group))
    .filter(([, p]) => p.resolved)
    .map(([name, p]) => ({ ecosystem: "NuGet", name, version: p.resolved }));

async function ask(path, body) {
  for (let attempt = 1; ; attempt++) {
    try {
      const init = body && { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) };
      const answer = await fetch(`https://api.osv.dev/v1/${path}`, { ...init, signal: AbortSignal.timeout(30_000) });
      if (!answer.ok) throw new Error(`osv.dev answered ${answer.status}`);
      return await answer.json();
    } catch (e) {
      if (attempt === 3) throw e;
      await new Promise((go) => setTimeout(go, attempt * 2000));
    }
  }
}

const label = (p) => `${p.ecosystem} ${p.name} ${p.version}`;
const packages = [...new Map([...crates(), ...npm(), ...nuget()].map((p) => [label(p), p])).values()];
for (const ecosystem of ["crates.io", "npm", "NuGet"]) {
  // An empty list would pass as "no advisories".
  if (!packages.some((p) => p.ecosystem === ecosystem)) throw new Error(`No ${ecosystem} packages found`);
}

const found = [];
for (let i = 0; i < packages.length; i += 500) {
  let left = packages.slice(i, i + 500).map((p) => ({ p, token: undefined }));
  while (left.length) {
    const queries = left.map(({ p, token }) => ({ package: { ecosystem: p.ecosystem, name: p.name }, version: p.version, ...(token && { page_token: token }) }));
    const { results } = await ask("querybatch", { queries });
    if (results?.length !== left.length) throw new Error("osv.dev left packages out of its answer");
    results.forEach((r, k) => (r.vulns ?? []).forEach((v) => found.push({ p: left[k].p, id: v.id })));
    left = left.flatMap(({ p }, k) => (results[k].next_page_token ? [{ p, token: results[k].next_page_token }] : []));
  }
}

const today = new Date().toISOString().slice(0, 10);
const exceptions = json("scripts/audit-exceptions.json");
const used = new Set();
let bad = 0;
for (const { p, id } of found) {
  const { aliases = [], summary = "" } = await ask(`vulns/${encodeURIComponent(id)}`);
  const exception = exceptions.find((e) => e.package === `${p.name} ${p.version}` && [id, ...aliases].includes(e.id));
  if (exception) used.add(exception);
  if (exception && exception.until >= today) continue;
  bad++;
  console.error(`${label(p)}: ${id} ${summary}${exception ? ` (exception ran out on ${exception.until})` : ""}`);
}
for (const e of exceptions.filter((e) => !used.has(e))) {
  bad++;
  console.error(`The exception for ${e.package}, ${e.id}, matches nothing any more: remove it.`);
}
console.log(`${packages.length} packages, ${found.length} advisory matches, ${used.size} excepted, ${bad} to look at.`);
process.exitCode = bad ? 1 : 0;
