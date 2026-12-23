//! Calendar, read-only: events from ICS links (Google, Outlook, iCloud "secret address" links, any webcal URL) and CalDAV
//! accounts, for a window from two months back to about three months ahead (DAYS_BACK, DAYS_AHEAD). The ICS link and the CalDAV app password live in Credential
//! Manager as `calendar.<source id>`; the settings only hold the CalDAV server and user name. The secret is kept with the
//! server and user it was entered for (`Stored`) and goes nowhere else: the settings can come from a backup someone changed.
//! The last good result per source is kept in memory and in `calendar-cache.json` in the app data folder, so the agenda
//! shows offline; a source that fails keeps its cached events and reports its error.
//! Errors: no-key, unconfirmed, moved, bad-url, auth, not-found, offline, too-large, parse, no-calendars, failed.

mod caldav;
mod ics;
mod recur;
mod windows_zones;

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use jiff::tz::TimeZone;
use jiff::Timestamp;
use reqwest::Url;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, State};

use crate::{net_error, now_ms};

pub use ics::Event;

/// Fresh enough for a normal poll, and the least time between two forced refreshes.
const CACHE: Duration = Duration::from_secs(10 * 60);
const MIN_FORCED: Duration = Duration::from_secs(20);
const MAX_SOURCES: usize = 20;
const MAX_ICS_BYTES: usize = 20 * 1024 * 1024;
/// One source, all its requests included: a CalDAV account makes several, each with its own timeout, and the cache
/// stays locked while the sources are fetched.
const SOURCE_DEADLINE: Duration = Duration::from_secs(30);
// The month view goes back one month and ahead two: the window covers them whatever today is.
const DAYS_BACK: i64 = 62;
const DAYS_AHEAD: i64 = 100;
const CACHE_FILE: &str = "calendar-cache.json";

/// One source from the settings. `url` and `user` are only set for CalDAV (an ICS link is a secret).
#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    id: String,
    kind: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    user: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    color: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarInfo {
    id: String,
    source: String,
    name: String,
    /// `#rrggbb`, from the server or the source's colour.
    color: String,
}

/// What Credential Manager holds for a source: the secret and where the user said it goes.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
struct Stored {
    kind: String,
    /// CalDAV: the server's address as parsed; empty for ICS, whose link is the secret.
    url: String,
    user: String,
    secret: String,
    /// Random, new with each secret: tells the cache that it changed without saying anything about the secret.
    version: String,
}

impl Stored {
    fn new((kind, url, user): (String, String, String), secret: &str) -> Result<Self, String> {
        Ok(Self { kind, url, user, secret: secret.into(), version: crate::phone_share::random_hex(8)? })
    }

    fn is_for(&self, (kind, url, user): &(String, String, String)) -> bool {
        self.kind == *kind && self.url == *url && self.user == *user
    }
}

/// Kind, address and user a secret belongs to.
fn destination(kind: &str, url: &str, user: &str) -> Result<(String, String, String), String> {
    match kind {
        "ics" => Ok(("ics".into(), String::new(), String::new())),
        "caldav" => {
            let url = web_url(url)?;
            // The account is the `user` beside it; one in the address would be sent instead.
            if has_account(&url) {
                return Err("bad-url".into());
            }
            Ok(("caldav".into(), url.to_string(), user.trim().into()))
        }
        _ => Err("failed".into()),
    }
}

/// The secret to use for `to` from what is stored. Versions before 1.4.5 stored the bare secret: a link is its own
/// destination and is taken over (true: to be saved). A password says nothing about its server, and the one in the settings may be
/// from a backup someone changed: it has to be typed again.
fn unlock(raw: Option<&str>, to: &(String, String, String)) -> Result<(Stored, bool), String> {
    let raw = raw.ok_or("no-key")?;
    match serde_json::from_str::<Stored>(raw) {
        Ok(s) if s.is_for(to) => Ok((s, false)),
        Ok(_) => Err("unconfirmed".into()),
        Err(_) if to.0 == "ics" && is_link(raw) => Ok((Stored::new(to.clone(), raw)?, true)),
        Err(_) => Err("unconfirmed".into()),
    }
}

