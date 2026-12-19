import { useEffect, useState } from "react";
import { t } from "../../i18n";
import { resources, type ResourcesNow } from "../../platform/services";
import { settings, updateSettings } from "../../settings/store";
import type { ResourceMode } from "../../settings/resources";
import { Group, Row, Segmented, Switch } from "../../ui/controls";
import type { RowSymbol } from "../../ui/materialNames";
import { setTaskbar } from "../taskbar/store";
import { useTaskbarShown } from "../taskbar/TaskbarSettings";
import { GlassFps } from "../themes/ThemeSettings";
import { formatNow, resourceRows, type ResourceId } from "./resources";

/** How often the live figures are read, only while the page is open. */
const EVERY_MS = 2000;

const ICONS: Record<ResourceId, RowSymbol> = {
  bar: "dock_to_bottom",
  barGlass: "blur_on",
  notchLive: "blur_linear",
  fps: "speed",
};

/** Settings → Resources: Ridge's RAM, CPU and GPU now, and the options that cost the most, each with its switch (resources.ts). */
export function ResourcesSettings() {
  return (
    <>
      <Mode />
      <Now />
      <Options />
    </>
  );
}

const MODE_HINT: Record<ResourceMode, string> = {
  saver: "Rests quickly, caps animations at 20 fps, polls half as often, and pauses idle bar Glass",
  balanced: "Default intervals, 30 fps animation cap, and standard rest timing",
  smooth: "60 fps animations, warm background readings, and no memory trim while screen is on",
};

function Mode() {
  const mode = settings.use().resourceMode;
  return (
    <Group title={t("Resource mode")}>
      <Row icon="tune" label={t("Mode")} hint={t(MODE_HINT[mode])}>
        <Segmented
          label={t("Resource mode")}
          id="resource-mode"
          size="sm"
          value={mode}
          onChange={(resourceMode) => updateSettings(() => ({ resourceMode }))}
          options={[
            { value: "saver", label: t("Saver") },
            { value: "balanced", label: t("Balanced") },
            { value: "smooth", label: t("Smooth") },
          ]}
        />
      </Row>
    </Group>
  );
}

/** The live figures, read every 2 s while this page is open and never otherwise. */
function Now() {
  const [now, setNow] = useState<ResourcesNow | null>(null);
  useEffect(() => {
    let alive = true;
    const read = () => void resources.now().then((n) => alive && setNow(n)).catch(() => {});
    read();
    const id = window.setInterval(read, EVERY_MS);
    return () => {
      alive = false;
      window.clearInterval(id);
    };
  }, []);
  const f = now && formatNow(now);
  const dash = "–";
  return (
    <Group title={t("Jetzt")} id="settings-resources">
      <Row
        icon="memory"
        label={t("Arbeitsspeicher")}
        hint={f && t("Ridge {crest}, WebView2 {webview} (davon Grafik {graphics})", { crest: f.crest, webview: f.webview, graphics: f.graphics })}
      >
        <span className="tabular text-body text-label">{f?.ram ?? dash}</span>
      </Row>
      <Row icon="developer_board" label={t("CPU")} hint={t("Anteil an allen Prozessorkernen")}>
        <span className="tabular text-body text-label">{f?.cpu ?? dash}</span>
      </Row>
      <Row icon="graphic_eq" label={t("GPU")} hint={t("Die am stärksten genutzte Einheit der Grafikkarte, wie im Task-Manager")}>
        <span className="tabular text-body text-label">{f?.gpu ?? dash}</span>
      </Row>
    </Group>
  );
}

/** The options that cost the most, each with the same setting as on its own page and an estimate. */
function Options() {
  const s = settings.use();
  const rows = resourceRows({ barOffered: useTaskbarShown() });
  const on: Record<Exclude<ResourceId, "fps">, boolean> = {
    bar: s.taskbar.enabled,
    barGlass: s.taskbar.glass,
    notchLive: s.themes.glassLive,
  };
  const set: Record<Exclude<ResourceId, "fps">, (v: boolean) => void> = {
    bar: (enabled) => setTaskbar({ enabled }),
    barGlass: (glass) => setTaskbar({ glass }),
    notchLive: (glassLive) => updateSettings((cur) => ({ themes: { ...cur.themes, glassLive } })),
  };
  return (
    <Group title={t("Was am meisten kostet")}>
      {rows.map((r) =>
        r.id === "fps" ? (
          <GlassFps key={r.id} note={t(r.cost)} />
        ) : (
          <Row key={r.id} icon={ICONS[r.id]} label={t(r.label)} hint={t(r.cost)}>
            <Switch label={t(r.label)} checked={on[r.id]} onChange={set[r.id]} />
          </Row>
        ),
      )}
      <Row icon="info" label={<span className="whitespace-normal text-caption text-label-3">{t("Die Werte sind Schätzungen, auf einem PC gemessen wie die Spalte Arbeitsspeicher im Task-Manager; auf anderen PCs weichen sie ab.")}</span>} />
    </Group>
  );
}
