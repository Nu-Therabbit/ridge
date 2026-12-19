// Translated from BrimDeck (Apache-2.0, github.com/MoFeng2223/BrimDeck), src/BrimDeck.Core/Notices/WindowsNoticeTrigger.cs and src/BrimDeck/Native/WindowsNoticeLog.cs (event log trigger).
//! Live notices: Windows toast notifications mirrored into the notch, and ridge-notify messages (notices, questions from scripts
//! and agent hooks) over a per-user pipe.
//!
//! Windows raises `UserNotificationListener`'s change event only for packaged apps, but its reading calls work for a
//! desktop program. The push notification service writes an entry to its event log for every toast delivered to this
//! user, with the toast's id and app id; Ridge subscribes to that log and reads the one toast it names. A toast its app
//! withdraws, or a clear in the notification centre, is in the log too, and sends `notices://gone` with the ids that left.
//! When the log is turned off or the subscription fails, the list is read every POLL instead. Both sources send
//! `notices://in`; rules, quiet hours and history live in the frontend.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};
use tokio::sync::watch;

use crate::now_ms;
use crate::notify_wire::{self, Frame, HookAnswer, RateLimiter, Reply};

const POLL: Duration = Duration::from_secs(5);
/// Entries come in bursts (ten toasts at once give ten entries within milliseconds): one wait covers them.
const COALESCE: Duration = Duration::from_millis(100);
const CHANNEL: &str = "Microsoft-Windows-PushNotification-Platform/Operational";
const DELIVERED: u32 = 3052;
const SUBMITTED: u32 = 3053;
/// An app withdrew one of its toasts, named by its id: a chat app does this once the message was read in it.
const CANCELED: u32 = 3054;
/// Toasts were cleared (by the user in the notification centre, or by their app); the entry does not say which.
const CLEARED: u32 = 3055;
/// Notifications Ridge itself might raise (the identifier in tauri.conf.json).
pub(crate) const OWN_APP: &str = "io.github.nu-therabbit.ridge";
const ICON_PX: f32 = 48.0;

pub struct NoticesState {
    /// Bumped when the Windows source is switched; its old thread then ends.
    windows_gen: AtomicU64,
    /// The running Windows source thread's channel, to stop it at once.
    windows_tx: Mutex<Option<mpsc::Sender<Trigger>>>,
    /// The Windows source stopped because access was not allowed; started again once it is.
    awaiting_access: AtomicBool,
    /// The pipe server's generation; a watch so a waiting accept wakes when it changes.
    pipe_gen: watch::Sender<u64>,
    on: Mutex<Switches>,
    cli_on: AtomicBool,
    hooks_on: AtomicBool,
    status: Mutex<Status>,
    served: Arc<Served>,
}

/// What the frontend switched on: the Windows source, ridge-notify for scripts, and agent hooks.
#[derive(Clone, Copy, Default, PartialEq)]
struct Switches {
    windows: bool,
    cli: bool,
    hooks: bool,
}

impl Switches {
    /// The pipe serves scripts and hooks, so it runs while either is on.
    fn pipe(self) -> bool {
        self.cli || self.hooks
    }
}

/// What the pipe's connections share. Scripts and hooks each have their own rate and their own waiting questions, and
/// each question list knows whether its kind is switched on.
struct Served {
    cli_rate: Mutex<RateLimiter>,
    hook_rate: Mutex<RateLimiter>,
    hook_notify_rate: Mutex<RateLimiter>,
    asks: Mutex<Waiting<Vec<String>, String>>,
    hooks: Mutex<Waiting<Option<tokio::sync::oneshot::Sender<()>>, HookAnswer>>,
    hook_ack_timeout: Duration,
}

impl Default for Served {
    fn default() -> Self {
        Served {
            cli_rate: Mutex::new(RateLimiter::new()),
            hook_rate: Mutex::new(RateLimiter::new()),
            hook_notify_rate: Mutex::new(RateLimiter::new()),
            asks: Mutex::new(Waiting::new(MAX_ASKS)),
            hooks: Mutex::new(Waiting::new(MAX_HOOKS)),
            hook_ack_timeout: Duration::from_secs(5),
        }
    }
}

impl Served {
    /// Switching a kind off answers its waiting questions with "no choice" and leaves the other kind's alone.
    fn switch(&self, to: Switches) {
        self.asks.lock().unwrap().switch(to.cli);
        self.hooks.lock().unwrap().switch(to.hooks);
    }
}

impl Default for NoticesState {
    fn default() -> Self {
        NoticesState {
            windows_gen: AtomicU64::new(0),
            windows_tx: Mutex::new(None),
            awaiting_access: AtomicBool::new(false),
            pipe_gen: watch::channel(0).0,
            on: Mutex::default(),
            cli_on: AtomicBool::new(false),
            hooks_on: AtomicBool::new(false),
            status: Mutex::new(Status::default()),
            served: Arc::default(),
        }
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// allowed | denied | unspecified | unavailable
    access: String,
    /// off | event-log | polling | failed
    mode: String,
    pipe: bool,
    pipe_cli: bool,
    pipe_hooks: bool,
    /// The ridge-notify channel could not be opened (no user id, or another program holds the name).
    pipe_failed: bool,
    /// The toasts waiting per app as `notices://count` last said, so a notch that reloads has them before the next change.
    counts: Option<BTreeMap<String, usize>>,
}

impl Status {
    /// Which of the two the running channel serves.
    fn serving(&mut self, cli: bool, hooks: bool) {
        self.pipe_cli = self.pipe && cli;
        self.pipe_hooks = self.pipe && hooks;
    }
}

impl Default for Status {
    fn default() -> Self {
        Status { access: "unspecified".into(), mode: "off".into(), pipe: false, pipe_cli: false, pipe_hooks: false, pipe_failed: false, counts: None }
    }
}

#[derive(Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct NoticeIn {
    /// windows | cli
    source: &'static str,
    app_id: String,
    app_name: String,
    title: String,
    body: String,
    /// A data URL of the app's logo, as Windows gives it; nothing is downloaded.
    icon: Option<String>,
    /// Milliseconds since 1970.
    at: u64,
    replace: Option<String>,
    progress: Option<f64>,
    exit_code: Option<i32>,
    duration_ms: Option<u64>,
    command: Option<String>,
    /// The id Windows gave the toast, so deleting it in Ridge can remove it from the notification centre too.
    windows_id: Option<u32>,
}

/// A custom closed-row part set or cleared by `ridge-notify part` (`notices://part`); the frontend keeps the list.
#[derive(Clone, Serialize, Default, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PartIn {
    id: String,
    source: String,
    text: Option<String>,
    icon: Option<String>,
    progress: Option<f64>,
    open: Option<String>,
    ttl: Option<u64>,
    clear: bool,
}

/// A question from `ridge-notify ask` (`notices://ask`); answered with notices_answer.
#[derive(Clone, Serialize, Default, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AskIn {
    id: u64,
    app_id: String,
    app_name: String,
    title: String,
    body: String,
    options: Vec<String>,
    at: u64,
}

/// What one ridge-notify request delivers.
/// An agent hook's approval or question (`notices://hook`); answered with notices_hook_answer.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HookIn {
    id: u64,
    agent: String,
    event: serde_json::Value,
    at: u64,
}

enum Delivery {
    Notice(NoticeIn),
    Part(PartIn),
    Hook(HookIn),
    /// The hook hung up, its time ran out or hooks were switched off (`notices://hook-closed`).
    HookClosed(u64),
    Ask(AskIn),
    /// The asker hung up or its time ran out: the question leaves the notch (`notices://ask-closed`).
    AskClosed(u64),
}

fn deliver(app: &AppHandle, d: Delivery) {
    let _ = match d {
        Delivery::Notice(n) => app.emit("notices://in", n),
        Delivery::Part(p) => app.emit("notices://part", p),
        Delivery::Hook(h) => app.emit("notices://hook", h),
        Delivery::HookClosed(id) => app.emit("notices://hook-closed", id),
        Delivery::Ask(a) => app.emit("notices://ask", a),
        Delivery::AskClosed(id) => app.emit("notices://ask-closed", id),
    };
}

/// Script questions and hook requests held open beyond these are refused at once. Each kind has its own slots, so long hook
/// waits never block scripts or the other way round.
const MAX_ASKS: usize = 8;
const MAX_HOOKS: usize = 8;

#[derive(Debug, PartialEq)]
enum Refused {
    Off,
    Full,
}

/// Open questions of one kind by id, each with what its answer is checked against and the channel its connection waits
/// on. Dropping a sender answers "no choice".
struct Waiting<M, A> {
    on: bool,
    limit: usize,
    next: u64,
    pending: BTreeMap<u64, (M, tokio::sync::oneshot::Sender<Option<A>>)>,
}

impl<M, A> Waiting<M, A> {
    fn new(limit: usize) -> Self {
        Waiting { on: false, limit, next: 0, pending: BTreeMap::new() }
    }

    fn switch(&mut self, on: bool) {
        self.on = on;
        if !on {
            self.pending.clear();
        }
    }

    /// Checked under the same lock as `switch`, so nothing starts waiting after its kind was switched off.
    fn add(&mut self, meta: M) -> Result<(u64, tokio::sync::oneshot::Receiver<Option<A>>), Refused> {
        if !self.on {
            return Err(Refused::Off);
        }
        if self.pending.len() >= self.limit {
            return Err(Refused::Full);
        }
        self.next += 1;
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.pending.insert(self.next, (meta, tx));
        Ok((self.next, rx))
    }

    /// Answers and removes a question; None is "no choice". False when the question is gone or `fits` refuses the answer
    /// (the question then stays).
    fn answer(&mut self, id: u64, answer: Option<A>, fits: impl FnOnce(&M, &A) -> bool) -> bool {
        match self.pending.get(&id) {
            Some((meta, _)) if answer.as_ref().is_none_or(|a| fits(meta, a)) => {}
            _ => return false,
        }
        let (_, tx) = self.pending.remove(&id).expect("checked above");
        tx.send(answer).is_ok()
    }

