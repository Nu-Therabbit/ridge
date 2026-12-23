//! Runs a Custom provider's script in QuickJS and reads what it returns.
//!
//! The script contract follows BrimDeck (Apache-2.0, github.com/MoFeng2223/BrimDeck, v1.4.2 commit 8a7ba429),
//! src/BrimDeck.Core/ScriptProvider.cs and src/BrimDeck.Core/UsageMetric.cs. Copyright the BrimDeck authors; modified for Ridge.
//! So scripts written for it run unchanged: a global `fetchUsage(ctx)`, sync or async,
//! returning an array of text items or an object with typed `metrics`. An object with a `plan` and text `items` works too.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rquickjs::{qjs, Context, Ctx, Error, Function, Promise, Runtime, Value as JsValue};
use serde::Serialize;
use serde_json::Value;

/// What a run may use. The numbers in `Default` are the app's; tests shorten the waits.
#[derive(Clone, Copy)]
pub struct Limits {
    pub deadline: Duration,
    /// Times QuickJS may ask whether to go on; it asks about every 10,000 loop turns and calls.
    pub work: u64,
    pub memory: usize,
    pub stack: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { deadline: Duration::from_secs(10), work: 2_000, memory: 32 << 20, stack: 4 << 20 }
    }
}

const MAX_SCRIPT: usize = 128_000;
const MAX_RESULT: usize = 1_000_000;
const MAX_ITEMS: usize = 100;
const MAX_TEXT: usize = 500;
const MAX_MEMORY: usize = 16 << 10;
const MAX_LOG_LINES: usize = 30;

pub struct Input {
    pub script: String,
    pub site: String,
    pub key: String,
    /// The local time as ISO 8601 with its offset, which scripts both parse and slice the offset from.
    pub now: String,
    /// What the script returned as `memory` last time.
    pub memory: Option<Value>,
}

/// One line of a provider's card.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub label: String,
    pub percent: Option<f64>,
    pub value: String,
    pub suffix: String,
    pub note: String,
    /// The reset as the script worded it, when it is not a time Ridge can read.
    pub reset: String,
    /// Unix ms.
    pub resets_at: Option<u64>,
    pub window_secs: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    pub plan: Option<String>,
    pub items: Vec<Item>,
    pub memory: Option<Value>,
}

pub struct Run {
    pub result: Result<Outcome, String>,
    pub log: Vec<String>,
}

/// The key replaced by asterisks, as it is and as it looks in a URL, then the text cut to `MAX_TEXT` characters. In that order:
/// cutting first could leave the start of a key that no longer matches.
pub fn redact(text: &str, key: &str) -> String {
    let mut out = text.to_owned();
    if !key.is_empty() {
        let mut encoded = String::new();
        for b in key.bytes() {
            if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
                encoded.push(b as char);
            } else {
                encoded.push_str(&format!("%{b:02X}"));
            }
        }
        out = out.replace(key, "***");
        if encoded != key {
            out = out.replace(&encoded, "***").replace(&encoded.to_lowercase(), "***");
        }
    }
    match out.char_indices().nth(MAX_TEXT) {
        Some((at, _)) => out[..at].to_owned(),
        None => out,
    }
}

/// Takes away every way a script has to turn a string into code. Runs before the script is compiled.
const LOCKDOWN: &str = r#"(() => {
  const deny = function () { throw new EvalError("Compiling code from strings is not allowed."); };
  const kinds = [function () {}, async function () {}, function* () {}, async function* () {}];
  deny.prototype = Function.prototype;
  for (const f of kinds) Object.defineProperty(Object.getPrototypeOf(f), "constructor", { value: deny, writable: false, configurable: false });
  Object.defineProperty(globalThis, "Function", { value: deny, writable: false, configurable: false });
  delete globalThis.eval;
})();"#;

