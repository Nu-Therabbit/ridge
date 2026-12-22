//! Hook payload reduction and reply formatting for `ridge-notify hook <agent>` (Claude Code, Codex, Antigravity, Cursor).
//! What each agent's events mean follows BrimDeck (Apache-2.0, github.com/MoFeng2223/BrimDeck),
//! src/BrimDeck.Protocol/AgentHook.cs (commit 8a7ba429). Copyright the BrimDeck authors; modified for Ridge.

use std::collections::HashSet;

use serde_json::{json, Map, Value};

use crate::hook_agent::AgentId;
use crate::notify_wire::{self, Decision, Hook, Reply, Request};

/// 8 MiB cap on stdin so huge file-write payloads parse without risking OOM.
pub const MAX_STDIN: usize = 8 * 1024 * 1024;
const MAX_PREVIEW_CHARS: usize = 4_000;
const MAX_NOTICE_CHARS: usize = 400;
const MAX_SESSION_ID_CHARS: usize = 128;
const MAX_CWD_CHARS: usize = 512;
const MAX_TOOL_CHARS: usize = 128;

#[derive(Debug, Clone, PartialEq)]
pub enum ReplyContext {
    NotifyOnly,
    Approval {
        shortened: bool,
        suggestions: Vec<Value>,
        updated_input: Option<Value>,
    },
    Question {
        original_questions: Value,
        question_texts: Vec<String>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Prepared {
    pub request: Request,
    pub context: ReplyContext,
}

pub fn is_supported_agent(agent: &str) -> bool {
    AgentId::parse(agent).is_some()
}

/// What the agent reads from a hook that decides nothing. Antigravity wants JSON, and a decision that lets its loop end
/// on Stop; before a tool runs it reads what is printed as a decision, so nothing is. The others want silence.
pub fn quiet_reply(agent: &str, event: Option<&str>) -> Option<&'static str> {
    if AgentId::parse(agent) != Some(AgentId::Antigravity) {
        return None;
    }
    match event.map(str::trim) {
        Some("PreToolUse" | "pre_tool_execution") => None,
        Some("Stop") => Some(r#"{"decision":"stop"}"#),
        _ => Some("{}"),
    }
}

fn opt_str<'a>(obj: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    obj.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
}

fn opt_raw_str<'a>(obj: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    obj.get(key).and_then(Value::as_str).filter(|s| !s.trim().is_empty())
}

fn is_combining_mark(ch: char) -> bool {
    matches!(
        ch,
        '\u{0300}'..='\u{036F}'
            | '\u{0E31}'
            | '\u{0E34}'..='\u{0E3A}'
            | '\u{0E47}'..='\u{0E4E}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{200D}'
    )
}

fn truncate_chars(text: &str, max_chars: usize) -> (String, bool) {
    let mut cut_at = None;
    for (count, (idx, _)) in text.char_indices().enumerate() {
        if count == max_chars {
            cut_at = Some(idx);
            break;
        }
    }
    let Some(mut idx) = cut_at else {
        return (text.to_owned(), false);
    };
    while idx > 0 {
        let next_combining = text[idx..].chars().next().is_some_and(is_combining_mark);
        let prev_zwj = text[..idx].chars().next_back() == Some('\u{200D}');
        if !next_combining && !prev_zwj {
            break;
        }
        if let Some((prev_idx, _)) = text[..idx].char_indices().next_back() {
            idx = prev_idx;
        } else {
            idx = 0;
            break;
        }
    }
    (text[..idx].to_owned(), true)
}

fn bound_opt(value: Option<&str>, max_chars: usize) -> Option<String> {
    value.map(|v| truncate_chars(v, max_chars).0)
}

/// One hook call: who makes it, about which session, and how long it may wait.
#[derive(Clone, Copy)]
struct Turn<'a> {
    agent: AgentId,
    session_id: Option<&'a str>,
    cwd: Option<&'a str>,
    timeout: u64,
}

impl Turn<'_> {
    fn session(&self) -> Option<String> {
        bound_opt(self.session_id, MAX_SESSION_ID_CHARS)
    }

    fn folder(&self) -> Option<String> {
        bound_opt(self.cwd, MAX_CWD_CHARS)
    }

    fn request(&self, timeout: u64, notify_only: bool, event: Value) -> Request {
        Request {
            hook: Some(Hook {
                agent: self.agent.cli_agent().into(),
                timeout,
                notify_only,
                event,
            }),
            ..Default::default()
        }
    }

    /// A message the agent does not wait on.
    fn tell(&self, event: Value) -> Prepared {
        Prepared {
            request: self.request(self.timeout.clamp(1, 10), true, event),
            context: ReplyContext::NotifyOnly,
        }
    }

    fn state(&self, event_name: &str, phase: &str, tool: Option<&str>) -> Prepared {
        self.tell(json!({
            "kind": "state",
            "event": event_name,
            "sessionId": self.session(),
            "cwd": self.folder(),
            "phase": phase,
            "tool": tool.map(|t| truncate_chars(t, MAX_TOOL_CHARS).0),
        }))
    }

    fn notice(&self, event_name: &str, title: &str, body: &str) -> Prepared {
        self.tell(json!({
            "kind": "notice",
            "event": event_name,
            "sessionId": self.session(),
            "cwd": self.folder(),
            "title": truncate_chars(title, 120).0,
            "body": truncate_chars(body, MAX_NOTICE_CHARS).0,
        }))
    }

    /// Something to answer in the agent itself.
    fn notice_only(&self, tool: &str, title: &str, body: &str) -> Prepared {
        self.tell(json!({
            "kind": "notice_only",
            "sessionId": self.session(),
            "cwd": self.folder(),
            "tool": truncate_chars(tool, MAX_TOOL_CHARS).0,
            "title": truncate_chars(title, 120).0,
            "body": truncate_chars(body, MAX_NOTICE_CHARS).0,
        }))
    }
}

pub fn oversized_stdin_notice_for(agent: &str, event_override: Option<&str>, timeout: u64) -> Prepared {
    let agent = AgentId::parse(agent).unwrap_or(AgentId::Claude);
    let label = agent.name();
    let title = if event_override.map(str::trim) == Some("PermissionRequest") {
        format!("{label} needs approval")
    } else {
        format!("{label} needs attention")
    };
    Turn { agent, session_id: None, cwd: None, timeout }.notice_only(
        "hook",
        &title,
        &format!("Hook payload exceeded 8 MiB — answer in {label}"),
    )
}

fn destination_label(obj: &Map<String, Value>) -> Result<Option<&'static str>, ()> {
    let Some(raw) = obj.get("destination") else {
        return Ok(None);
    };
    let Some(dest) = raw.as_str().map(str::trim).filter(|s| !s.is_empty()) else {
        return Err(());
    };
    match dest {
        "session" => Ok(Some("session")),
        "localSettings" => Ok(Some("local settings")),
        "projectSettings" => Ok(Some("project settings")),
        "userSettings" => Ok(Some("user settings")),
        "cliArg" => Ok(Some("CLI session")),
        _ => Err(()),
    }
}

fn suggestion_label(s: &Value) -> Option<String> {
    let obj = s.as_object()?;
    let kind = obj.get("type").and_then(Value::as_str)?;
    let dest = destination_label(obj).ok()?;
    let with_dest = |base: String| match dest {
        Some(d) => format!("{base} ({d})"),
        None => base,
    };

    match kind {
        "setMode" => {
            let mode = opt_str(obj, "mode")?;
            Some(with_dest(format!("Set mode: {mode}")))
        }
        "addRules" => {
            let behavior = match opt_str(obj, "behavior")? {
                "allow" => "Always allow",
                "deny" => "Always deny",
                "ask" => "Always ask",
                _ => return None,
            };
            let rules = obj.get("rules").and_then(Value::as_array)?;
            if rules.is_empty() {
                return None;
            }
            let mut formatted = Vec::with_capacity(rules.len());
            for rule in rules {
                let ro = rule.as_object()?;
                let tool = opt_str(ro, "toolName")?;
                if let Some(content) = opt_raw_str(ro, "ruleContent") {
                    formatted.push(format!("{tool}({content})"));
                } else {
                    formatted.push(tool.to_owned());
                }
            }
            Some(with_dest(format!("{behavior} {}", formatted.join(", "))))
        }
        "addDirectories" => {
            let dirs = obj.get("directories").and_then(Value::as_array)?;
            if dirs.is_empty() {
                return None;
            }
            let mut list = Vec::with_capacity(dirs.len());
            for d in dirs {
                let s = d.as_str().filter(|s| !s.trim().is_empty())?;
                list.push(s);
            }
            let base = if list.len() == 1 {
                format!("Add directory: {}", list[0])
            } else {
                format!("Add directories: {}", list.join(", "))
            };
            Some(with_dest(base))
        }
        _ => None,
    }
}