    /// True when it was still open.
    fn remove(&mut self, id: u64) -> bool {
        self.pending.remove(&id).is_some()
    }

    fn with_meta(&mut self, id: u64, f: impl FnOnce(&mut M)) -> bool {
        let Some((meta, _)) = self.pending.get_mut(&id) else {
            return false;
        };
        f(meta);
        true
    }
}

impl Served {
    /// The webview may only pick one of a script question's options.
    fn answer_ask(&self, id: u64, choice: Option<String>) -> bool {
        self.asks.lock().unwrap().answer(id, choice, |options, c| options.contains(c))
    }

    fn ack_hook(&self, id: u64) -> bool {
        self.hooks.lock().unwrap().with_meta(id, |tx| {
            if let Some(tx) = tx.take() {
                let _ = tx.send(());
            }
        })
    }

    /// An answer too long for one reply line is refused, so the user can shorten it instead of losing it.
    fn answer_hook(&self, id: u64, answer: Option<HookAnswer>) -> bool {
        self.hooks.lock().unwrap().answer(id, answer, |_, a| notify_wire::encode(&hook_reply(Some(a.clone()))).is_some())
    }
}

fn hook_reply(answer: Option<HookAnswer>) -> Reply {
    match answer {
        Some(a) => Reply { hook: Some(a), ..Reply::new("answered", None) },
        None => Reply::new("unanswered", None),
    }
}

/// The user clicked an option (or closed the question: `choice` None).
#[tauri::command]
pub fn notices_answer(id: u64, choice: Option<String>, state: State<'_, NoticesState>) -> bool {
    state.served.answer_ask(id, choice)
}

/// Confirms the webview received and displayed a hook request.
#[tauri::command]
pub fn notices_hook_ack(id: u64, state: State<'_, NoticesState>) -> bool {
    state.served.ack_hook(id)
}

/// The user decided on a hook's request (or handed it back to the agent: `answer` None).
#[tauri::command]
pub fn notices_hook_answer(id: u64, answer: Option<HookAnswer>, state: State<'_, NoticesState>) -> bool {
    state.served.answer_hook(id, answer)
}

/// Switches the sources. Called by the frontend on start and on every settings change.
#[tauri::command]
pub fn notices_configure(windows: bool, pipe: bool, hooks: bool, app: AppHandle, state: State<'_, NoticesState>) {
    let mut on = state.on.lock().unwrap();
    let to = Switches { windows, cli: pipe, hooks };
    state.cli_on.store(to.cli, Ordering::SeqCst);
    state.hooks_on.store(to.hooks, Ordering::SeqCst);
    let switches_changed = on.cli != to.cli || on.hooks != to.hooks;
    if on.windows != windows {
        let generation = state.windows_gen.fetch_add(1, Ordering::SeqCst) + 1;
        if windows {
            start_windows(&app, generation);
        } else {
            stop_windows(&app);
            set_status(&app, |s| s.mode = "off".into());
        }
    }
    // Before the server starts or stops: a kind is accepted from its first connection, and one that goes off is answered at once.
    state.served.switch(to);
    if on.pipe() != to.pipe() {
        let mut generation = 0;
        state.pipe_gen.send_modify(|g| {
            *g += 1;
            generation = *g;
        });
        if to.pipe() {
            tauri::async_runtime::spawn(pipe_server(app.clone(), generation));
        } else {
            set_status(&app, |s| (s.pipe, s.pipe_failed) = (false, false));
        }
    } else if switches_changed {
        set_status(&app, |_| {});
    }
    *on = to;
}

/// The current state. A Windows source that stopped for lack of access starts now if access was granted meanwhile in
/// Windows Settings (the settings page asks for this state when it opens).
#[tauri::command]
pub fn notices_status(app: AppHandle, state: State<'_, NoticesState>) -> Status {
    let on = state.on.lock().unwrap().clone();
    let mut status = state.status.lock().unwrap().clone();
    status.serving(on.cli, on.hooks);
    status.access = access().into();
    if status.access == "allowed" && state.awaiting_access.swap(false, Ordering::SeqCst) {
        start_if_on(&app);
    }
    status
}

/// Starts (or restarts) the Windows source while its switch is on. The `on` lock is held across the start, so a
/// concurrent notices_configure switching it off waits and then stops this thread, never leaving one running.
fn start_if_on(app: &AppHandle) {
    let state = app.state::<NoticesState>();
    let on = state.on.lock().unwrap();
    if on.windows {
        let generation = state.windows_gen.fetch_add(1, Ordering::SeqCst) + 1;
        start_windows(app, generation);
    }
    drop(on);
}

/// Asks Windows for access to notifications. Windows asks the user only the first time; afterwards the answer is the
/// earlier choice, changed in Settings > Privacy & security > Notifications. Restarts the Windows source when allowed.
/// "request-failed" when Windows refused the request itself (an unpackaged app may get no prompt at all).
#[tauri::command]
pub async fn notices_request_access(app: AppHandle) -> String {
    let (tx, rx) = tokio::sync::oneshot::channel();
    // The consent prompt belongs to the UI thread.
    let asked = app.run_on_main_thread(move || {
        let op = windows::UI::Notifications::Management::UserNotificationListener::Current().and_then(|l| l.RequestAccessAsync());
        let _ = tx.send(op.ok());
    });
    let answered = match (asked, rx.await) {
        (Ok(()), Ok(Some(op))) => matches!(tauri::async_runtime::spawn_blocking(move || op.join()).await, Ok(Ok(_))),
        _ => false,
    };
    let now = access();
    if !answered && now != "allowed" {
        return "request-failed".into();
    }
    if now == "allowed" {
        app.state::<NoticesState>().awaiting_access.store(false, Ordering::SeqCst);
        start_if_on(&app);
    }
    now.into()
}

fn access() -> &'static str {
    use windows::UI::Notifications::Management::{UserNotificationListener, UserNotificationListenerAccessStatus as A};
    match UserNotificationListener::Current().and_then(|l| l.GetAccessStatus()) {
        Ok(A::Allowed) => "allowed",
        Ok(A::Denied) => "denied",
        Ok(_) => "unspecified",
        Err(_) => "unavailable",
    }
}

fn set_status(app: &AppHandle, change: impl FnOnce(&mut Status)) {
    let state = app.state::<NoticesState>();
    let mut status = state.status.lock().unwrap();
    change(&mut status);
    status.serving(state.cli_on.load(Ordering::SeqCst), state.hooks_on.load(Ordering::SeqCst));
    status.access = access().into();
    let _ = app.emit("notices://status", status.clone());
}

// ---------- Windows notifications ----------

#[derive(Debug, PartialEq)]
enum Trigger {
    /// Read this toast and check it belongs to this app.
    Read(u32, String),
    /// This toast left the notification centre: it leaves Ridge too.
    Gone(u32),
    /// An entry without a usable id: compare the whole list with the known ids.
    Full,
    Ignore,
    /// The log stopped delivering.
    Broken,
    /// Switched off or restarted.
    Stop,
}

/// What one log entry asks for. A delivered toast is read directly only when both its id and app id are there, so an
/// entry never leads to showing another app's toast. A withdrawn toast needs only its id: the frontend drops just the
/// notice that showed it. A clear, or a withdrawal without an id, is found by reading the list again.
fn trigger(event_id: u32, kind: Option<&str>, app_id: Option<&str>, tracking: Option<u32>) -> Trigger {
    let tracking = tracking.filter(|&id| id > 0);
    if event_id == CANCELED {
        return tracking.map_or(Trigger::Full, Trigger::Gone);
    }
    if event_id == CLEARED {
        return Trigger::Full;
    }
    let toast = event_id == DELIVERED || (event_id == SUBMITTED && kind.is_some_and(|k| k.eq_ignore_ascii_case("toast")));
    if !toast {
        return Trigger::Ignore;
    }
    match (tracking, app_id.map(str::trim).filter(|a| !a.is_empty())) {
        (Some(id), Some(app)) => Trigger::Read(id, app.to_string()),
        _ => Trigger::Full,
    }
}

/// Toasts delivered to or submitted for this user only. A SID that is not plain digits and dashes is left out rather
/// than quoted into the query.
fn query(sid: Option<&str>) -> String {
    let user = match sid {
        Some(s) if s.starts_with("S-1-") && s.len() <= 184 && s[1..].chars().all(|c| c == '-' || c.is_ascii_digit()) => {
            format!(" and Security[@UserID='{s}']")
        }
        _ => String::new(),
    };
    format!("*[System[(EventID={DELIVERED} or EventID={CANCELED} or EventID={CLEARED}){user}] or (System[EventID={SUBMITTED}{user}] and EventData[Data[@Name='NotificationType']='toast'])]")
}

fn current(app: &AppHandle, generation: u64) -> bool {
    app.state::<NoticesState>().windows_gen.load(Ordering::SeqCst) == generation
}

/// Starts the Windows source thread for `generation`; the previous thread gets a stop message and ends at once.
fn start_windows(app: &AppHandle, generation: u64) {
    let (tx, rx) = mpsc::channel::<Trigger>();
    if let Some(old) = app.state::<NoticesState>().windows_tx.lock().unwrap().replace(tx.clone()) {
        let _ = old.send(Trigger::Stop);
    }
    let app = app.clone();
    std::thread::spawn(move || windows_source(app, generation, tx, rx));
}

fn stop_windows(app: &AppHandle) {
    if let Some(old) = app.state::<NoticesState>().windows_tx.lock().unwrap().take() {
        let _ = old.send(Trigger::Stop);
    }
}

/// The next wait before subscribing to the log again: 1 min, doubling up to 30 min.
fn resubscribe_after(failures: u32) -> Duration {
    Duration::from_secs(60 * 2u64.pow(failures.saturating_sub(1).min(5))).min(Duration::from_secs(30 * 60))
}

