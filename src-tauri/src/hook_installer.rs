// Translated from BrimDeck (Apache-2.0, github.com/MoFeng2223/BrimDeck), src/BrimDeck.Core/AgentHarnesses.cs (v1.4.2, commit 8a7ba429).
//! Installs, updates, and removes Ridge's hooks in Claude Code, Codex, Antigravity, and Cursor configs
//! without disturbing user entries or other settings.

use std::io;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{json, Map, Value};

const LONG_TIMEOUT_SECS: u64 = 1800;
const SHORT_TIMEOUT_SECS: u64 = 10;
const EXIT_TIMEOUT_SECS: u64 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentId {
    Claude,
    Codex,
    Antigravity,
    Cursor,
}

impl AgentId {
    pub const ALL: [AgentId; 4] = [AgentId::Claude, AgentId::Codex, AgentId::Antigravity, AgentId::Cursor];

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "claude" | "claude-code" => Some(Self::Claude),
            "codex" => Some(Self::Codex),
            "antigravity" => Some(Self::Antigravity),
            "cursor" => Some(Self::Cursor),
            _ => None,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Antigravity => "antigravity",
            Self::Cursor => "cursor",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "Codex",
            Self::Antigravity => "Antigravity",
            Self::Cursor => "Cursor",
        }
    }

    pub fn cli_agent(self) -> &'static str {
        match self {
            Self::Claude => "claude-code",
            Self::Codex => "codex",
            Self::Antigravity => "antigravity",
            Self::Cursor => "cursor",
        }
    }

    pub fn config_path(self, fs: &dyn ConfigFs) -> Option<PathBuf> {
        match self {
            Self::Claude => {
                let base = fs
                    .env_var("CLAUDE_CONFIG_DIR")
                    .map(PathBuf::from)
                    .or_else(|| Some(fs.home_dir()?.join(".claude")))?;
                Some(base.join("settings.json"))
            }
            Self::Codex => {
                let base = fs
                    .env_var("CODEX_HOME")
                    .map(PathBuf::from)
                    .or_else(|| Some(fs.home_dir()?.join(".codex")))?;
                Some(base.join("hooks.json"))
            }
            Self::Antigravity => Some(fs.home_dir()?.join(".gemini").join("config").join("hooks.json")),
            Self::Cursor => Some(fs.home_dir()?.join(".cursor").join("hooks.json")),
        }
    }
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AgentHookStatus {
    pub agent: String,
    pub name: String,
    pub config_path: String,
    /// "not_installed" | "installed" | "needs_update" | "error"
    pub state: String,
    pub error: Option<String>,
}

/// Outer-edge filesystem and environment seam so tests run on fake config files without touching real installs.
pub trait ConfigFs {
    fn read_to_string(&self, path: &Path) -> io::Result<String>;
    fn write_string(&self, path: &Path, content: &str) -> io::Result<()>;
    fn exists(&self, path: &Path) -> bool;
    fn env_var(&self, name: &str) -> Option<String>;
    fn home_dir(&self) -> Option<PathBuf>;
}

pub struct RealConfigFs;

impl ConfigFs for RealConfigFs {
    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        std::fs::read_to_string(path)
    }

    fn write_string(&self, path: &Path, content: &str) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, content)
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
}

struct EventSpec {
    event: &'static str,
    matcher: Option<&'static str>,
    timeout: u64,
}

fn events_for(agent: AgentId, codex_approvals: bool) -> Vec<EventSpec> {
    match agent {
        AgentId::Claude => vec![
            EventSpec { event: "SessionStart", matcher: None, timeout: SHORT_TIMEOUT_SECS },
            EventSpec { event: "UserPromptSubmit", matcher: None, timeout: SHORT_TIMEOUT_SECS },
            EventSpec { event: "PostToolUse", matcher: Some("*"), timeout: SHORT_TIMEOUT_SECS },
            EventSpec { event: "Stop", matcher: None, timeout: SHORT_TIMEOUT_SECS },
            EventSpec { event: "StopFailure", matcher: None, timeout: SHORT_TIMEOUT_SECS },
            EventSpec { event: "Notification", matcher: None, timeout: SHORT_TIMEOUT_SECS },
            EventSpec { event: "SessionEnd", matcher: None, timeout: SHORT_TIMEOUT_SECS },
            EventSpec { event: "PermissionRequest", matcher: Some("*"), timeout: LONG_TIMEOUT_SECS },
        ],
        AgentId::Codex => {
            let mut list = vec![
                EventSpec { event: "SessionStart", matcher: None, timeout: SHORT_TIMEOUT_SECS },
                EventSpec { event: "UserPromptSubmit", matcher: None, timeout: SHORT_TIMEOUT_SECS },
                EventSpec { event: "PostToolUse", matcher: None, timeout: SHORT_TIMEOUT_SECS },
                EventSpec { event: "Stop", matcher: None, timeout: SHORT_TIMEOUT_SECS },
                EventSpec { event: "SessionEnd", matcher: None, timeout: EXIT_TIMEOUT_SECS },
                EventSpec { event: "Interrupt", matcher: None, timeout: EXIT_TIMEOUT_SECS },
                EventSpec { event: "PreToolUse", matcher: Some("request_user_input"), timeout: SHORT_TIMEOUT_SECS },
            ];
            if codex_approvals {
                list.push(EventSpec { event: "PermissionRequest", matcher: None, timeout: LONG_TIMEOUT_SECS });
            }
            list
        }
        AgentId::Antigravity => vec![
            EventSpec { event: "SessionStart", matcher: None, timeout: SHORT_TIMEOUT_SECS },
            EventSpec { event: "PreInvocation", matcher: None, timeout: SHORT_TIMEOUT_SECS },
            EventSpec { event: "PreToolUse", matcher: Some("ask_question"), timeout: SHORT_TIMEOUT_SECS },
            EventSpec { event: "Stop", matcher: None, timeout: SHORT_TIMEOUT_SECS },
        ],
        AgentId::Cursor => vec![
            EventSpec { event: "sessionStart", matcher: None, timeout: SHORT_TIMEOUT_SECS },
            EventSpec { event: "beforeSubmitPrompt", matcher: None, timeout: SHORT_TIMEOUT_SECS },
            EventSpec { event: "postToolUse", matcher: None, timeout: SHORT_TIMEOUT_SECS },
            EventSpec { event: "stop", matcher: None, timeout: SHORT_TIMEOUT_SECS },
            EventSpec { event: "sessionEnd", matcher: None, timeout: SHORT_TIMEOUT_SECS },
        ],
    }
}