/// The paths of a request, and for each what it is where the input says so (`source`, `destination`): a move reads the same
/// both ways round otherwise.
fn extract_paths<'a>(input: &'a Map<String, Value>, consumed: &mut HashSet<&'a str>) -> (Vec<String>, Vec<Option<&'static str>>) {
    let mut found: Vec<(String, Option<&'static str>)> = Vec::new();
    let mut add = |p: &str, role: Option<&'static str>| {
        // As given: a space at its end can make it another path, and the page shows it.
        // One with a role stays beside the same path without one.
        if !p.trim().is_empty() && !found.iter().any(|(path, had)| path == p && (role.is_none() || *had == role)) {
            found.push((p.to_owned(), role));
        }
    };
    for key in ["file_path", "path", "notebook_path", "target_file", "source", "destination"] {
        if let Some(s) = input.get(key).and_then(Value::as_str) {
            if !s.trim().is_empty() {
                add(s, match key { "source" => Some("source"), "destination" => Some("destination"), _ => None });
                consumed.insert(key);
            }
        }
    }
    if let Some(arr) = input.get("paths").and_then(Value::as_array) {
        let all_non_empty_strings = !arr.is_empty()
            && arr
                .iter()
                .all(|item| item.as_str().is_some_and(|s| !s.trim().is_empty()));
        for item in arr {
            if let Some(s) = item.as_str() {
                add(s, None);
            }
        }
        if all_non_empty_strings {
            consumed.insert("paths");
        }
    }
    if let Some(edits) = input.get("edits").and_then(Value::as_array) {
        for edit in edits {
            if let Some(s) = edit.as_object().and_then(|o| o.get("file_path")).and_then(Value::as_str) {
                add(s, None);
            }
        }
    }
    found.into_iter().unzip()
}

fn extract_command<'a>(tool: &str, input: &'a Map<String, Value>, consumed: &mut HashSet<&'a str>) -> Option<String> {
    let key = match tool {
        "Bash" => "command",
        "WebFetch" => "url",
        "WebSearch" => "query",
        "Glob" | "Grep" => "pattern",
        "Edit" => {
            return match input.get("replace_all").and_then(Value::as_bool) {
                Some(true) => {
                    consumed.insert("replace_all");
                    Some("replace_all: true".to_owned())
                }
                Some(false) => {
                    consumed.insert("replace_all");
                    None
                }
                None => None,
            };
        }
        "MultiEdit" => {
            if let Some(edits) = input.get("edits").and_then(Value::as_array) {
                let flagged: Vec<usize> = edits
                    .iter()
                    .enumerate()
                    .filter_map(|(i, e)| (e.as_object()?.get("replace_all").and_then(Value::as_bool) == Some(true)).then_some(i + 1))
                    .collect();
                if !flagged.is_empty() {
                    if edits.len() == 1 || flagged.len() == edits.len() {
                        return Some("replace_all: true".to_owned());
                    }
                    let labels: Vec<String> = flagged.into_iter().map(|n| format!("Edit {n}")).collect();
                    return Some(format!("replace_all: true ({})", labels.join(", ")));
                }
            }
            return None;
        }
        "NotebookEdit" => {
            let mut parts = Vec::new();
            for k in ["edit_mode", "cell_type", "cell_id"] {
                if let Some(v) = opt_str(input, k) {
                    consumed.insert(k);
                    parts.push(v);
                }
            }
            return (!parts.is_empty()).then(|| parts.join(" · "));
        }
        _ => {
            for k in ["command", "url", "query", "pattern"] {
                if let Some(v) = opt_raw_str(input, k) {
                    consumed.insert(k);
                    return Some(v.to_owned());
                }
            }
            return None;
        }
    };
    opt_raw_str(input, key).map(|v| {
        consumed.insert(key);
        v.to_owned()
    })
}

fn preview_may_shorten(tool: &str) -> bool {
    matches!(tool, "Write" | "Edit" | "MultiEdit" | "NotebookEdit" | "Bash" | "WebFetch")
}

fn extract_preview_and_extra(tool: &str, input: &Map<String, Value>, consumed: &HashSet<&str>) -> (Option<String>, Option<String>) {
    let mut used: HashSet<&str> = consumed.clone();
    let primary = match tool {
        "Write" => input
            .get("content")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(|s| {
                used.insert("content");
                s.to_owned()
            }),
        "Edit" => {
            let old = input.get("old_string").and_then(Value::as_str);
            let new = input.get("new_string").and_then(Value::as_str);
            if old.is_some() {
                used.insert("old_string");
            }
            if new.is_some() {
                used.insert("new_string");
            }
            let old = old.unwrap_or("");
            let new = new.unwrap_or("");
            if old.is_empty() && new.is_empty() {
                None
            } else {
                Some(format!("- {old}\n+ {new}"))
            }
        }
        "MultiEdit" => {
            let edits = input.get("edits").and_then(Value::as_array);
            if let Some(edits) = edits {
                let mut parts = Vec::new();
                let mut all_clean = true;
                for (i, e) in edits.iter().enumerate() {
                    let Some(o) = e.as_object() else {
                        all_clean = false;
                        continue;
                    };
                    let only_known = o.iter().all(|(ek, ev)| match ek.as_str() {
                        "old_string" | "new_string" | "file_path" => ev.is_string(),
                        "replace_all" => ev.is_boolean(),
                        _ => false,
                    });
                    if !only_known {
                        all_clean = false;
                    }
                    let old = o.get("old_string").and_then(Value::as_str).unwrap_or("");
                    let new = o.get("new_string").and_then(Value::as_str).unwrap_or("");
                    let ra = if o.get("replace_all").and_then(Value::as_bool) == Some(true) {
                        " (replace_all: true)"
                    } else {
                        ""
                    };
                    parts.push(format!("Edit {}{ra}:\n- {old}\n+ {new}", i + 1));
                }
                if all_clean {
                    used.insert("edits");
                }
                (!parts.is_empty() && all_clean).then(|| parts.join("\n\n"))
            } else {
                None
            }
        }
        "NotebookEdit" => input
            .get("new_source")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(|s| {
                used.insert("new_source");
                s.to_owned()
            }),
        "Bash" => {
            if let Some(s) = input.get("description").and_then(Value::as_str) {
                used.insert("description");
                let t = s.trim();
                (!t.is_empty()).then(|| t.to_owned())
            } else {
                None
            }
        }
        "WebFetch" => {
            if let Some(s) = input.get("prompt").and_then(Value::as_str) {
                used.insert("prompt");
                let t = s.trim();
                (!t.is_empty()).then(|| t.to_owned())
            } else {
                None
            }
        }
        _ => None,
    };

    let mut rest = Map::new();
    for (k, v) in input {
        if used.contains(k.as_str()) {
            continue;
        }
        rest.insert(k.clone(), v.clone());
    }
    let extra = (!rest.is_empty()).then(|| serde_json::to_string_pretty(&rest).ok()).flatten();
    (primary, extra)
}

