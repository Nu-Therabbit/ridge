//! Claude Code hook payload reduction and reply formatting for `ridge-notify hook claude-code`.
#![allow(dead_code)]

use serde_json::{json, Map, Value};

use crate::notify_wire::{self, Decision, Hook, Reply, Request};

pub const AGENT: &str = "claude-code";
/// 8 MiB cap on stdin so huge file-write payloads parse without risking OOM.
pub const MAX_STDIN: usize = 8 * 1024 * 1024;
const MAX_PREVIEW_CHARS: usize = 4_000;
const MAX_NOTICE_CHARS: usize = 400;
const MAX_DESC_CHARS: usize = 500;
const MAX_SESSION_ID_CHARS: usize = 128;
const MAX_CWD_CHARS: usize = 512;
const MAX_TOOL_CHARS: usize = 128;

#[derive(Debug, Clone, PartialEq)]
pub enum ReplyContext {
    NotifyOnly,
    Approval {
        shortened: bool,
        suggestions: Vec<Value>,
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

fn hook_request(timeout: u64, notify_only: bool, event: Value) -> Request {
    Request {
        hook: Some(Hook {
            agent: AGENT.into(),
            timeout,
            notify_only,
            event,
        }),
        ..Default::default()
    }
}

fn opt_str<'a>(obj: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    obj.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
}

fn opt_raw_str<'a>(obj: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    obj.get(key).and_then(Value::as_str).filter(|s| !s.trim().is_empty())
}

fn truncate_chars(text: &str, max_chars: usize) -> (String, bool) {
    for (count, (idx, _)) in text.char_indices().enumerate() {
        if count == max_chars {
            return (text[..idx].to_owned(), true);
        }
    }
    (text.to_owned(), false)
}

fn bound_opt(value: Option<&str>, max_chars: usize) -> Option<String> {
    value.map(|v| truncate_chars(v, max_chars).0)
}

fn notice_only(session_id: Option<&str>, cwd: Option<&str>, tool: &str, title: &str, body: &str, timeout: u64) -> Prepared {
    let (short_tool, _) = truncate_chars(tool, MAX_TOOL_CHARS);
    let (short_title, _) = truncate_chars(title, 120);
    let (short_body, _) = truncate_chars(body, MAX_NOTICE_CHARS);
    let event = json!({
        "kind": "notice_only",
        "sessionId": bound_opt(session_id, MAX_SESSION_ID_CHARS),
        "cwd": bound_opt(cwd, MAX_CWD_CHARS),
        "tool": short_tool,
        "title": short_title,
        "body": short_body,
    });
    Prepared {
        request: hook_request(timeout.min(10).max(1), true, event),
        context: ReplyContext::NotifyOnly,
    }
}

fn suggestion_label(s: &Value) -> String {
    let Some(obj) = s.as_object() else {
        return "Always allow".into();
    };
    let kind = obj.get("type").and_then(Value::as_str).unwrap_or("");
    if kind == "setMode" {
        if let Some(mode) = opt_str(obj, "mode") {
            return format!("Set mode: {mode}");
        }
    }
    if kind == "addRules" {
        if let Some(rules) = obj.get("rules").and_then(Value::as_array) {
            if let Some(first) = rules.first().and_then(Value::as_object) {
                let tool = opt_str(first, "toolName").unwrap_or("tool");
                if let Some(content) = opt_str(first, "ruleContent") {
                    let (short, cut) = truncate_chars(content, 40);
                    return if cut {
                        format!("Always allow {tool} ({short}…)")
                    } else {
                        format!("Always allow {tool} ({short})")
                    };
                }
                return format!("Always allow {tool}");
            }
        }
    }
    opt_str(obj, "label").map(str::to_owned).unwrap_or_else(|| "Always allow".into())
}