const HEAD: &str = r#"(async function (send, logger, raw) {
  delete globalThis.__request; delete globalThis.__log; delete globalThis.__input;
  const input = JSON.parse(raw);
  const request = (method, url, options) => {
    const res = JSON.parse(send(JSON.stringify({ method, url: String(url), options: options || {} })));
    if (res.error) throw new Error(res.error);
    const text = res.body;
    return { status: res.status, headers: res.headers, text: () => text, json: () => JSON.parse(text) };
  };
  const http = Object.freeze({ get: async (url, options) => request("GET", url, options), post: async (url, options) => request("POST", url, options) });
  const ctx = Object.freeze({ site: input.site, secrets: Object.freeze({ key: input.key }), now: input.now, language: "en-US", memory: input.memory, http, log: (text) => logger(String(text)) });
  const fetcher = (function () {
"#;

const TAIL: &str = r#"
;
    if (typeof fetchUsage !== "function") throw new Error("Write a fetchUsage(ctx) function.");
    return fetchUsage;
  })();
  return JSON.stringify(await fetcher(ctx));
})(__request, __log, __input)"#;

/// Runs the script once, on a thread of its own with room for QuickJS's stack, and waits for it. `send` answers one HTTP
/// request: it gets `{method, url, options}` and the time left, and returns `{status, headers, body}` or `{error}`, all as JSON.
pub fn run(input: Input, limits: Limits, send: impl Fn(&str, Duration) -> String + Send + 'static) -> Run {
    let log = Arc::new(Mutex::new(Vec::new()));
    let key = input.key.clone();
    let lines = log.clone();
    let spawned = std::thread::Builder::new().name("custom-provider".into()).stack_size(16 << 20).spawn(move || evaluate(input, limits, send, lines));
    let result = match spawned.map(|t| t.join()) {
        Ok(Ok(result)) => result,
        _ => Err("The script could not be run.".to_owned()),
    };
    let log = std::mem::take(&mut *log.lock().unwrap_or_else(|e| e.into_inner()));
    let mut result = result.map_err(|e| redact(&e, &key));
    let mut log = log;
    if let Ok((_, dropped)) = &result {
        if let Some(note) = dropped {
            if log.len() < MAX_LOG_LINES {
                log.push(note.clone());
            }
        }
    }
    Run { result: result.as_mut().map(|(o, _)| std::mem::take(o)).map_err(|e| e.clone()), log }
}

type Parsed = (Outcome, Option<String>);

fn evaluate(input: Input, limits: Limits, send: impl Fn(&str, Duration) -> String + 'static, log: Arc<Mutex<Vec<String>>>) -> Result<Parsed, String> {
    if input.script.trim().is_empty() {
        return Err("Write a fetchUsage(ctx) function.".into());
    }
    if input.script.chars().count() > MAX_SCRIPT {
        return Err(format!("The script is longer than {MAX_SCRIPT} characters."));
    }
    let failed = |e: Error| format!("The script engine failed: {e}");
    let runtime = Runtime::new().map_err(failed)?;
    runtime.set_memory_limit(limits.memory);
    runtime.set_max_stack_size(limits.stack);
    let deadline = Instant::now() + limits.deadline;
    let stopped = Arc::new(AtomicBool::new(false));
    let flag = stopped.clone();
    let mut asked = 0u64;
    runtime.set_interrupt_handler(Some(Box::new(move || {
        asked += 1;
        let stop = asked > limits.work || Instant::now() >= deadline;
        if stop {
            flag.store(true, Ordering::Relaxed);
        }
        stop
    })));
    let context = Context::full(&runtime).map_err(failed)?;
    let raw = serde_json::json!({ "site": input.site, "key": input.key, "now": input.now, "memory": input.memory }).to_string();
    let key = input.key.clone();
    let text = context.with(|ctx| -> Result<String, String> {
        let setup = |ctx: &Ctx<'_>| -> Result<(), Error> {
            ctx.eval::<(), _>(LOCKDOWN)?;
            let globals = ctx.globals();
            globals.set("__input", raw.clone())?;
            globals.set("__request", Function::new(ctx.clone(), move |request: String| send(&request, deadline.saturating_duration_since(Instant::now())))?)?;
            let lines = log.clone();
            let key = key.clone();
            globals.set(
                "__log",
                Function::new(ctx.clone(), move |text: String| {
                    let mut lines = lines.lock().unwrap_or_else(|e| e.into_inner());
                    if lines.len() < MAX_LOG_LINES {
                        lines.push(redact(&text, &key));
                    }
                })?,
            )
        };
        setup(&ctx).map_err(|e| describe(&ctx, e, &stopped))?;
        let source = [HEAD, input.script.as_str(), TAIL].concat();
        let promise: Promise = ctx.eval(source).map_err(|e| describe(&ctx, e, &stopped))?;
        let value: JsValue = settle(&ctx, &promise, deadline, &stopped).map_err(|e| describe(&ctx, e, &stopped))?;
        match value.as_string() {
            Some(s) => s.to_string().map_err(|e| describe(&ctx, e, &stopped)),
            None => Err(SHAPE.to_owned()),
        }
    })?;
    parse(&text, &input.key)
}