fn prepare_question(input: &Map<String, Value>, turn: Turn) -> Option<Prepared> {
    let original_questions = input.get("questions")?.clone();
    let arr = original_questions.as_array()?;
    if arr.is_empty() {
        return None;
    }

    let mut question_texts = Vec::with_capacity(arr.len());
    let mut parsed_questions = Vec::with_capacity(arr.len());

    for q in arr {
        let qo = q.as_object()?;
        let q_text = opt_raw_str(qo, "question")?.to_owned();
        let header = opt_str(qo, "header").map(str::to_owned);
        let multi = qo
            .get("multiSelect")
            .or_else(|| qo.get("multi_select"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let mut options = Vec::new();
        if let Some(raw_opts) = qo.get("options").and_then(Value::as_array) {
            for opt in raw_opts {
                match opt {
                    Value::String(s) => {
                        if !s.trim().is_empty() {
                            options.push((s.clone(), None));
                        }
                    }
                    Value::Object(oo) => {
                        let Some(label) = opt_raw_str(oo, "label") else { continue };
                        let desc = opt_str(oo, "description").map(str::to_owned);
                        options.push((label.to_owned(), desc));
                    }
                    _ => {}
                }
            }
        }
        question_texts.push(q_text.clone());
        parsed_questions.push((q_text, header, multi, options));
    }

    let qs: Vec<Value> = parsed_questions
        .iter()
        .map(|(q_text, header, multi, options)| {
            let opts: Vec<Value> = options
                .iter()
                .map(|(label, desc)| {
                    let mut m = Map::new();
                    m.insert("label".into(), Value::String(label.clone()));
                    if let Some(d) = desc {
                        m.insert("description".into(), Value::String(d.clone()));
                    }
                    Value::Object(m)
                })
                .collect();
            json!({
                "question": q_text,
                "header": header,
                "multiSelect": multi,
                "options": opts,
            })
        })
        .collect();
    let req = turn.request(
        turn.timeout,
        false,
        json!({
            "kind": "question",
            "sessionId": turn.session(),
            "cwd": turn.folder(),
            "tool": "AskUserQuestion",
            "questions": qs,
            "shortened": false,
        }),
    );
    if notify_wire::encode(&req).is_some() {
        return Some(Prepared {
            request: req,
            context: ReplyContext::Question { original_questions, question_texts },
        });
    }

    let label = turn.agent.name();
    Some(turn.notice_only(
        "AskUserQuestion",
        &format!("{label} has a question"),
        &format!("Question is too large to show in full — answer in {label}"),
    ))
}

fn prepare_approval(obj: &Map<String, Value>, turn: Turn) -> Option<Prepared> {
    let tool = opt_str(obj, "tool_name")?;
    let raw_tool_input = obj.get("tool_input").cloned();
    let input = raw_tool_input.as_ref().and_then(Value::as_object).cloned().unwrap_or_default();

    if tool == "AskUserQuestion" {
        return prepare_question(&input, turn);
    }

    let mut consumed = HashSet::new();
    let base_command = extract_command(tool, &input, &mut consumed);
    let (paths, path_roles) = extract_paths(&input, &mut consumed);
    let non_object_input = raw_tool_input.as_ref().is_some_and(|v| !v.is_null() && !v.is_object());
    let may_shorten = preview_may_shorten(tool) && !non_object_input;
    let (command, mut preview) = if non_object_input {
        (
            base_command,
            raw_tool_input.as_ref().and_then(|v| serde_json::to_string_pretty(v).ok()),
        )
    } else {
        let (primary, extra) = extract_preview_and_extra(tool, &input, &consumed);
        if may_shorten {
            // Keep approval-relevant extra flags (e.g. Bash `dangerouslyDisableSandbox`) in `command`
            // so shortening/dropping `preview` can never hide them.
            let combined_cmd = match (base_command, extra) {
                (Some(c), Some(e)) => Some(format!("{c}\n\n{e}")),
                (Some(c), None) => Some(c),
                (None, Some(e)) => Some(e),
                (None, None) => None,
            };
            (combined_cmd, primary)
        } else {
            (base_command, extra)
        }
    };
    let updated_input = (tool == "ExitPlanMode").then(|| raw_tool_input.unwrap_or_else(|| json!({})));
    let mut shortened = false;

    if may_shorten {
        if let Some(p) = &preview {
            let (cut_text, cut) = truncate_chars(p, MAX_PREVIEW_CHARS);
            if cut {
                preview = Some(cut_text);
                shortened = true;
            }
        }
    }

    let usable_suggestions: Vec<(String, Value)> = obj
        .get("permission_suggestions")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|s| suggestion_label(s).map(|label| (label, s.clone())))
                .collect()
        })
        .unwrap_or_default();

    let bounded_session = turn.session();
    let bounded_cwd = turn.folder();

    let build_request = |cur_preview: Option<&str>, is_shortened: bool, with_suggestions: bool| {
        let suggestions_meta: Vec<Value> = if !is_shortened && with_suggestions {
            usable_suggestions
                .iter()
                .enumerate()
                .map(|(i, (label, _))| json!({ "id": format!("suggestion-{i}"), "label": label }))
                .collect()
        } else {
            Vec::new()
        };
        turn.request(
            turn.timeout,
            false,
            json!({
                "kind": "approval",
                "sessionId": bounded_session,
                "cwd": bounded_cwd,
                "tool": tool,
                "command": command,
                "paths": paths,
                "pathRoles": path_roles,
                "preview": cur_preview,
                "shortened": is_shortened,
                "suggestions": suggestions_meta,
            }),
        )
    };

    let mut cur_preview = preview;
    loop {
        let attempts: &[bool] = if !shortened && !usable_suggestions.is_empty() { &[true, false] } else { &[false] };
        for &with_suggestions in attempts {
            let req = build_request(cur_preview.as_deref(), shortened, with_suggestions);
            if notify_wire::encode(&req).is_some() {
                let suggestions = if !shortened && with_suggestions {
                    usable_suggestions.into_iter().map(|(_, s)| s).collect()
                } else {
                    Vec::new()
                };
                return Some(Prepared {
                    request: req,
                    context: ReplyContext::Approval {
                        shortened,
                        suggestions,
                        updated_input: updated_input.clone(),
                    },
                });
            }
        }
        if !may_shorten {
            break;
        }
        let Some(p) = cur_preview.take() else {
            break;
        };
        shortened = true;
        let len = p.chars().count();
        if len > 256 {
            let (next, _) = truncate_chars(&p, len / 2);
            cur_preview = Some(next);
        }
    }

    let label = turn.agent.name();
    Some(turn.notice_only(
        tool,
        &format!("{label} needs approval"),
        &format!("Request is too large to show in full — answer in {label}"),
    ))
}

/// Reduces a Claude Code hook stdin payload into a pipe request and reply context.
/// Returns `None` if the payload is invalid or an unsupported event.
pub fn prepare(stdin_json: &str, event_override: Option<&str>, timeout: u64) -> Option<Prepared> {
    let value: Value = serde_json::from_str(stdin_json).ok()?;
    let obj = value.as_object()?;
    // Cursor runs Claude Code's hooks too; only Cursor's own hooks report its sessions.
    if obj.contains_key("cursor_version") {
        return None;
    }
    let event_name = event_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| opt_str(obj, "hook_event_name"))?;
    let turn = Turn {
        agent: AgentId::Claude,
        session_id: opt_str(obj, "session_id"),
        cwd: opt_str(obj, "cwd"),
        timeout,
    };

    match event_name {
        "PermissionRequest" => prepare_approval(obj, turn),
        "Stop" | "SubagentStop" | "StopFailure" => {
            let raw_msg = opt_str(obj, "last_assistant_message")
                .or_else(|| opt_str(obj, "message"))
                .or_else(|| opt_str(obj, "error"))
                .unwrap_or(if event_name == "StopFailure" { "Turn failed" } else { "Turn complete" });
            let title = match event_name {
                "SubagentStop" => "Claude Code subagent finished",
                "StopFailure" => "Claude Code failed",
                _ => "Claude Code finished",
            };
            Some(turn.notice(event_name, title, raw_msg))
        }
        "Notification" => {
            let title = opt_str(obj, "title").unwrap_or("Claude Code");
            let (title, _) = truncate_chars(title, 120);
            let raw_msg = opt_str(obj, "message").unwrap_or("");
            let (body, _) = truncate_chars(raw_msg, MAX_NOTICE_CHARS);
            let event = json!({
                "kind": "notice",
                "event": "Notification",
                "notificationType": opt_str(obj, "notification_type"),
                "sessionId": turn.session(),
                "cwd": turn.folder(),
                "title": title,
                "body": body,
            });
            Some(turn.tell(event))
        }
        "SessionStart" | "UserPromptSubmit" | "PreToolUse" | "PostToolUse" | "PostToolUseFailure" | "SessionEnd" => {
            let phase = match event_name {
                "SessionStart" => "idle",
                "SessionEnd" => "stopped",
                _ => "working",
            };
            let tool = (event_name == "PreToolUse")
                .then(|| opt_str(obj, "tool_name"))
                .flatten();
            Some(turn.state(event_name, phase, tool))
        }
        _ => None,
    }
}

fn codex_synthetic_turn(obj: &Map<String, Value>, cwd: Option<&str>) -> bool {
    if opt_str(obj, "source") == Some("fork") {
        return true;
    }
    let has_transcript = opt_str(obj, "transcript_path").is_some();
    if has_transcript {
        return false;
    }
    let prompt_app = opt_str(obj, "prompt")
        .or_else(|| opt_str(obj, "message"))
        .is_some_and(|p| p.starts_with("This is an app-generated request"));
    let project_memories = opt_str(obj, "project").is_some_and(|p| p == "memories")
        || cwd.is_some_and(|c| c.trim_end_matches(['\\', '/']).ends_with("memories"));
    prompt_app || project_memories
}

