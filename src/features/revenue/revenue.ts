// The bar's Revenue widget: the Stripe sales and subscriptions Rust reads (stripe.rs) added up by the PC's own day and month. Pure,
// so the local-time rules can be tested without the app around them.

/** One sale as Rust sends it: `amount` in minor units of `currency` (Stripe's lower case), `created` in Unix seconds. */
export interface Sale {
  amount: number;
  currency: string;
  created: number;
}

/** One subscription item's price: `amount` minor units per `intervalCount` `interval`s, times `quantity`. */
export interface PlanItem {
  amount: number;
  currency: string;
  interval: string;
  intervalCount: number;
  quantity: number;
}

/** What the bar draws: the amount in the currency's own units, the sales counted, the change against last month in %. */
export interface Revenue {
  version: "today" | "month" | "mrr";
  currency: string;
  amount: number;
  sales: number;
  change: number | null;
  /** Masked while the screen is shared. */
  hidden: boolean;
}

/** The widget's poll; Rust caches a little under it. */
export const REVENUE_POLL_MS = 5 * 60_000;

/** Stripe's currencies without minor units: their amounts are already whole. */
const ZERO_DECIMAL = ["bif", "clp", "djf", "gnf", "jpy", "kmf", "krw", "mga", "pyg", "rwf", "ugx", "vnd", "vuv", "xaf", "xof", "xpf"];
/** Stripe's three-decimal currencies: their minor units are thousandths (5.124 KWD is 5124). */
const THREE_DECIMAL = ["bhd", "jod", "kwd", "omr", "tnd"];

export const toMajor = (amount: number, currency: string) => {
  const c = currency.toLowerCase();
  return ZERO_DECIMAL.includes(c) ? amount : THREE_DECIMAL.includes(c) ? amount / 1000 : amount / 100;
};

const seconds = (d: Date) => d.getTime() / 1000;

/** Local midnight on the 1st of last month, in Unix seconds: one read covers today, this month and the same days of last month. */
export const revenueSince = (now: Date) => seconds(new Date(now.getFullYear(), now.getMonth() - 1, 1));

/** The currency most of `list` uses, the earliest in the list on a tie (Stripe lists the newest first); null for an empty list. */
export function mainCurrency(list: readonly { currency: string }[]): string | null {
  const count = new Map<string, number>();
  for (const { currency } of list) count.set(currency, (count.get(currency) ?? 0) + 1);
  let best: string | null = null;
  for (const [c, n] of count) if (best === null || n > count.get(best)!) best = c;
  return best;
}

// shortcut: only the main currency counts, an account settling in two currencies shows one; convert the others once someone needs it.
function within(sales: readonly Sale[], from: Date, to = Infinity): { currency: string; amount: number; sales: number } | null {
  const currency = mainCurrency(sales);
  if (currency === null) return null;
  const kept = sales.filter((s) => s.currency === currency && s.created >= seconds(from) && s.created < to);
  return { currency, amount: toMajor(kept.reduce((sum, s) => sum + s.amount, 0), currency), sales: kept.length };
}

/** The sales since local midnight; null without any sale to take the currency from. */
export const todayRevenue = (sales: readonly Sale[], now: Date) => within(sales, new Date(now.getFullYear(), now.getMonth(), now.getDate()));

/**
 * The sales since the 1st of this month, and the change in whole % against last month from its 1st to the same day and time, or its
 * end when it is shorter (the 31st against February); null change when last month had none.
 */
export function monthRevenue(sales: readonly Sale[], now: Date): { currency: string; amount: number; sales: number; change: number | null } | null {
  const start = new Date(now.getFullYear(), now.getMonth(), 1);
  const cur = within(sales, start);
  if (!cur) return null;
  const sameTime = new Date(now.getFullYear(), now.getMonth() - 1, now.getDate(), now.getHours(), now.getMinutes(), now.getSeconds(), now.getMilliseconds());
  const prev = within(sales, new Date(now.getFullYear(), now.getMonth() - 1, 1), seconds(sameTime < start ? sameTime : start))!;
  return { ...cur, change: prev.amount > 0 ? Math.round(((cur.amount - prev.amount) / prev.amount) * 100) : null };
}

/** Months in one interval of each kind Stripe has. */
const PER_MONTH: Record<string, number> = { day: 365 / 12, week: 52 / 12, month: 1, year: 1 / 12 };

/** One item's price per month, in minor units: 0 for an interval Stripe does not have. */
export const monthlyAmount = (i: PlanItem) => ((PER_MONTH[i.interval] ?? 0) * i.amount * i.quantity) / Math.max(1, i.intervalCount);

/** The monthly recurring revenue of the items in the main currency; null without any. */
export function mrr(items: readonly PlanItem[]): { currency: string; amount: number } | null {
  const currency = mainCurrency(items);
  if (currency === null) return null;
  return { currency, amount: toMajor(items.filter((i) => i.currency === currency).reduce((sum, i) => sum + monthlyAmount(i), 0), currency) };
}

/** An amount at a glance: whole units, then K and M as the language writes them ("€1.2K", "1,2K €"). */
export const moneyText = (amount: number, currency: string, locale: string) =>
  new Intl.NumberFormat(locale, { style: "currency", currency: currency.toUpperCase(), notation: "compact", currencyDisplay: "narrowSymbol" }).format(amount);

/** "€84 · 6" today, "€1.2K ↑12%" for the month, "€640" for the MRR; dots while the screen is shared. */
export function revenueText(r: Revenue, locale: string): string {
  if (r.hidden) return "•••";
  const money = moneyText(r.amount, r.currency, locale);
  if (r.version === "today") return `${money} · ${r.sales}`;
  if (r.version === "month" && r.change !== null) return `${money} ${r.change < 0 ? "↓" : "↑"}${Math.abs(r.change)}%`;
  return money;
}