const SHAPE: &str = "fetchUsage must return an array of items, or an object with an items or a metrics array.";

/// Runs the script's queued promise jobs until its answer is there. Not `Promise::finish`: that goes on for as long as jobs
/// remain, and a job that was interrupted may have queued more, so the limits are checked between jobs here.
fn settle<'js>(ctx: &Ctx<'js>, promise: &Promise<'js>, deadline: Instant, stopped: &AtomicBool) -> Result<JsValue<'js>, Error> {
    loop {
        if stopped.load(Ordering::Relaxed) || Instant::now() >= deadline {
            stopped.store(true, Ordering::Relaxed);
            return Err(Error::WouldBlock);
        }
        if let Some(answer) = promise.result() {
            return answer;
        }
        if !run_job(ctx) {
            return Err(Error::WouldBlock);
        }
    }
}

/// Runs one queued job; false when there was none. rquickjs only offers the whole queue at once (`Ctx::drain_jobs`), which a
/// script that keeps queueing jobs never lets come back.
fn run_job(ctx: &Ctx<'_>) -> bool {
    let this = ctx.as_raw().as_ptr();
    let mut of = std::ptr::null_mut();
    // SAFETY: `ctx` is alive and its runtime locked by `Context::with`, on this thread.
    unsafe {
        let ran = qjs::JS_ExecutePendingJob(qjs::JS_GetRuntime(this), &mut of);
        if ran < 0 {
            // What a job threw is nobody's to read; left pending it would show up as the next call's error.
            qjs::JS_FreeValue(this, qjs::JS_GetException(this));
        }
        ran != 0
    }
}

fn describe(ctx: &Ctx<'_>, error: Error, stopped: &AtomicBool) -> String {
    if stopped.load(Ordering::Relaxed) {
        return "The script ran too long and was stopped.".into();
    }
    match error {
        Error::Exception => {
            let thrown = ctx.catch();
            if let Some(object) = thrown.as_object() {
                if let Ok(message) = object.get::<_, String>("message") {
                    return message;
                }
            }
            if let Some(Ok(text)) = thrown.as_string().map(|s| s.to_string()) {
                return text;
            }
            if thrown.is_null() {
                return "The script ran out of memory.".into();
            }
            "The script threw an error.".into()
        }
        Error::WouldBlock => "fetchUsage never finished: it waits for something that does not happen.".into(),
        other => other.to_string(),
    }
}

fn text(value: Option<&Value>, key: &str) -> Result<String, ()> {
    match value {
        None | Some(Value::Null) => Ok(String::new()),
        Some(Value::String(s)) => Ok(redact(s.trim(), key)),
        Some(_) => Err(()),
    }
}

