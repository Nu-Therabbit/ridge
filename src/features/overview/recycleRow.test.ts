import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (path: string) => readFileSync(new URL(path, import.meta.url), "utf8");

test("Overview's Recycle Bin row reads the bin as it shows, follows the bar's watch and polls nothing", () => {
  const row = read("./RecycleRow.tsx");
  assert.match(row, /taskbar\.recycle\(true\)/);
  assert.match(row, /return taskbar\.onRecycle\(setBin\)/);
  assert.doesNotMatch(row, /setInterval|setTimeout/);
  // Read only while its part is on, on Windows.
  assert.match(read("./OverviewView.tsx"), /const recycleOn = parts\.recycle;\s*const \[bin, reloadBin\] = useRecycle\(recycleOn\);/);
});

test("the row empties the bin only from its question, as the bar's panel does", () => {
  const row = read("./RecycleRow.tsx");
  // One call empties, behind the red button that shows while the row asks; the other button only asks.
  assert.equal(row.match(/recycleDo\("empty"\)/g)?.length, 1);
  const asking = row.slice(row.indexOf("{asking ? ("), row.indexOf(") : ("));
  assert.match(asking, /onClick=\{empty\}/);
  assert.match(row, /onClick=\{\(\) => setAsking\(true\)\}/);
  // The notch may call it: recycle.rs lets the notch in besides the bars.
  assert.match(read("../../../src-tauri/src/taskbar/recycle.rs"), /if window\.label\(\) != "notch" \{\s*bar::from_bar\(&window\)\?;/);
});
