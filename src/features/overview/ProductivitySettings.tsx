import { settings, updateSettings } from "../../settings/store";
import { Group, Row, Select, Switch } from "../../ui/controls";
import { lang, t } from "../../i18n";
import { DATE_LANGUAGES } from "../todos/dates";
import { SEARCH_ENGINES, type SearchSetting } from "../overview/search";
import { OVERVIEW_PARTS, WINDOWS_ONLY, setOverviewPart, type OverviewPart } from "../overview/parts";
import { stopAwake } from "../overview/store";
import { OverviewPowerSettings } from "../overview/OverviewPowerSettings";
import { hueVar, useIconColors, type Hue } from "../themes/hues";
import { isMac, noWinApis } from "../../platform/native";
import { Clock, CloudSun, Coffee, Moon, Play, SlidersHorizontal, SpeakerHigh, Sun, Trash, type Icon } from "../../ui/iconset";

/** Each Overview part's name (a key for t()), icon and hue, in Overview's order. */
const partInfo: Record<OverviewPart, { label: string; icon: Icon; hue: Hue }> = {
  clock: { label: "Uhrzeit", icon: Clock, hue: "blue" },
  weather: { label: "Wetter", icon: CloudSun, hue: "sky" },
  activity: { label: "Aktivität", icon: Play, hue: "pink" },
  focus: { label: "Fokus", icon: Moon, hue: "indigo" },
  awake: { label: "Wach halten", icon: Coffee, hue: "amber" },
  volume: { label: "Lautstärke", icon: SpeakerHigh, hue: "sky" },
  brightness: { label: "Helligkeit", icon: Sun, hue: "amber" },
  controls: { label: "Schnellsteuerung", icon: SlidersHorizontal, hue: "teal" },
  recycle: { label: "Papierkorb", icon: Trash, hue: "red" },
};

/**
 * Overview's parts, each with its switch, as the closed row's (SettingsView ClosedParts) but in a fixed order. The last part that
 * always shows stays on (parts.ts setOverviewPart); a Mac shows no tiles nor the Recycle Bin, so their switches are left out there.
 */
function OverviewParts() {
  const parts = settings.use().productivity.overview;
  const iconColors = useIconColors();
  // A Mac shows no tiles; a Mac and Linux show no Recycle Bin (taskbar/recycle.rs is Windows' only).
  const shown = OVERVIEW_PARTS.filter((id) => !(isMac && WINDOWS_ONLY.includes(id)) && !(noWinApis && id === "recycle"));
  const set = (id: OverviewPart, on: boolean) => {
    // Read now, as the Dock's trash does: the switch that cannot go off writes nothing.
    const cur = settings.get().productivity.overview, next = setOverviewPart(cur, id, on, isMac);
    if (next === cur) return;
    updateSettings((s) => ({ productivity: { ...s.productivity, overview: next } }));
    // Its tile is keep awake's switch in the notch (the bar's Keep awake widget is the other), and the closed row's cup opens
    // Overview: hidden, it must not keep the PC awake.
    if (id === "awake" && !on) stopAwake();
  };
  return (
    <div>
      <Row icon="widgets" label={t("Übersicht")} />
      <div className="divide-y divide-separator">
        {shown.map((id) => {
          const { label, icon: I, hue } = partInfo[id];
          const on = parts[id];
          return (
            <div key={id} className="flex h-9 items-center gap-2.5 px-3">
              <I size={15} weight="bold" className={on && iconColors ? "" : on ? "text-label-2" : "text-label-4"} style={on && iconColors ? { color: hueVar(hue) } : undefined} />
              <span className={`flex-1 text-body select-none ${on ? "text-label" : "text-label-3"}`}>{t(label)}</span>
              <Switch label={t(label)} checked={on} onChange={(v) => set(id, v)} />
            </div>
          );
        })}
      </div>
    </div>
  );
}

/** Settings → Tools: to-do reminders, Overview's search line and its parts. */
export function ProductivitySettings() {
  const s = settings.use();
  const p = s.productivity;
  const toolOn = (id: string) => s.tools.some((x) => x.id === id && x.enabled);
  const set = (patch: Partial<typeof p>) => updateSettings((cur) => ({ productivity: { ...cur.productivity, ...patch } }));

  return (
    <>
      <Group id="settings-todos" title={t("To-Dos und Übersicht")}>
        <Row icon="music_note" label={t("Ton bei Erinnerungen")} hint={toolOn("todos") ? t("Der Alarm-Ton des Timers, einmal") : t("Braucht das Tool To-Dos")}>
          <Switch label={t("Ton bei Erinnerungen")} checked={p.reminderSound} onChange={(reminderSound) => set({ reminderSound })} />
        </Row>
        {DATE_LANGUAGES.includes(lang()) && (
          <Row icon="edit_calendar" label={t("Datum in neuen Aufgaben erkennen")} hint={toolOn("todos") ? t("Zeigt eine Fälligkeit unter dem Feld; Enter übernimmt sie") : t("Braucht das Tool To-Dos")}>
            <Switch label={t("Datum in neuen Aufgaben erkennen")} checked={p.nlDates} onChange={(nlDates) => set({ nlDates })} />
          </Row>
        )}
        <Row icon="travel_explore" label={t("Websuche in der Übersicht")} hint={t("Ein Feld, das im Standardbrowser sucht")}>
          <Select<SearchSetting>
            width="w-36"
            value={p.search}
            onChange={(search) => set({ search })}
            options={[{ value: "off", label: t("Aus") }, ...SEARCH_ENGINES.map((e) => ({ value: e.id, label: e.name }))]}
          />
        </Row>
        <OverviewParts />
        <OverviewPowerSettings />
      </Group>
    </>
  );
}
