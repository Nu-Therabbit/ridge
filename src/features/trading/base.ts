import { settings, updateSettings } from "../../settings/store";
import { BASES } from "../convert/rates";

/*
 * Base currency (convert/rates.ts). Until one is stored (picked in Settings or adopted from Trading 212), the region decides. An
 * upgrade from the Trading 212-only version adopts that account's currency on the first fetch, so its history carries over.
 */

export { effectiveBase, regionBase } from "../convert/rates";

/** Stores `currency` as the base if none is stored yet. Returns true when it did. */
export function adoptBase(currency: string | null | undefined): boolean {
  const c = currency?.toUpperCase();
  if (settings.get().trading.base || !c || !(BASES as readonly string[]).includes(c)) return false;
  updateSettings((s) => ({ trading: { ...s.trading, base: c } }));
  return true;
}