/// What the script returned, as JSON, into the card's items. A second value is a note for the log.
fn parse(json: &str, key: &str) -> Result<Parsed, String> {
    if json.len() > MAX_RESULT {
        return Err("fetchUsage returned more than 1 MB.".into());
    }
    let value: Value = serde_json::from_str(json).map_err(|_| SHAPE.to_owned())?;
    let (raw, typed) = match &value {
        Value::Array(items) => (items, false),
        Value::Object(o) => match (o.get("metrics"), o.get("items")) {
            (Some(Value::Array(items)), _) => (items, true),
            (_, Some(Value::Array(items))) => (items, false),
            _ => return Err(SHAPE.into()),
        },
        _ => return Err(SHAPE.into()),
    };
    if raw.is_empty() {
        return Err("fetchUsage returned no items.".into());
    }
    let mut items = Vec::new();
    let mut first = None;
    for (i, entry) in raw.iter().take(MAX_ITEMS).enumerate() {
        match if typed { metric(entry, key) } else { item(entry, key) } {
            Ok(item) => items.push(item),
            Err(why) => {
                first.get_or_insert(format!("Item {}: {why}", i + 1));
            }
        }
    }
    if items.is_empty() {
        return Err(first.unwrap_or_else(|| SHAPE.into()));
    }
    let mut outcome = Outcome { items, ..Default::default() };
    let mut note = first;
    if value.is_object() {
        outcome.plan = text(value.get("plan"), key).ok().filter(|p| !p.is_empty());
        if let Some(memory @ Value::Object(_)) = value.get("memory") {
            if memory.to_string().len() <= MAX_MEMORY {
                outcome.memory = Some(memory.clone());
            } else {
                note = Some("memory is larger than 16 KB and was not kept.".into());
            }
        }
    }
    Ok((outcome, note))
}

fn item(entry: &Value, key: &str) -> Result<Item, String> {
    let o = entry.as_object().ok_or("must be an object")?;
    let label = text(o.get("title"), key).map_err(|_| "title must be a string")?;
    if label.is_empty() {
        return Err("title is required".into());
    }
    let percent = match o.get("percent") {
        None | Some(Value::Null) => None,
        Some(v) => Some(v.as_f64().filter(|p| (0.0..=100.0).contains(p)).ok_or("percent must be a number from 0 to 100")?),
    };
    let field = |name: &str| text(o.get(name), key).map_err(|_| format!("{name} must be a string"));
    let reset = field("resetAt")?;
    Ok(Item { label, percent, value: field("value")?, suffix: field("suffix")?, note: field("note")?, resets_at: time_ms(&reset), reset, window_secs: None })
}

fn time_ms(text: &str) -> Option<u64> {
    let at: jiff::Timestamp = text.parse().ok()?;
    u64::try_from(at.as_millisecond()).ok()
}

fn number(o: &serde_json::Map<String, Value>, name: &str) -> Result<Option<f64>, String> {
    match o.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v.as_f64().filter(|n| n.is_finite() && n.abs() <= 1e18).map(Some).ok_or(format!("{name} must be a number")),
    }
}

