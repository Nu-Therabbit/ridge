//! Custom providers: quota read by a short script the user wrote.
//!
//! The provider itself (script, site, allowed hosts) lives in the settings and travels in backups. Its key and the user's
//! confirmation do not: both are Credential Manager entries of this PC. A script runs only while the confirmation matches it
//! exactly, so one that was edited, or arrived in a backup, waits for the user. What a script keeps between runs is here in
//! memory and nowhere else.

mod engine;
mod net;

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

/// How long an answer, good or bad, stands before the script runs again.
const FRESH_MS: u64 = 2 * 60 * 1000;

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Config {
    id: String,
    script: String,
    #[serde(default)]
    site: String,
    #[serde(default)]
    hosts: Vec<String>,
    #[serde(default)]
    allow_local: bool,
}

impl Config {
    /// Every host the script may connect to, as the network gate reads them.
    fn reach(&self) -> Vec<String> {
        let all: BTreeSet<String> = std::iter::once(&self.site).chain(&self.hosts).filter_map(|h| net::host_of(h)).collect();
        all.into_iter().collect()
    }

    /// Everything the user confirms: the code, and where it may send the key.
    fn fingerprint(&self) -> String {
        let hosts: BTreeSet<String> = self.hosts.iter().filter_map(|h| net::host_of(h)).collect();
        let parts = json!({ "id": self.id, "script": self.script, "site": self.site.trim(), "hosts": hosts, "allowLocal": self.allow_local });
        hex(&parts.to_string())
    }
}

fn hex(text: &str) -> String {
    Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// This PC's side of a provider: its key and the fingerprint the user confirmed. Apart so tests can stand in for Credential Manager.
trait Vault {
    fn key(&self, id: &str) -> Option<String>;
    fn confirmed(&self, id: &str) -> Option<String>;
    fn confirm(&self, id: &str, fingerprint: &str) -> Result<(), String>;
    fn forget(&self, id: &str) -> Result<(), String>;
    fn revoke(&self, id: &str) -> Result<(), String>;
}

struct Credentials;

impl Vault for Credentials {
    fn key(&self, id: &str) -> Option<String> {
        crate::secrets::custom_key(id)
    }
    fn confirmed(&self, id: &str) -> Option<String> {
        crate::secrets::custom_confirmation(id)
    }
    fn confirm(&self, id: &str, fingerprint: &str) -> Result<(), String> {
        crate::secrets::custom_confirm(id, fingerprint)
    }
    fn forget(&self, id: &str) -> Result<(), String> {
        crate::secrets::custom_forget(id)
    }
    fn revoke(&self, id: &str) -> Result<(), String> {
        crate::secrets::custom_revoke(id)
    }
}

/// What a provider's card shows.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reading {
    plan: Option<String>,
    items: Vec<engine::Item>,
    /// `unconfirmed` or `failed`; with `failed`, the items are the last good ones.
    error: Option<String>,
    /// What went wrong, in words, with the key already hidden.
    message: Option<String>,
    updated_at: u64,
}

/// What "Test connection" shows.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Trial {
    #[serde(flatten)]
    reading: Reading,
    log: Vec<String>,
}

struct Slot {
    /// The confirmed fingerprint and the key this slot was filled with: with another of either, nothing here applies.
    stamp: String,
    memory: Option<Value>,
    reading: Reading,
    next_at: u64,
}

#[derive(Default)]
struct Store {
    slots: HashMap<String, Slot>,
    /// Bumped on confirm, revoke, remove, or key change so an in-flight `read` cannot write stale memory back.
    epochs: HashMap<String, u64>,
}

#[derive(Default)]
pub struct CustomState {
    store: Mutex<Store>,
    /// One run at a time per provider.
    running: Mutex<HashMap<String, Arc<Mutex<()>>>>,
}

