import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";

const root = new URL("../", import.meta.url);
const read = (path: string) => readFileSync(new URL(path, root), "utf8").replace(/\r\n/g, "\n");
const readme = read("README.md");
/** The BrimDeck files the code names, each looked up in BrimDeck v1.4.2 (commit 8a7ba429). Look a new one up there before adding it. */
const BRIMDECK_FILES = [
  "scripts/PortablePackage.ps1",
  "src/BrimDeck.Core/Agents/AgentHarnesses.cs",
  "src/BrimDeck.Core/BatteryModel.cs",
  "src/BrimDeck.Core/BrandFamilies.cs",
  "src/BrimDeck.Core/Brands/AsusStrixGo.cs",
  "src/BrimDeck.Core/Brands/RazerHeadsets.cs",
  "src/BrimDeck.Core/CollapsedGeometry.cs",
  "src/BrimDeck.Core/CollapsedMove.cs",
  "src/BrimDeck.Core/ColorMath.cs",
  "src/BrimDeck.Core/CompactColumn.cs",
  "src/BrimDeck.Core/CompactSpacing.cs",
  "src/BrimDeck.Core/DeckPages.cs",
  "src/BrimDeck.Core/DeviceArrivals.cs",
  "src/BrimDeck.Core/DeviceBatteryPace.cs",
  "src/BrimDeck.Core/DeviceProtocols.cs",
  "src/BrimDeck.Core/DeviceUse.cs",
  "src/BrimDeck.Core/Devices.cs",
  "src/BrimDeck.Core/EdgeFrame.cs",
  "src/BrimDeck.Core/HotkeyText.cs",
  "src/BrimDeck.Core/LogReader.cs",
  "src/BrimDeck.Core/MemoryModes.cs",
  "src/BrimDeck.Core/ModelUsage.cs",
  "src/BrimDeck.Core/MonitorFormat.cs",
  "src/BrimDeck.Core/Notices/WindowsNoticeTrigger.cs",
  "src/BrimDeck.Core/PanelThemes.Daylight.cs",
  "src/BrimDeck.Core/PanelThemes.HighContrast.cs",
  "src/BrimDeck.Core/PanelThemes.cs",
  "src/BrimDeck.Core/Power.cs",
  "src/BrimDeck.Core/Pricing.cs",
  "src/BrimDeck.Core/ProviderScripts.cs",
  "src/BrimDeck.Core/RateLimitBackoff.cs",
  "src/BrimDeck.Core/ScreenPolicy.cs",
  "src/BrimDeck.Core/ScriptProvider.cs",
  "src/BrimDeck.Core/ScrollCycles.cs",
  "src/BrimDeck.Core/Settings.cs",
  "src/BrimDeck.Core/SteadyRanking.cs",
  "src/BrimDeck.Core/Storage.cs",
  "src/BrimDeck.Core/SystemMonitor.cs",
  "src/BrimDeck.Core/Temperatures.cs",
  "src/BrimDeck.Core/ThemeColor.cs",
  "src/BrimDeck.Core/TrackNotice.cs",
  "src/BrimDeck.Core/UsageMetric.cs",
  "src/BrimDeck.Core/XInputBattery.cs",
  "src/BrimDeck.Protocol/AgentHook.cs",
  "src/BrimDeck/DeviceNotices.cs",
  "src/BrimDeck/MainWindow.CompactColumn.cs",
  "src/BrimDeck/MainWindow.ThemeFade.cs",
  "src/BrimDeck/ModelDetails.cs",
  "src/BrimDeck/Native/AppleBatteries.cs",
  "src/BrimDeck/Native/BluetoothBatteries.cs",
  "src/BrimDeck/Native/ClipFormats.cs",
  "src/BrimDeck/Native/CorsairReader.cs",
  "src/BrimDeck/Native/DeviceBatteryPaceStore.cs",
  "src/BrimDeck/Native/DeviceUse.cs",
  "src/BrimDeck/Native/GamingBatteries.cs",
  "src/BrimDeck/Native/Hid.cs",
  "src/BrimDeck/Native/HidBatteries.cs",
  "src/BrimDeck/Native/ProcessLoopbackCapture.cs",
  "src/BrimDeck/Native/PushEvents.cs",
  "src/BrimDeck/Native/StorageReader.cs",
  "src/BrimDeck/Native/TemperatureSensors.cs",
  "src/BrimDeck/Native/UsbSerial.cs",
  "src/BrimDeck/Native/WindowsNoticeLog.cs",
  "src/BrimDeck/SettingsCollapsedSize.cs",
  "src/BrimDeck/SettingsThemeEditor.cs",
];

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
  const named = new Set<string>();
  for (const file of files.filter((f) => /\.(rs|tsx?|css|ps1)$/.test(f) && f !== "src/licences.test.ts")) {
    for (const [path] of read(file).matchAll(/(?:src\/BrimDeck[\w.]*\/[\w./]*\.cs|scripts\/PortablePackage\.ps1)\b/g)) named.add(path);
    const head = read(file).split("\n").slice(0, 12).join("\n");
    if (!/(translated|ported|adapted|follows?)[^.]*BrimDeck/is.test(head)) continue;
    found++;
    assert.match(head, /BrimDeck \(Apache-2\.0,\s*(\/\/!? )?github\.com\/MoFeng2223\/BrimDeck/, file);
    assert.match(head, /(src|tests|scripts)\/[\w./]*(BrimDeck|PortablePackage)/, file);
  }
  assert.ok(found > 50, `only ${found} files found`);
  assert.deepEqual([...named].sort(), BRIMDECK_FILES);
  for (const file of readdirSync(new URL("src-tauri/src/batteries/", root))) {
    assert.match(read(`src-tauri/src/batteries/${file}`).slice(0, 900), /BrimDeck[\s\S]*Copyright the BrimDeck authors/, file);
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