/// A number without a float's noise: 12, 12.5, 0.07.
fn plain(n: f64) -> String {
    let s = format!("{n:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn metric(entry: &Value, key: &str) -> Result<Item, String> {
    let o = entry.as_object().ok_or("must be an object")?;
    let label = text(o.get("label"), key).map_err(|_| "label must be a string")?;
    if label.is_empty() {
        return Err("label is required".into());
    }
    let word = |name: &str| text(o.get(name), key).map_err(|_| format!("{name} must be a string"));
    let flag = |name: &str| o.get(name).and_then(Value::as_bool).unwrap_or(false);
    let mut out = Item { label, ..Default::default() };
    match o.get("resetAt") {
        Some(Value::Number(n)) => out.resets_at = n.as_f64().filter(|ms| *ms > 0.0 && *ms <= 1e18).map(|ms| ms as u64),
        Some(Value::String(s)) => {
            out.resets_at = time_ms(s);
            if out.resets_at.is_none() {
                out.reset = redact(s.trim(), key);
            }
        }
        _ => {}
    }
    out.window_secs = match number(o, "window")? {
        None => None,
        Some(m) if m >= 1.0 && m.fract() == 0.0 && m <= 5_256_000.0 => Some(m as u64 * 60),
        Some(_) => return Err("window must be a whole number of minutes".into()),
    };
    let currency = word("currency")?;
    let unit = word("unit")?;
    let with = |n: f64, what: &str| if what.is_empty() { plain(n) } else { format!("{} {what}", plain(n)) };
    let at_least = if flag("atLeast") { "≥ " } else { "" };
    match o.get("kind").and_then(Value::as_str) {
        Some("percent") => {
            let p = number(o, "percent")?.ok_or("percent is required")?;
            if p < 0.0 {
                return Err("percent must not be negative".into());
            }
            out.percent = Some(p.min(100.0));
        }
        Some("balance") => {
            out.value = if flag("unlimited") { "Unlimited".into() } else { format!("{at_least}{}", with(number(o, "amount")?.ok_or("amount is required")?, &currency)) };
            out.suffix = "left".into();
        }
        Some("spend") => {
            let amount = number(o, "amount")?.ok_or("amount is required")?;
            if amount < 0.0 {
                return Err("amount must not be negative".into());
            }
            out.value = format!("{at_least}{}", with(amount, &currency));
            out.suffix = "spent".into();
        }
        Some("count") => {
            let total = number(o, "total")?.filter(|t| *t > 0.0).ok_or("total must be more than 0")?;
            match number(o, "used")? {
                Some(used) if used < 0.0 => return Err("used must not be negative".into()),
                Some(used) => {
                    out.percent = Some((used / total * 100.0).min(100.0));
                    out.value = format!("{at_least}{} / {}", plain(used), with(total, &unit));
                }
                None => out.value = with(total, &unit),
            }
        }
        _ => return Err("kind must be percent, balance, spend or count".into()),
    }
    out.value = redact(&out.value, key);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offline(_: &str, _: Duration) -> String {
        r#"{"error":"no network in this test"}"#.into()
    }

    fn with(script: &str, key: &str, memory: Option<Value>) -> Run {
        run(Input { script: script.into(), site: "https://api.example.com".into(), key: key.into(), now: "2026-12-17T10:00:00.000+07:00".into(), memory }, Limits::default(), offline)
    }

    fn ok(script: &str) -> Outcome {
        with(script, "sk-secret", None).result.unwrap()
    }

    fn err(script: &str) -> String {
        with(script, "sk-secret", None).result.unwrap_err()
    }

    #[test]
    fn brimdecks_template_runs_as_it_is() {
        let out = ok(include_str!("../../../src/features/usage/custom/template.js"));
        assert_eq!(out.items.len(), 1);
        assert_eq!(out.items[0], Item { label: "5-hour".into(), percent: Some(35.0), value: "$12.50".into(), suffix: "used".into(), note: "No limit".into(), reset: "in 2h 13m".into(), ..Default::default() });
    }

    #[test]
    fn an_array_of_items_sync_or_async() {
        for head in ["function", "async function"] {
            let out = ok(&format!("{head} fetchUsage(ctx) {{ return [{{ title: ' Week ', percent: 12.5 }}, {{ title: 'Credits', value: '3' }}]; }}"));
            assert_eq!(out.items.iter().map(|i| (i.label.as_str(), i.percent)).collect::<Vec<_>>(), [("Week", Some(12.5)), ("Credits", None)]);
        }
    }

    #[test]
    fn a_bad_item_is_left_out_and_said_in_the_log() {
        let run = with("function fetchUsage() { return [{ title: 'ok' }, { title: 'bad', percent: '7' }]; }", "", None);
        assert_eq!(run.result.unwrap().items.len(), 1);
        assert_eq!(run.log, ["Item 2: percent must be a number from 0 to 100"]);
        assert_eq!(err("function fetchUsage() { return [{ percent: 3 }]; }"), "Item 1: title is required");
        assert_eq!(err("function fetchUsage() { return []; }"), "fetchUsage returned no items.");
    }

    #[test]
    fn a_plan_with_typed_metrics() {
        let out = ok(r#"function fetchUsage() { return { plan: "Pro", metrics: [
            { kind: "percent", label: "5-hour", percent: 140, resetAt: 1797500000000, window: 300 },
            { kind: "balance", label: "Balance", amount: 12.5, currency: "USD" },
            { kind: "spend", label: "Today", amount: 3, currency: "USD", atLeast: true },
            { kind: "count", label: "Requests", used: 25, total: 100, unit: "req" },
            { kind: "balance", label: "Credits", amount: 0, unlimited: true },
            { kind: "percent", label: "Week", percent: 10, resetAt: "2026-12-20T00:00:00Z" },
            { kind: "mystery", label: "x" },
        ] }; }"#);
        assert_eq!(out.plan.as_deref(), Some("Pro"));
        let items = &out.items;
        assert_eq!(items.len(), 6);
        assert_eq!((items[0].percent, items[0].resets_at, items[0].window_secs), (Some(100.0), Some(1_797_500_000_000), Some(18_000)));
        assert_eq!((items[1].value.as_str(), items[1].suffix.as_str()), ("12.5 USD", "left"));
        assert_eq!((items[2].value.as_str(), items[2].suffix.as_str()), ("≥ 3 USD", "spent"));
        assert_eq!((items[3].percent, items[3].value.as_str()), (Some(25.0), "25 / 100 req"));
        assert_eq!(items[4].value, "Unlimited");
        assert_eq!(items[5].resets_at, Some(1_797_724_800_000));
    }

    #[test]
    fn a_plan_with_items() {
        let out = ok("function fetchUsage() { return { plan: 'Pro', items: [{ title: 'Week', percent: 40 }], memory: { n: 1 } }; }");
        assert_eq!(out.plan.as_deref(), Some("Pro"));
        assert_eq!((out.items[0].label.as_str(), out.items[0].percent), ("Week", Some(40.0)));
        assert_eq!(out.memory, Some(serde_json::json!({ "n": 1 })));
    }

    #[test]
    fn anything_else_is_not_a_result() {
        for body in ["", "return 5", "return { plan: 'x' }", "return 'text'", "return null"] {
            assert_eq!(err(&format!("function fetchUsage() {{ {body} }}")), SHAPE, "{body}");
        }
        assert_eq!(err("const x = 1"), "Write a fetchUsage(ctx) function.");
        assert_eq!(err("   "), "Write a fetchUsage(ctx) function.");
    }

    #[test]
    fn at_most_a_hundred_items() {
        assert_eq!(ok("function fetchUsage() { return Array.from({ length: 250 }, (_, i) => ({ title: 'n' + i })); }").items.len(), 100);
    }

    #[test]
    fn memory_comes_back_next_time_up_to_16_kb() {
        let script = "function fetchUsage(ctx) { const n = (ctx.memory ? ctx.memory.n : 0) + 1; return { memory: { n }, metrics: [{ kind: 'count', label: 'runs', total: n }] }; }";
        let first = with(script, "", None).result.unwrap();
        assert_eq!(first.memory, Some(serde_json::json!({ "n": 1 })));
        assert_eq!(with(script, "", first.memory).result.unwrap().items[0].value, "2");
        let big = with("function fetchUsage() { return { memory: { s: 'x'.repeat(17000) }, metrics: [{ kind: 'count', label: 'a', total: 1 }] }; }", "", None);
        assert_eq!(big.result.unwrap().memory, None);
        assert_eq!(big.log, ["memory is larger than 16 KB and was not kept."]);
    }

    #[test]
    fn the_context() {
        let out = ok(r#"function fetchUsage(ctx) { return [{ title: [ctx.site, ctx.language, ctx.now.slice(-6), Date.parse(ctx.now), ctx.memory, Object.isFrozen(ctx), Object.isFrozen(ctx.secrets), typeof ctx.http.get, typeof ctx.http.post, typeof require, typeof globalThis.__request].join("|") }]; }"#);
        assert_eq!(out.items[0].label, "https://api.example.com|en-US|+07:00|1797476400000||true|true|function|function|undefined|undefined");
    }

    #[test]
    fn the_key_never_leaves_in_the_log_the_result_or_an_error() {
        let run = with("function fetchUsage(ctx) { ctx.log('key is ' + ctx.secrets.key); return { plan: ctx.secrets.key, metrics: [{ kind: 'balance', label: 'for ' + ctx.secrets.key, amount: 1, currency: ctx.secrets.key, resetAt: 'at ' + ctx.secrets.key }] }; }", "sk/secret+1", None);
        let out = run.result.unwrap();
        assert_eq!(run.log, ["key is ***"]);
        assert_eq!(out.plan.as_deref(), Some("***"));
        assert_eq!((out.items[0].label.as_str(), out.items[0].value.as_str(), out.items[0].reset.as_str()), ("for ***", "1 ***", "at ***"));
        let items = with("function fetchUsage(ctx) { const k = ctx.secrets.key; return [{ title: k, value: k, suffix: k, note: k, resetAt: encodeURIComponent(k) }]; }", "sk/secret+1", None).result.unwrap().items;
        let i = &items[0];
        assert!([&i.label, &i.value, &i.suffix, &i.note, &i.reset].iter().all(|f| *f == "***"), "{i:?}");
        assert_eq!(with("function fetchUsage(ctx) { throw new Error('bad ' + ctx.secrets.key); }", "sk/secret+1", None).result.unwrap_err(), "bad ***");
        assert_eq!(with("function fetchUsage(ctx) { throw ctx.secrets.key; }", "sk/secret+1", None).result.unwrap_err(), "***");
    }

    #[test]
    fn a_key_at_the_cut_is_hidden_before_the_cut() {
        let long = format!("{}{}", "a".repeat(495), "sk-secret");
        assert_eq!(redact(&long, "sk-secret"), format!("{}***", "a".repeat(495)));
    }

    #[test]
    fn thirty_log_lines_at_most() {
        let run = with("function fetchUsage(ctx) { for (let i = 0; i < 100; i++) ctx.log(i); return [{ title: 'x' }]; }", "", None);
        assert_eq!(run.log.len(), 30);
        assert_eq!(run.log[29], "29");
    }

    #[test]
    fn an_endless_loop_is_stopped() {
        let started = Instant::now();
        assert_eq!(err("function fetchUsage() { for (;;) {} }"), "The script ran too long and was stopped.");
        assert!(started.elapsed() < Duration::from_secs(12));
    }

    #[test]
    fn the_deadline_stops_a_script_whatever_work_is_left() {
        let limits = Limits { deadline: Duration::from_millis(150), work: u64::MAX, ..Default::default() };
        let run = run(Input { script: "function fetchUsage() { for (;;) {} }".into(), site: String::new(), key: String::new(), now: String::new(), memory: None }, limits, offline);
        assert_eq!(run.result.unwrap_err(), "The script ran too long and was stopped.");
    }

    #[test]
    fn a_script_cannot_catch_its_way_out_of_the_limit() {
        assert_eq!(err("function fetchUsage() { for (;;) { try { for (;;) {} } catch (e) {} } }"), "The script ran too long and was stopped.");
    }

    #[test]
    fn a_script_that_keeps_queueing_jobs_is_stopped() {
        let script = "async function fetchUsage() {
            const f = () => { try { Promise.resolve().then(f) } catch {} try { Promise.resolve().then(f) } catch {} };
            f(); await new Promise(() => {});
        }";
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let input = Input { script: script.into(), site: String::new(), key: String::new(), now: String::new(), memory: None };
            let _ = tx.send(run(input, Limits { deadline: Duration::from_millis(800), ..Limits::default() }, offline).result);
        });
        let result = rx.recv_timeout(Duration::from_secs(30)).expect("the run never came back");
        assert!(result.unwrap_err().contains("too long"));
    }

    #[test]
    fn ordinary_work_fits_the_budget() {
        let out = ok("function fetchUsage() { let n = 0; for (let i = 0; i < 1000000; i++) n += i % 7; return [{ title: String(n) }]; }");
        assert_eq!(out.items[0].label, "2999997");
    }

    #[test]
    fn memory_is_limited() {
        let e = err("function fetchUsage() { const all = []; for (;;) all.push('x'.repeat(1000000) + all.length); }");
        assert!(e.contains("memory"), "{e}");
    }

    #[test]
    fn recursion_is_limited_and_200_deep_is_fine() {
        assert_eq!(ok("function fetchUsage() { const d = (n) => (n ? 1 + d(n - 1) : 0); return [{ title: String(d(200)) }]; }").items[0].label, "200");
        let e = err("function fetchUsage() { const d = (n) => 1 + d(n + 1); return d(0); }");
        assert!(e.to_lowercase().contains("stack"), "{e}");
    }

    #[test]
    fn strings_cannot_become_code() {
        for attempt in [
            "eval('1')",
            "Function('return 1')()",
            "new Function('return 1')()",
            "(() => 0).constructor('return 1')()",
            "(async () => 0).constructor('return 1')",
            "(function* () {}).constructor('yield 1')",
            "(async function* () {}).constructor('yield 1')",
            "Object.getPrototypeOf(function () {}).constructor('return 1')",
            "globalThis.constructor.constructor('return 1')()",
        ] {
            let e = err(&format!("function fetchUsage() {{ {attempt}; return [{{ title: 'compiled' }}]; }}"));
            assert!(e.contains("Compiling code from strings is not allowed") || e.contains("eval"), "{attempt}: {e}");
        }
    }

    #[test]
    fn a_promise_that_never_settles_is_an_error() {
        assert_eq!(err("function fetchUsage() { return new Promise(() => {}); }"), "fetchUsage never finished: it waits for something that does not happen.");
    }

    #[test]
    fn http_goes_through_the_host() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let record = seen.clone();
        let script = r#"async function fetchUsage(ctx) {
            const [a, b] = await Promise.all([ctx.http.get(ctx.site + "/a", { headers: { Authorization: "Bearer " + ctx.secrets.key } }), ctx.http.post(ctx.site + "/b", { body: { q: 1 } })]);
            return [{ title: a.status + " " + a.headers["content-type"] + " " + a.json().n + " " + b.text() }];
        }"#;
        let run = run(Input { script: script.into(), site: "https://x.test".into(), key: "k1".into(), now: String::new(), memory: None }, Limits::default(), move |request, _| {
            record.lock().unwrap().push(serde_json::from_str::<Value>(request).unwrap());
            r#"{"status":201,"headers":{"content-type":"application/json"},"body":"{\"n\":7}"}"#.to_owned()
        });
        assert_eq!(run.result.unwrap().items[0].label, "201 application/json 7 {\"n\":7}");
        assert_eq!(*seen.lock().unwrap(), [
            serde_json::json!({ "method": "GET", "url": "https://x.test/a", "options": { "headers": { "Authorization": "Bearer k1" } } }),
            serde_json::json!({ "method": "POST", "url": "https://x.test/b", "options": { "body": { "q": 1 } } }),
        ]);
    }

    #[test]
    fn a_refused_request_is_an_error_the_script_can_catch() {
        assert_eq!(err("async function fetchUsage(ctx) { await ctx.http.get(ctx.site); }"), "no network in this test");
        assert_eq!(ok("async function fetchUsage(ctx) { try { await ctx.http.get(ctx.site); } catch (e) { return [{ title: e.message }]; } }").items[0].label, "no network in this test");
    }
}
