// Builds ridge-sensors.exe (src-tauri/sensors) and packs it with its libraries into src-tauri/sensors/dist/sensors.zip, which
// build.rs puts into ridge.exe. Runs before every `tauri build`; needs the .NET SDK. Without it a dev build has no such reader.
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { cpSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { join } from "node:path";

const root = fileURLToPath(new URL("..", import.meta.url));
const source = join(root, "src-tauri/sensors"), work = join(root, "src-tauri/target/sensors");
const out = join(work, "out"), pack = join(work, "pack"), zip = join(source, "dist/sensors.zip");

/** Holds HAWK, a kernel driver the library would install by itself. Ridge uses PawnIO, which the user installs. */
const NEVER = "BlackSharp.Driver.dll";

for (const dir of [out, pack]) rmSync(dir, { recursive: true, force: true });
execFileSync("dotnet", ["restore", "--locked-mode"], { cwd: source, stdio: "inherit" });
execFileSync("dotnet", ["build", "-c", "Release", "--no-restore", "-o", out], { cwd: source, stdio: "inherit" });

mkdirSync(pack, { recursive: true });
const files = readdirSync(out).filter((f) => /\.(dll|exe|config)$/.test(f) && f !== NEVER);
if (!files.includes("ridge-sensors.exe") || !files.includes("LibreHardwareMonitorLib.dll")) throw new Error("the build is incomplete");
for (const f of files) {
  // A driver file by its embedded name, in ASCII or UTF-16, whatever library it moves to.
  const bytes = readFileSync(join(out, f));
  for (const name of ["HAWK.sys"]) if (bytes.includes(name) || bytes.includes(Buffer.from(name, "utf16le"))) throw new Error(`${f} carries ${name}`);
  cpSync(join(out, f), join(pack, f));
}
// From the sources, not the output: a compiler update alone must not ask every user to update the reader.
const hash = createHash("sha256");
for (const f of ["Program.cs", "ridge-sensors.csproj", "packages.lock.json"]) hash.update(f).update(readFileSync(join(source, f), "utf8").replaceAll("\r\n", "\n"));
writeFileSync(join(pack, "version.txt"), hash.digest("hex").slice(0, 16));

mkdirSync(join(source, "dist"), { recursive: true });
rmSync(zip, { force: true });
// Windows' own tar writes zip files.
execFileSync(join(process.env.SystemRoot ?? "C:\\Windows", "System32/tar.exe"), ["-a", "-c", "-f", zip, "-C", pack, ...readdirSync(pack)], { stdio: "inherit" });
console.log(`${zip}: ${files.length} files, ${(readFileSync(zip).length / 1e6).toFixed(1)} MB`);