fn windows_source(app: AppHandle, generation: u64, tx: mpsc::Sender<Trigger>, rx: mpsc::Receiver<Trigger>) {
    use std::time::Instant;
    use windows::UI::Notifications::Management::UserNotificationListener;
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let Ok(listener) = UserNotificationListener::Current() else {
        return set_status(&app, |s| s.mode = "failed".into());
    };
    if access() != "allowed" {
        // Started again by notices_request_access or notices_status once allowed.
        app.state::<NoticesState>().awaiting_access.store(true, Ordering::SeqCst);
        return set_status(&app, |s| s.mode = "off".into());
    }
    let mut icons: HashMap<String, Option<String>> = HashMap::new();
    // The first reading is a baseline: toasts already in the action centre are not shown again. Each toast's app, for the counts.
    let mut known: HashMap<u32, String> = match read_all(&listener) {
        Ok(list) => ids(&list),
        Err(_) => return set_status(&app, |s| s.mode = "failed".into()),
    };

    let mut subscription = Subscription::start(tx.clone());
    let mut failures = u32::from(subscription.is_none());
    let mut retry_at = Instant::now() + resubscribe_after(failures);
    let mode = |on: bool| if on { "event-log" } else { "polling" };
    set_status(&app, |s| s.mode = mode(subscription.is_some()).into());
    // The toasts in the notification centre per app, for the bar's Unread widget: sent when they change, and null once this watcher
    // stops. Kept in the status too, which notices_status returns to a notch that missed the event (it reloaded, or listened late).
    let mut count = None;
    let mut tell_count = |now: Option<BTreeMap<String, usize>>| {
        if let Some(c) = count_change(&mut count, now) {
            app.state::<NoticesState>().status.lock().unwrap().counts = c.clone();
            let _ = app.emit("notices://count", c);
        }
    };
    tell_count(Some(counts(known.values().map(String::as_str))));

    while current(&app, generation) {
        // Without the log the list is read every POLL; with it nothing happens until an entry arrives.
        let wait = if subscription.is_some() { Duration::from_secs(3600) } else { POLL };
        let mut batch = Vec::new();
        if let Ok(t) = rx.recv_timeout(wait) {
            if t != Trigger::Stop {
                std::thread::sleep(COALESCE);
            }
            batch.push(t);
            batch.extend(rx.try_iter());
        }
        if batch.contains(&Trigger::Stop) || !current(&app, generation) {
            break;
        }
        if batch.contains(&Trigger::Broken) && subscription.is_some() {
            subscription = None;
            failures += 1;
            retry_at = Instant::now() + resubscribe_after(failures);
            set_status(&app, |s| s.mode = "polling".into());
        }
        if subscription.is_none() && Instant::now() >= retry_at {
            subscription = Subscription::start(tx.clone());
            if subscription.is_some() {
                failures = 0;
                set_status(&app, |s| s.mode = "event-log".into());
            } else {
                failures += 1;
                retry_at = Instant::now() + resubscribe_after(failures);
            }
        }

        let mut full = subscription.is_none() || batch.contains(&Trigger::Full);
        // Toasts their app withdrew go at once; the ones a clear took are found by the reading below.
        let mut gone: Vec<u32> = batch.iter().filter_map(|t| if let Trigger::Gone(id) = t { Some(*id) } else { None }).collect();
        if !full {
            for t in batch {
                let Trigger::Read(id, app_id) = t else { continue };
                if known.contains_key(&id) {
                    continue;
                }
                // Known only once shown: a toast Windows cannot return yet, or one whose app does not match the entry,
                // is left to a full reading of this batch instead of being lost.
                match listener.GetNotification(id) {
                    Ok(n) if emit_toast(&app, &n, Some(&app_id), &mut icons) => {
                        // The entry's app id, which emit_toast checked against the toast's.
                        known.insert(id, app_id.to_lowercase());
                    }
                    _ => full = true,
                }
            }
            if full {
                std::thread::sleep(Duration::from_millis(500));
            }
        }
        // A clear never says which toasts went, and a long session prunes the set: one reading answers both.
        if full || known.len() > 1000 {
            if let Ok(list) = read_all(&listener) {
                let now = ids(&list);
                if full {
                    for n in &list {
                        if n.Id().is_ok_and(|id| !known.contains_key(&id)) {
                            emit_toast(&app, n, None, &mut icons);
                        }
                    }
                }
                // What left the notification centre since the last reading leaves Ridge too, and the set stays its size.
                gone.extend(known.keys().filter(|id| !now.contains_key(id)));
                known = now;
            }
        }
        if !gone.is_empty() {
            for id in &gone {
                known.remove(id);
            }
            let _ = app.emit("notices://gone", gone);
        }
        tell_count(Some(counts(known.values().map(String::as_str))));
    }
    tell_count(None);
}

/// What to send the bar: `now` when it differs from the `last` sent, which it becomes.
fn count_change<T: PartialEq + Clone>(last: &mut Option<T>, now: Option<T>) -> Option<Option<T>> {
    (*last != now).then(|| {
        *last = now.clone();
        now
    })
}

/// The toasts of a reading by id, each with its app's lower-case id ("" where Windows gives none).
fn ids(list: &[windows::UI::Notifications::UserNotification]) -> HashMap<u32, String> {
    list.iter().filter_map(|n| Some((n.Id().ok()?, app_key(n)))).collect()
}

/// A toast's app id in lower case, read as read_toast reads it; "" where Windows gives none.
fn app_key(n: &windows::UI::Notifications::UserNotification) -> String {
    n.AppInfo().and_then(|i| i.AppUserModelId().or_else(|_| i.Id())).map(|id| id.to_string().to_lowercase()).unwrap_or_default()
}

/// The toasts per app, for the bar's Unread widget: without the ones Windows gave no app id and Ridge's own, sorted so the JSON and
/// the comparison stay the same for the same counts.
fn counts<'a>(apps: impl Iterator<Item = &'a str>) -> BTreeMap<String, usize> {
    let mut out = BTreeMap::new();
    for a in apps.filter(|a| !a.is_empty() && !a.eq_ignore_ascii_case(OWN_APP)) {
        *out.entry(a.to_string()).or_insert(0) += 1;
    }
    out
}

fn read_all(
    listener: &windows::UI::Notifications::Management::UserNotificationListener,
) -> windows::core::Result<Vec<windows::UI::Notifications::UserNotification>> {
    let list = listener.GetNotificationsAsync(windows::UI::Notifications::NotificationKinds::Toast)?.join()?;
    Ok(list.into_iter().collect())
}

/// Sends one toast to the frontend. `expected` is the app id the log entry named: a toast from another app is not shown.
fn emit_toast(
    app: &AppHandle,
    n: &windows::UI::Notifications::UserNotification,
    expected: Option<&str>,
    icons: &mut HashMap<String, Option<String>>,
) -> bool {
    let Some(notice) = read_toast(n, expected, icons) else { return false };
    app.emit("notices://in", notice).is_ok()
}

fn read_toast(
    n: &windows::UI::Notifications::UserNotification,
    expected: Option<&str>,
    icons: &mut HashMap<String, Option<String>>,
) -> Option<NoticeIn> {
    use windows::UI::Notifications::KnownNotificationBindings;
    let info = n.AppInfo().ok()?;
    let app_id = info.AppUserModelId().or_else(|_| info.Id()).ok()?.to_string();
    if app_id.is_empty() || app_id.eq_ignore_ascii_case(OWN_APP) {
        return None;
    }
    if expected.is_some_and(|e| !e.eq_ignore_ascii_case(&app_id)) {
        return None;
    }
    let display = info.DisplayInfo().ok();
    let app_name = display.as_ref().and_then(|d| d.DisplayName().ok()).map(|s| s.to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| app_id.clone());
    let visual = n.Notification().and_then(|x| x.Visual()).ok()?;
    let binding = KnownNotificationBindings::ToastGeneric()
        .and_then(|g| visual.GetBinding(&g))
        .or_else(|_| visual.Bindings().and_then(|b| b.GetAt(0)))
        .ok()?;
    let texts: Vec<String> = binding
        .GetTextElements()
        .ok()?
        .into_iter()
        .filter_map(|t| t.Text().ok())
        .map(|t| t.to_string().trim().to_string())
        .filter(|t| !t.is_empty())
        .collect();
    let title = notify_wire::clean(texts.first().cloned(), notify_wire::MAX_TITLE, false).unwrap_or_default();
    let body = notify_wire::clean(Some(texts.iter().skip(1).cloned().collect::<Vec<_>>().join("\n")), notify_wire::MAX_BODY, true).unwrap_or_default();
    if title.is_empty() && body.is_empty() {
        return None;
    }
    // DateTime counts 100 ns steps since 1601.
    let at = n.CreationTime().map(|t| ((t.UniversalTime - 116_444_736_000_000_000).max(0) / 10_000) as u64).unwrap_or_else(|_| now_ms());
    let icon = icons.entry(app_id.clone()).or_insert_with(|| display.as_ref().and_then(logo).or_else(|| start_icon(&app_id)).or_else(|| registered_icon(&app_id))).clone();
    Some(NoticeIn {
        source: "windows",
        app_name: notify_wire::clean(Some(app_name), notify_wire::MAX_FIELD, false).unwrap_or_default(),
        app_id,
        title,
        body,
        icon,
        at,
        windows_id: n.Id().ok(),
        ..Default::default()
    })
}

/// Deleting Windows notices in Ridge removes them from the Windows notification centre too.
#[cfg(windows)]
#[tauri::command]
pub fn notices_remove_windows(ids: Vec<u32>) {
    let Ok(listener) = windows::UI::Notifications::Management::UserNotificationListener::Current() else { return };
    for id in ids {
        let _ = listener.RemoveNotification(id);
    }
}