fn command_for(exe: &Path, agent: AgentId, event: &str) -> String {
    match agent {
        AgentId::Codex | AgentId::Cursor => {
            let escaped = exe.display().to_string().replace('\'', "''");
            format!("& '{}' hook {} -e {}", escaped, agent.cli_agent(), event)
        }
        AgentId::Claude | AgentId::Antigravity => {
            format!("\"{}\" hook {} -e {}", exe.display(), agent.cli_agent(), event)
        }
    }
}

fn parse_ridge_hook_command(cmd: &str, agent: AgentId) -> Option<(String, String)> {
    let trimmed = cmd.trim();
    if trimmed.contains("&&")
        || trimmed.contains("||")
        || trimmed.contains(';')
        || trimmed.contains('|')
        || trimmed.contains('>')
        || trimmed.contains('<')
        || trimmed.contains('\n')
        || trimmed.contains('\r')
    {
        return None;
    }

    let (exe_path, rest) = if let Some(after_amp) = trimmed.strip_prefix("& '") {
        let mut chars = after_amp.char_indices();
        let mut exe = String::new();
        let mut end_idx = None;
        while let Some((i, ch)) = chars.next() {
            if ch == '\'' {
                if let Some((_, '\'')) = chars.clone().next() {
                    chars.next();
                    exe.push('\'');
                } else {
                    end_idx = Some(i + 1);
                    break;
                }
            } else {
                exe.push(ch);
            }
        }
        let end = end_idx?;
        (exe, &after_amp[end..])
    } else if let Some(after_quote) = trimmed.strip_prefix('"') {
        let end = after_quote.find('"')?;
        (after_quote[..end].to_owned(), &after_quote[end + 1..])
    } else {
        return None;
    };

    let filename = exe_path.rsplit(['\\', '/']).next()?.to_ascii_lowercase();
    if filename != "ridge-notify.exe" && filename != "ridge-notify" {
        return None;
    }

    let rest = rest.trim();
    let after_hook = rest.strip_prefix("hook ")?;
    let mut tokens = after_hook.split_whitespace();
    let cli_name = tokens.next()?;
    let cli_ok = cli_name.eq_ignore_ascii_case(agent.cli_agent())
        || (agent == AgentId::Claude && cli_name.eq_ignore_ascii_case("claude"));
    if !cli_ok || tokens.next()? != "-e" {
        return None;
    }
    let event = tokens.next()?;
    if tokens.next().is_some()
        || event.is_empty()
        || !event.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return None;
    }
    Some((exe_path, event.to_owned()))
}

fn is_ridge_command(cmd: &str, agent: AgentId) -> bool {
    parse_ridge_hook_command(cmd, agent).is_some()
}

#[derive(Clone, Copy)]
struct JsonStyle {
    indent: &'static str,
    crlf: bool,
    trailing_newline: bool,
}

impl Default for JsonStyle {
    fn default() -> Self {
        Self { indent: "  ", crlf: false, trailing_newline: true }
    }
}

fn detect_style(raw: &str) -> JsonStyle {
    let trailing_newline = raw.is_empty() || raw.ends_with('\n');
    let crlf = raw.contains("\r\n");
    let mut indent = "  ";
    for line in raw.lines() {
        if line.starts_with('\t') && line.trim_start_matches('\t').len() < line.len() {
            indent = "\t";
            break;
        }
        let trimmed = line.trim_start_matches(' ');
        let spaces = line.len() - trimmed.len();
        if spaces >= 4 && !trimmed.is_empty() {
            indent = "    ";
            break;
        }
        if spaces == 2 && !trimmed.is_empty() {
            indent = "  ";
            break;
        }
    }
    JsonStyle { indent, crlf, trailing_newline }
}

fn format_json(value: &Value, style: JsonStyle) -> String {
    let mut buf = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(style.indent.as_bytes());
    let mut ser = serde_json::Serializer::with_formatter(&mut buf, formatter);
    value.serialize(&mut ser).expect("serializing JSON Value cannot fail");
    let mut s = String::from_utf8(buf).expect("UTF-8 JSON");
    if style.trailing_newline {
        s.push('\n');
    }
    if style.crlf {
        s = s.replace('\n', "\r\n");
    }
    s
}

fn read_json_or_empty(fs: &dyn ConfigFs, path: &Path) -> Result<(Value, JsonStyle, Option<String>), String> {
    if !fs.exists(path) {
        return Ok((Value::Object(Map::new()), JsonStyle::default(), None));
    }
    let raw = fs.read_to_string(path).map_err(|e| format!("Failed to read {}: {e}", path.display()))?;
    let style = detect_style(&raw);
    let trimmed = raw.trim().trim_start_matches('\u{feff}');
    if trimmed.is_empty() {
        return Ok((Value::Object(Map::new()), style, Some(raw)));
    }
    let val: Value = serde_json::from_str(trimmed).map_err(|e| format!("Invalid JSON in {}: {e}", path.display()))?;
    if !val.is_object() {
        return Err(format!("Expected JSON object in {}", path.display()));
    }
    Ok((val, style, Some(raw)))
}

fn entry_command(entry: &Value) -> Option<&str> {
    entry.get("command").and_then(Value::as_str)
}

/// Inspects a single agent's config without mutating it.
pub fn status_for(fs: &dyn ConfigFs, exe: &Path, agent: AgentId, codex_approvals: bool) -> AgentHookStatus {
    let Some(path) = agent.config_path(fs) else {
        return AgentHookStatus {
            agent: agent.id().into(),
            name: agent.name().into(),
            config_path: String::new(),
            state: "error".into(),
            error: Some("Home directory not found".into()),
        };
    };
    let path_str = path.display().to_string();
    let (root, _, _) = match read_json_or_empty(fs, &path) {
        Ok(v) => v,
        Err(err) => {
            return AgentHookStatus {
                agent: agent.id().into(),
                name: agent.name().into(),
                config_path: path_str,
                state: "error".into(),
                error: Some(err),
            };
        }
    };

    let expected = events_for(agent, codex_approvals);
    let (found_any, all_match) = match agent {
        AgentId::Claude | AgentId::Codex => check_nested(&root, agent, exe, &expected, codex_approvals),
        AgentId::Antigravity => check_antigravity(&root, exe, &expected),
        AgentId::Cursor => check_cursor(&root, exe, &expected),
    };

    let state = if !found_any {
        "not_installed"
    } else if all_match {
        "installed"
    } else {
        "needs_update"
    };

    AgentHookStatus {
        agent: agent.id().into(),
        name: agent.name().into(),
        config_path: path_str,
        state: state.into(),
        error: None,
    }
}