/// Whether a bare secret is surely an ICS link and no password, which would be looked up as a host name. A link saved without its
/// `https://` is not told apart and has to be entered again.
fn is_link(raw: &str) -> bool {
    let lower = raw.trim().to_ascii_lowercase();
    ["https://", "http://", "webcal://", "webcals://"].iter().any(|scheme| lower.starts_with(scheme)) && web_url(raw).is_ok()
}

/// A user name or password inside the address.
fn has_account(url: &Url) -> bool {
    !url.username().is_empty() || url.password().is_some()
}

/// What to store when the user saves a source; None: it stays. Without a new secret the stored one is kept only for the
/// place it was entered for.
fn record(raw: Option<&str>, to: (String, String, String), secret: &str) -> Result<Option<Stored>, String> {
    let secret = secret.trim();
    if !secret.is_empty() {
        return Stored::new(to, secret).map(Some);
    }
    // A calendar from a backup, without its link: its name and colour can change all the same.
    if raw.is_none() && to.0 == "ics" {
        return Ok(None);
    }
    match unlock(raw, &to) {
        Ok((s, save)) => Ok(save.then_some(s)),
        Err(_) => Err("need-secret".into()),
    }
}

fn store(id: &str, record: &Stored) -> Result<(), String> {
    crate::secrets::calendar_write(id, &serde_json::to_string(record).map_err(|e| e.to_string())?)
}

/// Saves a source's secret together with where it goes. An empty `secret` keeps the stored one, unless the server or the
/// user changed or it is a password from before 1.4.5: then it must be typed again (`need-secret`).
#[tauri::command]
pub fn calendar_secret_save(id: String, kind: String, url: String, user: String, secret: String) -> Result<(), String> {
    if !valid_id(&id) {
        return Err("failed".into());
    }
    let raw = crate::secrets::read(&format!("calendar.{id}"));
    match record(raw.as_deref(), destination(&kind, &url, &user)?, &secret)? {
        Some(r) => store(&id, &r),
        None => Ok(()),
    }
}

/// A source's last good fetch; `key` changes with its address, user or secret, so an edited source never shows old data.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    key: String,
    fetched_at: u64,
    calendars: Vec<CalendarInfo>,
    events: Vec<Event>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceStatus {
    id: String,
    error: Option<String>,
    /// When its shown events were fetched (null: never).
    fetched_at: Option<u64>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarData {
    calendars: Vec<CalendarInfo>,
    events: Vec<Event>,
    sources: Vec<SourceStatus>,
    fetched_at: u64,
}

#[derive(Default)]
struct Cache {
    loaded: bool,
    entries: HashMap<String, Entry>,
    last: Option<(String, Instant, CalendarData)>,
}

/// Held across a fetch, so two calls never fetch the same sources at once.
#[derive(Default)]
pub struct CalendarState(tokio::sync::Mutex<Cache>);

/// The body as text, at most `max` bytes.
async fn read_capped(r: reqwest::Response, max: usize) -> Result<String, String> {
    match crate::body::read(r, max).await {
        Ok(body) => Ok(String::from_utf8_lossy(&body).into_owned()),
        Err(crate::body::Fail::Net(e)) => Err(net_error(e)),
        Err(_) => Err("too-large".into()),
    }
}

fn check_status(status: reqwest::StatusCode) -> Result<(), String> {
    match status.as_u16() {
        200..=299 => Ok(()),
        401 | 403 => Err("auth".into()),
        404 | 410 => Err("not-found".into()),
        _ => Err("failed".into()),
    }
}

/// Source ids are generated by the settings: short lowercase letters and digits (they also name the secret).
fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 24 && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

/// `webcal://` and `webcals://` are https; only https is fetched (the password and the secret link travel in it), or
/// plain http to this computer.
fn web_url(raw: &str) -> Result<Url, String> {
    let raw = raw.trim();
    let lower = raw.to_ascii_lowercase();
    let fixed = if let Some(rest) = lower.strip_prefix("webcals://").or(lower.strip_prefix("webcal://")) {
        format!("https://{}", &raw[raw.len() - rest.len()..])
    } else if !raw.contains("://") {
        format!("https://{raw}")
    } else {
        raw.to_string()
    };
    let url = Url::parse(&fixed).map_err(|_| "bad-url".to_string())?;
    let ok = match url.scheme() {
        "https" => url.host_str().is_some(),
        "http" => this_computer(&url),
        _ => false,
    };
    if !ok {
        return Err("bad-url".into());
    }
    Ok(url)
}

fn hash<S: AsRef<str>>(parts: impl IntoIterator<Item = S>) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p.as_ref().as_bytes());
        h.update([0]);
    }
    h.finalize().iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// The window in UTC: local midnight DAYS_BACK days ago to local midnight DAYS_AHEAD days ahead.
