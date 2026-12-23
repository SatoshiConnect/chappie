//! Deterministic parser for simple Mission 1 natural-language commands.
//!
//! Only maps to allowlisted local actions. It uses no model, no shell and no
//! arbitrary text execution. Unsupported extra words make the command invalid.
use crate::local_control::ALLOWED_APPS;
use regex::Regex;
use serde_json::{json, Value};
use std::sync::OnceLock;

fn en_pattern() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)^(?:please\s+)?(?:open|launch|start|show)\s+(?:(?:the|app)\s+)*([a-z]+)(?:\s+app)?(?:\s+please)?$",
        )
        .expect("valid EN command regex")
    })
}

fn th_pattern() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"^(?:ช่วย)?\s*เปิด\s*(?:แอป|แอพ|โปรแกรม)?\s*([A-Za-z]+)\s*(?:หน่อย|ครับ|ค่ะ|นะ)*$",
        )
        .expect("valid TH command regex")
    })
}

fn allowed_app(name: &str) -> Option<&'static str> {
    ALLOWED_APPS
        .iter()
        .find(|app| app.to_lowercase() == name.to_lowercase())
        .copied()
}

pub fn parse_command(text: &Value) -> Value {
    let Some(text) = text.as_str() else {
        return json!({"ok": false, "reason_code": "INVALID_COMMAND"});
    };
    let words: Vec<&str> = text.split_whitespace().collect();
    let cleaned = words.join(" ");
    if cleaned.is_empty() || cleaned.chars().count() > 200 {
        return json!({"ok": false, "reason_code": "INVALID_COMMAND"});
    }
    let cleaned = cleaned.trim_end_matches(['.', '!']);
    let captured = en_pattern()
        .captures(cleaned)
        .or_else(|| th_pattern().captures(cleaned));
    let Some(captures) = captured else {
        return json!({"ok": false, "reason_code": "COMMAND_NOT_UNDERSTOOD"});
    };
    let raw_app = captures.get(1).map(|m| m.as_str()).unwrap_or("");
    match allowed_app(raw_app) {
        Some(app) => json!({"ok": true, "action": "open_app", "app": app}),
        None => json!({"ok": false, "reason_code": "APP_NOT_ALLOWED"}),
    }
}