fn extract_paths(input: &Map<String, Value>) -> Vec<String> {
    let mut paths = Vec::new();
    let mut push = |p: &str| {
        let trimmed = p.trim();
        if !trimmed.is_empty() && !paths.iter().any(|existing| existing == trimmed) {
            paths.push(trimmed.to_owned());
        }
    };
    for key in ["file_path", "path", "notebook_path", "target_file", "destination", "source"] {
        if let Some(s) = input.get(key).and_then(Value::as_str) {
            push(s);
        }
    }
    if let Some(arr) = input.get("paths").and_then(Value::as_array) {
        for item in arr {
            if let Some(s) = item.as_str() {
                push(s);
            }
        }
    }
    if let Some(edits) = input.get("edits").and_then(Value::as_array) {
        for edit in edits {
            if let Some(s) = edit.as_object().and_then(|o| o.get("file_path")).and_then(Value::as_str) {
                push(s);
            }
        }
    }
    paths
}

fn extract_command(tool: &str, input: &Map<String, Value>) -> Option<String> {
    let key = match tool {
        "Bash" => "command",
        "WebFetch" => "url",
        "WebSearch" => "query",
        "Glob" | "Grep" => "pattern",
        _ => {
            return opt_raw_str(input, "command")
                .or_else(|| opt_raw_str(input, "url"))
                .map(str::to_owned);
        }
    };
    opt_raw_str(input, key).map(str::to_owned)
}

fn extract_preview(tool: &str, input: &Map<String, Value>) -> Option<String> {
    match tool {
        "Write" => input.get("content").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_owned),
        "Edit" => {
            let old = input.get("old_string").and_then(Value::as_str).unwrap_or("");
            let new = input.get("new_string").and_then(Value::as_str).unwrap_or("");
            if old.is_empty() && new.is_empty() {
                None
            } else {
                Some(format!("- {old}\n+ {new}"))
            }
        }
        "MultiEdit" => {
            let edits = input.get("edits").and_then(Value::as_array)?;
            let mut parts = Vec::new();
            for (i, e) in edits.iter().enumerate() {
                let Some(o) = e.as_object() else { continue };
                let old = o.get("old_string").and_then(Value::as_str).unwrap_or("");
                let new = o.get("new_string").and_then(Value::as_str).unwrap_or("");
                parts.push(format!("Edit {}:\n- {old}\n+ {new}", i + 1));
            }
            (!parts.is_empty()).then(|| parts.join("\n\n"))
        }
        "NotebookEdit" => input.get("new_source").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_owned),
        "Bash" => opt_str(input, "description").map(str::to_owned),
        "WebFetch" => opt_str(input, "prompt").map(str::to_owned),
        _ => {
            let mut rest = Map::new();
            for (k, v) in input {
                if matches!(
                    k.as_str(),
                    "command" | "url" | "pattern" | "query" | "file_path" | "path" | "notebook_path" | "target_file" | "destination" | "source" | "paths"
                ) {
                    continue;
                }
                rest.insert(k.clone(), v.clone());
            }
            if rest.is_empty() {
                None
            } else {
                serde_json::to_string_pretty(&rest).ok()
            }
        }
    }
}

