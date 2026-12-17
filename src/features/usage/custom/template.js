// Define fetchUsage(ctx) and return an array (required, at least one item). Each item is one quota.
async function fetchUsage(ctx) {
  // ctx.site: the site address, a string; empty when not filled in.
  // ctx.secrets.key: the API key, a string; empty when not filled in.
  // Reading an API: const res = await ctx.http.get(url, { headers: { ... } }); res.json() returns the content.
  return [
    {
      title: "5-hour",         // String, required.
      percent: 35,             // Number, optional, 0–100. The length of the bar.
      value: "$12.50",         // String, optional. Shown under the title.
      suffix: "used",          // String, optional. Small text after the value.
      note: "No limit",        // String, optional. On the same line as the title.
      resetAt: "in 2h 13m"     // String, optional. A time such as "2026-12-20T00:00:00Z" shows as a countdown.
    }
  ];
}
