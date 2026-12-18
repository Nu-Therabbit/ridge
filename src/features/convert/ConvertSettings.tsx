import { t } from "../../i18n";
import { settings, updateSettings } from "../../settings/store";
import { Group, Row, Select } from "../../ui/controls";
import { BASES, effectiveBase } from "./rates";

const baseOptions = BASES.map((b) => ({ value: b as string, label: b }));

/** Settings > Tools: the base currency of the Converter, the Calculator and the bar's search. Shown once one of those tools is on. */
export function ConvertSettings() {
  const s = settings.use();
  if (!s.tools.some((x) => (x.id === "convert" || x.id === "calc") && x.enabled)) return null;
  return (
    <Group id="settings-convert" title={t("Converter")}>
      <Row icon="currency_exchange" label={t("Basiswährung")} hint={t("Für den Converter, den Rechner und die Suche der Leiste")}>
        <Select value={effectiveBase(s.currency.base)} options={baseOptions} onChange={(base) => updateSettings({ currency: { base } })} width="w-24" />
      </Row>
    </Group>
  );
}
