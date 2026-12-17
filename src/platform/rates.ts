import { invoke } from "@tauri-apps/api/core";
import { isNative } from "./native";
import type { Rates } from "../features/convert/rates";

/** Exchange rates and coin prices in `base` (src-tauri/src/rates.rs). In the browser, sample rates. */
export function fetchRates(base: string, crypto: string[], fiats: string[]): Promise<Rates> {
  return isNative ? invoke<Rates>("currency_rates", { base, crypto, fiats }) : Promise.resolve(mockRates(base));
}

/** Units per 1 EUR. */
export const eur: Record<string, number> = { EUR: 1, USD: 1.17, GBP: 0.86, CHF: 0.93, JPY: 176, CAD: 1.6, AUD: 1.78, SEK: 11, NOK: 11.6, DKK: 7.46, PLN: 4.25, CZK: 24.4 };
export const coinsEur: Record<string, number> = { BTC: 58_200, ETH: 2_140, SOL: 142 };

function mockRates(base: string): Rates {
  const b = eur[base] ?? 1;
  return {
    base,
    crypto: Object.fromEntries(Object.entries(coinsEur).map(([k, v]) => [k, v * b])),
    fx: Object.fromEntries(Object.entries(eur).map(([k, v]) => [k, v / b])),
    dates: Object.fromEntries(Object.keys(eur).map((k) => [k, "2026-10-30"])),
    failed: [],
  };
}