impl CustomState {
    pub(crate) fn clear(&self, id: &str) {
        let mut store = lock(&self.store);
        store.slots.remove(id);
        *store.epochs.entry(id.to_owned()).or_default() += 1;
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn unconfirmed() -> Reading {
    Reading { error: Some("unconfirmed".into()), ..Default::default() }
}

fn input(config: &Config, key: String, memory: Option<Value>) -> engine::Input {
    engine::Input {
        script: config.script.clone(),
        site: config.site.trim().to_owned(),
        key,
        now: jiff::Zoned::now().strftime("%Y-%m-%dT%H:%M:%S%.3f%:z").to_string(),
        memory,
    }
}

fn read(state: &CustomState, vault: &impl Vault, config: &Config, now_ms: u64, run: impl FnOnce(engine::Input) -> engine::Run) -> Reading {
    let gate = lock(&state.running).entry(config.id.clone()).or_default().clone();
    let _running = lock(&gate);
    let fingerprint = config.fingerprint();
    let epoch = lock(&state.store).epochs.get(&config.id).copied().unwrap_or(0);
    if vault.confirmed(&config.id).as_deref() != Some(fingerprint.as_str()) {
        state.clear(&config.id);
        return unconfirmed();
    }
    let key = vault.key(&config.id).unwrap_or_default();
    let stamp = hex(&format!("{fingerprint}\0{key}"));
    let (memory, last) = {
        let mut store = lock(&state.store);
        if store.epochs.get(&config.id).copied().unwrap_or(0) != epoch {
            (None, Reading::default())
        } else {
            match store.slots.get(&config.id) {
                Some(slot) if slot.stamp == stamp => {
                    if now_ms < slot.next_at {
                        return slot.reading.clone();
                    }
                    (slot.memory.clone(), slot.reading.clone())
                }
                _ => {
                    store.slots.remove(&config.id);
                    (None, Reading::default())
                }
            }
        }
    };
    let (reading, memory) = match run(input(config, key, memory.clone())).result {
        Ok(outcome) => (Reading { plan: outcome.plan, items: outcome.items, error: None, message: None, updated_at: now_ms }, outcome.memory),
        Err(message) => (Reading { error: Some("failed".into()), message: Some(message), ..last }, memory),
    };
    // Removed, revoked, or key-changed while the script ran: its answer and its memory belong to what was there before.
    if vault.confirmed(&config.id).as_deref() == Some(fingerprint.as_str()) {
        let mut store = lock(&state.store);
        if store.epochs.get(&config.id).copied().unwrap_or(0) == epoch {
            store.slots.insert(config.id.clone(), Slot { stamp, memory, reading: reading.clone(), next_at: now_ms + FRESH_MS });
        }
    }
    reading
}

fn confirm(state: &CustomState, vault: &impl Vault, config: &Config) -> Result<(), String> {
    vault.confirm(&config.id, &config.fingerprint())?;
    state.clear(&config.id);
    Ok(())
}

fn revoke(state: &CustomState, vault: &impl Vault, ids: &[String]) -> Result<(), String> {
    for id in ids {
        let res = vault.revoke(id);
        state.clear(id);
        res?;
    }
    Ok(())
}

fn remove(state: &CustomState, vault: &impl Vault, id: &str) -> Result<(), String> {
    state.clear(id);
    let res = vault.forget(id);
    state.clear(id);
    res?;
    lock(&state.running).remove(id);
    Ok(())
}

fn trial(vault: &impl Vault, config: &Config, now_ms: u64, run: impl FnOnce(engine::Input) -> engine::Run) -> Trial {
    if vault.confirmed(&config.id).as_deref() != Some(config.fingerprint().as_str()) {
        return Trial { reading: unconfirmed(), log: vec![] };
    }
    let done = run(input(config, vault.key(&config.id).unwrap_or_default(), None));
    let reading = match done.result {
        Ok(outcome) => Reading { plan: outcome.plan, items: outcome.items, error: None, message: None, updated_at: now_ms },
        Err(message) => Reading { error: Some("failed".into()), message: Some(message), ..Default::default() },
    };
    Trial { reading, log: done.log }
}

fn live(config: &Config) -> impl FnOnce(engine::Input) -> engine::Run {
    let gate = net::Gate::new(net::Wire, &config.site, &config.hosts, config.allow_local);
    move |input| engine::run(input, engine::Limits::default(), move |request, left| gate.answer(request, left))
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

#[tauri::command]
pub async fn custom_fetch(config: Config, app: tauri::AppHandle) -> Result<Reading, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = tauri::Manager::state::<CustomState>(&app);
        read(&state, &Credentials, &config, now_ms(), live(&config))
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn custom_test(config: Config) -> Result<Trial, String> {
    tauri::async_runtime::spawn_blocking(move || trial(&Credentials, &config, now_ms(), live(&config))).await.map_err(|e| e.to_string())
}

/// The user's yes to this script, this site and these hosts, on this PC.
#[tauri::command]
pub fn custom_confirm(config: Config, state: tauri::State<'_, CustomState>) -> Result<(), String> {
    confirm(&state, &Credentials, &config)
}

#[derive(Serialize)]
pub struct Standing {
    confirmed: bool,
    /// For the question put to the user: not the text as typed, which can name one host and mean another.
    hosts: Vec<String>,
}

#[tauri::command]
pub fn custom_confirmed(config: Config) -> Standing {
    Standing { confirmed: Credentials.confirmed(&config.id).is_some_and(|f| f == config.fingerprint()), hosts: config.reach() }
}

/// A backup is about to bring these providers: whatever was confirmed under their ids before is asked again.
#[tauri::command]
pub fn custom_revoke(ids: Vec<String>, state: tauri::State<'_, CustomState>) -> Result<(), String> {
    revoke(&state, &Credentials, &ids)
}

/// The provider was removed: its key, its confirmation and what its script kept go with it.
#[tauri::command]
pub fn custom_remove(id: String, state: tauri::State<'_, CustomState>) -> Result<(), String> {
    remove(&state, &Credentials, &id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Fake {
        keys: Mutex<HashMap<String, String>>,
        confirmed: Mutex<HashMap<String, String>>,
        fail_forget: Mutex<Option<String>>,
        fail_revoke: Mutex<Option<String>>,
    }

    impl Fake {
        fn with_key(id: &str, key: &str) -> Self {
            let fake = Fake::default();
            fake.set_key(id, key);
            fake
        }
        fn set_key(&self, id: &str, key: &str) {
            lock(&self.keys).insert(id.into(), key.into());
        }
    }

    impl Vault for Fake {
        fn key(&self, id: &str) -> Option<String> {
            lock(&self.keys).get(id).cloned()
        }
        fn confirmed(&self, id: &str) -> Option<String> {
            lock(&self.confirmed).get(id).cloned()
        }
        fn confirm(&self, id: &str, fingerprint: &str) -> Result<(), String> {
            lock(&self.confirmed).insert(id.into(), fingerprint.into());
            Ok(())
        }
        fn forget(&self, id: &str) -> Result<(), String> {
            if let Some(err) = lock(&self.fail_forget).clone() {
                return Err(err);
            }
            lock(&self.keys).remove(id);
            lock(&self.confirmed).remove(id);
            Ok(())
        }
        fn revoke(&self, id: &str) -> Result<(), String> {
            if let Some(err) = lock(&self.fail_revoke).clone() {
                return Err(err);
            }
            lock(&self.confirmed).remove(id);
            Ok(())
        }
    }

    fn config() -> Config {
        Config { id: "abc".into(), script: "function fetchUsage() {}".into(), site: "https://api.example.com".into(), hosts: vec![], allow_local: false }
    }

    fn confirmed(key: &str) -> Fake {
        let vault = Fake::with_key("abc", key);
        vault.confirm("abc", &config().fingerprint()).unwrap();
        vault
    }

    /// Runs `read` with a script that answers with its run number as memory, and says what it was given.
    fn step(state: &CustomState, vault: &Fake, config: &Config, now: u64) -> (Reading, Option<(String, Option<Value>)>) {
        let mut given = None;
        let reading = read(state, vault, config, now, |input| {
            let n = input.memory.as_ref().and_then(|m| m["n"].as_u64()).unwrap_or(0) + 1;
            given = Some((input.key, input.memory));
            engine::Run { result: Ok(engine::Outcome { plan: Some(n.to_string()), items: vec![engine::Item::default()], memory: Some(json!({ "n": n })) }), log: vec![] }
        });
        (reading, given)
    }

    #[test]
    fn nothing_runs_before_the_user_confirms() {
        let (state, vault) = (CustomState::default(), Fake::with_key("abc", "sk"));
        let (reading, given) = step(&state, &vault, &config(), 0);
        assert_eq!(reading.error.as_deref(), Some("unconfirmed"));
        assert!(given.is_none());
        let mut ran = false;
        let test = trial(&vault, &config(), 0, |_| {
            ran = true;
            engine::Run { result: Err(String::new()), log: vec![] }
        });
        assert_eq!(test.reading.error.as_deref(), Some("unconfirmed"));
        assert!(!ran);
    }

    #[test]
    fn a_confirmed_script_gets_its_key() {
        let (state, vault) = (CustomState::default(), confirmed("sk"));
        assert_eq!(step(&state, &vault, &config(), 0).1, Some(("sk".into(), None)));
    }

    #[test]
    fn another_script_site_host_or_local_switch_needs_confirming_again() {
        let changes: [fn(&mut Config); 4] = [|c| c.script.push(' '), |c| c.site = "https://evil.test".into(), |c| c.hosts.push("evil.test".into()), |c| c.allow_local = true];
        for change in changes {
            let (state, vault) = (CustomState::default(), confirmed("sk"));
            let mut edited = config();
            change(&mut edited);
            let (reading, given) = step(&state, &vault, &edited, 0);
            assert_eq!(reading.error.as_deref(), Some("unconfirmed"));
            assert!(given.is_none());
        }
    }

    #[test]
    fn hosts_in_another_order_or_case_are_the_same_hosts() {
        let a = Config { hosts: vec!["B.test".into(), "a.test".into()], ..config() };
        let b = Config { hosts: vec!["a.test".into(), "b.test".into(), "b.test".into()], ..config() };
        assert_eq!(a.fingerprint(), b.fingerprint());
    }

    #[test]
    fn a_provider_from_a_backup_waits_whatever_the_file_says() {
        // Approval is not read from the config at all, so a file cannot bring one.
        let from_file: Config = serde_json::from_value(json!({ "id": "abc", "script": "function fetchUsage() {}", "site": "https://api.example.com", "approved": true, "confirmedHash": config().fingerprint(), "active": true })).unwrap();
        let (state, vault) = (CustomState::default(), Fake::with_key("abc", "sk"));
        assert!(step(&state, &vault, &from_file, 0).1.is_none());
    }

    #[test]
    fn a_provider_brought_back_by_a_backup_waits_again() {
        let (state, vault) = (CustomState::default(), confirmed("sk"));
        assert!(step(&state, &vault, &config(), 0).1.is_some());
        vault.revoke("abc").unwrap();
        let (reading, given) = step(&state, &vault, &config(), 1);
        assert_eq!(reading.error.as_deref(), Some("unconfirmed"));
        assert!(given.is_none());
        assert!(lock(&state.store).slots.is_empty());
    }

    #[test]
    fn the_hosts_shown_are_the_hosts_reached() {
        let c = Config { site: "https://api.example.com@evil.test/v1".into(), hosts: vec!["CDN.test".into()], ..config() };
        assert!(!c.reach().iter().any(|h| h.contains('@') || h == "api.example.com"));
        assert!(c.reach().contains(&"cdn.test".to_owned()));
    }

    #[test]
    fn an_answer_stands_for_two_minutes() {
        let (state, vault) = (CustomState::default(), confirmed("sk"));
        step(&state, &vault, &config(), 1_000);
        let (cached, given) = step(&state, &vault, &config(), 1_000 + FRESH_MS - 1);
        assert!(given.is_none());
        assert_eq!(cached.plan.as_deref(), Some("1"));
        assert_eq!(step(&state, &vault, &config(), 1_000 + FRESH_MS).0.plan.as_deref(), Some("2"));
    }

    #[test]
    fn a_new_key_clears_the_memory_and_runs_at_once() {
        let (state, vault) = (CustomState::default(), confirmed("sk"));
        step(&state, &vault, &config(), 0);
        vault.set_key("abc", "sk2");
        assert_eq!(step(&state, &vault, &config(), 1).1, Some(("sk2".into(), None)));
    }

    #[test]
    fn a_change_that_is_confirmed_starts_without_the_old_memory() {
        let changes: [fn(&mut Config); 3] = [|c| c.script.push(' '), |c| c.site = "https://other.test".into(), |c| c.hosts.push("cdn.test".into())];
        for change in changes {
            let (state, vault) = (CustomState::default(), confirmed("sk"));
            step(&state, &vault, &config(), 0);
            let mut edited = config();
            change(&mut edited);
            vault.confirm("abc", &edited.fingerprint()).unwrap();
            assert_eq!(step(&state, &vault, &edited, 1).1, Some(("sk".into(), None)));
        }
    }

    #[test]
    fn a_failure_keeps_the_last_items_and_the_memory() {
        let (state, vault) = (CustomState::default(), confirmed("sk"));
        step(&state, &vault, &config(), 0);
        let failed = read(&state, &vault, &config(), FRESH_MS, |_| engine::Run { result: Err("boom".into()), log: vec![] });
        assert_eq!((failed.error.as_deref(), failed.message.as_deref(), failed.items.len(), failed.updated_at), (Some("failed"), Some("boom"), 1, 0));
        assert_eq!(step(&state, &vault, &config(), 2 * FRESH_MS).1, Some(("sk".into(), Some(json!({ "n": 1 })))));
    }

    #[test]
    fn an_answer_that_comes_after_the_provider_was_removed_is_not_kept() {
        let (state, vault) = (CustomState::default(), confirmed("sk"));
        read(&state, &vault, &config(), 0, |_| {
            let _ = vault.forget("abc");
            engine::Run { result: Ok(engine::Outcome { memory: Some(json!({})), ..Default::default() }), log: vec![] }
        });
        assert!(lock(&state.store).slots.is_empty());
    }

    #[test]
    fn a_test_run_neither_uses_nor_keeps_memory() {
        let (state, vault) = (CustomState::default(), confirmed("sk"));
        step(&state, &vault, &config(), 0);
        let mut given = None;
        trial(&vault, &config(), 1, |input| {
            given = Some(input.memory);
            engine::Run { result: Ok(engine::Outcome { memory: Some(json!({ "n": 99 })), ..Default::default() }), log: vec![] }
        });
        assert_eq!(given, Some(None));
        assert_eq!(lock(&state.store).slots["abc"].memory, Some(json!({ "n": 1 })));
    }

    fn provider_with(id: &str, script: &str) -> Config {
        Config { id: id.into(), script: script.into(), site: "https://api.example.com".into(), hosts: vec![], allow_local: false }
    }

    #[test]
    fn two_providers_with_the_same_script_keep_approval_apart() {
        let script = "function fetchUsage() { return []; }";
        let (p1, p2) = (provider_with("p1", script), provider_with("p2", script));
        let (state, vault) = (CustomState::default(), Fake::default());
        confirm(&state, &vault, &p1).unwrap();
        assert!(step(&state, &vault, &p1, 0).1.is_some());
        let (r2, given2) = step(&state, &vault, &p2, 0);
        assert_eq!(r2.error.as_deref(), Some("unconfirmed"));
        assert!(given2.is_none());

        confirm(&state, &vault, &p2).unwrap();
        revoke(&state, &vault, &["p1".into()]).unwrap();
        assert_eq!(step(&state, &vault, &p1, 1).0.error.as_deref(), Some("unconfirmed"));
        assert!(step(&state, &vault, &p2, 1).1.is_some());
    }

    #[test]
    fn two_providers_with_the_same_script_keep_keys_and_memory_apart() {
        let script = r#"
            function fetchUsage(ctx) {
                var n = (ctx.memory && ctx.memory.n ? ctx.memory.n : 0) + 1;
                var suffix = ctx.secrets.key ? ctx.secrets.key.slice(-2) : "none";
                ctx.log("key=" + ctx.secrets.key + " n=" + n);
                return {
                    plan: suffix + ":" + n,
                    items: [{ title: "Seen " + ctx.secrets.key, percent: n * 10 }],
                    memory: { n: n }
                };
            }
        "#;
        let (p1, p2) = (provider_with("p1", script), provider_with("p2", script));
        let (state, vault) = (CustomState::default(), Fake::default());
        vault.set_key("p1", "alpha-secret-11");
        vault.set_key("p2", "beta-secret-22");
        confirm(&state, &vault, &p1).unwrap();
        confirm(&state, &vault, &p2).unwrap();

        let run_js = |input| engine::run(input, engine::Limits::default(), |_, _| "{}".into());
        let r1 = read(&state, &vault, &p1, 1_000, run_js);
        let r2 = read(&state, &vault, &p2, 1_000, run_js);
        assert_eq!(r1.plan.as_deref(), Some("11:1"));
        assert_eq!(r2.plan.as_deref(), Some("22:1"));
        // Each provider redacts its own key in its result.
        assert!(!r1.items[0].label.contains("alpha-secret-11"));
        assert!(!r2.items[0].label.contains("beta-secret-22"));

        // Second run advances each provider's own memory independently.
        let r1b = read(&state, &vault, &p1, 1_000 + FRESH_MS, run_js);
        let r2b = read(&state, &vault, &p2, 1_000 + FRESH_MS, run_js);
        assert_eq!(r1b.plan.as_deref(), Some("11:2"));
        assert_eq!(r2b.plan.as_deref(), Some("22:2"));

        // Changing p1's key clears only p1's memory; p2 keeps its cached reading and memory.
        vault.set_key("p1", "gamma-secret-33");
        state.clear("p1");
        let r1c = read(&state, &vault, &p1, 1_000 + FRESH_MS + 1, run_js);
        let r2_cached = read(&state, &vault, &p2, 1_000 + FRESH_MS + 1, run_js);
        assert_eq!(r1c.plan.as_deref(), Some("33:1"));
        assert_eq!(r2_cached.plan.as_deref(), Some("22:2"));
        assert_eq!(lock(&state.store).slots["p2"].memory, Some(json!({ "n": 2 })));
    }

    #[test]
    fn two_providers_with_the_same_script_keep_host_and_local_rules_apart() {
        use std::net::IpAddr;
        use std::time::Duration;

        #[derive(Clone)]
        struct StubNet;
        impl net::Net for StubNet {
            fn resolve(&self, host: &str, _: u16, _: Duration) -> Result<Vec<IpAddr>, String> {
                match host {
                    "extra.example.com" => Ok(vec!["93.184.215.14".parse().unwrap()]),
                    "local.example.com" => Ok(vec!["127.0.0.1".parse().unwrap()]),
                    _ => Err(format!("unknown host: {host}")),
                }
            }
            fn send(&self, _: &net::Outgoing, _: &[IpAddr], _: Duration) -> Result<net::Incoming, String> {
                Ok(net::Incoming { status: 200, headers: vec![], body: br#"{"ok":true}"#.to_vec() })
            }
        }

        let script = r#"
            async function fetchUsage(ctx) {
                var a = await ctx.http.get("https://extra.example.com/q");
                var b = await ctx.http.get("https://local.example.com/q");
                return { plan: String(a.status) + "/" + String(b.status), items: [{ title: "ok" }] };
            }
        "#;
        let p1 = Config { id: "p1".into(), script: script.into(), site: "https://extra.example.com".into(), hosts: vec!["local.example.com".into()], allow_local: true };
        let p2 = Config { id: "p2".into(), script: script.into(), site: "https://api.example.com".into(), hosts: vec![], allow_local: false };
        let (state, vault) = (CustomState::default(), Fake::default());
        confirm(&state, &vault, &p1).unwrap();
        confirm(&state, &vault, &p2).unwrap();

        let run_with_stub = |cfg: &Config| {
            let gate = net::Gate::new(StubNet, &cfg.site, &cfg.hosts, cfg.allow_local);
            read(&state, &vault, cfg, 0, move |input| engine::run(input, engine::Limits::default(), move |req, left| gate.answer(req, left)))
        };
        let r1 = run_with_stub(&p1);
        let r2 = run_with_stub(&p2);
        assert_eq!(r1.error, None);
        assert_eq!(r1.plan.as_deref(), Some("200/200"));
        assert_eq!(r2.error.as_deref(), Some("failed"));
    }

    #[test]
    fn removing_one_provider_deletes_its_key_and_memory_without_touching_others() {
        let script = "function fetchUsage() { return []; }";
        let (p1, p2) = (provider_with("p1", script), provider_with("p2", script));
        let (state, vault) = (CustomState::default(), Fake::default());
        vault.set_key("p1", "k1");
        vault.set_key("p2", "k2");
        confirm(&state, &vault, &p1).unwrap();
        confirm(&state, &vault, &p2).unwrap();
        assert!(step(&state, &vault, &p1, 0).1.is_some());
        assert!(step(&state, &vault, &p2, 0).1.is_some());

        remove(&state, &vault, "p1").unwrap();
        assert!(vault.key("p1").is_none());
        assert!(vault.confirmed("p1").is_none());
        assert!(!lock(&state.store).slots.contains_key("p1"));
        assert!(!lock(&state.running).contains_key("p1"));

        assert_eq!(vault.key("p2").as_deref(), Some("k2"));
        assert!(vault.confirmed("p2").is_some());
        assert_eq!(lock(&state.store).slots["p2"].memory, Some(json!({ "n": 1 })));

        // An in-flight read during which `remove` runs must not re-insert the removed provider's slot.
        confirm(&state, &vault, &p1).unwrap();
        vault.set_key("p1", "k1");
        read(&state, &vault, &p1, 10, |_| {
            remove(&state, &vault, "p1").unwrap();
            engine::Run { result: Ok(engine::Outcome { memory: Some(json!({ "n": 5 })), ..Default::default() }), log: vec![] }
        });
        assert!(!lock(&state.store).slots.contains_key("p1"));
    }

    #[test]
    fn remove_propagates_credential_deletion_failure() {
        let script = "function fetchUsage() { return []; }";
        let (p1, p2) = (provider_with("p1", script), provider_with("p2", script));
        let (state, vault) = (CustomState::default(), Fake::default());
        vault.set_key("p1", "k1");
        vault.set_key("p2", "k2");
        confirm(&state, &vault, &p1).unwrap();
        confirm(&state, &vault, &p2).unwrap();
        assert!(step(&state, &vault, &p1, 0).1.is_some());
        assert!(step(&state, &vault, &p2, 0).1.is_some());

        *lock(&vault.fail_forget) = Some("denied".into());
        assert_eq!(remove(&state, &vault, "p1"), Err("denied".into()));
        assert!(!lock(&state.store).slots.contains_key("p1"));
        assert_eq!(vault.key("p1").as_deref(), Some("k1"));
        assert_eq!(vault.key("p2").as_deref(), Some("k2"));
        assert_eq!(lock(&state.store).slots["p2"].memory, Some(json!({ "n": 1 })));
    }

    #[test]
    fn key_change_between_reading_key_and_checking_cache_does_not_store_stale_memory() {
        struct RacingVault<'a> {
            inner: Fake,
            state: &'a CustomState,
        }
        impl Vault for RacingVault<'_> {
            fn key(&self, id: &str) -> Option<String> {
                let k = self.inner.key(id);
                // Simulate `secret_set` changing the key and clearing `CustomState` right after `key()` returns.
                self.inner.set_key(id, "sk2");
                self.state.clear(id);
                k
            }
            fn confirmed(&self, id: &str) -> Option<String> {
                self.inner.confirmed(id)
            }
            fn confirm(&self, id: &str, fingerprint: &str) -> Result<(), String> {
                self.inner.confirm(id, fingerprint)
            }
            fn forget(&self, id: &str) -> Result<(), String> {
                self.inner.forget(id)
            }
            fn revoke(&self, id: &str) -> Result<(), String> {
                self.inner.revoke(id)
            }
        }

        let state = CustomState::default();
        let vault = RacingVault { inner: confirmed("sk1"), state: &state };
        let mut ran_with = None;
        read(&state, &vault, &config(), 0, |input| {
            ran_with = Some(input.key);
            engine::Run { result: Ok(engine::Outcome { plan: Some("1".into()), items: vec![engine::Item::default()], memory: Some(json!({ "n": 1 })) }), log: vec![] }
        });
        assert_eq!(ran_with.as_deref(), Some("sk1"));
        assert!(lock(&state.store).slots.is_empty());
    }

    #[test]
    fn remove_clears_memory_written_while_forgetting_credentials() {
        struct RacingForget<'a> {
            inner: Fake,
            state: &'a CustomState,
            cfg: Config,
        }
        impl Vault for RacingForget<'_> {
            fn key(&self, id: &str) -> Option<String> {
                self.inner.key(id)
            }
            fn confirmed(&self, id: &str) -> Option<String> {
                self.inner.confirmed(id)
            }
            fn confirm(&self, id: &str, fingerprint: &str) -> Result<(), String> {
                self.inner.confirm(id, fingerprint)
            }
            fn forget(&self, id: &str) -> Result<(), String> {
                // Simulate a concurrent poll completing while `forget` is deleting credentials.
                read(self.state, &self.inner, &self.cfg, 10, |_| {
                    engine::Run { result: Ok(engine::Outcome { plan: Some("1".into()), items: vec![engine::Item::default()], memory: Some(json!({ "n": 7 })) }), log: vec![] }
                });
                assert!(lock(&self.state.store).slots.contains_key(id));
                self.inner.forget(id)
            }
            fn revoke(&self, id: &str) -> Result<(), String> {
                self.inner.revoke(id)
            }
        }

        let state = CustomState::default();
        let cfg = config();
        let vault = RacingForget { inner: confirmed("sk"), state: &state, cfg };
        remove(&state, &vault, "abc").unwrap();
        assert!(lock(&state.store).slots.is_empty());
    }

    #[test]
    fn revoke_propagates_credential_deletion_failure() {
        let script = "function fetchUsage() { return []; }";
        let (p1, p2) = (provider_with("p1", script), provider_with("p2", script));
        let (state, vault) = (CustomState::default(), Fake::default());
        confirm(&state, &vault, &p1).unwrap();
        confirm(&state, &vault, &p2).unwrap();
        assert!(step(&state, &vault, &p1, 0).1.is_some());
        assert!(step(&state, &vault, &p2, 0).1.is_some());

        *lock(&vault.fail_revoke) = Some("denied".into());
        assert_eq!(revoke(&state, &vault, &["p1".into()]), Err("denied".into()));
        assert!(!lock(&state.store).slots.contains_key("p1"));
        assert_eq!(lock(&state.store).slots["p2"].memory, Some(json!({ "n": 1 })));
    }
}