/// Opens the app a Windows notice came from by its AppUserModelID, as the Start menu does (the listener cannot
/// press the toast itself, so the app opens on its own start page). "no app" when the Start menu's app list does not
/// have the id (system notifications, a tray icon's balloon, an app removed since): Explorer would open Documents
/// instead (issue #50), so the caller opens the Notices page.
/// Two notices open what their toast would (issue #198): Snipping Tool's its capture, Windows Security's its own page
/// (its id is not in the Start menu's list). `at` is the notice's time.
#[cfg(windows)]
#[tauri::command]
pub async fn notices_open_app(app_id: String, at: Option<u64>) -> Result<(), String> {
    if !valid_app_id(&app_id) {
        return Err("not an app id".into());
    }
    if app_id == WINDOWS_SECURITY {
        return crate::opener().arg("windowsdefender:").spawn().map(|_| ()).map_err(|e| e.to_string());
    }
    if let (SNIPPING_TOOL, Some(at)) = (app_id.as_str(), at) {
        let opened = tauri::async_runtime::spawn_blocking(move || {
            let file = snip_for(&snips(), at)?.to_string_lossy().into_owned();
            crate::launcher::on_sta(move || unsafe { crate::taskbar::jumplist::activate_for_file(SNIPPING_TOOL, &file) }).flatten()
        })
        .await;
        if matches!(opened, Ok(Some(()))) {
            return Ok(());
        }
    }
    let probe = app_id.clone();
    let listed = tauri::async_runtime::spawn_blocking(move || crate::launcher::on_sta(move || crate::launcher::in_apps_folder(&probe)).unwrap_or(false))
        .await
        .unwrap_or(false);
    if !listed {
        return Err("no app".into());
    }
    crate::opener().arg(format!("shell:AppsFolder\\{app_id}")).spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[cfg(windows)]
const SNIPPING_TOOL: &str = "Microsoft.ScreenSketch_8wekyb3d8bbwe!App";
#[cfg(windows)]
const WINDOWS_SECURITY: &str = "Windows.Defender.SecurityCenter";

/// The capture written closest to a notice's time, when one is within 10 s of it; else the app opens on its start page.
fn snip_for(snips: &[(PathBuf, u64)], at: u64) -> Option<&PathBuf> {
    snips.iter().filter(|(_, t)| t.abs_diff(at) <= 10_000).min_by_key(|(_, t)| t.abs_diff(at)).map(|(path, _)| path)
}

/// Where Snipping Tool's captures are: its TempState\Snips when it saves none to disk (its toast opens them from there),
/// else Windows' Screenshots folder. The pictures in both, with their times in ms.
#[cfg(windows)]
fn snips() -> Vec<(PathBuf, u64)> {
    let temp = std::env::var_os("LOCALAPPDATA").map(|local| PathBuf::from(local).join(r"Packages\Microsoft.ScreenSketch_8wekyb3d8bbwe\TempState\Snips"));
    [temp, crate::capture::screenshots_dir()]
        .into_iter()
        .flatten()
        .filter_map(|dir| std::fs::read_dir(dir).ok())
        .flatten()
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            let picture = path.extension().and_then(|x| x.to_str()).is_some_and(|x| ["png", "jpg", "jpeg"].contains(&x.to_ascii_lowercase().as_str()));
            let meta = e.metadata().ok().filter(|m| picture && m.is_file())?;
            let t = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as u64;
            Some((path, t))
        })
        .collect()
}

/// An app's icon by its AppUserModelID, for the bar's Unread widget: its Start menu entry's, else the one registered for its
/// notifications (issue #43). Only an icon, and only for an id `valid_app_id` takes (both helpers check it).
#[cfg(windows)]
#[tauri::command]
pub async fn notices_icon(app_id: String) -> Option<String> {
    tauri::async_runtime::spawn_blocking(move || start_icon(&app_id).or_else(|| registered_icon(&app_id))).await.ok().flatten()
}

/// Copies the one-time code of a notice privately: marked so no clipboard history takes it
/// (Ridge's, Win+V, the cloud), and emptied after 30 s unless something else was copied since (clipboard.rs).
#[cfg(windows)]
#[tauri::command]
pub fn notices_copy_code(code: String) -> Result<(), String> {
    if !valid_code(&code) {
        return Err("not a code".into());
    }
    crate::clipboard::copy_private(&code, true)
}

/// The webview sends only what its detector found: 4 to 8 digits. Nothing else goes on the clipboard from here.
#[cfg(windows)]
fn valid_code(code: &str) -> bool {
    (4..=8).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_digit())
}

/// AppUserModelIDs are package family names with "!App", or for desktop apps a name or a known-folder path such as
/// "{6D809377-...}\App\app.exe" ("Notepad++" and the like too): letters, digits and a few separators, never quotes, & or a way up the tree.
#[cfg(windows)]
fn valid_app_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 512
        && !id.contains("..")
        && id.chars().all(|c| c.is_ascii_alphanumeric() || "._-!{}\\ +()@#=".contains(c))
}

fn logo(display: &windows::ApplicationModel::AppDisplayInfo) -> Option<String> {
    use base64::Engine;
    use windows::Storage::Streams::DataReader;
    let reference = display.GetLogo(windows::Foundation::Size { Width: ICON_PX, Height: ICON_PX }).ok()?;
    let stream = reference.OpenReadAsync().ok()?.join().ok()?;
    let size = stream.Size().ok()? as u32;
    // A logo is a few KB; anything far larger is not worth sending to the WebView on every notice.
    if size == 0 || size > 256 * 1024 {
        return None;
    }
    let reader = DataReader::CreateDataReader(&stream).ok()?;
    reader.LoadAsync(size).ok()?.join().ok()?;
    let mut bytes = vec![0u8; size as usize];
    reader.ReadBytes(&mut bytes).ok()?;
    let mime = match image::guess_format(&bytes) {
        Ok(image::ImageFormat::Jpeg) => "image/jpeg",
        Ok(image::ImageFormat::Ico) => "image/x-icon",
        Ok(image::ImageFormat::Bmp) => "image/bmp",
        _ => "image/png",
    };
    Some(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

/// Desktop programs (Chrome, Discord and the like) often give no logo above. The Start menu has an icon for most app
/// ids a toast can come from, the one Windows shows for them too (issue #31). Read on an STA thread, once per app.
fn start_icon(app_id: &str) -> Option<String> {
    if !valid_app_id(app_id) {
        return None;
    }
    let id = format!(r"shell:AppsFolder\{app_id}");
    crate::launcher::on_sta(move || crate::launcher::icon_png(&id)).flatten()
}

/// Ids with no Start menu entry (Windows Security and other system toasts) name their icon in the registry, under
/// `Classes\AppUserModelId\<id>` as `IconUri` (issue #43). Another program writes it, so `icon_source` checks it.
fn registered_icon(app_id: &str) -> Option<String> {
    use base64::Engine;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ};
    if !valid_app_id(app_id) {
        return None;
    }
    let key = windows::core::HSTRING::from(format!(r"Software\Classes\AppUserModelId\{app_id}"));
    // Most system values are "%SystemRoot%\...": RegGetValueW expands them, and `icon_source` checks the result.
    let uri = [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE].into_iter().find_map(|root| {
        let mut value = [0u16; 1024];
        let mut size = (value.len() * 2) as u32;
        let ok = unsafe { RegGetValueW(root, &key, windows::core::w!("IconUri"), RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ, None, Some(value.as_mut_ptr().cast()), Some(&mut size)) }
            == windows::Win32::Foundation::ERROR_SUCCESS;
        // After expanding, `size` still counts the stored string: the value ends at its first NUL.
        ok.then(|| String::from_utf16_lossy(value.split(|&c| c == 0).next().unwrap_or_default()))
    })?;
    match icon_source(&uri)? {
        IconSource::Shell(path) => crate::launcher::on_sta(move || crate::launcher::icon_png(&path)).flatten(),
        IconSource::Image(path) => {
            // The same cap as `logo`.
            let size = std::fs::metadata(&path).ok()?.len();
            if size == 0 || size > 256 * 1024 {
                return None;
            }
            let bytes = std::fs::read(&path).ok()?;
            let mime = match image::guess_format(&bytes).ok()? {
                image::ImageFormat::Png => "image/png",
                image::ImageFormat::Jpeg => "image/jpeg",
                image::ImageFormat::Bmp => "image/bmp",
                image::ImageFormat::Gif => "image/gif",
                _ => return None,
            };
            Some(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
        }
    }
}

#[derive(Debug, PartialEq)]
enum IconSource {
    /// An image file, read as it is.
    Image(String),
    /// An .exe or .ico, whose icon the shell extracts.
    Shell(String),
}

/// What an `IconUri` value points to. Only absolute paths on a drive letter: a UNC path would make Ridge connect to a
/// server another program chose. Package resources (`ms-resource:`, `@{...}`) and dlls (a generic icon) give None.
fn icon_source(uri: &str) -> Option<IconSource> {
    let uri = uri.trim();
    let b = uri.as_bytes();
    if b.len() < 4 || !b[0].is_ascii_alphabetic() || b[1] != b':' || b[2] != b'\\' || uri.contains("..") {
        return None;
    }
    // "app.exe,0": the icon index, dropped (the shell gives the main icon).
    let path = match uri.rsplit_once(',') {
        Some((p, n)) if n.trim().parse::<i32>().is_ok() => p,
        _ => uri,
    };
    match std::path::Path::new(path).extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" | "jpg" | "jpeg" | "bmp" | "gif" => Some(IconSource::Image(path.into())),
        "exe" | "ico" => Some(IconSource::Shell(path.into())),
        _ => None,
    }
}

/// The event log subscription. Its callback runs on a thread of the log service and only queues triggers.
struct Subscription {
    handle: windows::Win32::System::EventLog::EVT_HANDLE,
    context: *mut Context,
}

struct Context {
    tx: Mutex<mpsc::Sender<Trigger>>,
    render: windows::Win32::System::EventLog::EVT_HANDLE,
}

impl Subscription {
    fn start(tx: mpsc::Sender<Trigger>) -> Option<Self> {
        use windows::core::{w, HSTRING};
        use windows::Win32::System::EventLog::*;
        unsafe {
            // A turned-off log takes a subscription without complaint and then delivers nothing.
            let config = EvtOpenChannelConfig(None, &HSTRING::from(CHANNEL), 0).ok()?;
            let mut enabled = EVT_VARIANT::default();
            let mut used = 0u32;
            let read = EvtGetChannelConfigProperty(
                config,
                EvtChannelConfigEnabled,
                0,
                std::mem::size_of::<EVT_VARIANT>() as u32,
                Some(&mut enabled),
                &mut used,
            );
            let _ = EvtClose(config);
            if read.is_err() || enabled.Anonymous.BooleanVal.0 == 0 {
                return None;
            }
            let paths = [
                w!("Event/System/EventID"),
                w!("Event/EventData/Data[@Name='NotificationType']"),
                w!("Event/EventData/Data[@Name='AppUserModelId']"),
                w!("Event/EventData/Data[@Name='TrackingId']"),
            ];
            let render = EvtCreateRenderContext(Some(&paths), EvtRenderContextValues.0).ok()?;
            let context = Box::into_raw(Box::new(Context { tx: Mutex::new(tx), render }));
            let sid = notify_wire::identity().map(|(_, sid)| sid);
            let handle = EvtSubscribe(
                None,
                None,
                &HSTRING::from(CHANNEL),
                &HSTRING::from(query(sid.as_deref())),
                None,
                Some(context as *const _),
                Some(on_event),
                EvtSubscribeToFutureEvents.0,
            );
            match handle {
                Ok(handle) => Some(Subscription { handle, context }),
                Err(_) => {
                    let _ = EvtClose(render);
                    drop(Box::from_raw(context));
                    None
                }
            }
        }
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        use windows::Win32::System::EventLog::EvtClose;
        unsafe {
            // Closing the subscription waits for a running callback, so the context is unused afterwards.
            let _ = EvtClose(self.handle);
            let context = Box::from_raw(self.context);
            let _ = EvtClose(context.render);
        }
    }
}

unsafe extern "system" fn on_event(
    action: windows::Win32::System::EventLog::EVT_SUBSCRIBE_NOTIFY_ACTION,
    context: *const core::ffi::c_void,
    event: windows::Win32::System::EventLog::EVT_HANDLE,
) -> u32 {
    use windows::Win32::System::EventLog::*;
    let context = unsafe { &*(context as *const Context) };
    let send = |t: Trigger| {
        let _ = context.tx.lock().unwrap().send(t);
    };
    if action == EvtSubscribeActionError {
        send(Trigger::Broken);
        return 0;
    }
    if action != EvtSubscribeActionDeliver {
        return 0;
    }
    // Four values; strings point into the buffer, so it is sized from a first call. u64 keeps it aligned for EVT_VARIANT.
    let mut used = 0u32;
    let mut count = 0u32;
    let _ = unsafe { EvtRender(Some(context.render), event, EvtRenderEventValues.0, 0, None, &mut used, &mut count) };
    let mut buf = vec![0u64; (used as usize).div_ceil(8).max(1)];
    if unsafe { EvtRender(Some(context.render), event, EvtRenderEventValues.0, (buf.len() * 8) as u32, Some(buf.as_mut_ptr().cast()), &mut used, &mut count) }.is_err() || count < 4 {
        send(Trigger::Full);
        return 0;
    }
    let values = unsafe { std::slice::from_raw_parts(buf.as_ptr() as *const EVT_VARIANT, 4) };
    let number = |v: &EVT_VARIANT| -> Option<u32> {
        unsafe {
            let kind = EVT_VARIANT_TYPE(v.Type as i32);
            if kind == EvtVarTypeUInt16 {
                Some(v.Anonymous.UInt16Val as u32)
            } else if kind == EvtVarTypeUInt32 {
                Some(v.Anonymous.UInt32Val)
            } else if kind == EvtVarTypeInt32 {
                // The log declares TrackingId as Int32; the listener's ids are unsigned, so take it back bit for bit.
                Some(v.Anonymous.Int32Val as u32)
            } else {
                None
            }
        }
    };
    let text = |v: &EVT_VARIANT| -> Option<String> {
        unsafe { (EVT_VARIANT_TYPE(v.Type as i32) == EvtVarTypeString && !v.Anonymous.StringVal.is_null()).then(|| v.Anonymous.StringVal.to_string().ok()).flatten() }
    };
    let t = trigger(
        number(&values[0]).unwrap_or(0),
        text(&values[1]).as_deref(),
        text(&values[2]).as_deref(),
        number(&values[3]),
    );
    if t != Trigger::Ignore {
        send(t);
    }
    0
}

// ---------- ridge-notify pipe ----------

/// Builds the pipe's security descriptor: full access for this user's SID only, nobody else (not even administrators
/// or other sessions of the same machine through the network, which reject_remote_clients refuses as well).
struct Descriptor(windows::Win32::Security::PSECURITY_DESCRIPTOR);
// Safety: the descriptor is an immutable LocalAlloc block, only read by CreateNamedPipe and freed once on drop.
unsafe impl Send for Descriptor {}

impl Descriptor {
    fn for_user(sid: &str) -> Option<Self> {
        use windows::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
        let mut sd = windows::Win32::Security::PSECURITY_DESCRIPTOR::default();
        let sddl = windows::core::HSTRING::from(format!("D:P(A;;GA;;;{sid})"));
        unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(&sddl, SDDL_REVISION_1, &mut sd, None) }.ok()?;
        Some(Descriptor(sd))
    }
}

