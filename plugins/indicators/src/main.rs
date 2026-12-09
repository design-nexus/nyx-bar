//! Nyx Bar indicators: compact active-only status indicators (`night-light`,
//! `remote-session`, `dnd`, `keep-awake`, `recording`) with quick toggles in the popover.

use nyx_plugin_sdk::protocol::EventKind;
use nyx_plugin_sdk::view::*;
use nyx_plugin_sdk::{Input, Plugin, have};
use serde_json::Value;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

const ITEM: &str = "indicators";
const DEFAULT_ITEMS: [&str; 5] = ["night-light", "remote-session", "dnd", "keep-awake", "recording"];

#[derive(Debug, Clone, PartialEq, Eq)]
struct IndicatorState {
    id: String,
    label: &'static str,
    icon_name: &'static str,
    active: bool,
    toggleable: bool,
}

fn state_dir() -> PathBuf {
    std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/state"))
}

fn quiet(argv: &[&str]) -> bool {
    Command::new(argv[0])
        .args(&argv[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn stdout_of(argv: &[&str]) -> String {
    Command::new(argv[0])
        .args(&argv[1..])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}

pub fn has_remote_session(ss_out: &str, wayvnc_or_rdp: bool) -> bool {
    wayvnc_or_rdp || ss_out.lines().any(|l| !l.trim().is_empty())
}

fn proc_running(exact_comm: &str) -> bool {
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return false;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else { continue };
        if !name_str.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        if let Ok(comm) = std::fs::read_to_string(entry.path().join("comm"))
            && comm.trim() == exact_comm
        {
            return true;
        }
    }
    false
}

fn proc_cmdline_contains(needle: &str) -> bool {
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return false;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else { continue };
        if !name_str.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        if let Ok(raw) = std::fs::read(entry.path().join("cmdline"))
            && String::from_utf8_lossy(&raw).contains(needle)
        {
            return true;
        }
    }
    false
}

fn probe_night_light() -> bool {
    proc_running("hyprsunset")
        || quiet(&["systemctl", "--user", "is-active", "--quiet", "nyx-night-light.service"])
        || state_dir().join("omarchy/indicators/night-light").exists()
}

fn probe_remote_session() -> bool {
    let ss_out = if have("ss") {
        stdout_of(&["ss", "-Htn", "state", "established", "( sport = :22 )"])
    } else {
        String::new()
    };
    let vnc = proc_running("wayvnc") || proc_cmdline_contains("gnome-remote-desktop");
    has_remote_session(&ss_out, vnc)
}

fn probe_dnd() -> bool {
    if state_dir().join("omarchy/indicators/dnd").exists() {
        return true;
    }
    let out = stdout_of(&[
        "busctl",
        "--user",
        "get-property",
        "io.github.design_nexus.nyx.Notifications",
        "/io/github/design_nexus/nyx/Notifications",
        "io.github.design_nexus.nyx.Notifications1",
        "Dnd",
    ]);
    out.trim() == "b true"
}

fn probe_keep_awake() -> bool {
    quiet(&["systemctl", "--user", "is-active", "--quiet", "nyx-keep-awake.service"])
        || state_dir().join("omarchy/indicators/stay-awake").exists()
}

fn probe_recording() -> bool {
    proc_running("wf-recorder") || proc_running("gpu-screen-recorder")
}

fn configured_items(st: &Value) -> (Vec<String>, bool) {
    let items = st
        .get("items")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| DEFAULT_ITEMS.iter().map(|s| (*s).to_owned()).collect());
    let always_show = st.get("always_show").and_then(Value::as_bool).unwrap_or(false);
    (items, always_show)
}

fn collect(wanted: &[String]) -> Vec<IndicatorState> {
    wanted
        .iter()
        .filter_map(|id| match id.as_str() {
            "night-light" => Some(IndicatorState {
                id: id.clone(),
                label: "Night Light",
                icon_name: "night-light-symbolic|weather-clear-night-symbolic",
                active: probe_night_light(),
                toggleable: true,
            }),
            "remote-session" => Some(IndicatorState {
                id: id.clone(),
                label: "Remote Session",
                icon_name: "network-server-symbolic|computer-symbolic",
                active: probe_remote_session(),
                toggleable: false,
            }),
            "dnd" => Some(IndicatorState {
                id: id.clone(),
                label: "Do Not Disturb",
                icon_name: "notifications-disabled-symbolic",
                active: probe_dnd(),
                toggleable: true,
            }),
            "keep-awake" => Some(IndicatorState {
                id: id.clone(),
                label: "Keep Awake",
                icon_name: "preferences-desktop-screensaver-symbolic|caffeinate-symbolic",
                active: probe_keep_awake(),
                toggleable: true,
            }),
            "recording" => Some(IndicatorState {
                id: id.clone(),
                label: "Screen Recording",
                icon_name: "media-record-symbolic",
                active: probe_recording(),
                toggleable: false,
            }),
            _ => None,
        })
        .collect()
}