fn check_nested(root: &Value, agent: AgentId, exe: &Path, expected: &[EventSpec], codex_approvals: bool) -> (bool, bool) {
    let Some(hooks) = root.get("hooks").and_then(Value::as_object) else {
        return (false, false);
    };
    let mut found_any = false;
    let mut matched = 0usize;

    for (ev_name, groups) in hooks {
        let Some(arr) = groups.as_array() else { continue };
        for group in arr {
            let Some(inner) = group.get("hooks").and_then(Value::as_array) else { continue };
            for h in inner {
                if let Some(cmd) = entry_command(h) {
                    if is_ridge_command(cmd, agent) {
                        found_any = true;
                        if agent == AgentId::Codex && ev_name == "PermissionRequest" && !codex_approvals {
                            return (true, false);
                        }
                    }
                }
            }
        }
    }

    for spec in expected {
        let want_cmd = command_for(exe, agent, spec.event);
        let Some(groups) = hooks.get(spec.event).and_then(Value::as_array) else {
            continue;
        };
        let has_exact = groups.iter().any(|group| {
            let matcher_ok = match spec.matcher {
                Some(m) => group.get("matcher").and_then(Value::as_str) == Some(m),
                None => true,
            };
            matcher_ok
                && group
                    .get("hooks")
                    .and_then(Value::as_array)
                    .is_some_and(|arr| {
                        arr.iter().any(|h| {
                            entry_command(h).is_some_and(|c| c.eq_ignore_ascii_case(&want_cmd))
                                && h.get("timeout").and_then(Value::as_u64) == Some(spec.timeout)
                        })
                    })
        });
        if has_exact {
            matched += 1;
        }
    }

    (found_any, found_any && matched == expected.len())
}

const ANTIGRAVITY_GROUPS: [&str; 2] = ["ridge", "ridge-hooks"];

fn antigravity_group_has_ridge_command(group: &Map<String, Value>) -> bool {
    group.values().filter_map(Value::as_array).any(|arr| {
        arr.iter().any(|item| {
            entry_command(item).is_some_and(|c| is_ridge_command(c, AgentId::Antigravity))
                || item.get("hooks").and_then(Value::as_array).is_some_and(|inner| {
                    inner
                        .iter()
                        .any(|h| entry_command(h).is_some_and(|c| is_ridge_command(c, AgentId::Antigravity)))
                })
        })
    })
}

fn antigravity_group_has_non_ridge_content(group: &Map<String, Value>) -> bool {
    for (k, v) in group {
        if k == "enabled" {
            continue;
        }
        let Some(arr) = v.as_array() else {
            return true;
        };
        for item in arr {
            if entry_command(item).is_some_and(|c| is_ridge_command(c, AgentId::Antigravity)) {
                continue;
            }
            if let Some(inner) = item.get("hooks").and_then(Value::as_array) {
                let all_ridge = !inner.is_empty()
                    && inner
                        .iter()
                        .all(|h| entry_command(h).is_some_and(|c| is_ridge_command(c, AgentId::Antigravity)));
                if all_ridge {
                    continue;
                }
            }
            return true;
        }
    }
    false
}

fn antigravity_has_disabled_ridge_group(root: &Value) -> bool {
    let Some(root_obj) = root.as_object() else {
        return false;
    };
    ANTIGRAVITY_GROUPS.iter().any(|key| {
        root_obj.get(*key).and_then(Value::as_object).is_some_and(|group| {
            group.get("enabled").and_then(Value::as_bool) == Some(false)
                && antigravity_group_has_ridge_command(group)
        })
    })
}

fn check_antigravity(root: &Value, exe: &Path, expected: &[EventSpec]) -> (bool, bool) {
    let Some(root_obj) = root.as_object() else {
        return (false, false);
    };
    let mut found_any = false;
    let mut has_disabled_ridge_group = false;
    let mut has_stale_or_wrong_shape = false;
    let mut has_complete_enabled_group = false;

    for key in ANTIGRAVITY_GROUPS {
        let Some(group) = root_obj.get(key).and_then(Value::as_object) else {
            continue;
        };
        let group_has_ridge = antigravity_group_has_ridge_command(group);
        let group_disabled = group.get("enabled").and_then(Value::as_bool) == Some(false);
        if group_has_ridge {
            found_any = true;
            if group_disabled {
                has_disabled_ridge_group = true;
            }
        }

        for (ev_name, val) in group {
            let Some(arr) = val.as_array() else { continue };
            let spec = expected.iter().find(|s| s.event == ev_name);
            for item in arr {
                if entry_command(item).is_some_and(|c| is_ridge_command(c, AgentId::Antigravity)) {
                    match spec {
                        Some(s) if s.matcher.is_none() => {}
                        _ => has_stale_or_wrong_shape = true,
                    }
                }
                if let Some(inner) = item.get("hooks").and_then(Value::as_array) {
                    if inner.iter().any(|h| entry_command(h).is_some_and(|c| is_ridge_command(c, AgentId::Antigravity))) {
                        match spec {
                            Some(s) if s.matcher.is_some() => {}
                            _ => has_stale_or_wrong_shape = true,
                        }
                    }
                }
            }
        }

        if !group_disabled {
            let mut matched = 0usize;
            for spec in expected {
                let want_cmd = command_for(exe, AgentId::Antigravity, spec.event);
                let ok = group.get(spec.event).and_then(Value::as_array).is_some_and(|arr| {
                    if let Some(m) = spec.matcher {
                        arr.iter().any(|mg| {
                            mg.get("matcher").and_then(Value::as_str) == Some(m)
                                && mg.get("enabled").and_then(Value::as_bool) != Some(false)
                                && mg.get("hooks").and_then(Value::as_array).is_some_and(|inner| {
                                    inner.iter().any(|h| {
                                        entry_command(h).is_some_and(|c| c.eq_ignore_ascii_case(&want_cmd))
                                            && h.get("enabled").and_then(Value::as_bool) != Some(false)
                                    })
                                })
                        })
                    } else {
                        arr.iter().any(|h| {
                            h.get("hooks").is_none()
                                && entry_command(h).is_some_and(|c| c.eq_ignore_ascii_case(&want_cmd))
                                && h.get("enabled").and_then(Value::as_bool) != Some(false)
                        })
                    }
                });
                if ok {
                    matched += 1;
                }
            }
            if matched == expected.len() {
                has_complete_enabled_group = true;
            }
        }
    }

    (
        found_any,
        found_any && !has_disabled_ridge_group && !has_stale_or_wrong_shape && has_complete_enabled_group,
    )
}