impl Drop for Descriptor {
    fn drop(&mut self) {
        use windows::Win32::Foundation::{LocalFree, HLOCAL};
        unsafe {
            let _ = LocalFree(Some(HLOCAL(self.0 .0)));
        }
    }
}

fn create_pipe(name: &str, descriptor: &Descriptor, first: bool) -> std::io::Result<NamedPipeServer> {
    use windows::Win32::Security::SECURITY_ATTRIBUTES;
    let mut attrs = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor.0 .0,
        bInheritHandle: false.into(),
    };
    // Safety: attrs is a valid SECURITY_ATTRIBUTES that outlives the call.
    unsafe {
        ServerOptions::new()
            .first_pipe_instance(first)
            .reject_remote_clients(true)
            .max_instances(MAX_SERVING + 4)
            .create_with_security_attributes_raw(name, &mut attrs as *mut _ as *mut core::ffi::c_void)
    }
}

async fn pipe_server(app: AppHandle, generation: u64) {
    let state = app.state::<NoticesState>();
    let mut changed = state.pipe_gen.subscribe();
    let served = state.served.clone();
    let stopped =|rx: &watch::Receiver<u64>| *rx.borrow() != generation;
    let failed = |app: &AppHandle| set_status(app, |s| (s.pipe, s.pipe_failed) = (false, true));
    let Some((session, sid)) = notify_wire::identity() else { return failed(&app) };
    let Some(descriptor) = Descriptor::for_user(&sid) else { return failed(&app) };
    let name = notify_wire::pipe_name(session, &sid);

    // The first instance proves no other process holds the name. An old server still closing (switched off and on
    // quickly) can hold it for a moment, so it is tried a few times.
    let mut server = None;
    for _ in 0..10 {
        if stopped(&changed) {
            return;
        }
        match create_pipe(&name, &descriptor, true) {
            Ok(s) => {
                server = Some(s);
                break;
            }
            Err(_) => tokio::time::sleep(Duration::from_millis(500)).await,
        }
    }
    if server.is_none() {
        return failed(&app);
    }
    set_status(&app, |s| (s.pipe, s.pipe_failed) = (true, false));
    // Clients served at once; the rest wait (and ridge-notify retries a busy pipe), so instances never run out.
    let serving = Arc::new(tokio::sync::Semaphore::new(MAX_SERVING));

    loop {
        // A new instance can fail while all are busy; it is tried again shortly, the server never gives up.
        let Some(listening) = server.as_mut() else {
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_millis(250)) => server = create_pipe(&name, &descriptor, false).ok(),
                _ = changed.changed() => if stopped(&changed) { break },
            }
            continue;
        };
        tokio::select! {
            connected = listening.connect() => {
                let client = server.take();
                if connected.is_err() {
                    continue;
                }
                let Some(client) = client else { continue };
                let Ok(permit) = serving.clone().acquire_owned().await else { break };
                server = create_pipe(&name, &descriptor, false).ok();
                let app = app.clone();
                let served = served.clone();
                tauri::async_runtime::spawn(async move {
                    serve(client, session, served, move |d| deliver(&app, d)).await;
                    drop(permit);
                });
            }
            _ = changed.changed() => if stopped(&changed) { break },
        }
    }
    if !stopped(&changed) {
        set_status(&app, |s| s.pipe = false);
    }
}

/// Clients served at the same time: every waiting question of both kinds, and room for short messages beside them.
const MAX_SERVING: usize = MAX_ASKS + MAX_HOOKS + 4;

/// The logon session of the process at the other end of the pipe.
fn client_session(pipe: &NamedPipeServer) -> Option<u32> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Pipes::GetNamedPipeClientSessionId;
    let mut id = 0u32;
    unsafe { GetNamedPipeClientSessionId(HANDLE(pipe.as_raw_handle()), &mut id) }.ok()?;
    Some(id)
}

fn turned_off() -> Reply {
    Reply::new("off", Some("turned-off"))
}

