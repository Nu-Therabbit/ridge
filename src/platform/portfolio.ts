import { invoke } from "@tauri-apps/api/core";
import { isNative } from "./native";
import { secrets, type SecretName } from "./services";
import { demo, sample, showcaseCash, showcaseDayChange, showcasePositions, showcaseRealized } from "../dev/showcase-data";
import type { Account, History } from "../features/trading/portfolio";
import { coinsEur, eur } from "./rates";

export { fetchRates } from "./rates";

/*
 * Bridge to the portfolio backend (src-tauri/src/trading.rs). In the browser it returns
 * sample accounts for the providers whose key is set in the mock secrets.
 *
 * Error codes: no-key, unauthorized, forbidden, rate, bad-key, unknown-provider, network:…, api:…
 */

export function fetchAccount(provider: string, env: string): Promise<Account> {
  return isNative ? invoke<Account>("portfolio_fetch", { provider, env }) : mockAccount(provider);
}

/**
 * One coin for the bar's crypto widget over its range (prices.rs `CoinDay`): its price in the base, its change over the range in
 * percent, its line, oldest first, and how many of its last points the bar draws.
 */
export interface CoinDay {
  price: number;
  change: number | null;
  line: number[];
  day: number;
}

/** One coin by its symbol in `base` over the widget's `range` (trading.rs `portfolio_coin`, the notch's only); null for a coin CoinGecko does not know. */
export function fetchCoin(base: string, symbol: string, range: string): Promise<CoinDay | null> {
  return isNative ? invoke<CoinDay | null>("portfolio_coin", { base, symbol, range }) : Promise.resolve(mockCoin(base, symbol, range));
}

/**
 * One stock, fund or index for the bar's crypto widget over its range (prices.rs `StockDay`): its price in its own `currency`, its
 * change over the range in percent, its line, oldest first, of which the bar draws the last `day` points, and its name.
 */
export interface StockDay {
  price: number;
  currency: string;
  change: number | null;
  line: number[];
  /** When each point of `line` is, in Unix seconds. */
  times: number[];
  day: number;
  name: string | null;
}

/** One stock by its Yahoo Finance symbol over the widget's `range` (trading.rs `portfolio_stock`, the notch's only); null for a symbol Yahoo does not know. */
export function fetchStock(symbol: string, range: string): Promise<StockDay | null> {
  return isNative ? invoke<StockDay | null>("portfolio_stock", { symbol, range }) : Promise.resolve(mockStock(symbol, range));
}

export interface RecordEntry {
  scope: string;
  value: number;
  pnl: number;
  invested: number;
  /** Value of positions without a cost basis. */
  noCost: number;
  /** Trading 212 env whose old history seeds this scope once (same currency only). */
  seed?: string;
}

/** Stores today's point per scope and returns each scope's history. */
export function recordHistory(base: string, entries: RecordEntry[]): Promise<Record<string, History>> {
  const today = localDate(new Date());
  return isNative ? invoke<Record<string, History>>("portfolio_record", { base, today, entries }) : Promise.resolve(mockHistory(entries));
}

/** The key of `provider` was deleted: forget its cache, ledger and history. */
export function forgetAccount(provider: string): Promise<void> {
  return isNative ? invoke("portfolio_forget", { provider }) : Promise.resolve();
}

export function localDate(d: Date): string {
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}

// ---------- Browser samples ----------

const mockKeys: Record<string, SecretName> = {
  t212: "t212.key",
  kraken: "kraken.key",
  coinbase: "coinbase.key",
  binance: "binance.key",
  bitpanda: "bitpanda.key",
  etoro: "etoro.key",
  ibkr: "ibkr.token",
};

const none = { price: null, priceCurrency: null, value: null, cost: null, currency: null };