fn check_cursor(root: &Value, exe: &Path, expected: &[EventSpec]) -> (bool, bool) {
    let Some(hooks) = root.get("hooks").and_then(Value::as_object) else {
        return (false, false);
    };
    let mut found_any = false;
    let mut matched = 0usize;
    for arr in hooks.values().filter_map(Value::as_array) {
        for h in arr {
            if entry_command(h).is_some_and(|c| is_ridge_command(c, AgentId::Cursor)) {
                found_any = true;
            }
        }
    }
    for spec in expected {
        let want_cmd = command_for(exe, AgentId::Cursor, spec.event);
        let ok = hooks.get(spec.event).and_then(Value::as_array).is_some_and(|arr| {
            arr.iter()
                .any(|h| entry_command(h).is_some_and(|c| c.eq_ignore_ascii_case(&want_cmd)))
        });
        if ok {
            matched += 1;
        }
    }
    (found_any, found_any && matched == expected.len())
}

fn strip_nested_ridge(hooks: &mut Map<String, Value>, agent: AgentId) -> bool {
    let mut removed = false;
    let keys: Vec<String> = hooks.keys().cloned().collect();
    for key in keys {
        let Some(groups) = hooks.get_mut(&key).and_then(Value::as_array_mut) else {
            continue;
        };
        groups.retain_mut(|group| {
            let Some(inner) = group.get_mut("hooks").and_then(Value::as_array_mut) else {
                return true;
            };
            let before = inner.len();
            inner.retain(|h| !entry_command(h).is_some_and(|c| is_ridge_command(c, agent)));
            if inner.len() != before {
                removed = true;
            }
            !inner.is_empty()
        });
        if groups.is_empty() {
            hooks.remove(&key);
        }
    }
    removed
}

fn strip_antigravity_ridge(ridge: &mut Map<String, Value>) -> bool {
    let mut removed = false;
    let keys: Vec<String> = ridge.keys().cloned().collect();
    for key in keys {
        let Some(arr) = ridge.get_mut(&key).and_then(Value::as_array_mut) else {
            continue;
        };
        arr.retain_mut(|item| {
            if entry_command(item).is_some_and(|c| is_ridge_command(c, AgentId::Antigravity)) {
                removed = true;
                return false;
            }
            if let Some(inner) = item.get_mut("hooks").and_then(Value::as_array_mut) {
                let before = inner.len();
                inner.retain(|h| !entry_command(h).is_some_and(|c| is_ridge_command(c, AgentId::Antigravity)));
                if inner.len() != before {
                    removed = true;
                }
                return !inner.is_empty();
            }
            true
        });
        if arr.is_empty() {
            ridge.remove(&key);
        }
    }
    removed
}

fn strip_cursor_ridge(hooks: &mut Map<String, Value>) -> bool {
    let mut removed = false;
    let keys: Vec<String> = hooks.keys().cloned().collect();
    for key in keys {
        let Some(arr) = hooks.get_mut(&key).and_then(Value::as_array_mut) else {
            continue;
        };
        let before = arr.len();
        arr.retain(|h| !entry_command(h).is_some_and(|c| is_ridge_command(c, AgentId::Cursor)));
        if arr.len() != before {
            removed = true;
        }
        if arr.is_empty() {
            hooks.remove(&key);
        }
    }
    removed
}

pub fn install_agent(fs: &dyn ConfigFs, exe: &Path, agent: AgentId, codex_approvals: bool) -> Result<AgentHookStatus, String> {
    let path = agent.config_path(fs).ok_or_else(|| "Home directory not found".to_string())?;
    let (mut root, style, orig_raw) = read_json_or_empty(fs, &path)?;
    let root_obj = root.as_object_mut().ok_or_else(|| "Expected JSON object".to_string())?;
    let specs = events_for(agent, codex_approvals);

    match agent {
        AgentId::Claude | AgentId::Codex => {
            if !root_obj.get("hooks").is_some_and(Value::is_object) {
                root_obj.insert("hooks".into(), Value::Object(Map::new()));
            }
            let hooks = root_obj.get_mut("hooks").and_then(Value::as_object_mut).unwrap();
            strip_nested_ridge(hooks, agent);
            for spec in &specs {
                let entry = json!({
                    "type": "command",
                    "command": command_for(exe, agent, spec.event),
                    "timeout": spec.timeout,
                });
                let mut group = Map::new();
                if let Some(m) = spec.matcher {
                    group.insert("matcher".into(), Value::String(m.into()));
                }
                group.insert("hooks".into(), Value::Array(vec![entry]));
                let arr = hooks.entry(spec.event).or_insert_with(|| Value::Array(Vec::new()));
                if let Some(list) = arr.as_array_mut() {
                    list.push(Value::Object(group));
                }
            }
        }
        AgentId::Antigravity => {
            if let Some(existing) = root_obj.get("ridge") {
                if !existing.is_object() {
                    return Err("Existing 'ridge' hook group is not a JSON object".into());
                }
            }
            let ridge_disabled_user = root_obj.get("ridge").and_then(Value::as_object).is_some_and(|g| {
                g.get("enabled").and_then(Value::as_bool) == Some(false)
                    && antigravity_group_has_non_ridge_content(g)
            });

            for key in ANTIGRAVITY_GROUPS {
                if let Some(group) = root_obj.get_mut(key).and_then(Value::as_object_mut) {
                    strip_antigravity_ridge(group);
                    if group.is_empty() {
                        root_obj.remove(key);
                    }
                }
            }

            let target_key = if ridge_disabled_user { "ridge-hooks" } else { "ridge" };
            if let Some(existing) = root_obj.get(target_key) {
                let Some(obj) = existing.as_object() else {
                    return Err(format!("Existing '{target_key}' hook group is not a JSON object"));
                };
                if obj.get("enabled").and_then(Value::as_bool) == Some(false)
                    && antigravity_group_has_non_ridge_content(obj)
                {
                    return Err(format!("Existing '{target_key}' hook group is disabled"));
                }
            } else {
                root_obj.insert(target_key.into(), Value::Object(Map::new()));
            }
            let target = root_obj.get_mut(target_key).and_then(Value::as_object_mut).unwrap();
            if target.get("enabled").and_then(Value::as_bool) == Some(false) {
                target.remove("enabled");
            }
            for spec in &specs {
                let entry = json!({
                    "type": "command",
                    "command": command_for(exe, AgentId::Antigravity, spec.event),
                    "timeout": spec.timeout,
                });
                let item = if let Some(m) = spec.matcher {
                    json!({
                        "matcher": m,
                        "hooks": [entry],
                    })
                } else {
                    entry
                };
                let arr = target.entry(spec.event).or_insert_with(|| Value::Array(Vec::new()));
                if let Some(list) = arr.as_array_mut() {
                    list.push(item);
                }
            }
        }
        AgentId::Cursor => {
            root_obj.entry("version").or_insert_with(|| json!(1));
            if !root_obj.get("hooks").is_some_and(Value::is_object) {
                root_obj.insert("hooks".into(), Value::Object(Map::new()));
            }
            let hooks = root_obj.get_mut("hooks").and_then(Value::as_object_mut).unwrap();
            strip_cursor_ridge(hooks);
            for spec in &specs {
                let entry = json!({
                    "command": command_for(exe, AgentId::Cursor, spec.event),
                });
                let arr = hooks.entry(spec.event).or_insert_with(|| Value::Array(Vec::new()));
                if let Some(list) = arr.as_array_mut() {
                    list.push(entry);
                }
            }
        }
    }

    let formatted = format_json(&root, style);
    if orig_raw.as_deref() != Some(formatted.as_str()) {
        fs.write_string(&path, &formatted)
            .map_err(|e| format!("Failed to write {}: {e}", path.display()))?;
    }
    Ok(status_for(fs, exe, agent, codex_approvals))
}