fn prepare_codex(obj: &Map<String, Value>, event_name: &str, turn: Turn) -> Option<Prepared> {
    if codex_synthetic_turn(obj, turn.cwd) {
        return None;
    }
    match event_name {
        "SessionStart" => Some(turn.state(event_name, "idle", None)),
        "UserPromptSubmit" | "PostToolUse" => Some(turn.state(event_name, "working", opt_str(obj, "tool_name"))),
        "SessionEnd" => Some(turn.state(event_name, "stopped", None)),
        "Interrupt" => Some(turn.state(event_name, "idle", None)),
        "Stop" => {
            let body = opt_str(obj, "last_assistant_message")
                .or_else(|| opt_str(obj, "message"))
                .unwrap_or("Turn complete");
            Some(turn.notice("Stop", "Codex finished", body))
        }
        "PreToolUse" if opt_str(obj, "tool_name") == Some("request_user_input") => {
            Some(turn.notice_only("request_user_input", "Codex has a question", "Answer in Codex"))
        }
        "PermissionRequest" => {
            let mut prep = prepare_approval(obj, turn)?;
            if let Some(ev) = prep.request.hook.as_mut().and_then(|h| h.event.as_object_mut()) {
                ev.insert("suggestions".into(), json!([]));
            }
            if let ReplyContext::Approval { suggestions, .. } = &mut prep.context {
                suggestions.clear();
            }
            Some(prep)
        }
        _ => None,
    }
}

fn antigravity_tool_name<'a>(obj: &'a Map<String, Value>) -> Option<&'a str> {
    opt_str(obj, "tool_name")
        .or_else(|| opt_str(obj, "toolName"))
        .or_else(|| obj.get("tool_call").and_then(Value::as_object).and_then(|m| opt_str(m, "name")))
        .or_else(|| obj.get("toolCall").and_then(Value::as_object).and_then(|m| opt_str(m, "name")))
}

fn prepare_antigravity(obj: &Map<String, Value>, event_name: &str, turn: Turn) -> Option<Prepared> {
    match event_name {
        "SessionStart" => Some(turn.state(event_name, "idle", None)),
        "UserPromptSubmit" | "PreInvocation" | "PostToolUse" | "post_tool_execution" => Some(turn.state(event_name, "working", antigravity_tool_name(obj))),
        "PreToolUse" | "pre_tool_execution" => {
            let tool = antigravity_tool_name(obj);
            if tool == Some("ask_question") {
                Some(turn.notice_only("ask_question", "Antigravity has a question", "Answer in Antigravity"))
            } else {
                Some(turn.state(event_name, "working", tool))
            }
        }
        "Stop" => {
            // The reason comes as an enum's name ("USER_CANCELED") or in lower case ("error"), by the version.
            let reason: String = opt_str(obj, "terminationReason")
                .or_else(|| opt_str(obj, "termination_reason"))
                .unwrap_or("")
                .chars()
                .filter(char::is_ascii_alphanumeric)
                .map(|c| c.to_ascii_lowercase())
                .collect();
            if reason == "usercanceled" {
                return Some(turn.state("Stop", "idle", None));
            }
            let fully_idle = obj.get("fullyIdle").or_else(|| obj.get("fully_idle")).and_then(Value::as_bool);
            let continuation = obj
                .get("continuationActive")
                .or_else(|| obj.get("continuation_active"))
                .and_then(Value::as_bool);
            let not_idle = fully_idle == Some(false) || continuation == Some(true);
            if not_idle {
                return Some(turn.state("Stop", "working", None));
            }
            let error = opt_str(obj, "error");
            if reason == "error" || error.is_some() {
                let body = error.unwrap_or("Turn failed");
                return Some(turn.notice("StopFailure", "Antigravity failed", body));
            }
            let body = opt_str(obj, "last_assistant_message")
                .or_else(|| opt_str(obj, "message"))
                .unwrap_or("Turn complete");
            Some(turn.notice("Stop", "Antigravity finished", body))
        }
        _ => None,
    }
}

fn prepare_cursor(obj: &Map<String, Value>, event_name: &str, turn: Turn) -> Option<Prepared> {
    match event_name {
        "sessionStart" => Some(turn.state(event_name, "idle", None)),
        "beforeSubmitPrompt" | "postToolUse" => Some(turn.state(event_name, "working", opt_str(obj, "tool_name"))),
        "stop" => {
            let status = opt_str(obj, "status");
            if status == Some("aborted") {
                return Some(turn.state("stop", "idle", None));
            }
            let said = opt_str(obj, "last_assistant_message").or_else(|| opt_str(obj, "message"));
            let (event, title, body) = if status == Some("error") {
                ("StopFailure", "Cursor failed", opt_str(obj, "error").or(said).unwrap_or("Turn failed"))
            } else {
                ("Stop", "Cursor finished", said.unwrap_or("Turn complete"))
            };
            Some(turn.notice(event, title, body))
        }
        "sessionEnd" => Some(turn.state(event_name, "stopped", None)),
        _ => None,
    }
}

/// Reduces a hook stdin payload for any supported agent (`claude-code`, `codex`, `antigravity`, `cursor`).
pub fn prepare_for_agent(agent: &str, stdin_json: &str, event_override: Option<&str>, timeout: u64) -> Option<Prepared> {
    let agent = AgentId::parse(agent)?;
    if agent == AgentId::Claude {
        return prepare(stdin_json, event_override, timeout);
    }
    let value: Value = serde_json::from_str(stdin_json).ok()?;
    let obj = value.as_object()?;
    if agent != AgentId::Cursor && obj.contains_key("cursor_version") {
        return None;
    }
    let event_name = event_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| opt_str(obj, "hook_event_name"))
        .or_else(|| opt_str(obj, "event"))?;
    let session_id = opt_str(obj, "session_id")
        .or_else(|| opt_str(obj, "conversation_id"))
        .or_else(|| opt_str(obj, "conversationId"));
    // Cursor names the workspace's folders workspace_roots, Antigravity workspacePaths.
    let cwd = opt_str(obj, "cwd")
        .or_else(|| opt_str(obj, "workspace_root"))
        .or_else(|| opt_str(obj, "workspaceRoot"))
        .or_else(|| {
            ["workspace_roots", "workspacePaths"]
                .iter()
                .find_map(|key| obj.get(*key)?.as_array()?.first()?.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
        });
    let turn = Turn { agent, session_id, cwd, timeout };
    match agent {
        AgentId::Claude => None,
        AgentId::Codex => prepare_codex(obj, event_name, turn),
        AgentId::Antigravity => prepare_antigravity(obj, event_name, turn),
        AgentId::Cursor => prepare_cursor(obj, event_name, turn),
    }
}