fn prepare_question(
    obj: &Map<String, Value>,
    input: &Map<String, Value>,
    session_id: Option<&str>,
    cwd: Option<&str>,
    timeout: u64,
) -> Option<Prepared> {
    let original_questions = input.get("questions")?.clone();
    let arr = original_questions.as_array()?;
    if arr.is_empty() {
        return None;
    }

    let mut question_texts = Vec::with_capacity(arr.len());
    let mut parsed_questions = Vec::with_capacity(arr.len());
    let mut shortened = false;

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
                        let label = s.trim();
                        if !label.is_empty() {
                            options.push((label.to_owned(), None));
                        }
                    }
                    Value::Object(oo) => {
                        let Some(label) = opt_str(oo, "label") else { continue };
                        let desc = opt_str(oo, "description").map(|d| {
                            let (short, cut) = truncate_chars(d, MAX_DESC_CHARS);
                            if cut {
                                shortened = true;
                            }
                            short
                        });
                        options.push((label.to_owned(), desc));
                    }
                    _ => {}
                }
            }
        }
        question_texts.push(q_text.clone());
        parsed_questions.push((q_text, header, multi, options));
    }

    let build_event = |keep_desc: bool, is_shortened: bool| {
        let qs: Vec<Value> = parsed_questions
            .iter()
            .map(|(q_text, header, multi, options)| {
                let opts: Vec<Value> = options
                    .iter()
                    .map(|(label, desc)| {
                        let mut m = Map::new();
                        m.insert("label".into(), Value::String(label.clone()));
                        if keep_desc {
                            if let Some(d) = desc {
                                m.insert("description".into(), Value::String(d.clone()));
                            }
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
        json!({
            "kind": "question",
            "sessionId": session_id,
            "cwd": cwd,
            "tool": "AskUserQuestion",
            "questions": qs,
            "shortened": is_shortened,
        })
    };

    let req_with_desc = hook_request(timeout, false, build_event(true, shortened));
    if notify_wire::encode(&req_with_desc).is_some() {
        return Some(Prepared {
            request: req_with_desc,
            context: ReplyContext::Question { original_questions, question_texts },
        });
    }

    let req_no_desc = hook_request(timeout, false, build_event(false, true));
    if notify_wire::encode(&req_no_desc).is_some() {
        return Some(Prepared {
            request: req_no_desc,
            context: ReplyContext::Question { original_questions, question_texts },
        });
    }

    let _ = obj;
    Some(notice_only(
        session_id,
        cwd,
        "AskUserQuestion",
        "Claude Code has a question",
        "Question is too large to show in full — answer in Claude Code",
        timeout,
    ))
}

fn prepare_approval(
    obj: &Map<String, Value>,
    session_id: Option<&str>,
    cwd: Option<&str>,
    timeout: u64,
) -> Option<Prepared> {
    let tool = opt_str(obj, "tool_name")?;
    let input = obj.get("tool_input").and_then(Value::as_object).cloned().unwrap_or_default();

    if tool == "AskUserQuestion" {
        return prepare_question(obj, &input, session_id, cwd, timeout);
    }

    let command = extract_command(tool, &input);
    let paths = extract_paths(&input);
    let mut preview = extract_preview(tool, &input);
    let mut shortened = false;

    if let Some(p) = &preview {
        let (cut_text, cut) = truncate_chars(p, MAX_PREVIEW_CHARS);
        if cut {
            preview = Some(cut_text);
            shortened = true;
        }
    }

    let raw_suggestions = obj
        .get("permission_suggestions")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let build_request = |cur_preview: Option<&str>, is_shortened: bool| {
        let suggestions_meta: Vec<Value> = if is_shortened {
            Vec::new()
        } else {
            raw_suggestions
                .iter()
                .enumerate()
                .map(|(i, s)| json!({ "id": format!("suggestion-{i}"), "label": suggestion_label(s) }))
                .collect()
        };
        hook_request(
            timeout,
            false,
            json!({
                "kind": "approval",
                "sessionId": session_id,
                "cwd": cwd,
                "tool": tool,
                "command": command,
                "paths": paths,
                "preview": cur_preview,
                "shortened": is_shortened,
                "suggestions": suggestions_meta,
            }),
        )
    };

    let mut cur_preview = preview;
    loop {
        let req = build_request(cur_preview.as_deref(), shortened);
        if notify_wire::encode(&req).is_some() {
            let suggestions = if shortened { Vec::new() } else { raw_suggestions };
            return Some(Prepared {
                request: req,
                context: ReplyContext::Approval { shortened, suggestions },
            });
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

    Some(notice_only(
        session_id,
        cwd,
        tool,
        "Claude Code needs approval",
        "Request is too large to show in full — answer in Claude Code",
        timeout,
    ))
}

/// Reduces a Claude Code hook stdin payload into a pipe request and reply context.
/// Returns `None` if the payload is invalid or an unsupported event.
pub fn prepare(stdin_json: &str, event_override: Option<&str>, timeout: u64) -> Option<Prepared> {
    let value: Value = serde_json::from_str(stdin_json).ok()?;
    let obj = value.as_object()?;
    let event_name = event_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| opt_str(obj, "hook_event_name"))?;
    let session_id = opt_str(obj, "session_id");
    let cwd = opt_str(obj, "cwd");

    match event_name {
        "PermissionRequest" => prepare_approval(obj, session_id, cwd, timeout),
        "Stop" | "SubagentStop" => {
            let raw_msg = opt_str(obj, "last_assistant_message")
                .or_else(|| opt_str(obj, "message"))
                .unwrap_or("Turn complete");
            let (body, _) = truncate_chars(raw_msg, MAX_NOTICE_CHARS);
            let title = if event_name == "SubagentStop" { "Claude Code subagent finished" } else { "Claude Code finished" };
            let event = json!({
                "kind": "notice",
                "event": event_name,
                "sessionId": bound_opt(session_id, MAX_SESSION_ID_CHARS),
                "cwd": bound_opt(cwd, MAX_CWD_CHARS),
                "title": title,
                "body": body,
            });
            Some(Prepared {
                request: hook_request(timeout.min(10).max(1), true, event),
                context: ReplyContext::NotifyOnly,
            })
        }
        "Notification" => {
            let title = opt_str(obj, "title").unwrap_or("Claude Code");
            let (title, _) = truncate_chars(title, 120);
            let raw_msg = opt_str(obj, "message").unwrap_or("");
            let (body, _) = truncate_chars(raw_msg, MAX_NOTICE_CHARS);
            let event = json!({
                "kind": "notice",
                "event": "Notification",
                "sessionId": bound_opt(session_id, MAX_SESSION_ID_CHARS),
                "cwd": bound_opt(cwd, MAX_CWD_CHARS),
                "title": title,
                "body": body,
            });
            Some(Prepared {
                request: hook_request(timeout.min(10).max(1), true, event),
                context: ReplyContext::NotifyOnly,
            })
        }
        "SessionStart" | "UserPromptSubmit" | "PreToolUse" | "PostToolUse" | "PostToolUseFailure" | "SessionEnd" => {
            let phase = match event_name {
                "SessionStart" => "idle",
                "SessionEnd" => "stopped",
                _ => "working",
            };
            let tool = (event_name == "PreToolUse")
                .then(|| opt_str(obj, "tool_name"))
                .flatten()
                .map(|t| truncate_chars(t, MAX_TOOL_CHARS).0);
            let event = json!({
                "kind": "state",
                "event": event_name,
                "sessionId": bound_opt(session_id, MAX_SESSION_ID_CHARS),
                "cwd": bound_opt(cwd, MAX_CWD_CHARS),
                "phase": phase,
                "tool": tool,
            });
            Some(Prepared {
                request: hook_request(timeout.min(10).max(1), true, event),
                context: ReplyContext::NotifyOnly,
            })
        }
        _ => None,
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
        ReplyContext::Approval { shortened, suggestions } => match answer.decision {
            Decision::Allow => {
                if let Some(opt) = answer.option.as_deref() {
                    if *shortened {
                        return None;
                    }
                    let idx: usize = opt.strip_prefix("suggestion-")?.parse().ok()?;
                    let suggestion = suggestions.get(idx)?.clone();
                    Some(json!({
                        "hookSpecificOutput": {
                            "hookEventName": "PermissionRequest",
                            "decision": {
                                "behavior": "allow",
                                "updatedPermissions": [suggestion],
                            }
                        }
                    }))
                } else {
                    Some(json!({
                        "hookSpecificOutput": {
                            "hookEventName": "PermissionRequest",
                            "decision": {
                                "behavior": "allow"
                            }
                        }
                    }))
                }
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
        assert!(matches!(prep.context, ReplyContext::Approval { shortened: true, ref suggestions } if suggestions.is_empty()));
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
        let ctx = ReplyContext::Approval { shortened: false, suggestions: vec![suggestion()] };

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
        let ctx_short = ReplyContext::Approval { shortened: true, suggestions: vec![suggestion()] };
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

        let no = notice_only(Some(&huge), Some(&huge), &huge, &huge, &huge, 5);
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
}