fn window(local: &TimeZone) -> (Timestamp, Timestamp) {
    let today = local.to_datetime(Timestamp::now()).date();
    let at = |days: i64| {
        recur::add_days(today, days)
            .and_then(|d| local.to_ambiguous_timestamp(d.to_datetime(jiff::civil::Time::midnight())).compatible().ok())
            .unwrap_or_else(Timestamp::now)
    };
    (at(-DAYS_BACK), at(DAYS_AHEAD))
}

fn cache_path(app: &AppHandle) -> Option<PathBuf> {
    crate::portable::app_data_dir(app).ok().map(|d| d.join(CACHE_FILE))
}

fn this_computer(url: &Url) -> bool {
    matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
}

/// Whether an ICS link may be redirected to `next`: never from https to plain http, which only this computer may use, and never to
/// an address with an account in it, which would be signed in with.
fn may_follow(previous: &[Url], next: &Url) -> bool {
    let plain = |u: &Url| u.scheme() == "http" && this_computer(u);
    !has_account(next) && (next.scheme() == "https" || (plain(next) && previous.iter().all(plain)))
}

/// CalDAV follows redirects itself (caldav.rs), keeping PROPFIND and REPORT as they are. No Referer: an ICS link is a secret,
/// and the place it redirects to would get it.
fn client(follow_redirects: bool) -> Result<reqwest::Client, String> {
    let policy = if follow_redirects { reqwest::redirect::Policy::custom(|next| {
        if next.previous().len() > 5 || !may_follow(next.previous(), next.url()) {
            next.error("redirect refused")
        } else {
            next.follow()
        }
    }) } else { reqwest::redirect::Policy::none() };
    reqwest::Client::builder().timeout(Duration::from_secs(20)).user_agent("Ridge").referer(false).redirect(policy).build().map_err(|_| "failed".to_string())
}

/// Fetches one source; `key` is its fingerprint for the cache.
async fn fetch(src: &Source, secret: &str, key: &str, local: &TimeZone, (from, to): (Timestamp, Timestamp)) -> Result<Entry, String> {
    let own_color = ics::hex_color(&src.color).unwrap_or_default();
    let mut calendars = vec![];
    let mut events = vec![];
    let client = &client(src.kind == "ics")?;
    if src.kind == "ics" {
        let url = web_url(secret)?;
        let r = client.get(url.clone()).header("Accept", "text/calendar, */*").send().await.map_err(net_error)?;
        check_status(r.status())?;
        let text = read_capped(r, MAX_ICS_BYTES).await?;
        let (meta, list) = ics::events(&[&text], &src.id, from, to, local).ok_or("parse")?;
        let name = [src.name.trim(), meta.name.as_str(), url.host_str().unwrap_or("")].into_iter().find(|n| !n.is_empty()).unwrap_or("").to_string();
        let color = if own_color.is_empty() { meta.color } else { own_color };
        calendars.push(CalendarInfo { id: src.id.clone(), source: src.id.clone(), name, color });
        events = list;
    } else {
        let url = web_url(&src.url)?;
        let auth = caldav::Auth { user: src.user.trim(), pass: secret, server: &url };
        let fmt = |t: Timestamp| t.strftime("%Y%m%dT%H%M%SZ").to_string();
        // One calendar the account cannot read (shared with fewer rights, a broken event) does not hide the others;
        // the source fails only when none could be read.
        let mut failed = None;
        for cal in caldav::discover(client, &url, &auth).await? {
            let id = format!("{}/{}", src.id, hash([cal.href.as_str()]));
            let list = match caldav::events(client, &cal.href, &auth, &fmt(from), &fmt(to)).await {
                // An empty calendar returns no data at all, which is not a parse error.
                Ok(texts) if texts.is_empty() => Ok(vec![]),
                Ok(texts) => {
                    let refs: Vec<&str> = texts.iter().map(|s| s.as_str()).collect();
                    ics::events(&refs, &id, from, to, local).map(|r| r.1).ok_or_else(|| "parse".to_string())
                }
                Err(e) => Err(e),
            };
            match list {
                Ok(list) => {
                    calendars.push(CalendarInfo { id, source: src.id.clone(), name: cal.name, color: if cal.color.is_empty() { own_color.clone() } else { cal.color } });
                    events.extend(list);
                }
                Err(e) => {
                    failed.get_or_insert(e);
                }
            }
        }
        if let (true, Some(e)) = (calendars.is_empty(), failed) {
            return Err(e);
        }
    }
    Ok(Entry { key: key.to_string(), fetched_at: now_ms(), calendars, events })
}