/// One client: one request line, one reply line, within two seconds (the reply to an ask or a hook waits for the user). A
/// client from another logon session of the same user (a second sign-in, a service) is refused.
async fn serve(mut pipe: NamedPipeServer, session: u32, served: Arc<Served>, emit: impl Fn(Delivery)) {
    if client_session(&pipe) != Some(session) {
        return;
    }
    let read = async {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            match notify_wire::take_line(&buf) {
                Frame::Line(line) => return Some(line),
                Frame::TooLong => return None,
                Frame::Incomplete => {}
            }
            match pipe.read(&mut chunk).await {
                Ok(0) | Err(_) => return None,
                Ok(n) => buf.extend_from_slice(&chunk[..n]),
            }
        }
    };
    let Ok(Some(line)) = tokio::time::timeout(Duration::from_secs(2), read).await else { return };
    let reply = match notify_wire::parse(&line) {
        Err(why) => Reply::new("rejected", Some(why)),
        Ok(notify_wire::Request { hook: Some(h), .. }) => {
            let on = served.hooks.lock().unwrap().on;
            if !on {
                turned_off()
            } else if h.notify_only {
                if !served.hook_notify_rate.lock().unwrap().allow(now_ms()) {
                    Reply::new("limited", None)
                } else {
                    emit(Delivery::Hook(HookIn { id: 0, agent: h.agent, event: h.event, at: now_ms() }));
                    Reply::new("accepted", None)
                }
            } else if !served.hook_rate.lock().unwrap().allow(now_ms()) {
                Reply::new("limited", None)
            } else {
                wait_for_hook(&mut pipe, h, &served, &emit).await
            }
        }
        Ok(_) if !served.asks.lock().unwrap().on => turned_off(),
        Ok(_) if !served.cli_rate.lock().unwrap().allow(now_ms()) => Reply::new("limited", None),
        Ok(notify_wire::Request { part: Some(p), source, .. }) => {
            let source = source.unwrap_or_else(|| "ridge-notify".into());
            emit(Delivery::Part(PartIn { id: p.id, source, text: p.text, icon: p.icon, progress: p.progress, open: p.open, ttl: p.ttl, clear: p.clear }));
            Reply::new("accepted", None)
        }
        Ok(r) if r.ask.is_some() => wait_for_answer(&mut pipe, r, &served, &emit).await,
        Ok(r) => {
            let name = r.source.clone().unwrap_or_else(|| "ridge-notify".into());
            let notice = NoticeIn {
                source: "cli",
                app_id: format!("cli:{}", name.to_lowercase()),
                app_name: name,
                title: r.title.or_else(|| r.command.clone()).unwrap_or_default(),
                body: r.body.unwrap_or_default(),
                icon: None,
                at: now_ms(),
                replace: r.replace,
                progress: r.progress,
                exit_code: r.exit_code,
                duration_ms: r.duration_ms,
                command: r.command,
                windows_id: None,
            };
            emit(Delivery::Notice(notice));
            Reply::new("accepted", None)
        }
    };
    if let Some(out) = notify_wire::encode(&reply) {
        let _ = pipe.write_all(&out).await;
        let _ = pipe.flush().await;
    }
    // Disconnecting would discard a reply the client has not read yet; wait (briefly) for it to hang up instead.
    let _ = tokio::time::timeout(Duration::from_secs(1), pipe.read(&mut [0u8; 1])).await;
}

/// Holds the connection until the question is answered, its kind is switched off, the caller hangs up or the time runs
/// out. The answer, if any, and whether the question has to be taken off the notch.
async fn wait<M, A>(pipe: &mut NamedPipeServer, id: u64, answered: tokio::sync::oneshot::Receiver<Option<A>>, waiting: &Mutex<Waiting<M, A>>, timeout: u64) -> (Option<A>, bool) {
    let mut byte = [0u8; 1];
    // The client waits exactly its timeout; a little more here only frees a connection whose client hung.
    let (answer, dropped) = tokio::select! {
        a = answered => match a {
            Ok(a) => (a, false),
            Err(_) => (None, true),
        },
        _ = pipe.read(&mut byte) => (None, false),
        _ = tokio::time::sleep(Duration::from_secs(timeout + 5)) => (None, false),
    };
    let still_open = waiting.lock().unwrap().remove(id);
    (answer, dropped || still_open)
}

/// Shows a script's question and waits for the user's choice.
async fn wait_for_answer(pipe: &mut NamedPipeServer, r: notify_wire::Request, served: &Served, emit: &impl Fn(Delivery)) -> Reply {
    let ask = r.ask.expect("an ask");
    let added = served.asks.lock().unwrap().add(ask.options.clone());
    let (id, answered) = match added {
        Ok(added) => added,
        Err(Refused::Off) => return turned_off(),
        Err(Refused::Full) => return Reply::new("limited", Some("too-many-asks")),
    };
    let name = r.source.unwrap_or_else(|| "ridge-notify".into());
    emit(Delivery::Ask(AskIn {
        id,
        app_id: format!("cli:{}", name.to_lowercase()),
        app_name: name,
        title: r.title.unwrap_or_default(),
        body: r.body.unwrap_or_default(),
        options: ask.options,
        at: now_ms(),
    }));
    let (choice, close) = wait(pipe, id, answered, &served.asks, ask.timeout).await;
    if close {
        emit(Delivery::AskClosed(id));
    }
    match choice {
        Some(c) => Reply { choice: Some(c), ..Reply::new("answered", None) },
        None => Reply::new("unanswered", None),
    }
}

