// A provider's name, colour and mark, for the built-in ones and the user's own alike.
import { settings } from "../../../settings/store";
import { BrandLogo, brandColor, brandName } from "../../../ui/brands";
import type { ProviderId } from "../../../platform/services";
import { isCustomId, usageIdOf } from "./model.ts";
import { t } from "../../../i18n";

const custom = (id: ProviderId) => settings.get().customProviders.find((p) => usageIdOf(p.id) === id);

export function providerName(id: ProviderId): string {
  return isCustomId(id) ? custom(id)?.name || t("Custom provider") : brandName[id];
}

export function providerColor(id: ProviderId): string {
  return isCustomId(id) ? "#E879F9" : brandColor[id];
}

export function ProviderLogo({ id, size = 14, className }: { id: ProviderId; size?: number; className?: string }) {
  if (!isCustomId(id)) return <BrandLogo id={id} size={size} className={className} />;
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" className={className} aria-hidden fill="currentColor">
      <rect x="1.5" y="1.5" width="21" height="21" rx="6" fill="none" stroke="currentColor" strokeWidth="2" />
      <text x="12" y="16.6" textAnchor="middle" fontSize="13" fontWeight="700" fontFamily="Inter Variable, sans-serif">
        {(Array.from(providerName(id))[0] ?? "?").toUpperCase()}
      </text>
    </svg>
  );
}