pub fn uninstall_agent(fs: &dyn ConfigFs, exe: &Path, agent: AgentId) -> Result<AgentHookStatus, String> {
    let path = agent.config_path(fs).ok_or_else(|| "Home directory not found".to_string())?;
    if !fs.exists(&path) {
        return Ok(status_for(fs, exe, agent, false));
    }
    let (mut root, style, _orig_raw) = read_json_or_empty(fs, &path)?;
    let root_obj = root.as_object_mut().ok_or_else(|| "Expected JSON object".to_string())?;

    let mut changed = false;
    match agent {
        AgentId::Claude | AgentId::Codex => {
            if let Some(hooks) = root_obj.get_mut("hooks").and_then(Value::as_object_mut) {
                changed = strip_nested_ridge(hooks, agent);
                if hooks.is_empty() {
                    root_obj.remove("hooks");
                }
            }
        }
        AgentId::Antigravity => {
            for key in ANTIGRAVITY_GROUPS {
                if let Some(group) = root_obj.get_mut(key).and_then(Value::as_object_mut) {
                    if strip_antigravity_ridge(group) {
                        changed = true;
                    }
                    if group.is_empty() {
                        root_obj.remove(key);
                    }
                }
            }
        }
        AgentId::Cursor => {
            if let Some(hooks) = root_obj.get_mut("hooks").and_then(Value::as_object_mut) {
                changed = strip_cursor_ridge(hooks);
                if hooks.is_empty() {
                    root_obj.remove("hooks");
                }
            }
        }
    }

    if changed {
        let formatted = format_json(&root, style);
        fs.write_string(&path, &formatted)
            .map_err(|e| format!("Failed to write {}: {e}", path.display()))?;
    }
    Ok(status_for(fs, exe, agent, false))
}

pub fn status_all(fs: &dyn ConfigFs, exe: &Path, codex_approvals: bool) -> Vec<AgentHookStatus> {
    AgentId::ALL
        .iter()
        .map(|&agent| status_for(fs, exe, agent, codex_approvals))
        .collect()
}

pub fn sync_paths(fs: &dyn ConfigFs, exe: &Path, codex_approvals: bool) -> Vec<AgentHookStatus> {
    AgentId::ALL
        .iter()
        .map(|&agent| {
            let st = status_for(fs, exe, agent, codex_approvals);
            if st.state == "needs_update" {
                if agent == AgentId::Antigravity {
                    if let Some(path) = agent.config_path(fs) {
                        if let Ok((root, _, _)) = read_json_or_empty(fs, &path) {
                            if antigravity_has_disabled_ridge_group(&root) {
                                return st;
                            }
                        }
                    }
                }
                install_agent(fs, exe, agent, codex_approvals).unwrap_or(st)
            } else {
                st
            }
        })
        .collect()
}

#[allow(dead_code)]
pub fn uninstall_all(fs: &dyn ConfigFs, exe: &Path) {
    for &agent in &AgentId::ALL {
        let _ = uninstall_agent(fs, exe, agent);
    }
}

fn current_notify_exe() -> PathBuf {
    crate::portable::notify_exe().unwrap_or_else(|| PathBuf::from(crate::portable::NOTIFY_EXE))
}

#[tauri::command]
pub fn hooks_installer_status(codex_approvals: bool) -> Vec<AgentHookStatus> {
    status_all(&RealConfigFs, &current_notify_exe(), codex_approvals)
}

#[tauri::command]
pub fn hooks_install(agent: String, codex_approvals: bool) -> Result<AgentHookStatus, String> {
    let id = AgentId::parse(&agent).ok_or_else(|| format!("Unknown agent: {agent}"))?;
    install_agent(&RealConfigFs, &current_notify_exe(), id, codex_approvals)
}

#[tauri::command]
pub fn hooks_uninstall(agent: String) -> Result<AgentHookStatus, String> {
    let id = AgentId::parse(&agent).ok_or_else(|| format!("Unknown agent: {agent}"))?;
    uninstall_agent(&RealConfigFs, &current_notify_exe(), id)
}