/// Events of every source for the agenda. `force` skips the ten minutes' cache (but not the last 20 seconds').
#[tauri::command]
pub async fn calendar_fetch(app: AppHandle, sources: Vec<Source>, force: bool, state: State<'_, CalendarState>) -> Result<CalendarData, String> {
    if sources.len() > MAX_SOURCES || sources.iter().any(|s| !valid_id(&s.id) || (s.kind != "ics" && s.kind != "caldav")) {
        return Err("failed".into());
    }
    let mut cache = state.0.lock().await;
    let path = cache_path(&app);
    if !cache.loaded {
        cache.loaded = true;
        cache.entries = path.as_ref().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    }
    // Each source with its secret (read here, never sent to the page) and fingerprint, which holds nothing of the secret.
    let keyed: Vec<(Source, Result<String, String>, String)> = sources
        .into_iter()
        .map(|s| {
            let stored = destination(&s.kind, &s.url, &s.user).and_then(|to| {
                let (stored, save) = unlock(crate::secrets::read(&format!("calendar.{}", s.id)).as_deref(), &to)?;
                if save {
                    let _ = store(&s.id, &stored);
                }
                Ok(stored)
            });
            let version = stored.as_ref().map_or_else(|e| e.as_str(), |s| s.version.as_str());
            let key = hash([s.kind.as_str(), s.url.trim(), s.user.trim(), version]);
            (s, stored.map(|s| s.secret), key)
        })
        .collect();
    let sig = hash(keyed.iter().map(|(s, _, k)| format!("{}:{k}:{}:{}", s.id, s.name, s.color)));
    if let Some((last_sig, at, data)) = &cache.last {
        if *last_sig == sig && at.elapsed() < if force { MIN_FORCED } else { CACHE } {
            return Ok(data.clone());
        }
    }
    let local = TimeZone::system();
    let span = window(&local);
    let mut statuses = vec![];
    let mut entries: HashMap<String, Entry> = HashMap::new();
    for (src, secret, key) in &keyed {
        let cached = cache.entries.get(&src.id).filter(|e| e.key == *key).cloned();
        let result = match secret {
            Err(e) => Err(e.clone()),
            Ok(secret) => tokio::time::timeout(SOURCE_DEADLINE, fetch(src, secret, key, &local, span)).await.unwrap_or_else(|_| Err("offline".into())),
        };
        let (entry, error) = match result {
            Ok(e) => (Some(e), None),
            Err(e) => (cached, Some(e)),
        };
        statuses.push(SourceStatus { id: src.id.clone(), error, fetched_at: entry.as_ref().map(|e| e.fetched_at) });
        if let Some(mut e) = entry {
            // The name and colour typed in the settings apply to cached data too.
            if src.kind == "ics" {
                for c in &mut e.calendars {
                    if !src.name.trim().is_empty() {
                        c.name = src.name.trim().to_string();
                    }
                    if let Some(color) = ics::hex_color(&src.color) {
                        c.color = color;
                    }
                }
            }
            entries.insert(src.id.clone(), e);
        }
    }
    // Removed sources drop out of the file too.
    cache.entries = entries;
    if let Some(p) = &path {
        if cache.entries.is_empty() {
            let _ = std::fs::remove_file(p);
        } else if let Ok(json) = serde_json::to_vec(&cache.entries) {
            let p = p.clone();
            // Off the async thread, and whole or not at all: a half-written cache would be dropped at the next start.
            let _ = tokio::task::spawn_blocking(move || {
                let _ = p.parent().map(std::fs::create_dir_all);
                crate::write_atomic(&p, &json)
            })
            .await;
        }
    }
    let from_ms = span.0.as_millisecond();
    let order: HashMap<&str, usize> = keyed.iter().enumerate().map(|(i, (s, _, _))| (s.id.as_str(), i)).collect();
    let mut list: Vec<&Entry> = cache.entries.values().collect();
    list.sort_by_key(|e| e.calendars.first().and_then(|c| order.get(c.source.as_str())).copied().unwrap_or(usize::MAX));
    let mut events: Vec<Event> = list.iter().flat_map(|e| e.events.iter().filter(|ev| ev.end > from_ms || ev.start >= from_ms).cloned()).collect();
    events.sort_by_key(|e| (e.start, e.end));
    let data = CalendarData { calendars: list.iter().flat_map(|e| e.calendars.clone()).collect(), events, sources: statuses, fetched_at: now_ms() };
    cache.last = Some((sig, Instant::now(), data.clone()));
    Ok(data)
}

