import type { SecretName, UsageId } from "../../platform/services";
import { settings, updateSettings } from "../../settings/store";
import { BrandLogo, brandName } from "../../ui/brands";
import { Group, Row, Switch } from "../../ui/controls";
import { t } from "../../i18n";
import { SecretRow } from "../settings/SettingsView";
import { NAME_MAX } from "./cards";
import { ForecastSettings } from "./ForecastSettings";
import { ProviderList } from "./ProviderList";
import { CustomSettings } from "./custom/CustomSettings";
import { refreshUsage } from "./store";

const hints: Record<UsageId, string> = {
  claude: "Über Claude Code oder den Sitzungsschlüssel von claude.ai",
  codex: "Über die Anmeldung der Codex CLI",
  gemini: "Über die Antigravity-App oder die agy-CLI",
  cursor: "Über die Anmeldung der Cursor-App",
  openrouter: "Guthaben und Ausgaben, mit API-Schlüssel",
  deepseek: "Kontostand, mit API-Schlüssel",
  zai: "Limits des Coding-Plans, mit API-Schlüssel",
};

/**
 * Key sources and their Credential Manager entry; OpenRouter's keeps the name it had beside the removed AI chat. Claude's is optional: the
 * claude.ai session key, for people with only the desktop app (usage.rs `fetch_claude_web`).
 */
const keys: Partial<Record<UsageId, SecretName>> = { claude: "usage.claude-web", openrouter: "ai.openrouter", deepseek: "usage.deepseek", zai: "usage.zai" };

const keyHints: Partial<Record<UsageId, string>> = {
  claude: "Ohne Claude Code, oder solange dessen Anmeldung zu viele Anfragen meldet: der Cookie sessionKey von claude.ai. Er gibt Zugriff auf dein Konto und bleibt auf diesem Gerät",
};

/** The AI usage cards: drag (or Alt+arrows) to reorder, switch to add or remove, pencil to rename. Keys for the API-key sources below. */
export function UsageSettings() {
  const s = settings.use();
  const { order, names } = s.aiUsage;
  const keyed = order.filter((id) => keys[id] && s.usage[id]);

  const saveOrder = (next: UsageId[]) => updateSettings((cur) => ({ aiUsage: { ...cur.aiUsage, order: next } }));
  /** One place up (-1) or down (1). */
  const move = (id: UsageId, by: number) => {
    const i = order.indexOf(id), j = i + by;
    if (i < 0 || j < 0 || j >= order.length) return;
    const next = [...order];
    [next[i], next[j]] = [next[j], next[i]];
    saveOrder(next);
  };

  const rename = (id: UsageId, raw: string) => {
    const name = raw.trim().slice(0, NAME_MAX);
    updateSettings((cur) => {
      const next = { ...cur.aiUsage.names };
      if (name && name !== brandName[id]) next[id] = name;
      else delete next[id];
      return { aiUsage: { ...cur.aiUsage, names: next } };
    });
  };

  return (
    <>
      <Group title={t("AI-Nutzung")} id="settings-usage">
        <ProviderList
          items={order.map((id) => {
            const on = s.usage[id];
            return {
              id,
              name: names[id] || brandName[id],
              renameInitial: names[id] ?? "",
              placeholder: brandName[id],
              hint: [names[id] && brandName[id], t(hints[id])].filter(Boolean).join(" · "),
              icon: <BrandLogo id={id} size={14} className={`shrink-0 ${on ? "text-label-2" : "text-label-4"}`} />,
              dim: !on,
              trailing: (
                <Switch
                  label={names[id] || brandName[id]}
                  checked={on}
                  onChange={(v) => updateSettings((cur) => ({ usage: { ...cur.usage, [id]: v } }))}
                />
              ),
            };
          })}
          onReorder={(ids) => saveOrder(ids as UsageId[])}
          onMove={(id, by) => move(id as UsageId, by)}
          onRename={(id, name) => rename(id as UsageId, name)}
        />
        <Row icon="cloud"
          label={
            <span className="flex items-center gap-2 text-label-3">
              <BrandLogo id="grok" size={14} /> {brandName.grok}
            </span>
          }
          hint={t("xAI bietet keinen Abruf der Abo-Limits")}
        >
          <span className="text-caption text-label-4">{t("Nicht verfügbar")}</span>
        </Row>
      </Group>
      {keyed.length > 0 && (
        <Group title={t("Schlüssel für die AI-Nutzung")}>
          {keyed.map((id) => (
            // Saving a key asks the source again at once, so an old "no key" or "key rejected" does not linger.
            <SecretRow key={id} name={keys[id]!} icon="key" label={names[id] || brandName[id]} hint={keyHints[id] && t(keyHints[id])} onSaved={() => void refreshUsage()} />
          ))}
        </Group>
      )}
      <CustomSettings />
      <ForecastSettings />
    </>
  );
}