/// Shows a hook's request and waits for the user's decision. With every slot taken the hook hears "no decision" at once, so
/// its agent asks by itself.
async fn wait_for_hook(pipe: &mut NamedPipeServer, hook: notify_wire::Hook, served: &Served, emit: &impl Fn(Delivery)) -> Reply {
    let (ack_tx, ack_rx) = tokio::sync::oneshot::channel();
    let added = served.hooks.lock().unwrap().add(Some(ack_tx));
    let (id, mut answered) = match added {
        Ok(added) => added,
        Err(Refused::Off) => return turned_off(),
        Err(Refused::Full) => return Reply::new("unanswered", Some("too-many-hooks")),
    };
    emit(Delivery::Hook(HookIn { id, agent: hook.agent, event: hook.event, at: now_ms() }));
    let mut byte = [0u8; 1];
    tokio::select! {
        biased;
        a = &mut answered => {
            let still_open = served.hooks.lock().unwrap().remove(id);
            if a.is_err() || still_open {
                emit(Delivery::HookClosed(id));
            }
            return hook_reply(a.ok().flatten());
        }
        res = ack_rx => {
            if res.is_err() {
                let close = served.hooks.lock().unwrap().remove(id);
                if close {
                    emit(Delivery::HookClosed(id));
                }
                return Reply::new("unanswered", Some("no-ui"));
            }
        }
        _ = pipe.read(&mut byte) => {
            if served.hooks.lock().unwrap().remove(id) {
                emit(Delivery::HookClosed(id));
            }
            return Reply::new("unanswered", None);
        }
        _ = tokio::time::sleep(served.hook_ack_timeout) => {
            let close = served.hooks.lock().unwrap().remove(id);
            if close {
                emit(Delivery::HookClosed(id));
            }
            return Reply::new("unanswered", Some("no-ui"));
        }
    }
    let (answer, close) = wait(pipe, id, answered, &served.hooks, hook.timeout).await;
    if close {
        emit(Delivery::HookClosed(id));
    }
    hook_reply(answer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_snipping_tool_notice_opens_the_capture_taken_with_it() {
        let snips = [(PathBuf::from("a.png"), 1_000_000), (PathBuf::from("b.png"), 1_060_000), (PathBuf::from("c.png"), 1_062_000)];
        assert_eq!(snip_for(&snips, 1_000_400), Some(&PathBuf::from("a.png"))); // an older notice keeps its own capture
        assert_eq!(snip_for(&snips, 1_061_500), Some(&PathBuf::from("c.png"))); // the closest one
        assert_eq!(snip_for(&snips, 1_030_000), None); // none near it: the app opens as before
        assert_eq!(snip_for(&[], 1_000_000), None);
    }

    #[test]
    fn the_count_goes_to_the_bar_only_when_it_changes() {
        let mut last = None;
        assert_eq!(count_change(&mut last, Some(0)), Some(Some(0))); // the first count
        assert_eq!(count_change(&mut last, Some(0)), None);
        assert_eq!(count_change(&mut last, Some(3)), Some(Some(3)));
        assert_eq!(count_change(&mut last, None), Some(None)); // the watcher stopped
        assert_eq!(count_change(&mut last, None), None);
        // The same with the counts by app, as the Unread widget gets them.
        let map = |v: &[(&str, usize)]| v.iter().map(|&(k, n)| (k.to_string(), n)).collect::<BTreeMap<_, _>>();
        let mut last = None;
        assert_eq!(count_change(&mut last, Some(map(&[("a", 1)]))), Some(Some(map(&[("a", 1)]))));
        assert_eq!(count_change(&mut last, Some(map(&[("a", 1)]))), None);
        assert_eq!(count_change(&mut last, Some(map(&[("a", 2)]))), Some(Some(map(&[("a", 2)]))));
        assert_eq!(count_change(&mut last, None), Some(None));
        assert_eq!(count_change(&mut last, None), None);
    }

    #[test]
    fn counts_go_by_app() {
        let got = counts(["a", "a", "b", "", OWN_APP].into_iter());
        assert_eq!(got, [("a".to_string(), 2), ("b".to_string(), 1)].into_iter().collect::<BTreeMap<_, _>>());
    }

    #[cfg(windows)]
    #[test]
    fn app_ids() {
        assert!(valid_app_id("Microsoft.WindowsTerminal_8wekyb3d8bbwe!App"));
        assert!(valid_app_id(r"{6D809377-6AF0-444B-8957-A3773F02200E}\Mozilla Firefox\firefox.exe"));
        assert!(valid_app_id("Chrome"));
        assert!(valid_app_id(r"{6D809377-6AF0-444B-8957-A3773F02200E}\Notepad++\notepad++.exe"));
        assert!(!valid_app_id(""));
        assert!(!valid_app_id("app\" --evil"));
        assert!(!valid_app_id(r"..\..\Windows\System32\cmd.exe"));
        assert!(!valid_app_id("a&calc"));
    }

    #[test]
    fn icon_sources() {
        use IconSource::*;
        assert_eq!(icon_source(r"C:\WINDOWS\system32\WindowsSecurityIcon.png"), Some(Image(r"C:\WINDOWS\system32\WindowsSecurityIcon.png".into())));
        assert_eq!(icon_source(r"d:\Apps\logo.JPG"), Some(Image(r"d:\Apps\logo.JPG".into())));
        assert_eq!(icon_source(r"C:\Apps\Gemini.exe,0"), Some(Shell(r"C:\Apps\Gemini.exe".into())));
        assert_eq!(icon_source(r"C:\Apps\Gemini.exe"), Some(Shell(r"C:\Apps\Gemini.exe".into())));
        assert_eq!(icon_source(r"C:\Apps\app.ico"), Some(Shell(r"C:\Apps\app.ico".into())));
        // A dll's own icon is the generic one.
        assert_eq!(icon_source(r"C:\WINDOWS\system32\shell32.dll,-16"), None);
        // UNC, device and relative paths, or a way up the tree, never reach the file system.
        assert_eq!(icon_source(r"\\server\share\logo.png"), None);
        assert_eq!(icon_source("//server/share/logo.png"), None);
        assert_eq!(icon_source(r"\\?\C:\logo.png"), None);
        assert_eq!(icon_source(r"Assets\logo.png"), None);
        assert_eq!(icon_source(r"C:logo.png"), None);
        assert_eq!(icon_source(r"C:\Apps\..\..\logo.png"), None);
        assert_eq!(icon_source("ms-resource://Windows.UI.ShellCommon/Files/Images/NearShare.png"), None);
        assert_eq!(icon_source(r"@{C:\WINDOWS\SystemApps\x\resources.pri?ms-resource://x/Files/Assets/Logo.png}"), None);
        // Variables are expanded before this; one left over is not a path.
        assert_eq!(icon_source(r"%SystemRoot%\system32\logo.png"), None);
        assert_eq!(icon_source(""), None);
        assert_eq!(icon_source(r"C:\Apps\readme.txt"), None);
    }

    #[cfg(windows)]
    #[test]
    fn codes() {
        assert!(valid_code("1234") && valid_code("482913") && valid_code("12345678"));
        assert!(!valid_code("") && !valid_code("123") && !valid_code("123456789"));
        assert!(!valid_code("123 456") && !valid_code("12-3456") && !valid_code("12345a") && !valid_code("١٢٣٤٥٦"));
    }

    #[test]
    fn triggers() {
        assert_eq!(trigger(DELIVERED, None, Some(" App.Id "), Some(7)), Trigger::Read(7, "App.Id".into()));
        assert_eq!(trigger(SUBMITTED, Some("Toast"), Some("a"), Some(7)), Trigger::Read(7, "a".into()));
        assert_eq!(trigger(SUBMITTED, Some("tile"), Some("a"), Some(7)), Trigger::Ignore);
        assert_eq!(trigger(DELIVERED, None, None, Some(7)), Trigger::Full);
        assert_eq!(trigger(DELIVERED, None, Some("a"), Some(0)), Trigger::Full);
        assert_eq!(trigger(DELIVERED, None, Some("a"), None), Trigger::Full);
        // An app withdrew its toast (issue #30): no reading needed, its id is enough.
        assert_eq!(trigger(CANCELED, None, Some("a"), Some(7)), Trigger::Gone(7));
        assert_eq!(trigger(CANCELED, None, None, Some(7)), Trigger::Gone(7));
        assert_eq!(trigger(CANCELED, None, Some("a"), None), Trigger::Full);
        // A clear does not say which toasts went: the list read again does.
        assert_eq!(trigger(CLEARED, None, None, None), Trigger::Full);
        assert_eq!(trigger(1, None, Some("a"), Some(7)), Trigger::Ignore);
        // An id past i32::MAX arrives negative from the log and is taken back bit for bit.
        assert_eq!(trigger(DELIVERED, None, Some("a"), Some(-5i32 as u32)), Trigger::Read(4294967291, "a".into()));
    }

    #[test]
    fn backoff() {
        let mins = |f| resubscribe_after(f).as_secs() / 60;
        assert_eq!((mins(0), mins(1), mins(2), mins(3), mins(5), mins(6), mins(40)), (1, 1, 2, 4, 16, 30, 30));
    }

    #[test]
    fn queries() {
        assert!(query(Some("S-1-5-21-1-2")).contains("Security[@UserID='S-1-5-21-1-2']"));
        assert!(query(None).contains("EventID=3054") && query(None).contains("EventID=3055"));
        assert!(!query(Some("S-1-5' or '1'='1")).contains("UserID"));
        assert!(!query(None).contains("UserID"));
    }

    fn both() -> Switches {
        Switches { windows: false, cli: true, hooks: true }
    }

    fn served(to: Switches) -> Arc<Served> {
        let s = Arc::new(Served::default());
        s.switch(to);
        s
    }

    fn allow() -> HookAnswer {
        HookAnswer { decision: notify_wire::Decision::Allow, option: None, reason: None, answers: vec![] }
    }

    fn opts(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn ask_queue() {
        let s = served(both());
        let add = |o: &[&str]| s.asks.lock().unwrap().add(opts(o));
        let (a, mut ra) = add(&["allow", "deny"]).unwrap();
        let (b, mut rb) = add(&["yes"]).unwrap();
        // Only an offered option answers, and only once.
        assert!(!s.answer_ask(a, Some("always".into())));
        assert!(ra.try_recv().is_err() && s.asks.lock().unwrap().pending.contains_key(&a));
        assert!(s.answer_ask(a, Some("deny".into())));
        assert_eq!(ra.try_recv(), Ok(Some("deny".to_string())));
        assert!(!s.answer_ask(a, Some("deny".into())), "answered once");
        // Closing the question is "no choice".
        assert!(s.answer_ask(b, None));
        assert_eq!(rb.try_recv(), Ok(None));
        assert!(!s.asks.lock().unwrap().remove(b));
        // The asker gone: answering fails, removing reports it was open.
        let (c, rc) = add(&["a"]).unwrap();
        drop(rc);
        assert!(!s.answer_ask(c, Some("a".into())));
        let (d, _rd) = add(&["a"]).unwrap();
        assert!(s.asks.lock().unwrap().remove(d));
    }

    #[test]
    fn the_pipe_runs_while_either_switch_is_on() {
        for (cli, hooks, runs) in [(false, false, false), (true, false, true), (false, true, true), (true, true, true)] {
            assert_eq!(Switches { windows: true, cli, hooks }.pipe(), runs, "cli {cli}, hooks {hooks}");
        }
    }

    #[test]
    fn scripts_and_hooks_wait_in_their_own_slots() {
        let s = served(both());
        let asks: Vec<_> = (0..MAX_ASKS).map(|_| s.asks.lock().unwrap().add(opts(&["a"])).unwrap()).collect();
        assert_eq!(s.asks.lock().unwrap().add(opts(&["a"])).err(), Some(Refused::Full));
        let hooks: Vec<_> = (0..MAX_HOOKS).map(|_| s.hooks.lock().unwrap().add(None).unwrap()).collect();
        assert_eq!(s.hooks.lock().unwrap().add(None).err(), Some(Refused::Full));
        // A freed slot of one kind opens nothing for the other.
        assert!(s.answer_hook(hooks[0].0, None));
        assert_eq!(s.asks.lock().unwrap().add(opts(&["a"])).err(), Some(Refused::Full));
        assert!(s.hooks.lock().unwrap().add(None).is_ok());
        assert!(MAX_SERVING >= MAX_ASKS + MAX_HOOKS + 4);
        drop(asks);
    }

    #[test]
    fn switching_a_kind_off_answers_only_its_questions() {
        use tokio::sync::oneshot::error::TryRecvError;
        let s = served(both());
        let (_, mut ask) = s.asks.lock().unwrap().add(opts(&["a"])).unwrap();
        let (_, mut hook) = s.hooks.lock().unwrap().add(None).unwrap();
        s.switch(Switches { hooks: false, ..both() });
        assert_eq!(hook.try_recv(), Err(TryRecvError::Closed));
        assert_eq!(ask.try_recv(), Err(TryRecvError::Empty));
        assert_eq!(s.hooks.lock().unwrap().add(None).err(), Some(Refused::Off));

        s.switch(both());
        let (_, mut hook) = s.hooks.lock().unwrap().add(None).unwrap();
        s.switch(Switches { cli: false, ..both() });
        assert_eq!(ask.try_recv(), Err(TryRecvError::Closed));
        assert_eq!(hook.try_recv(), Err(TryRecvError::Empty));
    }

    #[test]
    fn a_hook_answer_too_long_for_a_reply_stays_open() {
        let s = served(both());
        let (id, mut rx) = s.hooks.lock().unwrap().add(None).unwrap();
        let typed = |text: String| HookAnswer { decision: notify_wire::Decision::Answer, answers: vec![notify_wire::Answer { selected: vec![], text: Some(text) }], ..allow() };
        assert!(!s.answer_hook(id, Some(typed("ก".repeat(notify_wire::MAX_FRAME / 3)))));
        assert!(s.answer_hook(id, Some(typed("ก".repeat(20_000)))));
        assert!(rx.try_recv().unwrap().is_some());
    }

    /// Serves one request line on a real pipe with the user-only descriptor and returns the reply line. `emit` gets what
    /// the server sends to the notch, with the shared state to answer or switch through.
    fn exchange(served: Arc<Served>, request: &str, emit: impl Fn(Delivery, &Served) + Send + Sync + 'static) -> String {
        use std::io::{BufRead, Write};
        use std::os::windows::fs::OpenOptionsExt;
        use std::os::windows::io::AsRawHandle;
        static N: AtomicU64 = AtomicU64::new(0);
        let (session, sid) = notify_wire::identity().unwrap();
        let descriptor = Descriptor::for_user(&sid).unwrap();
        let name = format!("{}-test-{}-{}", notify_wire::pipe_name(session, &sid), std::process::id(), N.fetch_add(1, Ordering::SeqCst));
        let request = request.to_string();
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async move {
            let server = create_pipe(&name, &descriptor, true).expect("first instance");
            assert!(create_pipe(&name, &descriptor, true).is_err(), "a second first instance must fail");
            let task = tokio::spawn(async move {
                server.connect().await.unwrap();
                let shared = served.clone();
                serve(server, session, served, move |d| emit(d, &shared)).await;
            });
            let client_name = name.clone();
            let reply = tokio::task::spawn_blocking(move || {
                let qos = windows::Win32::Storage::FileSystem::SECURITY_IDENTIFICATION.0;
                let mut pipe = std::fs::OpenOptions::new().read(true).write(true).security_qos_flags(qos).open(&client_name).unwrap();
                let mut pid = 0u32;
                unsafe { windows::Win32::System::Pipes::GetNamedPipeServerProcessId(windows::Win32::Foundation::HANDLE(pipe.as_raw_handle()), &mut pid) }.unwrap();
                // The check ridge-notify makes: the server end runs as this user.
                assert_eq!(notify_wire::pid_token(pid), notify_wire::own_token());
                pipe.write_all(request.as_bytes()).unwrap();
                let mut out = String::new();
                std::io::BufReader::new(pipe).read_line(&mut out).unwrap();
                out
            })
            .await
            .unwrap();
            task.await.unwrap();
            reply
        })
    }

    const NOTICE: &str = "{\"title\":\"Build\",\"source\":\"CI\",\"progress\":40}\n";
    const RUN: &str = "{\"command\":\"cargo test\",\"exitCode\":0,\"durationMs\":5}\n";
    const PART: &str = "{\"part\":{\"id\":\"build\",\"text\":\"Compiling\"}}\n";
    const ASK: &str = "{\"title\":\"Bash\",\"body\":\"cargo test\",\"source\":\"Agent\",\"ask\":{\"options\":[\"allow\",\"always\",\"deny\"],\"timeout\":30}}\n";
    const HOOK: &str = "{\"hook\":{\"agent\":\"claude-code\",\"timeout\":30,\"event\":{\"tool\":\"Bash\"}}}\n";

    /// Answers whatever is asked at once: a script's question with "always", a hook with allow.
    fn answer_all(d: Delivery, s: &Served) {
        match d {
            Delivery::Ask(a) => assert!(s.answer_ask(a.id, Some("always".into()))),
            Delivery::Hook(h) => assert!(s.answer_hook(h.id, Some(allow()))),
            Delivery::AskClosed(_) | Delivery::HookClosed(_) => panic!("an answered question is not closed again"),
            _ => {}
        }
    }

    #[test]
    fn pipe_round_trip() {
        let notices = Arc::new(Mutex::new(Vec::<NoticeIn>::new()));
        let got = notices.clone();
        let reply = exchange(served(both()), NOTICE, move |d, _| {
            if let Delivery::Notice(n) = d {
                got.lock().unwrap().push(n);
            }
        });
        assert_eq!(reply.trim(), r#"{"result":"accepted"}"#);
        let got = notices.lock().unwrap();
        assert_eq!((got[0].app_id.as_str(), got[0].title.as_str(), got[0].progress), ("cli:ci", "Build", Some(40.0)));
    }

    /// An ask holds the connection until the webview answers; the answer comes back as the reply.
    #[test]
    fn pipe_ask() {
        let shown = Arc::new(Mutex::new(Vec::<AskIn>::new()));
        let seen = shown.clone();
        let reply = exchange(served(both()), ASK, move |d, s| {
            if let Delivery::Ask(a) = &d {
                seen.lock().unwrap().push(a.clone());
            }
            answer_all(d, s);
        });
        assert_eq!(reply.trim(), r#"{"result":"answered","choice":"always"}"#);
        let shown = shown.lock().unwrap();
        assert_eq!((shown[0].app_id.as_str(), shown[0].title.as_str(), shown[0].options.len()), ("cli:agent", "Bash", 3));
        let closed = exchange(served(both()), ASK, |d, s| {
            if let Delivery::Ask(a) = d {
                s.answer_ask(a.id, None);
            }
        });
        assert_eq!(closed.trim(), r#"{"result":"unanswered"}"#);
    }

    #[test]
    fn pipe_accepts_what_its_switches_allow() {
        let off = r#"{"result":"off","reason":"turned-off"}"#;
        let accepted = r#"{"result":"accepted"}"#;
        let asked = r#"{"result":"answered","choice":"always"}"#;
        let hooked = r#"{"result":"answered","hook":{"decision":"allow"}}"#;
        let cli_only = Switches { hooks: false, ..both() };
        let hooks_only = Switches { cli: false, ..both() };
        let table = [
            (cli_only, [accepted, accepted, accepted, asked, off]),
            (hooks_only, [off, off, off, off, hooked]),
            (both(), [accepted, accepted, accepted, asked, hooked]),
            (Switches::default(), [off, off, off, off, off]),
        ];
        for (switches, expected) in table {
            for (request, expected) in [NOTICE, RUN, PART, ASK, HOOK].into_iter().zip(expected) {
                let reply = exchange(served(switches), request, answer_all);
                assert_eq!(reply.trim(), expected, "cli {}, hooks {}: {request}", switches.cli, switches.hooks);
            }
        }
    }

    #[test]
    fn pipe_hook_over_its_limit_gets_no_decision_at_once() {
        let s = served(both());
        let held: Vec<_> = (0..MAX_HOOKS).map(|_| s.hooks.lock().unwrap().add(None).unwrap()).collect();
        let start = std::time::Instant::now();
        let reply = exchange(s.clone(), HOOK, |_, _| panic!("a refused hook is not shown"));
        assert_eq!(reply.trim(), r#"{"result":"unanswered","reason":"too-many-hooks"}"#);
        assert!(start.elapsed() < Duration::from_secs(10), "it did not wait for the hook's 30 s");
        // A script's question still gets in beside them.
        assert_eq!(exchange(s, ASK, answer_all).trim(), r#"{"result":"answered","choice":"always"}"#);
        drop(held);
    }

    #[test]
    fn pipe_hook_carries_a_long_thai_answer_and_many_answers() {
        let thai = "ก".repeat(20_000);
        let typed = thai.clone();
        let reply = exchange(served(both()), HOOK, move |d, s| {
            if let Delivery::Hook(h) = d {
                assert_eq!((h.agent.as_str(), h.event["tool"].as_str()), ("claude-code", Some("Bash")));
                let answers = vec![notify_wire::Answer { selected: vec![], text: Some(typed.clone()) }];
                assert!(s.answer_hook(h.id, Some(HookAnswer { decision: notify_wire::Decision::Answer, answers, ..allow() })));
            }
        });
        assert!(reply.ends_with('\n') && reply.len() > 60_000 && reply.len() <= notify_wire::MAX_FRAME);
        let parsed: Reply = serde_json::from_str(&reply).unwrap();
        assert_eq!(parsed.hook.unwrap().answers[0].text.as_deref(), Some(thai.as_str()));

        let reply = exchange(served(both()), HOOK, |d, s| {
            if let Delivery::Hook(h) = d {
                let answers = (0..40).map(|i| notify_wire::Answer { selected: opts(&["one", "two"]), text: Some(format!("note {i}")) }).collect();
                assert!(s.answer_hook(h.id, Some(HookAnswer { decision: notify_wire::Decision::Answer, answers, ..allow() })));
            }
        });
        let parsed: Reply = serde_json::from_str(&reply).unwrap();
        let answers = parsed.hook.unwrap().answers;
        assert_eq!((answers.len(), answers[39].text.as_deref(), answers[39].selected.len()), (40, Some("note 39"), 2));
    }

    #[test]
    fn pipe_questions_get_no_choice_when_the_pipe_stops() {
        for request in [ASK, HOOK] {
            let closed = Arc::new(AtomicBool::new(false));
            let saw = closed.clone();
            let reply = exchange(served(both()), request, move |d, s| match d {
                Delivery::Ask(_) | Delivery::Hook(_) => s.switch(Switches::default()),
                Delivery::AskClosed(_) | Delivery::HookClosed(_) => saw.store(true, Ordering::SeqCst),
                _ => {}
            });
            assert_eq!(reply.trim(), r#"{"result":"unanswered"}"#, "{request}");
            assert!(closed.load(Ordering::SeqCst), "the question leaves the notch: {request}");
        }
    }

    #[test]
    fn pipe_notify_only_hook_delivers_without_taking_a_waiting_slot() {
        let notify = "{\"hook\":{\"agent\":\"claude-code\",\"timeout\":10,\"notify_only\":true,\"event\":{\"kind\":\"state\",\"phase\":\"working\"}}}\n";
        let off = exchange(served(Switches { windows: false, cli: true, hooks: false }), notify, |_, _| panic!("hooks off"));
        assert_eq!(off.trim(), r#"{"result":"off","reason":"turned-off"}"#);

        let s = served(Switches { windows: false, cli: false, hooks: true });
        let held: Vec<_> = (0..MAX_HOOKS).map(|_| s.hooks.lock().unwrap().add(None).unwrap()).collect();
        let delivered = Arc::new(AtomicBool::new(false));
        let saw = delivered.clone();
        let reply = exchange(s, notify, move |d, _| {
            if let Delivery::Hook(h) = d {
                assert_eq!((h.id, h.agent.as_str(), h.event["kind"].as_str()), (0, "claude-code", Some("state")));
                saw.store(true, Ordering::SeqCst);
            }
        });
        assert_eq!(reply.trim(), r#"{"result":"accepted"}"#);
        assert!(delivered.load(Ordering::SeqCst));
        drop(held);
    }

    #[test]
    fn pipe_notify_only_burst_does_not_rate_limit_interactive_hooks() {
        let s = served(both());
        for _ in 0..notify_wire::RATE_MAX {
            assert!(s.hook_notify_rate.lock().unwrap().allow(now_ms()));
        }
        let notify = "{\"hook\":{\"agent\":\"claude-code\",\"timeout\":10,\"notify_only\":true,\"event\":{\"kind\":\"state\",\"phase\":\"working\"}}}\n";
        assert_eq!(exchange(s.clone(), notify, |_, _| {}).trim(), r#"{"result":"limited"}"#);
        assert_eq!(exchange(s, HOOK, answer_all).trim(), r#"{"result":"answered","hook":{"decision":"allow"}}"#);
    }

    #[test]
    fn pipe_unacked_hook_returns_no_decision_promptly() {
        let mut s = Served::default();
        s.switch(both());
        s.hook_ack_timeout = Duration::from_millis(80);
        let s = Arc::new(s);
        let closed = Arc::new(AtomicBool::new(false));
        let saw_closed = closed.clone();
        let reply = exchange(s, HOOK, move |d, _| {
            if let Delivery::HookClosed(_) = d {
                saw_closed.store(true, Ordering::SeqCst);
            }
        });
        assert_eq!(reply.trim(), r#"{"result":"unanswered","reason":"no-ui"}"#);
        assert!(closed.load(Ordering::SeqCst));
    }
}