/// An https link with a host and no user name, as parsed (and re-encoded) by Url.
fn https_link(raw: &str) -> Option<Url> {
    Url::parse(raw.trim()).ok().filter(|u| u.scheme() == "https" && u.host_str().is_some() && u.username().is_empty() && u.password().is_none())
}

/// Opens an event's meeting link in the default browser. Only https, so the page cannot start a program or open a file.
#[tauri::command]
pub fn calendar_open_link(url: String) -> Result<(), String> {
    let url = https_link(&url).ok_or("bad-url")?;
    crate::open_url(url.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_https_links_open() {
        assert_eq!(https_link(" https://meet.google.com/abc-defg-hij ").unwrap().as_str(), "https://meet.google.com/abc-defg-hij");
        assert!(https_link("http://zoom.us/j/1").is_none());
        assert!(https_link("file:///C:/Windows/System32/cmd.exe").is_none());
        assert!(https_link("ms-settings:").is_none());
        assert!(https_link("https://user@zoom.us/j/1").is_none());
    }

    #[test]
    fn webcal_links_become_https() {
        assert_eq!(web_url("webcal://p52-caldav.icloud.com/published/2/AbC").unwrap().as_str(), "https://p52-caldav.icloud.com/published/2/AbC");
        assert_eq!(web_url("WEBCALS://x.example/a.ics").unwrap().as_str(), "https://x.example/a.ics");
        assert_eq!(web_url("calendar.google.com/calendar/ical/x/basic.ics").unwrap().host_str(), Some("calendar.google.com"));
        assert!(web_url("file:///C:/x.ics").is_err());
        assert!(web_url("javascript:alert(1)").is_err());
    }

    #[test]
    fn plain_http_only_to_this_computer() {
        assert!(web_url("http://localhost:8080/dav").is_ok());
        assert!(web_url("http://127.0.0.1/x.ics").is_ok());
        assert!(web_url("http://nextcloud.lan/remote.php/dav").is_err());
        assert!(web_url("http://localhost.example.com/x").is_err());
        assert!(web_url("http://localhost@evil.example/x").is_err());
    }

    fn caldav(url: &str, user: &str) -> (String, String, String) {
        destination("caldav", url, user).unwrap()
    }

    #[test]
    fn a_password_only_goes_where_it_was_entered_for() {
        let home = caldav("https://caldav.example.com/dav", " me ");
        let saved = serde_json::to_string(&record(None, home.clone(), "pw").unwrap().unwrap()).unwrap();
        assert_eq!(unlock(Some(&saved), &home).unwrap().0.secret, "pw");
        // What a changed backup could bring under the same id.
        for other in [
            caldav("https://evil.example/dav", "me"),
            caldav("https://caldav.example.com:8443/dav", "me"),
            caldav("https://caldav.example.com/other", "me"),
            caldav("https://caldav.example.com/dav", "you"),
            destination("ics", "", "").unwrap(),
        ] {
            assert_eq!(unlock(Some(&saved), &other).unwrap_err(), "unconfirmed");
            assert_eq!(record(Some(&saved), other.clone(), " ").unwrap_err(), "need-secret");
            assert_eq!(record(Some(&saved), other, "new").unwrap().unwrap().secret, "new");
        }
        assert_eq!(record(Some(&saved), home.clone(), "").unwrap(), None);
        assert_eq!(unlock(None, &home).unwrap_err(), "no-key");
        assert_eq!(record(None, home, "").unwrap_err(), "need-secret");
        assert_eq!(record(None, destination("ics", "", "").unwrap(), ""), Ok(None));
    }

    #[test]
    fn a_caldav_address_carries_no_account() {
        assert_eq!(destination("caldav", "https://you@caldav.example.com", "me").unwrap_err(), "bad-url");
        assert_eq!(destination("caldav", "https://:pw@caldav.example.com", "me").unwrap_err(), "bad-url");
    }

    #[test]
    fn secrets_of_older_versions() {
        let (home, ics) = (caldav("https://caldav.example.com", "me"), destination("ics", "", "").unwrap());
        // A password is never bound to what the settings say now, whatever server, user or kind that is; a link is taken over.
        for to in [&home, &caldav("https://evil.example", "me"), &caldav("https://caldav.example.com", "you"), &ics] {
            assert_eq!(unlock(Some("abcd-efgh"), to).unwrap_err(), "unconfirmed");
            assert_eq!(record(Some("abcd-efgh"), to.clone(), " ").unwrap_err(), "need-secret");
        }
        assert_eq!(record(Some("abcd-efgh"), home.clone(), "typed").unwrap().unwrap().secret, "typed");
        let (link, save) = unlock(Some("webcal://x.example/a.ics"), &ics).unwrap();
        assert!(save && link.secret == "webcal://x.example/a.ics");
        // Neither is ever taken for the other.
        for password in ["a.b/c", "x://y.z", "pass/word.1", "https://"] {
            assert_eq!(unlock(Some(password), &ics).unwrap_err(), "unconfirmed", "{password}");
        }
        assert_eq!(record(Some("https://x.example/a.ics"), home, "").unwrap_err(), "need-secret");
    }

    #[test]
    fn an_ics_link_never_steps_down_from_https() {
        let u = |s: &str| Url::parse(s).unwrap();
        assert!(may_follow(&[u("https://a.example/x")], &u("https://b.example/x")));
        assert!(!may_follow(&[u("https://a.example/x")], &u("http://a.example/x")));
        assert!(!may_follow(&[u("https://a.example/x")], &u("http://127.0.0.1/x")));
        assert!(!may_follow(&[u("https://localhost/x")], &u("http://localhost/x")));
        assert!(!may_follow(&[u("https://a.example/x")], &u("https://me:pw@b.example/x")));
        assert!(may_follow(&[u("http://localhost/x")], &u("http://localhost:81/x")));
    }

    #[test]
    fn source_ids() {
        assert!(valid_id("k3x9a"));
        assert!(!valid_id(""));
        assert!(!valid_id("a.b"));
        assert!(!valid_id("A"));
        assert!(!valid_id(&"a".repeat(25)));
    }

    #[test]
    fn fingerprints_change_with_each_part() {
        assert_ne!(hash(["ics", "", "", "a"]), hash(["ics", "", "", "b"]));
        assert_ne!(hash(["ab", "c"]), hash(["a", "bc"]));
        assert_eq!(hash(["x"]).len(), 16);
    }
}
