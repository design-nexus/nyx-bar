//! Custom user bar modules: Waybar-JSON/plain-text `command` scripts and standalone `qml` widgets.

use serde::Deserialize;
use serde_json::Value;
use std::path::PathBuf;

fn default_interval() -> u64 {
    5
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct CustomModule {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub exec: String,
    #[serde(default = "default_interval")]
    pub interval: u64,
    #[serde(default)]
    pub tooltip: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default, alias = "onClick")]
    pub on_click: String,
    #[serde(default, alias = "onRightClick")]
    pub on_right_click: String,
    #[serde(default, alias = "onMiddleClick")]
    pub on_middle_click: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub settings: Value,
}

impl CustomModule {
    pub fn clamped_interval(&self) -> u64 {
        self.interval.clamp(1, 3600)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandOutput {
    pub text: String,
    pub tooltip: Option<String>,
    pub classes: Vec<String>,
}

/// Parse stdout from a custom `command` module: Waybar JSON (`text`, `tooltip`, `class`)
/// or the first non-empty plain-text line. Empty output hides the item.
pub fn parse_command_output(raw: &str) -> Option<CommandOutput> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with('{')
        && let Ok(val) = serde_json::from_str::<Value>(trimmed)
    {
        let text = val.get("text").and_then(Value::as_str).unwrap_or("").trim().to_owned();
        if text.is_empty() {
            return None;
        }
        let tooltip = val
            .get("tooltip")
            .and_then(Value::as_str)
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        let classes = match val.get("class") {
            Some(Value::String(s)) => s.split_whitespace().map(str::to_owned).collect(),
            Some(Value::Array(arr)) => arr
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect(),
            _ => Vec::new(),
        };
        return Some(CommandOutput { text, tooltip, classes });
    }
    let first = trimmed.lines().find(|l| !l.trim().is_empty())?.trim().to_owned();
    Some(CommandOutput {
        text: first,
        tooltip: None,
        classes: Vec::new(),
    })
}

pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn config_dir() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config"))
}

/// Resolve a custom QML module path (`source` or `~/.config/nyx/bar/modules/<id>.qml`).
pub fn resolve_qml_source(id: &str, source: &str) -> Option<PathBuf> {
    if !valid_id(id) {
        return None;
    }
    let path = if source.trim().is_empty() {
        config_dir().join("nyx/bar/modules").join(format!("{id}.qml"))
    } else if let Some(rest) = source.trim().strip_prefix("~/") {
        PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(rest)
    } else {
        PathBuf::from(source.trim())
    };
    (path.extension().is_some_and(|e| e == "qml") && path.is_absolute()).then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_waybar_json_and_plain_text() {
        let j = parse_command_output(r#"{"text":"󰌆 VPN","tooltip":"Work VPN","class":"active connected"}"#).unwrap();
        assert_eq!(j.text, "󰌆 VPN");
        assert_eq!(j.tooltip.as_deref(), Some("Work VPN"));
        assert_eq!(j.classes, vec!["active", "connected"]);

        let arr = parse_command_output(r#"{"text":"GPU 42%","class":["warm","high"]}"#).unwrap();
        assert_eq!(arr.classes, vec!["warm", "high"]);

        assert!(parse_command_output(r#"{"text":""}"#).is_none());
        assert!(parse_command_output("   \n  ").is_none());

        let plain = parse_command_output("hello world\nsecond line\n").unwrap();
        assert_eq!(plain.text, "hello world");
        assert!(plain.classes.is_empty());
    }

    #[test]
    fn resolves_qml_paths() {
        let p = resolve_qml_source("gpu", "").unwrap();
        assert!(p.ends_with("nyx/bar/modules/gpu.qml"));
        assert!(resolve_qml_source("../evil", "").is_none());
        assert!(resolve_qml_source("gpu", "/tmp/not_qml.txt").is_none());
        let abs = resolve_qml_source("gpu", "/tmp/gpu.qml").unwrap();
        assert_eq!(abs, PathBuf::from("/tmp/gpu.qml"));
    }
}
