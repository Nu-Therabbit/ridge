// Translated from BrimDeck (Apache-2.0, github.com/MoFeng2223/BrimDeck), src/BrimDeck.Core/Agents/AgentHarnesses.cs (v1.4.2, commit 8a7ba429).
// Copyright the BrimDeck authors; modified for Ridge.
//! Installs, updates, and removes Ridge's hooks in Claude Code, Codex, Antigravity, and Cursor configs.
//! The files are edited in place: what Ridge does not own keeps its text, comments included.

use std::io;
use std::path::{Path, PathBuf};

use jsonc_parser::cst::{CstArray, CstInputValue, CstNode, CstObject, CstRootNode};
use jsonc_parser::ParseOptions;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::Emitter;

use crate::hook_agent::AgentId;

const LONG_TIMEOUT_SECS: u64 = 1800;
const SHORT_TIMEOUT_SECS: u64 = 10;
/// Codex gives SessionEnd and Interrupt at most 3 seconds.
const EXIT_TIMEOUT_SECS: u64 = 3;

impl AgentId {
    pub fn config_path(self, fs: &dyn ConfigFs) -> Option<PathBuf> {
        let under = |variable: &str, folder: &str| {
            fs.env_var(variable)
                .map(PathBuf::from)
                .or_else(|| Some(fs.home_dir()?.join(folder)))
        };
        match self {
            Self::Claude => Some(under("CLAUDE_CONFIG_DIR", ".claude")?.join("settings.json")),
            Self::Codex => Some(under("CODEX_HOME", ".codex")?.join("hooks.json")),
            Self::Antigravity => Some(fs.home_dir()?.join(".gemini").join("config").join("hooks.json")),
            Self::Cursor => Some(fs.home_dir()?.join(".cursor").join("hooks.json")),
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum HookState {
    NotInstalled,
    Installed,
    NeedsUpdate,
    Error,
}

/// Why a config could not be read or changed; the settings page words it.
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum HookErrorCode {
    UnknownAgent,
    NoHome,
    Read,
    InvalidJson,
    /// Something Ridge would have to overwrite to add its hooks; `detail` names it.
    UnexpectedShape,
    DisabledGroup,
    Write,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct HookError {
    pub code: HookErrorCode,
    pub detail: String,
}

impl HookError {
    fn new(code: HookErrorCode, detail: impl Into<String>) -> Self {
        Self { code, detail: detail.into() }
    }
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AgentHookStatus {
    pub agent: String,
    pub name: String,
    pub config_path: String,
    pub state: HookState,
    pub error: Option<HookError>,
}

/// Outer-edge filesystem and environment seam so tests run on fake config files without touching real installs.
pub trait ConfigFs {
    fn read_to_string(&self, path: &Path) -> io::Result<String>;
    fn write_string(&self, path: &Path, content: &str) -> io::Result<()>;
    fn remove_file(&self, path: &Path) -> io::Result<()>;
    fn exists(&self, path: &Path) -> bool;
    fn env_var(&self, name: &str) -> Option<String>;
    fn home_dir(&self) -> Option<PathBuf>;
    /// The folder's 8.3 form, where the volume has one.
    fn short_path(&self, _dir: &Path) -> Option<PathBuf> {
        None
    }
    /// Whether two paths name one file.
    fn same_file(&self, a: &Path, b: &Path) -> bool {
        a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
    }
}

pub struct RealConfigFs;

impl ConfigFs for RealConfigFs {
    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        std::fs::read_to_string(path)
    }

    fn write_string(&self, path: &Path, content: &str) -> io::Result<()> {
        // A linked config (dotfiles) is written through: renaming over the link would replace it with a file.
        let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        crate::write_atomic(&target, content.as_bytes())
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        }
    }

    fn exists(&self, path: &Path) -> bool {
        path.is_file()
    }

    fn env_var(&self, name: &str) -> Option<String> {
        std::env::var(name).ok().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
    }

    fn home_dir(&self) -> Option<PathBuf> {
        std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from)
    }

    /// Resolved on disk, so a short (8.3) or differently written path matches too.
    fn same_file(&self, a: &Path, b: &Path) -> bool {
        matches!((std::fs::canonicalize(a), std::fs::canonicalize(b)), (Ok(a), Ok(b)) if a == b)
    }

    #[cfg(windows)]
    fn short_path(&self, dir: &Path) -> Option<PathBuf> {
        use std::os::windows::ffi::OsStrExt;
        use windows::core::PCWSTR;
        use windows::Win32::Storage::FileSystem::GetShortPathNameW;

        let wide: Vec<u16> = dir.as_os_str().encode_wide().chain(Some(0)).collect();
        let mut buf = [0u16; 1024];
        let len = unsafe { GetShortPathNameW(PCWSTR(wide.as_ptr()), Some(&mut buf)) } as usize;
        (len > 0 && len < buf.len()).then(|| PathBuf::from(String::from_utf16_lossy(&buf[..len])))
    }
}

struct EventSpec {
    event: &'static str,
    matcher: Option<&'static str>,
    timeout: u64,
}

fn report(event: &'static str) -> EventSpec {
    EventSpec { event, matcher: None, timeout: SHORT_TIMEOUT_SECS }
}

fn events_for(agent: AgentId, codex_approvals: bool) -> Vec<EventSpec> {
    let waits = |event| EventSpec { event, matcher: None, timeout: LONG_TIMEOUT_SECS };
    match agent {
        AgentId::Claude => vec![
            report("SessionStart"),
            report("UserPromptSubmit"),
            EventSpec { matcher: Some("*"), ..report("PostToolUse") },
            report("Stop"),
            report("StopFailure"),
            report("Notification"),
            report("SessionEnd"),
            EventSpec { matcher: Some("*"), ..waits("PermissionRequest") },
        ],
        AgentId::Codex => {
            let mut list = vec![
                report("SessionStart"),
                report("UserPromptSubmit"),
                report("PostToolUse"),
                report("Stop"),
                // Codex runs SessionEnd in place and warns about a hook that asks otherwise.
                EventSpec { timeout: EXIT_TIMEOUT_SECS, ..report("SessionEnd") },
                EventSpec { timeout: EXIT_TIMEOUT_SECS, ..report("Interrupt") },
                EventSpec { matcher: Some("request_user_input"), ..report("PreToolUse") },
            ];
            if codex_approvals {
                list.push(waits("PermissionRequest"));
            }
            list
        }
        AgentId::Antigravity => vec![
            report("SessionStart"),
            report("PreInvocation"),
            EventSpec { matcher: Some("ask_question"), ..report("PreToolUse") },
            report("Stop"),
        ],
        AgentId::Cursor => vec![
            report("sessionStart"),
            report("beforeSubmitPrompt"),
            report("postToolUse"),
            report("stop"),
            report("sessionEnd"),
        ],
    }
}

/// Whether PowerShell or cmd would read the path as something other than one program name.
fn needs_quoting(path: &str) -> bool {
    path.chars().any(|c| c.is_whitespace() || "&()^%!'`;,{}$@=|<>".contains(c))
}

/// Antigravity runs its command through `cmd`, which may be handed the quotes escaped: a folder with spaces is given in
/// its short form where there is one. Only the folder is shortened, so the program keeps the name that marks it as Ridge's.
fn cmd_program(fs: &dyn ConfigFs, exe: &Path) -> String {
    let full = exe.display().to_string();
    if !needs_quoting(&full) {
        return full;
    }
    let short = exe
        .parent()
        .and_then(|dir| fs.short_path(dir))
        .zip(exe.file_name())
        .map(|(dir, file)| dir.join(file).display().to_string())
        .filter(|path| !needs_quoting(path));
    short.unwrap_or_else(|| format!("\"{full}\""))
}

/// The hook entry Ridge writes for one event.
fn handler(fs: &dyn ConfigFs, exe: &Path, agent: AgentId, spec: &EventSpec) -> Value {
    let full = exe.display().to_string();
    let words = ["hook", agent.cli_agent(), "-e", spec.event];
    let line = |program: String| format!("{program} {}", words.join(" "));
    let powershell = || {
        if needs_quoting(&full) {
            // PowerShell takes a quoted path as a string, not a program, without the call operator.
            line(format!("& '{}'", full.replace('\'', "''")))
        } else {
            line(full.clone())
        }
    };
    let mut entry = match agent {
        // Run without a shell: which one Claude Code would use depends on the machine.
        AgentId::Claude => json!({ "type": "command", "command": full, "args": words }),
        AgentId::Codex => json!({ "type": "command", "command": powershell() }),
        AgentId::Antigravity => json!({ "type": "command", "command": line(cmd_program(fs, exe)) }),
        AgentId::Cursor => json!({ "command": powershell() }),
    };
    // State reports must finish in event order; a late tool report could otherwise undo Stop or SessionEnd.
    entry["timeout"] = json!(spec.timeout);
    entry
}

/// Whether the event's entries sit in a `{ "matcher": …, "hooks": […] }` group.
fn is_grouped(agent: AgentId, spec: &EventSpec) -> bool {
    match agent {
        AgentId::Claude | AgentId::Codex => true,
        AgentId::Antigravity => spec.matcher.is_some(),
        AgentId::Cursor => false,
    }
}

fn is_notify_program(path: &str) -> bool {
    let name = path.rsplit(['\\', '/']).next().unwrap_or("").to_ascii_lowercase();
    name == "ridge-notify.exe" || name == "ridge-notify"
}

fn is_hook_words(words: &[&str], agent: AgentId) -> bool {
    matches!(words, ["hook", name, "-e", event]
        if AgentId::parse(name) == Some(agent)
            && !event.is_empty()
            && event.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'))
}

/// The program and the rest of a command line as Ridge writes one: `& '…'`, `"…"` or bare.
fn split_program(command: &str) -> Option<(String, &str)> {
    if let Some(quoted) = command.strip_prefix("& '") {
        let mut program = String::new();
        let mut chars = quoted.char_indices().peekable();
        while let Some((i, c)) = chars.next() {
            if c != '\'' {
                program.push(c);
            } else if chars.next_if(|(_, next)| *next == '\'').is_some() {
                program.push('\'');
            } else {
                return Some((program, &quoted[i + 1..]));
            }
        }
        return None;
    }
    if let Some(quoted) = command.strip_prefix('"') {
        let end = quoted.find('"')?;
        return Some((quoted[..end].to_owned(), &quoted[end + 1..]));
    }
    let (program, rest) = command.split_once(' ')?;
    // A bare program holding shell syntax is a chain of the user's, not a path.
    (!needs_quoting(program)).then(|| (program.to_owned(), rest))
}

/// Whether a hook entry is one Ridge wrote: it runs ridge-notify's `hook` for this agent and nothing else. A user's own
/// wrapper or chain that merely mentions it is not.
fn is_ours(entry: &Value, agent: AgentId) -> bool {
    let Some(command) = entry.get("command").and_then(Value::as_str).map(str::trim) else {
        return false;
    };
    if let Some(args) = entry.get("args") {
        let words: Option<Vec<&str>> = args.as_array().and_then(|a| a.iter().map(Value::as_str).collect());
        return is_notify_program(command) && words.is_some_and(|words| is_hook_words(&words, agent));
    }
    split_program(command).is_some_and(|(program, rest)| {
        is_notify_program(&program) && is_hook_words(&rest.split_whitespace().collect::<Vec<_>>(), agent)
    })
}

/// The program one of Ridge's entries runs.
fn program_of(entry: &Value) -> Option<String> {
    let command = entry.get("command")?.as_str()?.trim();
    if entry.get("args").is_some() {
        return Some(command.to_owned());
    }
    split_program(command).map(|(program, _)| program)
}

const ANTIGRAVITY_GROUPS: [&str; 2] = ["ridge", "ridge-hooks"];

/// One of Ridge's entries as it stands in a file, to compare with what installing would write.
#[derive(PartialEq)]
struct Placed {
    event: String,
    /// The matcher of the group around the entry and whether it is switched off, where there is a group.
    group: Option<(Option<String>, bool)>,
    handler: Value,
}

/// Paths are not case sensitive.
fn comparable(mut handler: Value) -> Value {
    if let Some(command) = handler.get("command").and_then(Value::as_str) {
        let lower = command.to_lowercase();
        handler["command"] = Value::String(lower);
    }
    handler
}

fn placed_in(events: &Value, agent: AgentId, found: &mut Vec<Placed>) {
    let Some(events) = events.as_object() else { return };
    for (event, list) in events {
        for item in list.as_array().into_iter().flatten() {
            match item.get("hooks").and_then(Value::as_array) {
                Some(inner) => {
                    let group = (
                        item.get("matcher").and_then(Value::as_str).map(str::to_owned),
                        is_disabled(item),
                    );
                    found.extend(inner.iter().filter(|h| is_ours(h, agent)).map(|h| Placed {
                        event: event.clone(),
                        group: Some(group.clone()),
                        handler: comparable(h.clone()),
                    }));
                }
                None if is_ours(item, agent) => {
                    found.push(Placed { event: event.clone(), group: None, handler: comparable(item.clone()) })
                }
                None => {}
            }
        }
    }
}

fn wanted(fs: &dyn ConfigFs, exe: &Path, agent: AgentId, codex_approvals: bool) -> Vec<Placed> {
    events_for(agent, codex_approvals)
        .iter()
        .map(|spec| Placed {
            event: spec.event.to_owned(),
            group: is_grouped(agent, spec).then(|| (spec.matcher.map(str::to_owned), false)),
            handler: comparable(handler(fs, exe, agent, spec)),
        })
        .collect()
}

/// The same entries, whatever their order.
fn same_entries(found: &[Placed], mut wanted: Vec<Placed>) -> bool {
    found.len() == wanted.len()
        && found.iter().all(|entry| match wanted.iter().position(|w| w == entry) {
            Some(at) => {
                wanted.swap_remove(at);
                true
            }
            None => false,
        })
}

struct ConfigText {
    bom: bool,
    /// What is on disk; `None` when there is no file.
    original: Option<String>,
    root: CstRootNode,
}

impl ConfigText {
    fn read(fs: &dyn ConfigFs, path: &Path) -> Result<Self, HookError> {
        let original = if fs.exists(path) {
            Some(fs.read_to_string(path).map_err(|e| HookError::new(HookErrorCode::Read, e.to_string()))?)
        } else {
            None
        };
        let text = original.as_deref().unwrap_or("");
        let body = text.strip_prefix('\u{feff}').unwrap_or(text);
        let body = if body.trim().is_empty() { "{}\n" } else { body };
        // Comments and trailing commas are kept as they are; anything else that is not JSON is refused.
        let options = ParseOptions {
            allow_comments: true,
            allow_trailing_commas: true,
            allow_loose_object_property_names: false,
            allow_missing_commas: false,
            allow_single_quoted_strings: false,
            allow_hexadecimal_numbers: false,
            allow_unary_plus_numbers: false,
            allow_bare_decimal_point_numbers: false,
            allow_non_finite_numbers: false,
            allow_extended_string_escapes: false,
        };
        let root = CstRootNode::parse(body, &options).map_err(|e| HookError::new(HookErrorCode::InvalidJson, e.to_string()))?;
        let bom = text.starts_with('\u{feff}');
        let config = Self { bom, original, root };
        config.top()?;
        Ok(config)
    }

    fn value(&self) -> Value {
        self.root.to_serde_value().unwrap_or(Value::Null)
    }

    fn top(&self) -> Result<CstObject, HookError> {
        self.root
            .object_value_or_create()
            .ok_or_else(|| HookError::new(HookErrorCode::UnexpectedShape, "$"))
    }

    fn write(&self, fs: &dyn ConfigFs, path: &Path) -> Result<(), HookError> {
        let text = if self.bom { format!("\u{feff}{}", self.root) } else { self.root.to_string() };
        if self.original.as_deref() == Some(text.as_str()) {
            return Ok(());
        }
        fs.write_string(path, &text)
            .map_err(|e| HookError::new(HookErrorCode::Write, e.to_string()))
    }
}

fn child_object(parent: &CstObject, key: &str) -> Result<CstObject, HookError> {
    parent
        .object_value_or_create(key)
        .ok_or_else(|| HookError::new(HookErrorCode::UnexpectedShape, key))
}

fn child_array(parent: &CstObject, key: &str) -> Result<CstArray, HookError> {
    parent
        .array_value_or_create(key)
        .ok_or_else(|| HookError::new(HookErrorCode::UnexpectedShape, key))
}

fn remove_key(object: &CstObject, key: &str) {
    if let Some(prop) = object.get(key) {
        prop.remove();
    }
}

fn input(value: &Value) -> CstInputValue {
    match value {
        Value::Null => CstInputValue::Null,
        Value::Bool(b) => CstInputValue::Bool(*b),
        Value::Number(n) => CstInputValue::Number(n.to_string()),
        Value::String(s) => CstInputValue::String(s.clone()),
        Value::Array(a) => CstInputValue::Array(a.iter().map(input).collect()),
        Value::Object(o) => CstInputValue::Object(o.iter().map(|(k, v)| (k.clone(), input(v))).collect()),
    }
}

/// Takes Ridge's entries out of every event of `events`, along with the groups and events that leaves empty. What was
/// empty before stays. Returns whether anything was Ridge's.
fn strip(events: &CstObject, agent: AgentId) -> bool {
    let ours = |node: &CstNode| node.to_serde_value().is_some_and(|v| is_ours(&v, agent));
    let mut changed = false;
    for prop in events.properties() {
        let Some(list) = prop.value().and_then(|v| v.as_array()) else {
            continue;
        };
        let mut touched = false;
        for item in list.elements() {
            match item.as_object().and_then(|o| o.array_value("hooks")) {
                Some(inner) => {
                    let mine: Vec<CstNode> = inner.elements().into_iter().filter(|h| ours(h)).collect();
                    if mine.is_empty() {
                        continue;
                    }
                    touched = true;
                    mine.into_iter().for_each(CstNode::remove);
                    if inner.elements().is_empty() {
                        item.remove();
                    }
                }
                None if ours(&item) => {
                    touched = true;
                    item.remove();
                }
                None => {}
            }
        }
        if touched {
            changed = true;
            if list.elements().is_empty() {
                prop.remove();
            }
        }
    }
    changed
}

/// Adds Ridge's entries to `events`.
fn add(fs: &dyn ConfigFs, exe: &Path, agent: AgentId, codex_approvals: bool, events: &CstObject) -> Result<(), HookError> {
    for spec in events_for(agent, codex_approvals) {
        let entry = handler(fs, exe, agent, &spec);
        let item = match spec.matcher {
            _ if !is_grouped(agent, &spec) => entry,
            Some(matcher) => json!({ "matcher": matcher, "hooks": [entry] }),
            None => json!({ "hooks": [entry] }),
        };
        child_array(events, spec.event)?.append(input(&item));
    }
    Ok(())
}

fn is_disabled(group: &Value) -> bool {
    group.get("enabled").and_then(Value::as_bool) == Some(false)
}

/// A named hook group holding something besides Ridge's entries and its switch.
fn has_user_content(group: &Value) -> bool {
    let Some(group) = group.as_object() else { return true };
    group.iter().filter(|(key, _)| key.as_str() != "enabled").any(|(_, value)| {
        let Some(list) = value.as_array() else { return true };
        list.iter().any(|item| match item.get("hooks").and_then(Value::as_array) {
            Some(inner) => inner.is_empty() || !inner.iter().all(|h| is_ours(h, AgentId::Antigravity)),
            None => !is_ours(item, AgentId::Antigravity),
        })
    })
}

fn has_ours(group: &Value) -> bool {
    let mut found = Vec::new();
    placed_in(group, AgentId::Antigravity, &mut found);
    !found.is_empty()
}

struct Inspection {
    state: HookState,
    /// The user switched off the Antigravity group holding Ridge's hooks: start-up leaves it alone.
    disabled: bool,
    /// The programs Ridge's entries run, in lower case.
    programs: Vec<String>,
}

fn inspect(fs: &dyn ConfigFs, exe: &Path, agent: AgentId, codex_approvals: bool, root: &Value) -> Result<Inspection, HookError> {
    let mut found = Vec::new();
    let mut disabled = false;
    if agent == AgentId::Antigravity {
        for group in ANTIGRAVITY_GROUPS.iter().filter_map(|key| root.get(key)) {
            disabled |= is_disabled(group) && has_ours(group);
            placed_in(group, agent, &mut found);
        }
    } else if let Some(events) = root.get("hooks") {
        if !events.is_object() {
            return Err(HookError::new(HookErrorCode::UnexpectedShape, "hooks"));
        }
        placed_in(events, agent, &mut found);
    }
    let state = if found.is_empty() {
        HookState::NotInstalled
    } else if !disabled && same_entries(&found, wanted(fs, exe, agent, codex_approvals)) {
        HookState::Installed
    } else {
        HookState::NeedsUpdate
    };
    Ok(Inspection { state, disabled, programs: found.iter().filter_map(|p| program_of(&p.handler)).collect() })
}

fn status(agent: AgentId, path: Option<&Path>, result: Result<HookState, HookError>) -> AgentHookStatus {
    let (state, error) = match result {
        Ok(state) => (state, None),
        Err(error) => (HookState::Error, Some(error)),
    };
    AgentHookStatus {
        agent: agent.id().into(),
        name: agent.name().into(),
        config_path: path.map(|p| p.display().to_string()).unwrap_or_default(),
        state,
        error,
    }
}

fn config_of(fs: &dyn ConfigFs, agent: AgentId) -> Result<PathBuf, HookError> {
    agent
        .config_path(fs)
        .ok_or_else(|| HookError::new(HookErrorCode::NoHome, ""))
}

fn inspect_file(fs: &dyn ConfigFs, exe: &Path, agent: AgentId, codex_approvals: bool, path: &Path) -> Result<Inspection, HookError> {
    let config = ConfigText::read(fs, path)?;
    inspect(fs, exe, agent, codex_approvals, &config.value())
}

/// Inspects a single agent's config without mutating it.
pub fn status_for(fs: &dyn ConfigFs, exe: &Path, agent: AgentId, codex_approvals: bool) -> AgentHookStatus {
    match config_of(fs, agent) {
        Ok(path) => {
            let state = inspect_file(fs, exe, agent, codex_approvals, &path).map(|i| i.state);
            status(agent, Some(&path), state)
        }
        Err(error) => status(agent, None, Err(error)),
    }
}

pub fn install_agent(fs: &dyn ConfigFs, exe: &Path, agent: AgentId, codex_approvals: bool) -> Result<AgentHookStatus, HookError> {
    let path = config_of(fs, agent)?;
    let config = ConfigText::read(fs, &path)?;
    let value = config.value();
    if inspect(fs, exe, agent, codex_approvals, &value)?.state == HookState::Installed {
        return Ok(status_for(fs, exe, agent, codex_approvals));
    }
    let top = config.top()?;

    match agent {
        AgentId::Claude | AgentId::Codex | AgentId::Cursor => {
            if agent == AgentId::Cursor && top.get("version").is_none() {
                top.insert(0, "version", CstInputValue::Number("1".into()));
            }
            let events = child_object(&top, "hooks")?;
            strip(&events, agent);
            add(fs, exe, agent, codex_approvals, &events)?;
        }
        AgentId::Antigravity => {
            if value.get("ridge").is_some_and(|g| !g.is_object()) {
                return Err(HookError::new(HookErrorCode::UnexpectedShape, "ridge"));
            }
            // A group the user switched off keeps its switch and their entries; Ridge's go beside it.
            let beside = value.get("ridge").is_some_and(|g| is_disabled(g) && has_user_content(g));
            let target = if beside { "ridge-hooks" } else { "ridge" };
            if beside && value.get(target).is_some_and(|g| is_disabled(g) && has_user_content(g)) {
                return Err(HookError::new(HookErrorCode::DisabledGroup, target));
            }
            for key in ANTIGRAVITY_GROUPS {
                if let Some(group) = top.object_value(key) {
                    if strip(&group, agent) && group.properties().is_empty() && key != target {
                        remove_key(&top, key);
                    }
                }
            }
            let group = child_object(&top, target)?;
            if value.get(target).is_some_and(is_disabled) {
                remove_key(&group, "enabled");
            }
            add(fs, exe, agent, codex_approvals, &group)?;
        }
    }

    config.write(fs, &path)?;
    Ok(status_for(fs, exe, agent, codex_approvals))
}

pub fn uninstall_agent(fs: &dyn ConfigFs, exe: &Path, agent: AgentId) -> Result<AgentHookStatus, HookError> {
    let path = config_of(fs, agent)?;
    if !fs.exists(&path) {
        return Ok(status_for(fs, exe, agent, false));
    }
    let config = ConfigText::read(fs, &path)?;
    let top = config.top()?;
    let keys: &[&str] = if agent == AgentId::Antigravity { &ANTIGRAVITY_GROUPS } else { &["hooks"] };
    let mut changed = false;
    for key in keys {
        let Some(events) = top.object_value(key) else {
            continue;
        };
        if strip(&events, agent) {
            changed = true;
            if events.properties().is_empty() {
                remove_key(&top, key);
            }
        }
    }
    if changed {
        config.write(fs, &path)?;
    }
    Ok(status_for(fs, exe, agent, false))
}

pub fn status_all(fs: &dyn ConfigFs, exe: &Path, codex_approvals: bool) -> Vec<AgentHookStatus> {
    AgentId::ALL
        .iter()
        .map(|&agent| status_for(fs, exe, agent, codex_approvals))
        .collect()
}

/// Brings installed hooks up to date (a moved copy, an upgrade), and leaves the rest alone.
pub fn sync_paths(fs: &dyn ConfigFs, exe: &Path, codex_approvals: bool) -> Vec<AgentHookStatus> {
    AgentId::ALL
        .iter()
        .map(|&agent| {
            let current = status_for(fs, exe, agent, codex_approvals);
            if current.state != HookState::NeedsUpdate {
                return current;
            }
            let disabled = config_of(fs, agent)
                .and_then(|path| inspect_file(fs, exe, agent, codex_approvals, &path))
                .is_ok_and(|i| i.disabled);
            if disabled {
                return current;
            }
            install_agent(fs, exe, agent, codex_approvals).unwrap_or_else(|error| {
                status(agent, config_of(fs, agent).ok().as_deref(), Err(error))
            })
        })
        .collect()
}

/// Whether an agent's hooks run another copy of Ridge that is still there (a portable one, say): they are that copy's.
/// Hooks whose program is gone belong to no copy, and are removed like this one's.
fn runs_another_copy(fs: &dyn ConfigFs, exe: &Path, programs: &[String]) -> bool {
    !programs.is_empty()
        && programs.iter().all(|program| {
            let program = Path::new(program);
            fs.exists(program) && !fs.same_file(program, exe)
        })
}

/// The agents whose hooks an uninstall of this copy leaves alone.
fn agents_of_another_copy(fs: &dyn ConfigFs, exe: &Path) -> Vec<AgentId> {
    AgentId::ALL
        .into_iter()
        .filter(|&agent| {
            config_of(fs, agent)
                .and_then(|path| inspect_file(fs, exe, agent, false, &path))
                .is_ok_and(|i| runs_another_copy(fs, exe, &i.programs))
        })
        .collect()
}

fn uninstall_own(fs: &dyn ConfigFs, exe: &Path) {
    let others = agents_of_another_copy(fs, exe);
    for agent in AgentId::ALL.into_iter().filter(|agent| !others.contains(agent)) {
        let _ = uninstall_agent(fs, exe, agent);
    }
}

fn current_notify_exe() -> PathBuf {
    crate::portable::notify_exe().unwrap_or_else(|| PathBuf::from(crate::portable::NOTIFY_EXE))
}

fn parse_agent(agent: &str) -> Result<AgentId, HookError> {
    AgentId::parse(agent).ok_or_else(|| HookError::new(HookErrorCode::UnknownAgent, agent))
}

#[tauri::command]
pub fn hooks_installer_status(codex_approvals: bool) -> Vec<AgentHookStatus> {
    status_all(&RealConfigFs, &current_notify_exe(), codex_approvals)
}

#[tauri::command]
pub fn hooks_install(app: tauri::AppHandle, agent: String, codex_approvals: bool) -> Result<AgentHookStatus, HookError> {
    let exe = current_notify_exe();
    let res = install_agent(&RealConfigFs, &exe, parse_agent(&agent)?, codex_approvals)?;
    if let Some(dir) = resolve_app_data_dir(&app) {
        forget_agent(&RealConfigFs, &dir, parse_agent(&agent)?);
        let _ = app.emit(RESTORE_PROMPT_EVENT, &pending_restore_prompt(&RealConfigFs, &exe, &dir));
    }
    Ok(res)
}

#[tauri::command]
pub fn hooks_uninstall(app: tauri::AppHandle, agent: String) -> Result<AgentHookStatus, HookError> {
    let agent = parse_agent(&agent)?;
    let res = uninstall_agent(&RealConfigFs, &current_notify_exe(), agent)?;
    // Removed by the user: a restore still owed from an earlier uninstall must not bring them back.
    if let Some(dir) = resolve_app_data_dir(&app) {
        forget_agent(&RealConfigFs, &dir, agent);
    }
    Ok(res)
}

pub const LIFECYCLE_RECORD: &str = "hook-lifecycle.json";
pub const LIFECYCLE_DONE: &str = "hook-lifecycle.done";
pub const RESTORE_PROMPT_EVENT: &str = "hooks://restore-prompt";
const BUNDLE_ID: &str = "io.github.nu-therabbit.ridge";

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum HookLifecycleState {
    Pending,
    Uninstalled,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HookLifecycleRecord {
    pub state: HookLifecycleState,
    /// Pending: restored at the next start without asking. Uninstalled: restored only on the user's yes.
    pub agents: Vec<String>,
    /// While pending: agents of an earlier uninstall that finished and whose question is still open.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ask: Vec<String>,
    #[serde(default)]
    pub codex_approvals: bool,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HookRestorePrompt {
    pub agents: Vec<String>,
    pub codex_approvals: bool,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HookStartupResult {
    pub statuses: Vec<AgentHookStatus>,
    pub restored: Vec<String>,
    pub codex_approvals: bool,
    pub prompt: Option<HookRestorePrompt>,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HookRestoreAnswerResult {
    pub statuses: Vec<AgentHookStatus>,
    pub codex_approvals: bool,
}

pub fn installed_app_data_dir(fs: &dyn ConfigFs) -> Option<PathBuf> {
    fs.env_var("APPDATA").map(|p| PathBuf::from(p).join(BUNDLE_ID))
}

fn detect_installed_agents(fs: &dyn ConfigFs, exe: &Path) -> (Vec<AgentId>, bool) {
    let mut agents = Vec::new();
    let mut codex_approvals = false;
    for &agent in &AgentId::ALL {
        let Ok(path) = config_of(fs, agent) else { continue };
        let Ok(insp) = inspect_file(fs, exe, agent, false, &path) else { continue };
        if insp.disabled || runs_another_copy(fs, exe, &insp.programs) {
            continue;
        }
        if matches!(insp.state, HookState::Installed | HookState::NeedsUpdate) {
            agents.push(agent);
            if agent == AgentId::Codex {
                if let Ok(cfg) = ConfigText::read(fs, &path) {
                    if let Some(hooks) = cfg.value().get("hooks").and_then(Value::as_object) {
                        if hooks
                            .get("PermissionRequest")
                            .and_then(Value::as_array)
                            .is_some_and(|arr| {
                                arr.iter().any(|g| {
                                    g.get("hooks").and_then(Value::as_array).is_some_and(|inner| {
                                        inner.iter().any(|h| is_ours(h, AgentId::Codex))
                                    })
                                })
                            })
                        {
                            codex_approvals = true;
                        }
                    }
                }
            }
        }
    }
    (agents, codex_approvals)
}

/// Known agents only, each once, in the fixed order.
fn in_order(ids: &[String]) -> Vec<String> {
    let parsed: Vec<AgentId> = ids.iter().filter_map(|s| AgentId::parse(s)).collect();
    AgentId::ALL.iter().filter(|a| parsed.contains(a)).map(|a| a.id().to_owned()).collect()
}

pub fn read_lifecycle_record(fs: &dyn ConfigFs, data_dir: &Path) -> Option<HookLifecycleRecord> {
    let raw = fs.read_to_string(&data_dir.join(LIFECYCLE_RECORD)).ok()?;
    let mut rec: HookLifecycleRecord = serde_json::from_str(raw.trim()).ok()?;
    if fs.exists(&data_dir.join(LIFECYCLE_DONE)) {
        rec.state = HookLifecycleState::Uninstalled;
    }
    if rec.state == HookLifecycleState::Uninstalled {
        let ask = std::mem::take(&mut rec.ask);
        rec.agents.extend(ask);
    }
    rec.agents = in_order(&rec.agents);
    rec.ask = in_order(&rec.ask);
    rec.ask.retain(|id| !rec.agents.contains(id));
    (!rec.agents.is_empty() || !rec.ask.is_empty()).then_some(rec)
}

/// Writes what is still owed, or removes the record when nothing is.
fn keep_lifecycle_record(fs: &dyn ConfigFs, data_dir: &Path, mut rec: HookLifecycleRecord) {
    if rec.agents.is_empty() {
        rec.state = HookLifecycleState::Uninstalled;
        rec.agents = std::mem::take(&mut rec.ask);
    }
    if rec.agents.is_empty() {
        return clear_lifecycle_record(fs, data_dir);
    }
    if let Ok(json) = serde_json::to_string_pretty(&rec) {
        // The mark goes last: a stop in between leaves a record that asks, not one that restores unasked.
        if fs.write_string(&data_dir.join(LIFECYCLE_RECORD), &json).is_ok() {
            let _ = fs.remove_file(&data_dir.join(LIFECYCLE_DONE));
        }
    }
}

/// The user set this agent's hooks themself: nothing is owed for it any more.
fn forget_agent(fs: &dyn ConfigFs, data_dir: &Path, agent: AgentId) {
    let Some(mut rec) = read_lifecycle_record(fs, data_dir) else { return };
    rec.agents.retain(|id| id != agent.id());
    rec.ask.retain(|id| id != agent.id());
    keep_lifecycle_record(fs, data_dir, rec);
}

/// Installs the agents' hooks: those that came back, and those that could not (a config that can't be read or written).
fn restore_agents(fs: &dyn ConfigFs, exe: &Path, agents: &[String], codex_approvals: bool) -> (Vec<String>, Vec<String>) {
    agents.iter().cloned().partition(|id| {
        AgentId::parse(id).is_some_and(|agent| install_agent(fs, exe, agent, codex_approvals).is_ok())
    })
}

pub fn clear_lifecycle_record(fs: &dyn ConfigFs, data_dir: &Path) {
    let _ = fs.remove_file(&data_dir.join(LIFECYCLE_RECORD));
    let _ = fs.remove_file(&data_dir.join(LIFECYCLE_DONE));
}

#[allow(dead_code)]
pub fn mark_uninstall_finished(fs: &dyn ConfigFs, data_dir: &Path) {
    if fs.exists(&data_dir.join(LIFECYCLE_RECORD)) {
        let _ = fs.write_string(&data_dir.join(LIFECYCLE_DONE), "uninstalled");
    }
}

pub fn uninstall_for_installer(fs: &dyn ConfigFs, exe: &Path, data_dir: &Path) {
    let prior = read_lifecycle_record(fs, data_dir);
    let (found_now, codex_now) = detect_installed_agents(fs, exe);
    let codex_approvals = if found_now.contains(&AgentId::Codex) {
        codex_now
    } else {
        prior.as_ref().is_some_and(|r| r.codex_approvals)
    };
    let mut agents: Vec<String> = found_now.iter().map(|a| a.id().to_owned()).collect();
    let mut ask = Vec::new();
    if let Some(prior) = prior {
        match prior.state {
            HookLifecycleState::Pending => {
                agents.extend(prior.agents);
                ask = prior.ask;
            }
            // Not answered yet: this uninstall being cancelled is no answer.
            HookLifecycleState::Uninstalled => ask = prior.agents,
        }
    }
    let agents = in_order(&agents);
    ask.retain(|id| !agents.contains(id));
    // Written before the hooks go, so an uninstall that stops in between still brings them back.
    if !agents.is_empty() || !ask.is_empty() {
        let rec = HookLifecycleRecord { state: HookLifecycleState::Pending, agents, ask, codex_approvals };
        keep_lifecycle_record(fs, data_dir, rec);
    }
    uninstall_own(fs, exe);
}

/// At start: hooks a cancelled or failed uninstall took come back at once, those of a finished one are asked about, and
/// what could not be restored stays owed for the next start.
pub fn startup_lifecycle(fs: &dyn ConfigFs, exe: &Path, data_dir: &Path, codex_approvals: bool) -> HookStartupResult {
    let mut restored = Vec::new();
    let mut codex = codex_approvals;
    if let Some(mut rec) = read_lifecycle_record(fs, data_dir) {
        if rec.state == HookLifecycleState::Pending {
            codex |= rec.codex_approvals && rec.agents.iter().any(|id| id == AgentId::Codex.id());
            (restored, rec.agents) = restore_agents(fs, exe, &rec.agents, codex);
        }
        keep_lifecycle_record(fs, data_dir, rec);
    }
    let statuses = sync_paths(fs, exe, codex);
    let prompt = pending_restore_prompt(fs, exe, data_dir);
    if let Some(mut rec) = read_lifecycle_record(fs, data_dir) {
        // An agent that has its hooks again needs no question; one whose config can't be read now keeps its own.
        let asked = asked_of(&mut rec);
        let before = asked.len();
        asked.retain(|id| {
            AgentId::parse(id).is_some_and(|a| matches!(status_for(fs, exe, a, codex).state, HookState::NotInstalled | HookState::Error))
        });
        if asked.len() != before {
            keep_lifecycle_record(fs, data_dir, rec);
        }
    }
    HookStartupResult { statuses, restored, codex_approvals: codex, prompt }
}

/// The agents whose hooks come back only on the user's yes.
fn asked_of(rec: &mut HookLifecycleRecord) -> &mut Vec<String> {
    match rec.state {
        HookLifecycleState::Pending => &mut rec.ask,
        HookLifecycleState::Uninstalled => &mut rec.agents,
    }
}

pub fn pending_restore_prompt(fs: &dyn ConfigFs, exe: &Path, data_dir: &Path) -> Option<HookRestorePrompt> {
    let mut rec = read_lifecycle_record(fs, data_dir)?;
    let asked = std::mem::take(asked_of(&mut rec));
    let remaining: Vec<String> = asked
        .into_iter()
        .filter(|id| AgentId::parse(id).is_some_and(|a| status_for(fs, exe, a, false).state == HookState::NotInstalled))
        .collect();
    (!remaining.is_empty()).then_some(HookRestorePrompt { agents: remaining, codex_approvals: rec.codex_approvals })
}

pub fn answer_restore_prompt(
    fs: &dyn ConfigFs,
    exe: &Path,
    data_dir: &Path,
    restore: bool,
    codex_approvals: bool,
) -> HookRestoreAnswerResult {
    let mut codex = codex_approvals;
    if let Some(mut rec) = read_lifecycle_record(fs, data_dir) {
        // The answer is about the agents the prompt named; one whose config can't be read now is asked about later.
        let (later, asked): (Vec<_>, Vec<_>) = std::mem::take(asked_of(&mut rec))
            .into_iter()
            .partition(|id| AgentId::parse(id).is_some_and(|a| status_for(fs, exe, a, codex).state == HookState::Error));
        let owed = if rec.state == HookLifecycleState::Pending { std::mem::take(&mut rec.agents) } else { Vec::new() };
        rec = HookLifecycleRecord { state: HookLifecycleState::Pending, agents: owed, ask: later, ..rec };
        if restore {
            codex |= rec.codex_approvals && asked.iter().any(|id| id == AgentId::Codex.id());
            // The user said yes: one that fails now is tried again at the next start without another question.
            let (_, failed) = restore_agents(fs, exe, &asked, codex);
            rec.agents.extend(failed);
        }
        keep_lifecycle_record(fs, data_dir, rec);
    }
    HookRestoreAnswerResult { statuses: status_all(fs, exe, codex), codex_approvals: codex }
}

#[cfg(windows)]
pub fn uninstall_for_installer_now() {
    let exe = current_notify_exe();
    if let Some(dir) = installed_app_data_dir(&RealConfigFs) {
        uninstall_for_installer(&RealConfigFs, &exe, &dir);
    } else {
        uninstall_own(&RealConfigFs, &exe);
    }
}

fn resolve_app_data_dir(app: &tauri::AppHandle) -> Option<PathBuf> {
    crate::portable::app_data_dir(app)
        .ok()
        .or_else(|| installed_app_data_dir(&RealConfigFs))
}

#[tauri::command]
pub fn hooks_sync_paths(app: tauri::AppHandle, codex_approvals: bool) -> HookStartupResult {
    let exe = current_notify_exe();
    let res = match resolve_app_data_dir(&app) {
        Some(dir) => startup_lifecycle(&RealConfigFs, &exe, &dir, codex_approvals),
        None => HookStartupResult {
            statuses: sync_paths(&RealConfigFs, &exe, codex_approvals),
            restored: Vec::new(),
            codex_approvals,
            prompt: None,
        },
    };
    let _ = app.emit(RESTORE_PROMPT_EVENT, &res.prompt);
    res
}

#[tauri::command]
pub fn hooks_restore_prompt(app: tauri::AppHandle) -> Option<HookRestorePrompt> {
    let dir = resolve_app_data_dir(&app)?;
    pending_restore_prompt(&RealConfigFs, &current_notify_exe(), &dir)
}

#[tauri::command]
pub fn hooks_restore_answer(app: tauri::AppHandle, restore: bool, codex_approvals: bool) -> HookRestoreAnswerResult {
    let exe = current_notify_exe();
    let res = if let Some(dir) = resolve_app_data_dir(&app) {
        answer_restore_prompt(&RealConfigFs, &exe, &dir, restore, codex_approvals)
    } else {
        HookRestoreAnswerResult {
            statuses: status_all(&RealConfigFs, &exe, codex_approvals),
            codex_approvals,
        }
    };
    let _ = app.emit(RESTORE_PROMPT_EVENT, Option::<HookRestorePrompt>::None);
    res
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    struct FakeFs {
        env: BTreeMap<String, String>,
        files: RefCell<BTreeMap<PathBuf, String>>,
        short: Option<PathBuf>,
    }

    impl FakeFs {
        fn new() -> Self {
            Self { env: BTreeMap::new(), files: RefCell::new(BTreeMap::new()), short: None }
        }

        fn put(&self, agent: AgentId, text: &str) {
            let path = agent.config_path(self).unwrap();
            self.files.borrow_mut().insert(path, text.to_owned());
        }

        fn text(&self, agent: AgentId) -> String {
            self.files.borrow()[&agent.config_path(self).unwrap()].clone()
        }

        fn json(&self, agent: AgentId) -> Value {
            serde_json::from_str(self.text(agent).trim_start_matches('\u{feff}')).unwrap()
        }
    }

    impl ConfigFs for FakeFs {
        fn read_to_string(&self, path: &Path) -> io::Result<String> {
            self.files.borrow().get(path).cloned().ok_or_else(|| io::ErrorKind::NotFound.into())
        }

        fn write_string(&self, path: &Path, content: &str) -> io::Result<()> {
            self.files.borrow_mut().insert(path.to_path_buf(), content.to_owned());
            Ok(())
        }

        fn remove_file(&self, path: &Path) -> io::Result<()> {
            self.files.borrow_mut().remove(path);
            Ok(())
        }

        fn exists(&self, path: &Path) -> bool {
            self.files.borrow().keys().any(|p| self.same_file(p, path)) // as on Windows, whatever the case
        }

        fn env_var(&self, name: &str) -> Option<String> {
            self.env.get(name).cloned()
        }

        fn home_dir(&self) -> Option<PathBuf> {
            Some(PathBuf::from(r"C:\Users\Tester"))
        }

        fn short_path(&self, _dir: &Path) -> Option<PathBuf> {
            self.short.clone()
        }
    }

    const EXE: &str = r"C:\Apps\Ridge\ridge-notify.exe";
    const MOVED: &str = r"D:\Portable\Ridge\ridge-notify.exe";

    #[test]
    fn install_then_remove_gives_back_the_file_as_it_was() {
        let user = "{\n    \"permissions\": { \"allow\": [\"Bash(ls)\", \"Read\"] },\n    // chosen by hand\n    \"model\": \"opus\",\n    \"hooks\": {\n        \"PreCompact\": [],\n        \"Stop\": [\n            { \"hooks\": [{ \"type\": \"command\", \"command\": \"echo user\" }] }\n        ]\n    }\n}\n";
        for text in [user.to_owned(), user.replace('\n', "\r\n"), format!("\u{feff}{user}")] {
            let fs = FakeFs::new();
            fs.put(AgentId::Claude, &text);
            let installed = install_agent(&fs, Path::new(EXE), AgentId::Claude, false).unwrap();
            assert_eq!(installed.state, HookState::Installed);
            let with_hooks = fs.text(AgentId::Claude);
            assert!(with_hooks.contains("{ \"allow\": [\"Bash(ls)\", \"Read\"] }"), "{with_hooks}");
            assert!(with_hooks.contains("// chosen by hand"), "{with_hooks}");
            let crlf = if text.contains("\r\n") { with_hooks.matches('\n').count() } else { 0 };
            assert_eq!(with_hooks.matches("\r\n").count(), crlf);
            uninstall_agent(&fs, Path::new(EXE), AgentId::Claude).unwrap();
            assert_eq!(fs.text(AgentId::Claude), text);
        }
    }

    #[test]
    fn a_config_ridge_would_have_to_overwrite_is_refused_and_left_alone() {
        for (agent, text) in [
            (AgentId::Claude, "{\n  \"hooks\": [\"user data\"]\n}\n"),
            (AgentId::Claude, "{\n  \"hooks\": { \"Stop\": \"user data\" }\n}\n"),
            (AgentId::Cursor, "{\n  \"version\": 1,\n  \"hooks\": \"user data\"\n}\n"),
            (AgentId::Antigravity, "{\n  \"ridge\": \"user data\"\n}\n"),
            (AgentId::Codex, "[1]\n"),
            (AgentId::Codex, "{broken json"),
        ] {
            let fs = FakeFs::new();
            fs.put(agent, text);
            assert!(install_agent(&fs, Path::new(EXE), agent, false).is_err(), "{text}");
            assert_eq!(fs.text(agent), text);
        }
    }

    #[test]
    fn each_agent_gets_entries_its_own_shell_can_run() {
        let exe = Path::new(r"C:\Program Files\O'Malley\ridge-notify.exe");
        let mut fs = FakeFs::new();
        for agent in AgentId::ALL {
            assert_eq!(install_agent(&fs, exe, agent, true).unwrap().state, HookState::Installed, "{agent:?}");
        }
        // Claude Code runs the program itself: no shell to quote for.
        let claude = fs.json(AgentId::Claude);
        let stop = &claude["hooks"]["Stop"][0]["hooks"][0];
        assert_eq!(stop["command"], exe.display().to_string());
        assert_eq!(stop["args"], json!(["hook", "claude-code", "-e", "Stop"]));
        assert!(stop.get("async").is_none());
        assert_eq!(claude["hooks"]["PermissionRequest"][0]["hooks"][0]["timeout"], 1800);
        assert!(claude["hooks"]["PermissionRequest"][0]["hooks"][0].get("async").is_none());

        let codex = fs.json(AgentId::Codex);
        assert_eq!(
            codex["hooks"]["Stop"][0]["hooks"][0]["command"],
            r"& 'C:\Program Files\O''Malley\ridge-notify.exe' hook codex -e Stop"
        );
        assert!(codex["hooks"]["SessionEnd"][0]["hooks"][0].get("async").is_none());

        let cursor = fs.json(AgentId::Cursor);
        assert_eq!(cursor["version"], 1);
        assert_eq!(cursor["hooks"]["stop"][0]["timeout"], 10);
        assert!(cursor["hooks"]["stop"][0]["command"].as_str().unwrap().starts_with("& '"));

        let antigravity = fs.json(AgentId::Antigravity);
        assert_eq!(
            antigravity["ridge"]["Stop"][0]["command"],
            "\"C:\\Program Files\\O'Malley\\ridge-notify.exe\" hook antigravity -e Stop"
        );
        assert_eq!(antigravity["ridge"]["PreToolUse"][0]["matcher"], "ask_question");

        // Where the folder has a short name, cmd is given it, and the entry is still known as Ridge's.
        fs.short = Some(PathBuf::from(r"C:\PROGRA~1\OMALLE~1"));
        assert_eq!(status_for(&fs, exe, AgentId::Antigravity, false).state, HookState::NeedsUpdate);
        install_agent(&fs, exe, AgentId::Antigravity, false).unwrap();
        assert_eq!(
            fs.json(AgentId::Antigravity)["ridge"]["Stop"][0]["command"],
            r"C:\PROGRA~1\OMALLE~1\ridge-notify.exe hook antigravity -e Stop"
        );
        for agent in AgentId::ALL {
            uninstall_agent(&fs, exe, agent).unwrap();
            assert_eq!(status_for(&fs, exe, agent, false).state, HookState::NotInstalled, "{agent:?}");
        }
    }

    #[test]
    fn state_hooks_are_synchronous_and_old_async_entries_are_updated() {
        let fs = FakeFs::new();
        let exe = Path::new(EXE);
        for agent in [AgentId::Claude, AgentId::Codex] {
            install_agent(&fs, exe, agent, true).unwrap();
            let mut value = fs.json(agent);
            for event in value["hooks"].as_object().unwrap().values() {
                for group in event.as_array().unwrap() {
                    for handler in group["hooks"].as_array().unwrap() {
                        assert!(handler.get("async").is_none());
                    }
                }
            }
            value["hooks"]["PostToolUse"][0]["hooks"][0]["async"] = json!(true);
            fs.put(agent, &value.to_string());
            assert_eq!(status_for(&fs, exe, agent, true).state, HookState::NeedsUpdate);
            sync_paths(&fs, exe, true);
            assert_eq!(status_for(&fs, exe, agent, true).state, HookState::Installed);
            assert!(fs.json(agent)["hooks"]["PostToolUse"][0]["hooks"][0].get("async").is_none());
        }
    }

    #[test]
    fn writing_a_config_preserves_an_existing_sibling_file() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("settings.json");
        let sibling = dir.path().join("settings.tmp");
        std::fs::write(&config, "{}").unwrap();
        std::fs::write(&sibling, "user data").unwrap();

        RealConfigFs.write_string(&config, r#"{"hooks":{}}"#).unwrap();

        assert_eq!(std::fs::read_to_string(config).unwrap(), r#"{"hooks":{}}"#);
        assert_eq!(std::fs::read_to_string(sibling).unwrap(), "user data");
    }

    #[test]
    fn a_moved_copy_needs_an_update_and_gets_one_without_duplicates() {
        let fs = FakeFs::new();
        fs.put(AgentId::Cursor, "{\n  \"version\": 1,\n  \"hooks\": {\n    \"stop\": [{ \"command\": \"echo user\" }]\n  }\n}\n");
        for agent in AgentId::ALL {
            install_agent(&fs, Path::new(EXE), agent, false).unwrap();
        }
        let same: Vec<String> = AgentId::ALL.iter().map(|&a| fs.text(a)).collect();
        sync_paths(&fs, Path::new(EXE), false);
        assert_eq!(AgentId::ALL.iter().map(|&a| fs.text(a)).collect::<Vec<_>>(), same);

        assert!(status_all(&fs, Path::new(MOVED), false).iter().all(|s| s.state == HookState::NeedsUpdate));
        assert!(sync_paths(&fs, Path::new(MOVED), false).iter().all(|s| s.state == HookState::Installed));
        assert_eq!(fs.json(AgentId::Claude)["hooks"]["Stop"].as_array().unwrap().len(), 1);
        assert_eq!(fs.json(AgentId::Cursor)["hooks"]["stop"].as_array().unwrap().len(), 2);
        uninstall_own(&fs, Path::new(MOVED));
        assert!(status_all(&fs, Path::new(MOVED), false).iter().all(|s| s.state == HookState::NotInstalled));
        assert!(fs.text(AgentId::Cursor).contains("\"echo user\""));
    }

    #[test]
    fn codex_approvals_switch_controls_permission_request() {
        let mut fs = FakeFs::new();
        fs.env.insert("CODEX_HOME".into(), r"C:\Custom\Codex".into());
        let exe = Path::new(EXE);
        assert_eq!(AgentId::Codex.config_path(&fs).unwrap(), PathBuf::from(r"C:\Custom\Codex\hooks.json"));

        install_agent(&fs, exe, AgentId::Codex, false).unwrap();
        assert!(fs.json(AgentId::Codex)["hooks"].get("PermissionRequest").is_none());
        install_agent(&fs, exe, AgentId::Codex, true).unwrap();
        assert_eq!(fs.json(AgentId::Codex)["hooks"]["PermissionRequest"][0]["hooks"][0]["timeout"], 1800);
        assert_eq!(status_for(&fs, exe, AgentId::Codex, false).state, HookState::NeedsUpdate);
        install_agent(&fs, exe, AgentId::Codex, false).unwrap();
        assert!(fs.json(AgentId::Codex)["hooks"].get("PermissionRequest").is_none());
    }

    #[test]
    fn a_users_own_commands_that_mention_ridge_notify_are_never_removed() {
        let fs = FakeFs::new();
        let text = json!({ "hooks": { "Stop": [{ "hooks": [
            { "type": "command", "command": "echo ridge-notify hook claude-code -e Stop" },
            { "type": "command", "command": r#"my.cmd && "C:\Tools\ridge-notify.exe" hook claude-code -e Stop"# },
            { "type": "command", "command": r"my.cmd&&C:\Tools\ridge-notify.exe hook claude-code -e Stop" },
            { "type": "command", "command": r#""C:\Tools\ridge-notify.exe" hook claude-code -e Stop && my.cmd"# },
            { "type": "command", "command": r"C:\Tools\ridge-notify.exe", "args": ["run", "build"] }
        ] }] } })
        .to_string();
        fs.put(AgentId::Claude, &text);
        assert_eq!(status_for(&fs, Path::new(EXE), AgentId::Claude, false).state, HookState::NotInstalled);
        uninstall_agent(&fs, Path::new(EXE), AgentId::Claude).unwrap();
        assert_eq!(fs.text(AgentId::Claude), text);
    }

    #[test]
    fn antigravity_legacy_shape_is_replaced_by_flat_pre_invocation() {
        let fs = FakeFs::new();
        let old = |event: &str| json!([{ "hooks": [{ "type": "command", "command": format!("\"{EXE}\" hook antigravity -e {event}"), "timeout": 10 }] }]);
        fs.put(
            AgentId::Antigravity,
            &json!({ "ridge": { "UserPromptSubmit": old("UserPromptSubmit"), "Stop": old("Stop") } }).to_string(),
        );
        let exe = Path::new(EXE);
        assert_eq!(status_for(&fs, exe, AgentId::Antigravity, false).state, HookState::NeedsUpdate);
        assert_eq!(install_agent(&fs, exe, AgentId::Antigravity, false).unwrap().state, HookState::Installed);
        let value = fs.json(AgentId::Antigravity);
        assert!(value["ridge"].get("UserPromptSubmit").is_none());
        assert!(value["ridge"]["PreInvocation"][0]["command"].is_string());
        assert!(value["ridge"]["Stop"][0].get("hooks").is_none());
    }

    #[test]
    fn antigravity_preserves_a_group_the_user_switched_off() {
        let exe = Path::new(EXE);
        let ridge_stop = format!("{EXE} hook antigravity -e Stop");
        // Their entry only: Ridge goes beside it.
        let fs = FakeFs::new();
        fs.put(AgentId::Antigravity, r#"{ "ridge": { "enabled": false, "Stop": [{ "type": "command", "command": "echo mine" }] } }"#);
        sync_paths(&fs, exe, false);
        assert!(fs.json(AgentId::Antigravity).get("ridge-hooks").is_none());
        assert_eq!(install_agent(&fs, exe, AgentId::Antigravity, false).unwrap().state, HookState::Installed);
        let value = fs.json(AgentId::Antigravity);
        assert_eq!(value["ridge"]["enabled"], false);
        assert_eq!(value["ridge"]["Stop"].as_array().unwrap().len(), 1);
        assert!(value["ridge-hooks"]["SessionStart"][0]["command"].is_string());
        uninstall_agent(&fs, exe, AgentId::Antigravity).unwrap();
        assert!(fs.json(AgentId::Antigravity).get("ridge-hooks").is_none());
        assert_eq!(fs.json(AgentId::Antigravity)["ridge"]["Stop"][0]["command"], "echo mine");

        // Both: start-up leaves it off; installing moves Ridge's out.
        fs.put(
            AgentId::Antigravity,
            &json!({ "ridge": { "enabled": false, "Stop": [{ "type": "command", "command": "echo mine" }, { "type": "command", "command": ridge_stop }] } })
                .to_string(),
        );
        assert_eq!(status_for(&fs, exe, AgentId::Antigravity, false).state, HookState::NeedsUpdate);
        sync_paths(&fs, exe, false);
        assert!(fs.json(AgentId::Antigravity).get("ridge-hooks").is_none());
        assert_eq!(install_agent(&fs, exe, AgentId::Antigravity, false).unwrap().state, HookState::Installed);
        assert_eq!(fs.json(AgentId::Antigravity)["ridge"]["Stop"].as_array().unwrap().len(), 1);

        // Only Ridge's: start-up leaves it off; installing switches it on.
        fs.put(AgentId::Antigravity, &json!({ "ridge": { "enabled": false, "Stop": [{ "type": "command", "command": ridge_stop }] } }).to_string());
        sync_paths(&fs, exe, false);
        assert_eq!(fs.json(AgentId::Antigravity)["ridge"]["enabled"], false);
        assert_eq!(install_agent(&fs, exe, AgentId::Antigravity, false).unwrap().state, HookState::Installed);
        assert!(fs.json(AgentId::Antigravity)["ridge"].get("enabled").is_none());
    }

    #[test]
    fn upgrade_and_uninstall_lifecycle_covers_all_nine_spec_cases() {
        let data_dir = PathBuf::from(r"C:\Users\Tester\AppData\Roaming\io.github.nu-therabbit.ridge");
        let exe_v1 = Path::new(r"C:\Program Files\Ridge\v1\ridge-notify.exe");
        let exe_v2 = Path::new(r"C:\Program Files\Ridge\v2\ridge-notify.exe");

        // Case 1 & 2: In-app update / new installer over old version skips uninstall -> hooks stay, path updates at start.
        let fs = FakeFs::new();
        install_agent(&fs, exe_v1, AgentId::Claude, false).unwrap();
        let res = startup_lifecycle(&fs, exe_v2, &data_dir, false);
        assert!(res.prompt.is_none());
        assert_eq!(status_for(&fs, exe_v2, AgentId::Claude, false).state, HookState::Installed);

        // Case 3 & 8: Upgrade removing old version first / Uninstall then reinstall with app data kept ->
        // pre-uninstall + post-uninstall -> asks once; Yes restores, No leaves removed, record cleared.
        let fs = FakeFs::new();
        install_agent(&fs, exe_v1, AgentId::Claude, false).unwrap();
        install_agent(&fs, exe_v1, AgentId::Codex, true).unwrap();
        uninstall_for_installer(&fs, exe_v1, &data_dir);
        assert_eq!(status_for(&fs, exe_v1, AgentId::Claude, false).state, HookState::NotInstalled);
        assert_eq!(status_for(&fs, exe_v1, AgentId::Codex, true).state, HookState::NotInstalled);
        mark_uninstall_finished(&fs, &data_dir);

        let st_yes = startup_lifecycle(&fs, exe_v2, &data_dir, false);
        let prompt = st_yes.prompt.expect("should ask once after uninstall with app data kept");
        assert_eq!(prompt.agents, vec!["claude", "codex"]);
        assert!(prompt.codex_approvals);
        assert!(pending_restore_prompt(&fs, exe_v2, &data_dir).is_some());
        let after_yes = answer_restore_prompt(&fs, exe_v2, &data_dir, true, false);
        assert!(after_yes.codex_approvals);
        assert_eq!(after_yes.statuses.iter().find(|s| s.agent == "claude").unwrap().state, HookState::Installed);
        assert_eq!(after_yes.statuses.iter().find(|s| s.agent == "codex").unwrap().state, HookState::Installed);
        assert!(fs.json(AgentId::Codex)["hooks"].get("PermissionRequest").is_some());
        assert!(read_lifecycle_record(&fs, &data_dir).is_none());

        // Answering No leaves hooks removed and clears the record so it does not ask again.
        uninstall_for_installer(&fs, exe_v2, &data_dir);
        mark_uninstall_finished(&fs, &data_dir);
        assert!(startup_lifecycle(&fs, exe_v2, &data_dir, false).prompt.is_some());
        let after_no = answer_restore_prompt(&fs, exe_v2, &data_dir, false, false);
        assert!(after_no.statuses.iter().all(|s| s.state == HookState::NotInstalled));
        assert!(read_lifecycle_record(&fs, &data_dir).is_none());
        assert!(startup_lifecycle(&fs, exe_v2, &data_dir, false).prompt.is_none());

        // Case 4: Real uninstall with app data deleted -> user hooks kept, record deleted, post-uninstall does not recreate.
        let fs = FakeFs::new();
        fs.put(AgentId::Claude, r#"{ "hooks": { "Stop": [{ "hooks": [{ "type": "command", "command": "echo keep" }] }] } }"#);
        install_agent(&fs, exe_v1, AgentId::Claude, false).unwrap();
        uninstall_for_installer(&fs, exe_v1, &data_dir);
        assert!(fs.text(AgentId::Claude).contains("echo keep"));
        assert_eq!(status_for(&fs, exe_v1, AgentId::Claude, false).state, HookState::NotInstalled);
        clear_lifecycle_record(&fs, &data_dir); // simulates DeleteAppData removing $APPDATA\BUNDLEID
        mark_uninstall_finished(&fs, &data_dir);
        assert!(read_lifecycle_record(&fs, &data_dir).is_none());

        // Case 5 & 7 (pending): Cancelled uninstall / failed upgrade before removal finished -> auto-restores at start,
        // preserving Codex PermissionRequest even when called with codex_approvals = false, and skipping disabled Antigravity groups.
        let fs = FakeFs::new();
        install_agent(&fs, exe_v1, AgentId::Claude, false).unwrap();
        install_agent(&fs, exe_v1, AgentId::Codex, true).unwrap();
        install_agent(&fs, exe_v1, AgentId::Cursor, false).unwrap();
        let ridge_ag_stop = format!("\"{}\" hook antigravity -e Stop", exe_v1.display());
        fs.put(
            AgentId::Antigravity,
            &json!({ "ridge": { "enabled": false, "Stop": [{ "type": "command", "command": ridge_ag_stop }] } }).to_string(),
        );
        uninstall_for_installer(&fs, exe_v1, &data_dir);
        let res5 = startup_lifecycle(&fs, exe_v1, &data_dir, false);
        assert_eq!(res5.restored, vec!["claude", "codex", "cursor"]);
        assert!(res5.codex_approvals);
        assert!(res5.prompt.is_none());
        assert_eq!(status_for(&fs, exe_v1, AgentId::Claude, false).state, HookState::Installed);
        assert_eq!(status_for(&fs, exe_v1, AgentId::Codex, true).state, HookState::Installed);
        assert!(fs.json(AgentId::Codex)["hooks"].get("PermissionRequest").is_some());
        assert_eq!(status_for(&fs, exe_v1, AgentId::Cursor, false).state, HookState::Installed);
        assert_eq!(status_for(&fs, exe_v1, AgentId::Antigravity, false).state, HookState::NotInstalled);
        assert!(read_lifecycle_record(&fs, &data_dir).is_none());

        // Case 6: Cancelled uninstall followed by second uninstall before Ridge starts -> merges, never overwrites with empty.
        let fs = FakeFs::new();
        install_agent(&fs, exe_v1, AgentId::Claude, false).unwrap();
        install_agent(&fs, exe_v1, AgentId::Antigravity, false).unwrap();
        uninstall_for_installer(&fs, exe_v1, &data_dir);
        uninstall_for_installer(&fs, exe_v1, &data_dir); // second run finds 0 hooks now, must keep Claude + Antigravity!
        let rec6 = read_lifecycle_record(&fs, &data_dir).unwrap();
        assert_eq!(rec6.agents, vec!["claude", "antigravity"]);
        let res6 = startup_lifecycle(&fs, exe_v1, &data_dir, false);
        assert_eq!(res6.restored, vec!["claude", "antigravity"]);

        // Case 9: Portable folder moved -> path updated in place without duplicates or prompt.
        let fs = FakeFs::new();
        let port_v1 = Path::new(r"D:\Portable\Old\ridge-notify.exe");
        let port_v2 = Path::new(r"D:\Portable\New\ridge-notify.exe");
        install_agent(&fs, port_v1, AgentId::Claude, false).unwrap();
        let res9 = startup_lifecycle(&fs, port_v2, &data_dir, false);
        assert!(res9.prompt.is_none());
        assert_eq!(status_for(&fs, port_v2, AgentId::Claude, false).state, HookState::Installed);
        assert_eq!(fs.json(AgentId::Claude)["hooks"]["Stop"].as_array().unwrap().len(), 1);
    }

    const DATA: &str = r"C:\Users\Tester\AppData\Roaming\io.github.nu-therabbit.ridge";

    fn state_of(fs: &FakeFs, agent: AgentId) -> HookState {
        status_for(fs, Path::new(EXE), agent, false).state
    }

    #[test]
    fn hooks_that_could_not_be_restored_stay_owed_until_they_are() {
        let (fs, exe, data) = (FakeFs::new(), Path::new(EXE), Path::new(DATA));
        install_agent(&fs, exe, AgentId::Claude, false).unwrap();
        install_agent(&fs, exe, AgentId::Cursor, false).unwrap();
        uninstall_for_installer(&fs, exe, data);
        fs.put(AgentId::Claude, "{ broken");
        assert_eq!(startup_lifecycle(&fs, exe, data, false).restored, ["cursor"]);
        assert_eq!(read_lifecycle_record(&fs, data).unwrap().agents, ["claude"]);

        fs.put(AgentId::Claude, "{}");
        assert_eq!(startup_lifecycle(&fs, exe, data, false).restored, ["claude"]);
        assert!(read_lifecycle_record(&fs, data).is_none());

        // Asked about while its config can't be read: the question waits, and an answer about the others is not its own.
        uninstall_for_installer(&fs, exe, data);
        mark_uninstall_finished(&fs, data);
        fs.put(AgentId::Claude, "{ broken");
        assert_eq!(startup_lifecycle(&fs, exe, data, false).prompt.unwrap().agents, ["cursor"]);
        answer_restore_prompt(&fs, exe, data, true, false);
        assert_eq!(state_of(&fs, AgentId::Cursor), HookState::Installed);
        assert!(startup_lifecycle(&fs, exe, data, false).prompt.is_none());
        fs.put(AgentId::Claude, "{}");
        assert_eq!(startup_lifecycle(&fs, exe, data, false).prompt.unwrap().agents, ["claude"]);

        // Set by the user meanwhile: nothing is owed any more.
        forget_agent(&fs, data, AgentId::Claude);
        assert!(read_lifecycle_record(&fs, data).is_none());

        // A yes that could not be carried out is tried again without another question.
        install_agent(&fs, exe, AgentId::Claude, false).unwrap();
        uninstall_own(&fs, exe);
        fs.put(AgentId::Claude, r#"{ "hooks": { "Stop": "mine" } }"#);
        let rec = HookLifecycleRecord { state: HookLifecycleState::Uninstalled, agents: vec!["claude".into()], ask: vec![], codex_approvals: false };
        keep_lifecycle_record(&fs, data, rec);
        answer_restore_prompt(&fs, exe, data, true, false);
        assert!(pending_restore_prompt(&fs, exe, data).is_none());
        fs.put(AgentId::Claude, "{}");
        assert_eq!(startup_lifecycle(&fs, exe, data, false).restored, ["claude"]);
    }

    #[test]
    fn a_cancelled_uninstall_does_not_answer_an_open_question() {
        let (fs, exe, data) = (FakeFs::new(), Path::new(EXE), Path::new(DATA));
        install_agent(&fs, exe, AgentId::Codex, true).unwrap();
        uninstall_for_installer(&fs, exe, data);
        mark_uninstall_finished(&fs, data);
        assert!(startup_lifecycle(&fs, exe, data, false).prompt.is_some());
        // Not answered; Claude's hooks are new. The next uninstall is cancelled, then tried again.
        install_agent(&fs, exe, AgentId::Claude, false).unwrap();
        uninstall_for_installer(&fs, exe, data);
        uninstall_for_installer(&fs, exe, data);
        let start = startup_lifecycle(&fs, exe, data, false);
        assert_eq!(start.restored, ["claude"]);
        assert_eq!(start.prompt.unwrap().agents, ["codex"]);
        assert!(!start.codex_approvals); // Codex's switch waits for the yes too
        assert_eq!(state_of(&fs, AgentId::Codex), HookState::NotInstalled);
        assert!(answer_restore_prompt(&fs, exe, data, true, false).codex_approvals);
        assert!(read_lifecycle_record(&fs, data).is_none());

        // An uninstall that does finish asks about both.
        uninstall_for_installer(&fs, exe, data);
        mark_uninstall_finished(&fs, data);
        assert_eq!(startup_lifecycle(&fs, exe, data, false).prompt.unwrap().agents, ["claude", "codex"]);
    }

    #[test]
    fn uninstalling_leaves_the_hooks_of_another_copy_that_is_still_there() {
        let (fs, exe, data) = (FakeFs::new(), Path::new(EXE), Path::new(DATA));
        install_agent(&fs, exe, AgentId::Claude, false).unwrap();
        install_agent(&fs, Path::new(MOVED), AgentId::Cursor, false).unwrap();
        install_agent(&fs, Path::new(r"E:\Gone\ridge-notify.exe"), AgentId::Codex, false).unwrap();
        for there in [EXE, MOVED] {
            fs.files.borrow_mut().insert(there.into(), String::new());
        }
        uninstall_for_installer(&fs, exe, data);
        assert_eq!(state_of(&fs, AgentId::Claude), HookState::NotInstalled);
        assert_eq!(state_of(&fs, AgentId::Codex), HookState::NotInstalled); // its copy is gone
        assert_eq!(status_for(&fs, Path::new(MOVED), AgentId::Cursor, false).state, HookState::Installed);
        assert_eq!(read_lifecycle_record(&fs, data).unwrap().agents, ["claude", "codex"]);
    }
}
