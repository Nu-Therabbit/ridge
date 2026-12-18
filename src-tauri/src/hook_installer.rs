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
            EventSpec { event: "Stop", matcher: None, timeout: SHORT_TIMEOUT_SECS },
            EventSpec { event: "PreToolUse", matcher: None, timeout: SHORT_TIMEOUT_SECS },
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
    format!("\"{}\" hook {} -e {}", exe.display(), agent.cli_agent(), event)
}

fn is_ridge_command(cmd: &str, agent: AgentId) -> bool {
    let lower = cmd.to_ascii_lowercase();
    if !lower.contains("ridge-notify") {
        return false;
    }
    let needle = format!("hook {}", agent.cli_agent());
    lower.contains(&needle) || (agent == AgentId::Claude && lower.contains("hook claude"))
}

fn detect_indent(raw: &str) -> (&'static str, bool) {
    let trailing_newline = raw.is_empty() || raw.ends_with('\n');
    for line in raw.lines() {
        let trimmed = line.trim_start_matches(' ');
        let spaces = line.len() - trimmed.len();
        if spaces >= 4 && !trimmed.is_empty() {
            return ("    ", trailing_newline);
        }
        if spaces == 2 && !trimmed.is_empty() {
            return ("  ", trailing_newline);
        }
    }
    ("  ", trailing_newline)
}

fn format_json(value: &Value, indent: &str, trailing_newline: bool) -> String {
    let mut buf = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(indent.as_bytes());
    let mut ser = serde_json::Serializer::with_formatter(&mut buf, formatter);
    value.serialize(&mut ser).expect("serializing JSON Value cannot fail");
    let mut s = String::from_utf8(buf).expect("UTF-8 JSON");
    if trailing_newline {
        s.push('\n');
    }
    s
}

fn read_json_or_empty(fs: &dyn ConfigFs, path: &Path) -> Result<(Value, &'static str, bool), String> {
    if !fs.exists(path) {
        return Ok((Value::Object(Map::new()), "  ", true));
    }
    let raw = fs.read_to_string(path).map_err(|e| format!("Failed to read {}: {e}", path.display()))?;
    let (indent, trailing_nl) = detect_indent(&raw);
    let trimmed = raw.trim().trim_start_matches('\u{feff}');
    if trimmed.is_empty() {
        return Ok((Value::Object(Map::new()), indent, trailing_nl));
    }
    let val: Value = serde_json::from_str(trimmed).map_err(|e| format!("Invalid JSON in {}: {e}", path.display()))?;
    if !val.is_object() {
        return Err(format!("Expected JSON object in {}", path.display()));
    }
    Ok((val, indent, trailing_nl))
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

fn check_antigravity(root: &Value, exe: &Path, expected: &[EventSpec]) -> (bool, bool) {
    let Some(ridge) = root.get("ridge").and_then(Value::as_object) else {
        return (false, false);
    };
    let enabled = ridge.get("enabled").and_then(Value::as_bool) == Some(true);
    let mut matched = 0usize;
    for spec in expected {
        let want_cmd = command_for(exe, AgentId::Antigravity, spec.event);
        let ok = ridge.get(spec.event).and_then(Value::as_array).is_some_and(|arr| {
            arr.iter()
                .any(|h| entry_command(h).is_some_and(|c| c.eq_ignore_ascii_case(&want_cmd)))
        });
        if ok {
            matched += 1;
        }
    }
    (true, enabled && matched == expected.len())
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

fn strip_nested_ridge(hooks: &mut Map<String, Value>, agent: AgentId) {
    let keys: Vec<String> = hooks.keys().cloned().collect();
    for key in keys {
        let Some(groups) = hooks.get_mut(&key).and_then(Value::as_array_mut) else {
            continue;
        };
        groups.retain_mut(|group| {
            let Some(inner) = group.get_mut("hooks").and_then(Value::as_array_mut) else {
                return true;
            };
            inner.retain(|h| !entry_command(h).is_some_and(|c| is_ridge_command(c, agent)));
            !inner.is_empty()
        });
        if groups.is_empty() {
            hooks.remove(&key);
        }
    }
}

fn strip_cursor_ridge(hooks: &mut Map<String, Value>) {
    let keys: Vec<String> = hooks.keys().cloned().collect();
    for key in keys {
        let Some(arr) = hooks.get_mut(&key).and_then(Value::as_array_mut) else {
            continue;
        };
        arr.retain(|h| !entry_command(h).is_some_and(|c| is_ridge_command(c, AgentId::Cursor)));
        if arr.is_empty() {
            hooks.remove(&key);
        }
    }
}

pub fn install_agent(fs: &dyn ConfigFs, exe: &Path, agent: AgentId, codex_approvals: bool) -> Result<AgentHookStatus, String> {
    let path = agent.config_path(fs).ok_or_else(|| "Home directory not found".to_string())?;
    let (mut root, indent, trailing_nl) = read_json_or_empty(fs, &path)?;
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
            let mut ridge = Map::new();
            ridge.insert("enabled".into(), Value::Bool(true));
            for spec in &specs {
                ridge.insert(
                    spec.event.into(),
                    Value::Array(vec![json!({
                        "command": command_for(exe, AgentId::Antigravity, spec.event),
                    })]),
                );
            }
            root_obj.insert("ridge".into(), Value::Object(ridge));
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

    let formatted = format_json(&root, indent, trailing_nl);
    fs.write_string(&path, &formatted)
        .map_err(|e| format!("Failed to write {}: {e}", path.display()))?;
    Ok(status_for(fs, exe, agent, codex_approvals))
}

pub fn uninstall_agent(fs: &dyn ConfigFs, exe: &Path, agent: AgentId) -> Result<AgentHookStatus, String> {
    let path = agent.config_path(fs).ok_or_else(|| "Home directory not found".to_string())?;
    if !fs.exists(&path) {
        return Ok(status_for(fs, exe, agent, false));
    }
    let (mut root, indent, trailing_nl) = read_json_or_empty(fs, &path)?;
    let root_obj = root.as_object_mut().ok_or_else(|| "Expected JSON object".to_string())?;

    match agent {
        AgentId::Claude | AgentId::Codex => {
            if let Some(hooks) = root_obj.get_mut("hooks").and_then(Value::as_object_mut) {
                strip_nested_ridge(hooks, agent);
                if hooks.is_empty() {
                    root_obj.remove("hooks");
                }
            }
        }
        AgentId::Antigravity => {
            root_obj.remove("ridge");
        }
        AgentId::Cursor => {
            if let Some(hooks) = root_obj.get_mut("hooks").and_then(Value::as_object_mut) {
                strip_cursor_ridge(hooks);
                if hooks.is_empty() {
                    root_obj.remove("hooks");
                }
            }
        }
    }

    let formatted = format_json(&root, indent, trailing_nl);
    fs.write_string(&path, &formatted)
        .map_err(|e| format!("Failed to write {}: {e}", path.display()))?;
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

        // Antigravity preserved customTool.
        let ag_val: Value = serde_json::from_str(&fs.read_to_string(&ag_path).unwrap()).unwrap();
        assert_eq!(ag_val["customTool"]["enabled"], true);
        assert_eq!(ag_val["ridge"]["enabled"], true);

        // Cursor preserved user stop hook.
        let cursor_val: Value = serde_json::from_str(&fs.read_to_string(&cursor_path).unwrap()).unwrap();
        assert_eq!(cursor_val["hooks"]["stop"].as_array().unwrap().len(), 2);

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
}