fn toggle_indicator(id: &str) {
    match id {
        "night-light" => {
            if probe_night_light() {
                quiet(&["pkill", "-x", "hyprsunset"]);
                quiet(&["systemctl", "--user", "stop", "nyx-night-light.service"]);
            } else if quiet(&["systemctl", "--user", "cat", "nyx-night-light.service"]) {
                quiet(&["systemctl", "--user", "start", "nyx-night-light.service"]);
            } else if have("hyprsunset")
                && let Ok(mut child) = Command::new("hyprsunset")
                    .args(["-t", "4500"])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
            {
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
            }
        }
        "dnd" => {
            if have("omarchy-toggle-dnd") {
                quiet(&["omarchy-toggle-dnd"]);
            } else {
                let next = if probe_dnd() { "false" } else { "true" };
                quiet(&[
                    "busctl",
                    "--user",
                    "set-property",
                    "io.github.design_nexus.nyx.Notifications",
                    "/io/github/design_nexus/nyx/Notifications",
                    "io.github.design_nexus.nyx.Notifications1",
                    "Dnd",
                    "b",
                    next,
                ]);
            }
        }
        "keep-awake" => {
            if have("omarchy-toggle-idle") {
                quiet(&["omarchy-toggle-idle", "toggle"]);
            } else if probe_keep_awake() {
                quiet(&["systemctl", "--user", "stop", "nyx-keep-awake.service"]);
            } else if quiet(&["systemctl", "--user", "cat", "nyx-keep-awake.service"]) {
                quiet(&["systemctl", "--user", "start", "nyx-keep-awake.service"]);
            } else {
                quiet(&[
                    "systemd-run",
                    "--user",
                    "--unit",
                    "nyx-keep-awake.service",
                    "systemd-inhibit",
                    "--what=idle",
                    "--who=NyxOS",
                    "--why=Keep-awake",
                    "sleep",
                    "infinity",
                ]);
            }
        }
        _ => {}
    }
}

fn bar_item(states: &[IndicatorState], always_show: bool) -> Item {
    let shown: Vec<&IndicatorState> = states
        .iter()
        .filter(|s| always_show || s.active)
        .collect();
    if shown.is_empty() {
        return item(ITEM).hidden(true);
    }
    let icons: Vec<Node> = shown
        .iter()
        .map(|s| {
            let ic = icon_sized(s.icon_name, 14);
            if s.active { ic.class("active") } else { ic.class("dim") }
        })
        .collect();
    let active_labels: Vec<&str> = states.iter().filter(|s| s.active).map(|s| s.label).collect();
    let tip = if active_labels.is_empty() {
        "No active indicators".to_string()
    } else {
        format!("Active: {}", active_labels.join(", "))
    };
    item(ITEM).view(hbox(icons).spacing(5)).tooltip(tip)
}

fn popover(states: &[IndicatorState]) -> Node {
    let mut rows = vec![header("Indicators")];
    for s in states {
        let subtitle = if s.active { "Active" } else { "Off" };
        if s.toggleable {
            rows.push(toggle(&format!("toggle:{}", s.id), s.label, s.active));
        } else {
            rows.push(row(Some(s.icon_name), s.label, Some(subtitle.into()), None));
        }
    }
    vbox(rows).spacing(6).width(260)
}

fn main() {
    let (plugin, inputs) = Plugin::<Vec<IndicatorState>>::start();
    let (mut wanted, mut always_show) = configured_items(plugin.settings());
    let wanted_shared = std::sync::Arc::new(std::sync::Mutex::new(wanted.clone()));
    let send = plugin.data();
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    let ws = wanted_shared.clone();
    std::thread::spawn(move || {
        loop {
            let list = ws.lock().unwrap().clone();
            send(collect(&list));
            let _ = rx.recv_timeout(Duration::from_secs(3));
        }
    });

    let mut last = collect(&wanted);
    plugin.item(bar_item(&last, always_show));
    plugin.popover(ITEM, Some(popover(&last)));

    for input in inputs {
        match input {
            Input::Data(states) => {
                if states != last {
                    last = states;
                    plugin.item(bar_item(&last, always_show));
                    plugin.popover(ITEM, Some(popover(&last)));
                }
            }
            Input::Settings(st) => {
                let (w, a) = configured_items(&st);
                wanted = w;
                always_show = a;
                *wanted_shared.lock().unwrap() = wanted.clone();
                last = collect(&wanted);
                plugin.item(bar_item(&last, always_show));
                plugin.popover(ITEM, Some(popover(&last)));
                let _ = tx.send(());
            }
            Input::Event(e) if matches!(e.kind, EventKind::Action | EventKind::Toggle) => {
                if let Some(id) = e.control.as_deref().and_then(|c| c.strip_prefix("toggle:")) {
                    toggle_indicator(id);
                    let _ = tx.send(());
                }
            }
            Input::Shutdown => break,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hides_when_nothing_active_unless_always_show() {
        let inactive = vec![IndicatorState {
            id: "dnd".into(),
            label: "Do Not Disturb",
            icon_name: "notifications-disabled-symbolic",
            active: false,
            toggleable: true,
        }];
        assert!(!bar_item(&inactive, false).visible);
        assert!(bar_item(&inactive, true).visible);
    }

    #[test]
    fn detects_remote_sessions() {
        assert!(!has_remote_session("", false));
        assert!(has_remote_session("10.0.0.1:22 10.0.0.2:51234", false));
        assert!(has_remote_session("", true));
    }
}