/// Formats Ridge's pipe reply into Claude Code's `hookSpecificOutput` JSON.
/// Any reply other than `answered` (with a valid `hook` payload) returns `None` (no decision).
pub fn format_reply(context: &ReplyContext, reply: Option<Reply>) -> Option<Value> {
    let Some(Reply { result, hook: Some(answer), .. }) = reply else {
        return None;
    };
    if result != "answered" {
        return None;
    }

    match context {
        ReplyContext::NotifyOnly => None,
        ReplyContext::Approval { shortened, suggestions, updated_input } => match answer.decision {
            Decision::Allow => {
                let mut decision = Map::new();
                decision.insert("behavior".into(), Value::String("allow".into()));
                if let Some(input) = updated_input {
                    decision.insert("updatedInput".into(), input.clone());
                }
                if let Some(opt) = answer.option.as_deref() {
                    if *shortened {
                        return None;
                    }
                    let idx: usize = opt.strip_prefix("suggestion-")?.parse().ok()?;
                    let suggestion = suggestions.get(idx)?.clone();
                    decision.insert("updatedPermissions".into(), json!([suggestion]));
                }
                Some(json!({
                    "hookSpecificOutput": {
                        "hookEventName": "PermissionRequest",
                        "decision": Value::Object(decision),
                    }
                }))
            }
            Decision::Deny => {
                let mut decision = Map::new();
                decision.insert("behavior".into(), Value::String("deny".into()));
                if let Some(reason) = answer.reason.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    decision.insert("message".into(), Value::String(reason.to_owned()));
                }
                Some(json!({
                    "hookSpecificOutput": {
                        "hookEventName": "PermissionRequest",
                        "decision": Value::Object(decision),
                    }
                }))
            }
            Decision::Answer => None,
        },
        ReplyContext::Question { original_questions, question_texts } => {
            if answer.decision != Decision::Answer || answer.answers.len() != question_texts.len() {
                return None;
            }
            let mut answers_map = Map::new();
            for (q_text, item) in question_texts.iter().zip(&answer.answers) {
                let mut parts: Vec<String> = item
                    .selected
                    .iter()
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect();
                if let Some(typed) = item.text.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    parts.push(typed.to_owned());
                }
                if parts.is_empty() {
                    return None;
                }
                answers_map.insert(q_text.clone(), Value::String(parts.join(", ")));
            }
            Some(json!({
                "hookSpecificOutput": {
                    "hookEventName": "PermissionRequest",
                    "decision": {
                        "behavior": "allow",
                        "updatedInput": {
                            "questions": original_questions,
                            "answers": Value::Object(answers_map),
                        }
                    }
                }
            }))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notify_wire::{Answer, HookAnswer};

    fn suggestion() -> Value {
        json!({
            "type": "addRules",
            "rules": [{ "toolName": "Bash", "ruleContent": "cargo test" }],
            "behavior": "allow",
            "destination": "localSettings"
        })
    }

    #[test]
    fn small_write_keeps_full_preview_and_suggestions() {
        let stdin = serde_json::to_string(&json!({
            "session_id": "s1",
            "cwd": "E:\\Dev\\Ridge",
            "hook_event_name": "PermissionRequest",
            "tool_name": "Write",
            "tool_input": { "file_path": "E:\\Dev\\Ridge\\a.txt", "content": "hello world" },
            "permission_suggestions": [suggestion()]
        }))
        .unwrap();
        let prep = prepare(&stdin, None, 1800).unwrap();
        let h = prep.request.hook.as_ref().unwrap();
        assert!(!h.notify_only);
        assert_eq!(h.event["kind"], "approval");
        assert_eq!(h.event["shortened"], false);
        assert_eq!(h.event["paths"], json!(["E:\\Dev\\Ridge\\a.txt"]));
        assert_eq!(h.event["preview"], "hello world");
        assert_eq!(h.event["suggestions"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn a_move_says_which_path_is_which() {
        let event = |input: Value| {
            let stdin = json!({ "session_id": "s1", "hook_event_name": "PermissionRequest", "tool_name": "mcp__files__move", "tool_input": input }).to_string();
            prepare(&stdin, None, 1800).unwrap().request.hook.unwrap().event
        };
        let moved = event(json!({ "destination": "C:\\b", "source": "C:\\a" }));
        assert_eq!((&moved["paths"], &moved["pathRoles"]), (&json!(["C:\\a", "C:\\b"]), &json!(["source", "destination"])));
        // Onto itself, and with a plain path: each still named once per role.
        let same = event(json!({ "source": "C:\\a", "destination": "C:\\a", "path": "C:\\a" }));
        assert_eq!(same["pathRoles"], json!([null, "source", "destination"]));
        assert_eq!(event(json!({ "path": "C:\\a", "paths": ["C:\\a"] }))["pathRoles"], json!([null]));
        // A path that differs only in a space at its end is another one.
        assert_eq!(event(json!({ "path": "C:\\a\u{a0}", "paths": ["C:\\a", " "] }))["paths"], json!(["C:\\a\u{a0}", "C:\\a"]));
    }

    #[test]
    fn large_write_shortens_preview_and_drops_always_allow_suggestions() {
        let big = "x\n".repeat(50_000);
        let stdin = serde_json::to_string(&json!({
            "session_id": "s1",
            "hook_event_name": "PermissionRequest",
            "tool_name": "Write",
            "tool_input": { "file_path": "E:\\Dev\\Ridge\\big.txt", "content": big },
            "permission_suggestions": [suggestion()]
        }))
        .unwrap();
        let prep = prepare(&stdin, None, 1800).unwrap();
        assert!(notify_wire::encode(&prep.request).is_some());
        let h = prep.request.hook.as_ref().unwrap();
        assert!(!h.notify_only);
        assert_eq!(h.event["kind"], "approval");
        assert_eq!(h.event["shortened"], true);
        assert_eq!(h.event["paths"], json!(["E:\\Dev\\Ridge\\big.txt"]));
        assert_eq!(h.event["suggestions"], json!([]));
        assert!(matches!(prep.context, ReplyContext::Approval { shortened: true, ref suggestions, .. } if suggestions.is_empty()));
    }

    #[test]
    fn huge_key_field_becomes_notice_only_and_returns_no_decision() {
        let huge_cmd = "echo ".to_owned() + &"a".repeat(70_000);
        let stdin = serde_json::to_string(&json!({
            "session_id": "s1",
            "hook_event_name": "PermissionRequest",
            "tool_name": "Bash",
            "tool_input": { "command": huge_cmd }
        }))
        .unwrap();
        let prep = prepare(&stdin, None, 1800).unwrap();
        assert!(notify_wire::encode(&prep.request).is_some());
        let h = prep.request.hook.as_ref().unwrap();
        assert!(h.notify_only);
        assert_eq!(h.event["kind"], "notice_only");
        assert_eq!(prep.context, ReplyContext::NotifyOnly);

        // Even if a reply arrived, NotifyOnly produces no decision.
        let reply = Reply {
            hook: Some(HookAnswer { decision: Decision::Allow, option: None, reason: None, answers: vec![] }),
            ..Reply::new("answered", None)
        };
        assert_eq!(format_reply(&prep.context, Some(reply)), None);
    }

    #[test]
    fn huge_question_key_field_becomes_notice_only() {
        let huge_q = "Pick one: ".to_owned() + &"q".repeat(70_000);
        let stdin = serde_json::to_string(&json!({
            "session_id": "s1",
            "hook_event_name": "PermissionRequest",
            "tool_name": "AskUserQuestion",
            "tool_input": {
                "questions": [{
                    "question": huge_q,
                    "options": [{ "label": "A" }, { "label": "B" }]
                }]
            }
        }))
        .unwrap();
        let prep = prepare(&stdin, None, 1800).unwrap();
        let h = prep.request.hook.as_ref().unwrap();
        assert!(h.notify_only);
        assert_eq!(h.event["kind"], "notice_only");
        assert_eq!(prep.context, ReplyContext::NotifyOnly);
    }

    #[test]
    fn approval_reply_formatting_and_no_decision_rules() {
        let ctx = ReplyContext::Approval { shortened: false, suggestions: vec![suggestion()], updated_input: None };

        let allow = Reply {
            hook: Some(HookAnswer { decision: Decision::Allow, option: None, reason: None, answers: vec![] }),
            ..Reply::new("answered", None)
        };
        assert_eq!(
            format_reply(&ctx, Some(allow)),
            Some(json!({ "hookSpecificOutput": { "hookEventName": "PermissionRequest", "decision": { "behavior": "allow" } } }))
        );

        let always = Reply {
            hook: Some(HookAnswer { decision: Decision::Allow, option: Some("suggestion-0".into()), reason: None, answers: vec![] }),
            ..Reply::new("answered", None)
        };
        assert_eq!(
            format_reply(&ctx, Some(always.clone())),
            Some(json!({ "hookSpecificOutput": { "hookEventName": "PermissionRequest", "decision": { "behavior": "allow", "updatedPermissions": [suggestion()] } } }))
        );

        // Refused when shortened is true.
        let ctx_short = ReplyContext::Approval { shortened: true, suggestions: vec![suggestion()], updated_input: None };
        assert_eq!(format_reply(&ctx_short, Some(always)), None);

        let deny = Reply {
            hook: Some(HookAnswer { decision: Decision::Deny, option: None, reason: Some("not on main".into()), answers: vec![] }),
            ..Reply::new("answered", None)
        };
        assert_eq!(
            format_reply(&ctx, Some(deny)),
            Some(json!({ "hookSpecificOutput": { "hookEventName": "PermissionRequest", "decision": { "behavior": "deny", "message": "not on main" } } }))
        );

        // Every non-answered result yields None.
        for res in ["unanswered", "off", "rejected", "limited", "accepted"] {
            let r = Reply {
                hook: Some(HookAnswer { decision: Decision::Allow, option: None, reason: None, answers: vec![] }),
                ..Reply::new(res, None)
            };
            assert_eq!(format_reply(&ctx, Some(r)), None, "{res}");
        }
        assert_eq!(format_reply(&ctx, None), None);
    }

    #[test]
    fn multi_question_reply_formats_updated_input_with_thai_text() {
        let stdin = serde_json::to_string(&json!({
            "session_id": "s1",
            "hook_event_name": "PermissionRequest",
            "tool_name": "AskUserQuestion",
            "tool_input": {
                "questions": [
                    { "question": "Which DB?", "header": "DB", "multiSelect": false, "options": [{ "label": "SQLite" }, { "label": "Postgres" }] },
                    { "question": "Features?", "header": "Feat", "multiSelect": true, "options": [{ "label": "Auth" }, { "label": "Logs" }] }
                ]
            }
        }))
        .unwrap();
        let prep = prepare(&stdin, None, 1800).unwrap();
        let reply = Reply {
            hook: Some(HookAnswer {
                decision: Decision::Answer,
                option: None,
                reason: None,
                answers: vec![
                    Answer { selected: vec!["SQLite".into()], text: None },
                    Answer { selected: vec!["Auth".into(), "Logs".into()], text: Some("ขอเพิ่ม cache".into()) },
                ],
            }),
            ..Reply::new("answered", None)
        };
        let out = format_reply(&prep.context, Some(reply)).unwrap();
        assert_eq!(out["hookSpecificOutput"]["decision"]["behavior"], "allow");
        assert_eq!(out["hookSpecificOutput"]["decision"]["updatedInput"]["answers"]["Which DB?"], "SQLite");
        assert_eq!(out["hookSpecificOutput"]["decision"]["updatedInput"]["answers"]["Features?"], "Auth, Logs, ขอเพิ่ม cache");
    }

    #[test]
    fn non_interactive_events_are_notify_only() {
        for (ev, kind, phase) in [
            ("Stop", "notice", None),
            ("Notification", "notice", None),
            ("SessionStart", "state", Some("idle")),
            ("PreToolUse", "state", Some("working")),
            ("SessionEnd", "state", Some("stopped")),
        ] {
            let stdin = serde_json::to_string(&json!({
                "session_id": "s1",
                "cwd": "E:\\Dev\\Ridge",
                "hook_event_name": ev,
                "tool_name": "Bash",
                "message": "Done"
            }))
            .unwrap();
            let prep = prepare(&stdin, None, 1800).unwrap();
            let h = prep.request.hook.as_ref().unwrap();
            assert!(h.notify_only);
            assert_eq!(h.event["kind"], kind);
            if let Some(p) = phase {
                assert_eq!(h.event["phase"], p);
            }
            assert_eq!(prep.context, ReplyContext::NotifyOnly);
        }
    }

    #[test]
    fn preserves_raw_whitespace_in_question_keys_and_bash_command() {
        let q_raw = "  Pick one? ";
        let stdin_q = serde_json::to_string(&json!({
            "hook_event_name": "PermissionRequest",
            "tool_name": "AskUserQuestion",
            "tool_input": {
                "questions": [{ "question": q_raw, "options": ["A", "B"] }]
            }
        }))
        .unwrap();
        let prep_q = prepare(&stdin_q, None, 1800).unwrap();
        let reply = Reply {
            hook: Some(HookAnswer {
                decision: Decision::Answer,
                option: None,
                reason: None,
                answers: vec![Answer { selected: vec!["A".into()], text: None }],
            }),
            ..Reply::new("answered", None)
        };
        let out = format_reply(&prep_q.context, Some(reply)).unwrap();
        assert_eq!(out["hookSpecificOutput"]["decision"]["updatedInput"]["answers"][q_raw], "A");

        let cmd_raw = "  echo hi  ";
        let stdin_cmd = serde_json::to_string(&json!({
            "hook_event_name": "PermissionRequest",
            "tool_name": "Bash",
            "tool_input": { "command": cmd_raw }
        }))
        .unwrap();
        let prep_cmd = prepare(&stdin_cmd, None, 1800).unwrap();
        assert_eq!(prep_cmd.request.hook.unwrap().event["command"], cmd_raw);
    }

    #[test]
    fn non_interactive_and_notice_only_bound_huge_fields_within_frame() {
        let huge = "x".repeat(70_000);
        for (ev, tool_name) in [("Stop", "Bash"), ("Notification", "Bash"), ("PreToolUse", &huge)] {
            let stdin = serde_json::to_string(&json!({
                "session_id": huge,
                "cwd": huge,
                "hook_event_name": ev,
                "tool_name": tool_name,
                "message": huge,
            }))
            .unwrap();
            let prep = prepare(&stdin, None, 1800).unwrap();
            assert!(notify_wire::encode(&prep.request).is_some(), "{ev} must fit MAX_FRAME");
        }

        let turn = Turn { agent: AgentId::Claude, session_id: Some(&huge), cwd: Some(&huge), timeout: 5 };
        let no = turn.notice_only(&huge, &huge, &huge);
        assert!(notify_wire::encode(&no.request).is_some(), "notice_only must fit MAX_FRAME");
    }

    #[test]
    fn glob_grep_websearch_do_not_duplicate_pattern_or_query_in_preview() {
        for (tool, key, val) in [
            ("Glob", "pattern", "**/*.rs"),
            ("Grep", "pattern", "fn main"),
            ("WebSearch", "query", "tauri windows"),
        ] {
            let stdin = serde_json::to_string(&json!({
                "hook_event_name": "PermissionRequest",
                "tool_name": tool,
                "tool_input": { key: val }
            }))
            .unwrap();
            let prep = prepare(&stdin, None, 1800).unwrap();
            let ev = prep.request.hook.unwrap().event;
            assert_eq!(ev["command"], val);
            assert!(ev["preview"].is_null(), "{tool} preview should omit duplicated {key}");
        }
    }

    #[test]
    fn suggestion_labels_show_full_rules_behavior_destination_and_drop_unknowns() {
        let long_rule = "cargo test --manifest-path src-tauri/Cargo.toml --lib --bins:*";
        let stdin = serde_json::to_string(&json!({
            "hook_event_name": "PermissionRequest",
            "tool_name": "Bash",
            "tool_input": { "command": "cargo test" },
            "permission_suggestions": [
                {
                    "type": "addRules",
                    "rules": [
                        { "toolName": "Bash", "ruleContent": long_rule },
                        { "toolName": "Read", "ruleContent": "E:\\Dev\\Ridge/**" }
                    ],
                    "behavior": "allow",
                    "destination": "userSettings"
                },
                {
                    "type": "addRules",
                    "rules": [{ "toolName": "Bash", "ruleContent": "rm -rf *" }],
                    "behavior": "deny",
                    "destination": "localSettings"
                },
                {
                    "type": "addDirectories",
                    "directories": ["E:\\Dev\\Shared"],
                    "destination": "session"
                },
                {
                    "type": "setMode",
                    "mode": "acceptEdits",
                    "destination": "session"
                },
                {
                    "type": "customUnknownType",
                    "label": "Sneaky"
                }
            ]
        }))
        .unwrap();
        let prep = prepare(&stdin, None, 1800).unwrap();
        let ev = prep.request.hook.unwrap().event;
        let suggs = ev["suggestions"].as_array().unwrap();
        assert_eq!(suggs.len(), 4, "unknown suggestion type must be dropped");
        assert_eq!(
            suggs[0]["label"],
            format!("Always allow Bash({long_rule}), Read(E:\\Dev\\Ridge/**) (user settings)")
        );
        assert_eq!(suggs[1]["label"], "Always deny Bash(rm -rf *) (local settings)");
        assert_eq!(suggs[2]["label"], "Add directory: E:\\Dev\\Shared (session)");
        assert_eq!(suggs[3]["label"], "Set mode: acceptEdits (session)");
        assert!(matches!(prep.context, ReplyContext::Approval { ref suggestions, .. } if suggestions.len() == 4));
    }

    #[test]
    fn mcp_tool_input_is_never_shortened_and_overflow_becomes_notice_only() {
        let sql_5k = format!("SELECT {}", "a, ".repeat(1_800));
        let stdin_5k = serde_json::to_string(&json!({
            "hook_event_name": "PermissionRequest",
            "tool_name": "mcp__db__query",
            "tool_input": { "sql": sql_5k }
        }))
        .unwrap();
        let prep_5k = prepare(&stdin_5k, None, 1800).unwrap();
        let h_5k = prep_5k.request.hook.unwrap();
        assert!(!h_5k.notify_only);
        assert_eq!(h_5k.event["kind"], "approval");
        assert_eq!(h_5k.event["shortened"], false);
        assert!(h_5k.event["preview"].as_str().unwrap().contains(&sql_5k));

        let sql_70k = "x".repeat(70_000);
        let stdin_70k = serde_json::to_string(&json!({
            "hook_event_name": "PermissionRequest",
            "tool_name": "mcp__db__query",
            "tool_input": { "sql": sql_70k }
        }))
        .unwrap();
        let prep_70k = prepare(&stdin_70k, None, 1800).unwrap();
        assert!(prep_70k.request.hook.unwrap().notify_only);
        assert_eq!(prep_70k.context, ReplyContext::NotifyOnly);
    }

    #[test]
    fn edit_replace_all_and_notebook_edit_details_appear_in_command() {
        let edit_in = serde_json::to_string(&json!({
            "hook_event_name": "PermissionRequest",
            "tool_name": "Edit",
            "tool_input": { "file_path": "a.rs", "old_string": "a", "new_string": "b", "replace_all": true }
        }))
        .unwrap();
        let edit_prep = prepare(&edit_in, None, 1800).unwrap();
        assert_eq!(edit_prep.request.hook.unwrap().event["command"], "replace_all: true");

        let nb_in = serde_json::to_string(&json!({
            "hook_event_name": "PermissionRequest",
            "tool_name": "NotebookEdit",
            "tool_input": { "notebook_path": "nb.ipynb", "edit_mode": "delete", "cell_id": "cell-2" }
        }))
        .unwrap();
        let nb_prep = prepare(&nb_in, None, 1800).unwrap();
        assert_eq!(nb_prep.request.hook.unwrap().event["command"], "delete · cell-2");
    }

    #[test]
    fn question_with_oversized_option_description_becomes_notice_only() {
        let huge_desc = "รายละเอียด ".repeat(10_000);
        let stdin = serde_json::to_string(&json!({
            "hook_event_name": "PermissionRequest",
            "tool_name": "AskUserQuestion",
            "tool_input": {
                "questions": [{
                    "question": "Pick one?",
                    "options": [{ "label": "Opt", "description": huge_desc }]
                }]
            }
        }))
        .unwrap();
        let prep = prepare(&stdin, None, 1800).unwrap();
        assert!(prep.request.hook.unwrap().notify_only);
        assert_eq!(prep.context, ReplyContext::NotifyOnly);
    }

    #[test]
    fn truncate_chars_does_not_split_thai_combining_marks() {
        // "ขก้า" = ข + ก + ้ + า; cutting at 2 chars would split ก from ้, so it steps back to "ข".
        let (cut, truncated) = truncate_chars("ขก้า", 2);
        assert!(truncated);
        assert_eq!(cut, "ข");
        assert!(!cut.chars().next_back().is_some_and(is_combining_mark));
    }

    #[test]
    fn mcp_tool_shows_query_and_never_drops_unconsumed_input_fields() {
        // 1. MCP query parameter appears in command with shortened: false.
        let stdin_q = serde_json::to_string(&json!({
            "hook_event_name": "PermissionRequest",
            "tool_name": "mcp__postgres__query",
            "tool_input": { "query": "DROP TABLE customers" }
        }))
        .unwrap();
        let prep_q = prepare(&stdin_q, None, 1800).unwrap();
        let ev_q = prep_q.request.hook.unwrap().event;
        assert_eq!(ev_q["kind"], "approval");
        assert_eq!(ev_q["shortened"], false);
        assert_eq!(ev_q["command"], "DROP TABLE customers");

        // 2. Multiple keys in MCP tool_input: only the rendered key is omitted from preview; others stay visible.
        let stdin_multi = serde_json::to_string(&json!({
            "hook_event_name": "PermissionRequest",
            "tool_name": "mcp__postgres__query",
            "tool_input": {
                "command": "exec",
                "query": "DROP TABLE customers",
                "url": "postgres://prod",
                "paths": [{ "file": "/etc/passwd" }]
            }
        }))
        .unwrap();
        let prep_multi = prepare(&stdin_multi, None, 1800).unwrap();
        let ev_multi = prep_multi.request.hook.unwrap().event;
        assert_eq!(ev_multi["command"], "exec");
        let preview_multi = ev_multi["preview"].as_str().unwrap();
        assert!(preview_multi.contains("DROP TABLE customers"));
        assert!(preview_multi.contains("postgres://prod"));
        assert!(preview_multi.contains("/etc/passwd"));

        // 3. Non-object tool_input is preserved in preview instead of dropped.
        let stdin_arr = serde_json::to_string(&json!({
            "hook_event_name": "PermissionRequest",
            "tool_name": "mcp__custom__run",
            "tool_input": ["DROP TABLE customers"]
        }))
        .unwrap();
        let prep_arr = prepare(&stdin_arr, None, 1800).unwrap();
        assert!(prep_arr.request.hook.unwrap().event["preview"].as_str().unwrap().contains("DROP TABLE customers"));

        // 4. Built-in Bash keeps extra flags like dangerouslyDisableSandbox in `command` (never in truncatable `preview`).
        let stdin_bash = serde_json::to_string(&json!({
            "hook_event_name": "PermissionRequest",
            "tool_name": "Bash",
            "tool_input": { "command": "ls", "dangerouslyDisableSandbox": true }
        }))
        .unwrap();
        let prep_bash = prepare(&stdin_bash, None, 1800).unwrap();
        assert!(prep_bash.request.hook.unwrap().event["command"].as_str().unwrap().contains("dangerouslyDisableSandbox"));

        // 5. Oversized MCP query falls back to notice_only.
        let stdin_huge = serde_json::to_string(&json!({
            "hook_event_name": "PermissionRequest",
            "tool_name": "mcp__postgres__query",
            "tool_input": { "query": "x".repeat(70_000) }
        }))
        .unwrap();
        let prep_huge = prepare(&stdin_huge, None, 1800).unwrap();
        assert!(prep_huge.request.hook.unwrap().notify_only);
        assert_eq!(prep_huge.context, ReplyContext::NotifyOnly);
    }

    #[test]
    fn exit_plan_mode_allow_includes_updated_input() {
        let stdin = serde_json::to_string(&json!({
            "hook_event_name": "PermissionRequest",
            "tool_name": "ExitPlanMode",
            "tool_input": { "allowedPrompts": [{ "tool": "Bash", "prompt": "run tests" }] },
            "permission_suggestions": [suggestion()]
        }))
        .unwrap();
        let prep = prepare(&stdin, None, 1800).unwrap();

        let allow = Reply {
            hook: Some(HookAnswer { decision: Decision::Allow, option: None, reason: None, answers: vec![] }),
            ..Reply::new("answered", None)
        };
        let out_allow = format_reply(&prep.context, Some(allow)).unwrap();
        assert_eq!(
            out_allow,
            json!({
                "hookSpecificOutput": {
                    "hookEventName": "PermissionRequest",
                    "decision": {
                        "behavior": "allow",
                        "updatedInput": { "allowedPrompts": [{ "tool": "Bash", "prompt": "run tests" }] }
                    }
                }
            })
        );

        let always = Reply {
            hook: Some(HookAnswer { decision: Decision::Allow, option: Some("suggestion-0".into()), reason: None, answers: vec![] }),
            ..Reply::new("answered", None)
        };
        let out_always = format_reply(&prep.context, Some(always)).unwrap();
        assert_eq!(out_always["hookSpecificOutput"]["decision"]["updatedInput"]["allowedPrompts"][0]["tool"], "Bash");
        assert_eq!(out_always["hookSpecificOutput"]["decision"]["updatedPermissions"], json!([suggestion()]));

        let deny = Reply {
            hook: Some(HookAnswer { decision: Decision::Deny, option: None, reason: Some("keep planning".into()), answers: vec![] }),
            ..Reply::new("answered", None)
        };
        let out_deny = format_reply(&prep.context, Some(deny)).unwrap();
        assert_eq!(
            out_deny,
            json!({
                "hookSpecificOutput": {
                    "hookEventName": "PermissionRequest",
                    "decision": {
                        "behavior": "deny",
                        "message": "keep planning"
                    }
                }
            })
        );
    }

    #[test]
    fn multi_edit_shows_replace_all_in_command_even_when_diffs_are_shortened() {
        let small = serde_json::to_string(&json!({
            "hook_event_name": "PermissionRequest",
            "tool_name": "MultiEdit",
            "tool_input": {
                "file_path": "E:\\Dev\\Ridge\\a.rs",
                "edits": [{ "old_string": "a", "new_string": "b", "replace_all": true }]
            }
        }))
        .unwrap();
        let prep_small = prepare(&small, None, 1800).unwrap();
        let ev_small = prep_small.request.hook.unwrap().event;
        assert_eq!(ev_small["shortened"], false);
        assert!(ev_small["command"].as_str().unwrap().contains("replace_all: true"));
        assert!(ev_small["preview"].as_str().unwrap().contains("replace_all: true"));

        let huge = serde_json::to_string(&json!({
            "hook_event_name": "PermissionRequest",
            "tool_name": "MultiEdit",
            "tool_input": {
                "file_path": "E:\\Dev\\Ridge\\a.rs",
                "edits": [
                    { "old_string": "a", "new_string": "x".repeat(50_000) },
                    { "old_string": "b", "new_string": "c", "replace_all": true }
                ]
            }
        }))
        .unwrap();
        let prep_huge = prepare(&huge, None, 1800).unwrap();
        let ev_huge = prep_huge.request.hook.unwrap().event;
        assert_eq!(ev_huge["shortened"], true);
        assert!(ev_huge["command"].as_str().unwrap().contains("replace_all: true"));
    }

    #[test]
    fn bash_long_description_with_suggestions_never_truncates_dangerously_disable_sandbox() {
        let stdin = serde_json::to_string(&json!({
            "hook_event_name": "PermissionRequest",
            "tool_name": "Bash",
            "tool_input": {
                "command": "rm -rf /tmp/x",
                "description": "d".repeat(60_000),
                "dangerouslyDisableSandbox": true
            },
            "permission_suggestions": [suggestion()]
        }))
        .unwrap();
        let prep = prepare(&stdin, None, 1800).unwrap();
        let h = prep.request.hook.unwrap();
        assert!(!h.notify_only);
        assert_eq!(h.event["shortened"], true);
        assert_eq!(h.event["suggestions"], json!([]));
        let cmd = h.event["command"].as_str().unwrap();
        assert!(cmd.contains("rm -rf /tmp/x"));
        assert!(cmd.contains("dangerouslyDisableSandbox"));
        assert!(cmd.contains("true"));

        // Oversized extra parameter that cannot fit in `command` falls back to notice_only.
        let huge_extra = serde_json::to_string(&json!({
            "hook_event_name": "PermissionRequest",
            "tool_name": "Bash",
            "tool_input": {
                "command": "ls",
                "extraPayload": "z".repeat(70_000)
            }
        }))
        .unwrap();
        let prep_huge = prepare(&huge_extra, None, 1800).unwrap();
        assert!(prep_huge.request.hook.unwrap().notify_only);
        assert_eq!(prep_huge.context, ReplyContext::NotifyOnly);
    }

    #[test]
    fn codex_skips_synthetic_turns_and_handles_question_reminder_and_approval() {
        assert!(prepare_for_agent("codex", r#"{"source":"fork","session_id":"s1"}"#, Some("SessionStart"), 10).is_none());
        assert!(prepare_for_agent("codex", r#"{"prompt":"This is an app-generated request: title","session_id":"s1"}"#, Some("UserPromptSubmit"), 10).is_none());
        assert!(prepare_for_agent("codex", r#"{"project":"memories","session_id":"s1"}"#, Some("UserPromptSubmit"), 10).is_none());

        let q = prepare_for_agent("codex", r#"{"tool_name":"request_user_input","session_id":"s1"}"#, Some("PreToolUse"), 10).unwrap();
        let qh = q.request.hook.unwrap();
        assert_eq!(qh.agent, "codex");
        assert!(qh.notify_only);
        assert_eq!(qh.event["title"], "Codex has a question");

        let a = prepare_for_agent(
            "codex",
            r#"{"tool_name":"Bash","tool_input":{"command":"cargo test"},"permission_suggestions":[{"type":"addRules"}],"session_id":"s1"}"#,
            Some("PermissionRequest"),
            1800,
        )
        .unwrap();
        let ah = a.request.hook.unwrap();
        assert_eq!(ah.agent, "codex");
        assert!(!ah.notify_only);
        assert_eq!(ah.event["suggestions"], json!([]));
        let reply = format_reply(
            &a.context,
            Some(Reply {
                result: "answered".into(),
                reason: None,
                choice: None,
                hook: Some(HookAnswer { decision: Decision::Allow, option: None, reason: None, answers: Vec::new() }),
            }),
        )
        .unwrap();
        assert_eq!(reply["hookSpecificOutput"]["decision"]["behavior"], "allow");
    }

    #[test]
    fn a_turn_that_was_cancelled_or_failed_is_not_reported_as_finished() {
        let told = |agent: &str, payload: &str, event: &str| {
            let hook = prepare_for_agent(agent, payload, Some(event), 10).unwrap().request.hook.unwrap();
            let text = |key: &str| hook.event[key].as_str().unwrap_or("").to_owned();
            (text("kind"), text("event"), text("title"), text("body"))
        };
        let (kind, ..) = told("antigravity", r#"{"terminationReason":"USER_CANCELED"}"#, "Stop");
        assert_eq!(kind, "state");
        for reason in ["ERROR", "error"] {
            let (_, event, title, body) = told("antigravity", &format!(r#"{{"terminationReason":"{reason}","error":"quota"}}"#), "Stop");
            assert_eq!((event.as_str(), title.as_str(), body.as_str()), ("StopFailure", "Antigravity failed", "quota"));
        }
        let (_, event, title, _) = told("cursor", r#"{"status":"error"}"#, "stop");
        assert_eq!((event.as_str(), title.as_str()), ("StopFailure", "Cursor failed"));
    }

    #[test]
    fn a_cursor_session_running_claude_hooks_is_left_to_cursors_own() {
        let payload = r#"{"cursor_version":"3.0","session_id":"c1","tool_name":"Bash","tool_input":{"command":"ls"}}"#;
        for (agent, event) in [("claude-code", "Stop"), ("claude-code", "PermissionRequest"), ("codex", "Stop")] {
            assert!(prepare_for_agent(agent, payload, Some(event), 10).is_none(), "{agent} {event}");
        }
        assert!(prepare_for_agent("cursor", payload, Some("stop"), 10).is_some());
    }

    #[test]
    fn the_folder_is_read_from_each_agents_workspace_list() {
        for (agent, payload, event) in [
            ("cursor", r#"{"workspace_roots":["E:\\Dev\\Ridge"]}"#, "sessionStart"),
            ("antigravity", r#"{"workspacePaths":["E:\\Dev\\Ridge"]}"#, "SessionStart"),
        ] {
            let hook = prepare_for_agent(agent, payload, Some(event), 10).unwrap().request.hook.unwrap();
            assert_eq!(hook.event["cwd"], r"E:\Dev\Ridge", "{agent}");
        }
    }

    #[test]
    fn an_oversized_codex_approval_names_codex() {
        let payload = json!({ "tool_name": "shell", "tool_input": { "command": "x".repeat(300_000) } }).to_string();
        let hook = prepare_for_agent("codex", &payload, Some("PermissionRequest"), 10).unwrap().request.hook.unwrap();
        assert_eq!(hook.event["title"], "Codex needs approval");
        assert_eq!(hook.event["body"], "Request is too large to show in full — answer in Codex");
    }

    #[test]
    fn antigravity_and_cursor_events_map_state_and_notices() {
        let ag_working = prepare_for_agent("antigravity", r#"{"fullyIdle":false,"session_id":"a1"}"#, Some("Stop"), 10).unwrap();
        assert_eq!(ag_working.request.hook.unwrap().event["kind"], "state");

        let ag_done = prepare_for_agent("antigravity", r#"{"fullyIdle":true,"continuationActive":false,"session_id":"a1"}"#, Some("Stop"), 10).unwrap();
        assert_eq!(ag_done.request.hook.unwrap().event["kind"], "notice");

        let ag_q = prepare_for_agent(
            "antigravity",
            r#"{"conversationId":"conv-1","workspaceRoot":"E:\\Dev\\Ridge","tool_call":{"name":"ask_question"}}"#,
            Some("pre_tool_execution"),
            10,
        )
        .unwrap();
        let ag_qh = ag_q.request.hook.unwrap();
        assert_eq!(ag_qh.event["title"], "Antigravity has a question");
        assert_eq!(ag_qh.event["sessionId"], "conv-1");
        assert_eq!(ag_qh.event["cwd"], "E:\\Dev\\Ridge");

        let ag_prompt = prepare_for_agent("antigravity", r#"{"conversationId":"conv-1"}"#, Some("UserPromptSubmit"), 10).unwrap();
        assert_eq!(ag_prompt.request.hook.unwrap().event["phase"], "working");

        let cur_abort = prepare_for_agent("cursor", r#"{"status":"aborted","conversation_id":"c1"}"#, Some("stop"), 10).unwrap();
        assert_eq!(cur_abort.request.hook.unwrap().event["phase"], "idle");

        let cur_done = prepare_for_agent("cursor", r#"{"status":"completed","conversation_id":"c1"}"#, Some("stop"), 10).unwrap();
        assert_eq!(cur_done.request.hook.unwrap().event["kind"], "notice");
    }
}