async function mockAccount(provider: string): Promise<Account> {
  await new Promise((r) => setTimeout(r, sample ? 160 : 450));
  const key = mockKeys[provider];
  if (!key || !(await secrets.has(key))) throw "no-key";
  const base = { trades: [], realized: null, partial: false, warning: null };
  if (provider === "t212") {
    return {
      ...base,
      holdings: [
        ...showcasePositions.map((p) => ({
          symbol: p.ticker,
          name: p.name,
          kind: "stock" as const,
          quantity: p.quantity,
          price: p.currentPrice,
          priceCurrency: p.priceCurrency,
          value: p.value,
          cost: p.cost,
          currency: "EUR",
          quote: p.ticker,
        })),
        { ...none, symbol: "EUR", name: "", kind: "fiat", quantity: showcaseCash, value: showcaseCash, currency: "EUR" },
      ],
      realized: { amount: showcaseRealized, currency: "EUR" },
    };
  }
  if (provider === "kraken") {
    return {
      ...base,
      holdings: [
        { ...none, symbol: "BTC", name: "", kind: "crypto", quantity: 0.0825 },
        { ...none, symbol: "ETH", name: "", kind: "crypto", quantity: 1.4 },
        { ...none, symbol: "EUR", name: "", kind: "fiat", quantity: 230.5 },
      ],
      trades: [
        { time: 1, legs: [{ asset: "EUR", fiat: true, net: -2600 }, { asset: "BTC", fiat: false, net: 0.0825 }] },
        { time: 2, legs: [{ asset: "EUR", fiat: true, net: -3150 }, { asset: "ETH", fiat: false, net: 1.4 }] },
      ],
    };
  }
  return {
    ...base,
    holdings: [
      { ...none, symbol: "SOL", name: "", kind: "crypto", quantity: 12 },
      { ...none, symbol: "USD", name: "", kind: "fiat", quantity: 140 },
    ],
    warning: provider === "binance" ? "key-can-trade" : null,
  };
}

/** A week of hourly prices climbing in waves to the sample's price, up 1.8 % on the day; the others CoinGecko would not know. */
function mockCoin(base: string, symbol: string, range: string): CoinDay | null {
  const eurPrice = coinsEur[symbol];
  if (!eurPrice) return null;
  const price = eurPrice * (eur[base] ?? 1);
  const line = Array.from({ length: 168 }, (_, i) => price * (1 - (0.04 * (167 - i)) / 167 + 0.006 * Math.sin((i - 167) / 7)));
  return { price, change: 1.8, line, day: range === "1d" ? 25 : line.length };
}

/** In the browser: five sessions of 26 quarter hours ending at a fixed price, a gentle climb; "X" stands for a symbol nobody knows. */
function mockStock(symbol: string, range: string): StockDay | null {
  if (symbol === "X") return null;
  const line = Array.from({ length: 130 }, (_, i) => 350 * (1 + (0.02 * i) / 129 + 0.004 * Math.sin(i / 5)));
  // 26 quarter hours a day from 9:30, the last session today.
  const open = new Date();
  open.setHours(9, 30, 0, 0);
  const times = line.map((_, i) => Math.floor(open.getTime() / 1000) - (4 - Math.floor(i / 26)) * 86_400 + (i % 26) * 900);
  return { price: line[129], currency: "USD", change: 0.43, line, times, day: range === "1d" ? 26 : line.length, name: `${symbol} Inc.` };
}

/** 30 days of growth with a dip, ending at today's P&L; intraday from 9:00 every 2 min. */
function mockHistory(entries: RecordEntry[]): Record<string, History> {
  const out: Record<string, History> = {};
  for (const e of entries) {
    const change = sample && e.scope === "all" ? showcaseDayChange : e.value * 0.009;
    const yesterday = e.pnl - change;
    const history = [];
    for (let i = 30; i >= 0; i--) {
      const d = new Date();
      d.setDate(d.getDate() - i);
      const f = (30 - i) / 30;
      const pnl = i === 0 ? e.pnl : i === 1 ? yesterday : yesterday - e.value * 0.05 * (1 - f) + Math.sin(i * 0.9) * e.value * 0.004 - Math.max(0, 1 - Math.abs(i - 14) / 5) * e.value * 0.014;
      history.push({ date: localDate(d), value: e.value - e.pnl + pnl, invested: e.invested, pnl, noCost: e.noCost });
    }
    const start = new Date();
    start.setHours(9, 0, 0, 0);
    const steps = Math.max(2, Math.floor((Date.now() - start.getTime()) / 120_000));
    const intraday = Array.from({ length: steps }, (_, i) => {
      const f = i / (steps - 1);
      const p = i === steps - 1 ? e.pnl : yesterday + change * f + Math.sin(i * (demo ? 0.12 : 0.8)) * change * 0.15 * (1 - f) - Math.sin(f * Math.PI) * change * 0.2;
      return { t: start.getTime() + i * 120_000, value: e.value - e.pnl + p, pnl: p, noCost: e.noCost };
    });
    out[e.scope] = { history, intraday };
  }
  return out;
}
