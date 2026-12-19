import { useEffect, useState } from "react";
import { fetchRates } from "../../platform/rates";
import { settings } from "../../settings/store";
import { pollIntervalMs } from "../../settings/resources";
import { lastPair } from "../convert/currency";
import { convertMoney, pairOf } from "../convert/fx";
import { effectiveBase } from "../convert/rates";
import { barFeed } from "./barStores";
import { useSlice } from "./slice";

// The notch's source of the bar's Exchange rate widget, which feed.tsx runs while the widget is on the bar.

/** How often the exchange rate is read: the reference rates change once a working day, and the Converter's own read shares Rust's cache. */
const CURRENCY_EVERY = 60 * 60_000;
/** How soon a failed exchange rate is read again, only while it fails. */
const RETRY_MS = 60_000;

/**
 * The Converter's pair at one unit's rate, in the feed's currency slice: read now, every CURRENCY_EVERY, and again when the base or
 * the pair changes (picked in the Converter, which saves it for every window). Through the base, as the Converter converts, so both
 * share the rates. A failed read keeps the last rate and tries again after RETRY_MS (a start before the network is up); another
 * pair's last rate is not sent under this pair's name.
 */
export function CurrencySource(): null {
  const s = settings.use();
  const base = effectiveBase(s.currency.base);
  const [from, to] = pairOf(lastPair.use(), base);
  const everyMs = pollIntervalMs(CURRENCY_EVERY, s.resourceMode);
  const [rate, setRate] = useState(() => barFeed.get().currency);
  useEffect(() => {
    let on = true, retry = 0;
    const again = () => {
      window.clearTimeout(retry);
      retry = window.setTimeout(read, RETRY_MS);
    };
    const read = () =>
      void fetchRates(base, [], [from, to]).then(
        (r) => {
          if (!on) return;
          const one = convertMoney(1, from, to, r);
          if (one !== null) setRate({ from, to, rate: one });
          // Keyed on Frankfurter failing, not on a missing rate, so a pair it does not list is not read once a minute.
          if (r.failed.includes("frankfurter")) again();
        },
        () => {
          if (on) again();
        },
      );
    read();
    const id = window.setInterval(read, everyMs);
    return () => {
      on = false;
      window.clearInterval(id);
      window.clearTimeout(retry);
    };
  }, [base, from, to, everyMs]);
  useSlice("currency", rate && rate.from === from && rate.to === to ? rate : null);
  return null;
}