#[tauri::command]
pub fn hooks_sync_paths(codex_approvals: bool) -> Vec<AgentHookStatus> {
    sync_paths(&RealConfigFs, &current_notify_exe(), codex_approvals)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    #[derive(Default)]
    struct FakeFs {
        home: PathBuf,
        env: BTreeMap<String, String>,
        files: RefCell<BTreeMap<PathBuf, String>>,
    }

    impl FakeFs {
        fn new() -> Self {
            Self {
                home: PathBuf::from(r"C:\Users\Tester"),
                env: BTreeMap::new(),
                files: RefCell::new(BTreeMap::new()),
            }
        }
    }

    impl ConfigFs for FakeFs {
        fn read_to_string(&self, path: &Path) -> io::Result<String> {
            self.files
                .borrow()
                .get(path)
                .cloned()
                .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "not found"))
        }

        fn write_string(&self, path: &Path, content: &str) -> io::Result<()> {
            self.files.borrow_mut().insert(path.to_path_buf(), content.to_owned());
            Ok(())
        }

        fn exists(&self, path: &Path) -> bool {
            self.files.borrow().contains_key(path)
        }

        fn env_var(&self, name: &str) -> Option<String> {
            self.env.get(name).cloned()
        }

        fn home_dir(&self) -> Option<PathBuf> {
            Some(self.home.clone())
        }
    }

    #[test]
    fn install_update_and_remove_all_four_agents_preserving_user_entries_and_indent() {
        let fs = FakeFs::new();
        let exe_v1 = Path::new(r"C:\Apps\Ridge\ridge-notify.exe");
        let exe_v2 = Path::new(r"D:\Portable\Ridge\ridge-notify.exe");

        // Pre-populate user entries with 4-space indentation for Claude, Antigravity, Cursor.
        let claude_path = AgentId::Claude.config_path(&fs).unwrap();
        fs.write_string(
            &claude_path,
            "{\n    \"model\": \"opus\",\n    \"hooks\": {\n        \"Stop\": [{\"hooks\": [{\"type\": \"command\", \"command\": \"echo user\"}]}]\n    }\n}\n",
        )
        .unwrap();

        let ag_path = AgentId::Antigravity.config_path(&fs).unwrap();
        fs.write_string(&ag_path, "{\n    \"customTool\": {\"enabled\": true}\n}\n").unwrap();

        let cursor_path = AgentId::Cursor.config_path(&fs).unwrap();
        fs.write_string(
            &cursor_path,
            "{\n    \"version\": 1,\n    \"hooks\": {\n        \"stop\": [{\"command\": \"echo user-cursor\"}]\n    }\n}\n",
        )
        .unwrap();

        for &agent in &AgentId::ALL {
            let st = install_agent(&fs, exe_v1, agent, false).unwrap();
            assert_eq!(st.state, "installed", "{agent:?}");
        }

        // Claude preserved user model & user Stop hook + 4-space indent + long timeout on PermissionRequest.
        let claude_text = fs.read_to_string(&claude_path).unwrap();
        assert!(claude_text.contains("    \"model\": \"opus\""));
        assert!(claude_text.contains("\"echo user\""));
        let claude_val: Value = serde_json::from_str(&claude_text).unwrap();
        assert_eq!(claude_val["hooks"]["PermissionRequest"][0]["hooks"][0]["timeout"], 1800);

        // Antigravity preserved customTool, uses flat handlers for SessionStart/PreInvocation/Stop,
        // and nested hooks with ask_question matcher for PreToolUse.
        let ag_val: Value = serde_json::from_str(&fs.read_to_string(&ag_path).unwrap()).unwrap();
        assert_eq!(ag_val["customTool"]["enabled"], true);
        assert!(ag_val["ridge"].get("UserPromptSubmit").is_none());
        assert_eq!(ag_val["ridge"]["SessionStart"][0]["type"], "command");
        assert!(ag_val["ridge"]["SessionStart"][0]["command"].is_string());
        assert!(ag_val["ridge"]["SessionStart"][0].get("hooks").is_none());
        assert!(ag_val["ridge"]["SessionStart"][0].get("matcher").is_none());
        assert_eq!(ag_val["ridge"]["PreInvocation"][0]["type"], "command");
        assert!(ag_val["ridge"]["PreInvocation"][0]["command"].is_string());
        assert!(ag_val["ridge"]["PreInvocation"][0].get("hooks").is_none());
        assert_eq!(ag_val["ridge"]["Stop"][0]["type"], "command");
        assert!(ag_val["ridge"]["Stop"][0]["command"].is_string());
        assert!(ag_val["ridge"]["Stop"][0].get("hooks").is_none());
        assert_eq!(ag_val["ridge"]["PreToolUse"][0]["matcher"], "ask_question");
        assert_eq!(ag_val["ridge"]["PreToolUse"][0]["hooks"][0]["type"], "command");
        assert!(ag_val["ridge"]["PreToolUse"][0]["hooks"][0].get("enabled").is_none());

        // Cursor preserved user stop hook and uses PowerShell call operator `& '...'`.
        let cursor_val: Value = serde_json::from_str(&fs.read_to_string(&cursor_path).unwrap()).unwrap();
        assert_eq!(cursor_val["hooks"]["stop"].as_array().unwrap().len(), 2);
        let cursor_cmd = cursor_val["hooks"]["stop"][1]["command"].as_str().unwrap();
        assert!(cursor_cmd.starts_with("& '"));

        // Portable copy moved -> all 4 report needs_update, sync_paths updates without duplicates.
        let statuses = status_all(&fs, exe_v2, false);
        assert!(statuses.iter().all(|s| s.state == "needs_update"));
        let synced = sync_paths(&fs, exe_v2, false);
        assert!(synced.iter().all(|s| s.state == "installed"));
        let claude_after: Value = serde_json::from_str(&fs.read_to_string(&claude_path).unwrap()).unwrap();
        assert_eq!(claude_after["hooks"]["Stop"].as_array().unwrap().len(), 2);

        // Uninstall all removes only Ridge's entries and keeps user entries intact.
        uninstall_all(&fs, exe_v2);
        let after_uninstall = status_all(&fs, exe_v2, false);
        assert!(after_uninstall.iter().all(|s| s.state == "not_installed"));
        assert!(fs.read_to_string(&claude_path).unwrap().contains("\"echo user\""));
        assert!(fs.read_to_string(&ag_path).unwrap().contains("\"customTool\""));
        assert!(!fs.read_to_string(&ag_path).unwrap().contains("\"ridge\""));
        assert!(fs.read_to_string(&cursor_path).unwrap().contains("\"echo user-cursor\""));
    }

    #[test]
    fn codex_approvals_switch_controls_permission_request_and_invalid_json_is_untouched() {
        let mut fs = FakeFs::new();
        fs.env.insert("CODEX_HOME".into(), r"C:\Custom\Codex".into());
        let exe = Path::new(r"C:\Apps\Ridge\ridge-notify.exe");
        let codex_path = AgentId::Codex.config_path(&fs).unwrap();
        assert_eq!(codex_path, PathBuf::from(r"C:\Custom\Codex\hooks.json"));

        // Off: no PermissionRequest
        let st = install_agent(&fs, exe, AgentId::Codex, false).unwrap();
        assert_eq!(st.state, "installed");
        let val: Value = serde_json::from_str(&fs.read_to_string(&codex_path).unwrap()).unwrap();
        assert!(val["hooks"].get("PermissionRequest").is_none());

        // On: PermissionRequest added with long timeout; off sees needs_update and removes it.
        let st_on = install_agent(&fs, exe, AgentId::Codex, true).unwrap();
        assert_eq!(st_on.state, "installed");
        let val_on: Value = serde_json::from_str(&fs.read_to_string(&codex_path).unwrap()).unwrap();
        assert_eq!(val_on["hooks"]["PermissionRequest"][0]["hooks"][0]["timeout"], 1800);
        assert_eq!(status_for(&fs, exe, AgentId::Codex, false).state, "needs_update");
        install_agent(&fs, exe, AgentId::Codex, false).unwrap();
        let val_off: Value = serde_json::from_str(&fs.read_to_string(&codex_path).unwrap()).unwrap();
        assert!(val_off["hooks"].get("PermissionRequest").is_none());

        // Corrupt JSON is reported as error and never overwritten.
        fs.write_string(&codex_path, "{broken json").unwrap();
        assert_eq!(status_for(&fs, exe, AgentId::Codex, false).state, "error");
        assert!(install_agent(&fs, exe, AgentId::Codex, false).is_err());
        assert_eq!(fs.read_to_string(&codex_path).unwrap(), "{broken json");
    }

    #[test]
    fn strict_ownership_never_removes_user_wrappers_and_preserves_crlf() {
        let fs = FakeFs::new();
        let exe = Path::new(r"C:\Program Files\O'Malley\ridge-notify.exe");

        // User wrapper mentioning ridge-notify must never be treated as Ridge-owned.
        let cursor_path = AgentId::Cursor.config_path(&fs).unwrap();
        let orig_cursor = "{\r\n  \"version\": 1,\r\n  \"hooks\": {\r\n    \"stop\": [\r\n      {\r\n        \"command\": \"echo ridge-notify hook cursor -e stop\"\r\n      }\r\n    ]\r\n  }\r\n}\r\n";
        fs.write_string(&cursor_path, orig_cursor).unwrap();

        // Uninstalling when not installed must not touch formatting or rewrite the file.
        let st = uninstall_agent(&fs, exe, AgentId::Cursor).unwrap();
        assert_eq!(st.state, "not_installed");
        assert_eq!(fs.read_to_string(&cursor_path).unwrap(), orig_cursor);

        // Installing adds Ridge's `& '...'` command with escaped single quote, keeping CRLF and user entry.
        let st = install_agent(&fs, exe, AgentId::Cursor, false).unwrap();
        assert_eq!(st.state, "installed");
        let after_install = fs.read_to_string(&cursor_path).unwrap();
        assert!(after_install.contains("\r\n"));
        assert!(after_install.contains("echo ridge-notify hook cursor -e stop"));
        assert!(after_install.contains(r#"& 'C:\\Program Files\\O''Malley\\ridge-notify.exe' hook cursor -e stop"#));

        // Removing deletes only Ridge's entry and preserves the user wrapper.
        uninstall_agent(&fs, exe, AgentId::Cursor).unwrap();
        let after_remove = fs.read_to_string(&cursor_path).unwrap();
        assert!(after_remove.contains("echo ridge-notify hook cursor -e stop"));
        assert!(!after_remove.contains("O''Malley"));

        // Chained command is rejected by strict ownership parser.
        assert!(!is_ridge_command("my-script.cmd && \"C:\\Tools\\ridge-notify.exe\" hook claude-code -e Stop", AgentId::Claude));

        // User-created entries inside Antigravity's "ridge" group are preserved on install and uninstall.
        let ag_path = AgentId::Antigravity.config_path(&fs).unwrap();
        let orig_ag = r#"{
  "ridge": {
    "description": "my custom ridge hooks",
    "Stop": [
      { "type": "command", "command": "echo user-ridge-stop" }
    ]
  }
}
"#;
        fs.write_string(&ag_path, orig_ag).unwrap();
        install_agent(&fs, exe, AgentId::Antigravity, false).unwrap();
        let ag_installed: Value = serde_json::from_str(&fs.read_to_string(&ag_path).unwrap()).unwrap();
        assert_eq!(ag_installed["ridge"]["description"], "my custom ridge hooks");
        assert_eq!(ag_installed["ridge"]["Stop"].as_array().unwrap().len(), 2);
        uninstall_agent(&fs, exe, AgentId::Antigravity).unwrap();
        let ag_removed: Value = serde_json::from_str(&fs.read_to_string(&ag_path).unwrap()).unwrap();
        assert_eq!(ag_removed["ridge"]["description"], "my custom ridge hooks");
        assert_eq!(ag_removed["ridge"]["Stop"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn antigravity_legacy_nested_and_user_prompt_submit_upgrades_to_flat_pre_invocation() {
        let fs = FakeFs::new();
        let exe = Path::new(r"C:\Apps\Ridge\ridge-notify.exe");
        let ag_path = AgentId::Antigravity.config_path(&fs).unwrap();
        let legacy_cmd = |ev: &str| command_for(exe, AgentId::Antigravity, ev);
        let legacy_json = serde_json::to_string_pretty(&json!({
            "ridge": {
                "SessionStart": [{ "hooks": [{ "type": "command", "command": legacy_cmd("SessionStart"), "timeout": 10 }] }],
                "UserPromptSubmit": [{ "hooks": [{ "type": "command", "command": legacy_cmd("UserPromptSubmit"), "timeout": 10 }] }],
                "PreToolUse": [{ "matcher": "ask_question", "hooks": [{ "type": "command", "command": legacy_cmd("PreToolUse"), "timeout": 10 }] }],
                "Stop": [{ "hooks": [{ "type": "command", "command": legacy_cmd("Stop"), "timeout": 10 }] }]
            }
        }))
        .unwrap();
        fs.write_string(&ag_path, &legacy_json).unwrap();

        assert_eq!(status_for(&fs, exe, AgentId::Antigravity, false).state, "needs_update");
        let upgraded = install_agent(&fs, exe, AgentId::Antigravity, false).unwrap();
        assert_eq!(upgraded.state, "installed");
        let ag_val: Value = serde_json::from_str(&fs.read_to_string(&ag_path).unwrap()).unwrap();
        assert!(ag_val["ridge"].get("UserPromptSubmit").is_none());
        assert!(ag_val["ridge"]["SessionStart"][0]["command"].is_string());
        assert!(ag_val["ridge"]["SessionStart"][0].get("hooks").is_none());
        assert!(ag_val["ridge"]["PreInvocation"][0]["command"].is_string());
        assert!(ag_val["ridge"]["PreInvocation"][0].get("hooks").is_none());
        assert!(ag_val["ridge"]["Stop"][0]["command"].is_string());
        assert!(ag_val["ridge"]["Stop"][0].get("hooks").is_none());
        assert_eq!(ag_val["ridge"]["PreToolUse"][0]["matcher"], "ask_question");
        assert!(ag_val["ridge"]["PreToolUse"][0]["hooks"][0]["command"].is_string());
    }

    #[test]
    fn antigravity_preserves_user_disabled_ridge_group_across_sync_and_install() {
        let fs = FakeFs::new();
        let exe = Path::new(r"C:\Apps\Ridge\ridge-notify.exe");
        let ag_path = AgentId::Antigravity.config_path(&fs).unwrap();

        // Case 1: User has disabled "ridge" group with their own hook and no Ridge hooks.
        // status_for -> not_installed; sync_paths leaves it alone; explicit install_agent preserves
        // "ridge.enabled: false" + user hook and installs Ridge hooks in "ridge-hooks".
        fs.write_string(
            &ag_path,
            r#"{ "ridge": { "enabled": false, "Stop": [{ "type": "command", "command": "echo user-disabled" }] } }"#,
        )
        .unwrap();
        assert_eq!(status_for(&fs, exe, AgentId::Antigravity, false).state, "not_installed");
        sync_paths(&fs, exe, false);
        let after_sync1: Value = serde_json::from_str(&fs.read_to_string(&ag_path).unwrap()).unwrap();
        assert_eq!(after_sync1["ridge"]["enabled"], false);
        assert!(after_sync1.get("ridge-hooks").is_none());

        let installed = install_agent(&fs, exe, AgentId::Antigravity, false).unwrap();
        assert_eq!(installed.state, "installed");
        let val1: Value = serde_json::from_str(&fs.read_to_string(&ag_path).unwrap()).unwrap();
        assert_eq!(val1["ridge"]["enabled"], false);
        assert_eq!(val1["ridge"]["Stop"][0]["command"], "echo user-disabled");
        assert_eq!(val1["ridge"]["Stop"].as_array().unwrap().len(), 1);
        assert!(val1["ridge-hooks"]["SessionStart"][0]["command"].is_string());

        uninstall_agent(&fs, exe, AgentId::Antigravity).unwrap();
        let after_uninst1: Value = serde_json::from_str(&fs.read_to_string(&ag_path).unwrap()).unwrap();
        assert_eq!(after_uninst1["ridge"]["enabled"], false);
        assert_eq!(after_uninst1["ridge"]["Stop"][0]["command"], "echo user-disabled");
        assert!(after_uninst1.get("ridge-hooks").is_none());

        // Case 2: Disabled "ridge" group contains both user hook and Ridge hook.
        // status_for -> needs_update; sync_paths does NOT re-enable on startup; explicit install
        // moves Ridge hooks into "ridge-hooks" without touching "ridge.enabled: false" or user hook.
        let ridge_stop = command_for(exe, AgentId::Antigravity, "Stop");
        fs.write_string(
            &ag_path,
            &serde_json::to_string_pretty(&json!({
                "ridge": {
                    "enabled": false,
                    "Stop": [
                        { "type": "command", "command": "echo user-disabled" },
                        { "type": "command", "command": ridge_stop, "timeout": 10 }
                    ]
                }
            }))
            .unwrap(),
        )
        .unwrap();
        assert_eq!(status_for(&fs, exe, AgentId::Antigravity, false).state, "needs_update");
        sync_paths(&fs, exe, false);
        let after_sync2: Value = serde_json::from_str(&fs.read_to_string(&ag_path).unwrap()).unwrap();
        assert_eq!(after_sync2["ridge"]["enabled"], false);
        assert!(after_sync2.get("ridge-hooks").is_none());

        let installed2 = install_agent(&fs, exe, AgentId::Antigravity, false).unwrap();
        assert_eq!(installed2.state, "installed");
        let val2: Value = serde_json::from_str(&fs.read_to_string(&ag_path).unwrap()).unwrap();
        assert_eq!(val2["ridge"]["enabled"], false);
        assert_eq!(val2["ridge"]["Stop"].as_array().unwrap().len(), 1);
        assert_eq!(val2["ridge"]["Stop"][0]["command"], "echo user-disabled");
        assert!(val2["ridge-hooks"]["Stop"][0]["command"].is_string());

        // Case 3: Disabled "ridge" group contains ONLY Ridge hooks (no user content).
        // sync_paths does NOT re-enable on startup; explicit install re-enables "ridge" in place.
        let _ = uninstall_agent(&fs, exe, AgentId::Antigravity).unwrap();
        fs.write_string(
            &ag_path,
            &serde_json::to_string_pretty(&json!({
                "ridge": {
                    "enabled": false,
                    "Stop": [{ "type": "command", "command": ridge_stop, "timeout": 10 }]
                }
            }))
            .unwrap(),
        )
        .unwrap();
        assert_eq!(status_for(&fs, exe, AgentId::Antigravity, false).state, "needs_update");
        sync_paths(&fs, exe, false);
        let after_sync3: Value = serde_json::from_str(&fs.read_to_string(&ag_path).unwrap()).unwrap();
        assert_eq!(after_sync3["ridge"]["enabled"], false);

        let installed3 = install_agent(&fs, exe, AgentId::Antigravity, false).unwrap();
        assert_eq!(installed3.state, "installed");
        let val3: Value = serde_json::from_str(&fs.read_to_string(&ag_path).unwrap()).unwrap();
        assert!(val3["ridge"].get("enabled").is_none());
    }
}
