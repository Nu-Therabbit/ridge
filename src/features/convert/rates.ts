/*
 * Exchange rates for the Converter, the Calculator and the bar's Search (and, until it goes, the Depot): their shape, the base
 * currencies offered and conversion into the base. Rust fetches them (src-tauri/src/rates.rs, platform/rates.ts).
 *
 * Base currency: until one is stored, the region of the WebView's language (navigator.language, e.g. "en-GB" → GBP) decides.
 */

export interface Rates {
  base: string;
  /** Price of one coin in `base`. */
  crypto: Record<string, number>;
  /** Units of a currency per one `base`. */
  fx: Record<string, number>;
  /** The day each rate in `fx` is from ("2026-10-31"): the banks behind them publish on different days. */
  dates?: Record<string, string>;
  failed: string[];
}

/** Base currencies offered (supported by both price sources). */
export const BASES = ["EUR", "USD", "GBP", "CHF", "JPY", "CAD", "AUD", "SEK", "NOK", "DKK", "PLN", "CZK"] as const;

const baseOfRegion: Record<string, string> = {
  US: "USD", GB: "GBP", CH: "CHF", LI: "CHF", JP: "JPY", CA: "CAD", AU: "AUD", SE: "SEK", NO: "NOK", DK: "DKK", PL: "PLN", CZ: "CZK",
};

/** Default base currency for a region code ("GB" → GBP); the euro otherwise. */
export function baseForRegion(region: string): string {
  return baseOfRegion[region.toUpperCase()] ?? "EUR";
}

export function toBase(amount: number, currency: string, rates: Rates): number | null {
  const c = currency.toUpperCase();
  if (c === rates.base) return amount;
  const r = rates.fx[c];
  return r > 0 ? amount / r : null;
}

export function regionBase(): string {
  try {
    return baseForRegion(new Intl.Locale(navigator.language || "en-US").maximize().region ?? "");
  } catch {
    return "EUR";
  }
}

/** The stored base currency, or the region's when none is stored. */
export function effectiveBase(stored: string): string {
  return stored || regionBase();
}
