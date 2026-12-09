//! Nyx Bar updates: a package icon and how many updates are waiting, hidden when there
//! are none. On NyxOS it reads `$XDG_CACHE_HOME/nyx/update-status.json` (and refreshes
//! via `nyx-system update status --json`); on Arch it runs `checkupdates`.

use nyx_plugin_sdk::protocol::EventKind;
use nyx_plugin_sdk::view::*;
use nyx_plugin_sdk::{Input, Plugin, have, spawn};
use serde_json::Value;
use std::time::Duration;

const ITEM: &str = "updates";
const SHOWN: usize = 12;

#[derive(Debug, Clone, PartialEq)]
struct Update {
    name: String,
    old: String,
    new: String,
}

/// `checkupdates`' lines: "name old -> new".
fn parse(out: &str) -> Vec<Update> {
    out.lines()
        .filter_map(|l| {
            let mut w = l.split_whitespace();
            let (name, old, arrow, new) = (w.next()?, w.next()?, w.next()?, w.next()?);
            (arrow == "->").then(|| Update { name: name.into(), old: old.into(), new: new.into() })
        })
        .collect()
}

fn nyxos_cache_path() -> std::path::PathBuf {
    let cache = std::env::var_os("XDG_CACHE_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".cache"));
    cache.join("nyx/update-status.json")
}

fn parse_nyxos_json(text: &str) -> Option<Vec<Update>> {
    let val: Value = serde_json::from_str(text).ok()?;
    let targets = val.get("targets")?.as_array()?;
    let out = targets
        .iter()
        .filter_map(|t| {
            let avail = t.get("available").and_then(Value::as_str)?.trim();
            if avail.is_empty() {
                return None;
            }
            let installed = t.get("installed").and_then(Value::as_str).unwrap_or("-").trim();
            if installed == avail {
                return None;
            }
            let name = t
                .get("name")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .or_else(|| t.get("id").and_then(Value::as_str))?;
            Some(Update {
                name: name.to_owned(),
                old: if installed.is_empty() { "-".into() } else { installed.to_owned() },
                new: avail.to_owned(),
            })
        })
        .collect();
    Some(out)
}

fn check_nyxos(force_probe: bool) -> Option<Vec<Update>> {
    let nyxos = have("nyx-system");
    let cache_path = nyxos_cache_path();
    if force_probe && nyxos
        && let Ok(out) = std::process::Command::new("nyx-system")
            .args(["update", "status", "--json"])
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
        && out.status.success()
        && let Some(parsed) = parse_nyxos_json(&String::from_utf8_lossy(&out.stdout))
    {
        return Some(parsed);
    }
    if let Ok(text) = std::fs::read_to_string(&cache_path)
        && let Some(parsed) = parse_nyxos_json(&text)
    {
        return Some(parsed);
    }
    nyxos.then(Vec::new)
}

fn check(force_probe: bool) -> Option<Vec<Update>> {
    if let Some(nyxos_updates) = check_nyxos(force_probe) {
        return Some(nyxos_updates);
    }
    if !have("checkupdates") {
        return None;
    }
    let out = std::process::Command::new("checkupdates").stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).output().ok()?;
    // 2 is "no updates"; anything else but 0 is a failed check, which keeps the last count.
    match out.status.code() {
        Some(0) => Some(parse(&String::from_utf8_lossy(&out.stdout))),
        Some(2) => Some(vec![]),
        _ => None,
    }
}

fn command(st: &Value) -> Vec<String> {
    let set: Vec<String> =
        st.get("command").and_then(|c| c.as_array()).map(|a| a.iter().filter_map(|s| s.as_str().map(String::from)).collect()).unwrap_or_default();
    if !set.is_empty() {
        set
    } else if have("nyx-store") {
        vec!["nyx-store".into()]
    } else if have("nyx-system") {
        vec!["xdg-terminal-exec".into(), "nyx".into(), "update".into()]
    } else if have("omarchy-update") {
        vec!["omarchy-launch-floating-terminal-with-presentation".into(), "omarchy-update".into()]
    } else {
        ["xdg-terminal-exec", "sudo", "pacman", "-Syu"].map(String::from).to_vec()
    }
}

fn bar_item(u: &[Update]) -> Item {
    if u.is_empty() {
        return item(ITEM).hidden(true);
    }
    let n = u.len();
    item(ITEM)
        .view(hbox([icon_sized("software-update-available-symbolic|package-x-generic-symbolic", 15), label(n.to_string()).class("xs")]).spacing(4))
        .tooltip(if n == 1 { "1 update".to_string() } else { format!("{n} updates") })
}

fn popover(u: &[Update]) -> Node {
    let n = u.len();
    let count = if n == 1 { "1 update".to_string() } else { format!("{n} updates") };
    let mut rows = vec![
        hbox([
            icon_sized("software-update-available-symbolic|package-x-generic-symbolic", 16).class("dim"),
            label(count.clone()).class("uhead").expand(),
            button("refresh", None, Some("view-refresh-symbolic")).class("ibtn").tooltip("Check again"),
        ])
        .spacing(9)
        .margin(2, 4, 4, 4),
    ];
    let list: Vec<Node> = u
        .iter()
        .take(SHOWN)
        .map(|p| hbox([label(p.name.clone()).expand(), label(format!("{} → {}", p.old, p.new)).class("tertiary").class("small")]).spacing(10).class("urow"))
        .collect();
    rows.push(vbox(list).spacing(0));
    if n > SHOWN {
        rows.push(label(format!("and {} more", n - SHOWN)).class("tertiary").class("small").margin(2, 6, 0, 6));
    }
    rows.push(footer("update", "Update now", Some(label(count).class("tertiary").class("xs"))));
    vbox(rows).spacing(2).width(340)
}

fn main() {
    let (plugin, inputs) = Plugin::<Option<Vec<Update>>>::start();
    let mut cmd = command(plugin.settings());
    let every = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(plugin.setting_i64("interval", 60).clamp(5, 24 * 60) as u64));
    let send = plugin.data();
    let (tx, rx) = std::sync::mpsc::channel::<bool>();
    let ev = every.clone();
    std::thread::spawn(move || {
        let mut force_probe = false;
        loop {
            send(check(force_probe));
            force_probe = rx.recv_timeout(Duration::from_secs(ev.load(std::sync::atomic::Ordering::Relaxed) * 60)).unwrap_or(false);
        }
    });
    plugin.item(item(ITEM).hidden(true));
    let mut last: Vec<Update> = vec![];
    for input in inputs {
        match input {
            Input::Data(Some(u)) => {
                if u != last {
                    plugin.item(bar_item(&u));
                    plugin.popover(ITEM, (!u.is_empty()).then(|| popover(&u)));
                    last = u;
                }
            }
            Input::Settings(st) => {
                cmd = command(&st);
                let next_interval = st
                    .get("interval")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(60)
                    .clamp(5, 24 * 60) as u64;
                let prev = every.swap(next_interval, std::sync::atomic::Ordering::Relaxed);
                if next_interval != prev {
                    let _ = tx.send(false);
                }
            }
            Input::Event(e) if e.kind == EventKind::Action => match e.control.as_deref() {
                Some("refresh") => {
                    let _ = tx.send(true);
                }
                Some("update") => {
                    let argv: Vec<&str> = cmd.iter().map(String::as_str).collect();
                    spawn(&argv);
                }
                _ => {}
            },
            Input::Shutdown => break,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_checkupdates() {
        let u = parse("linux 6.17.1-1 -> 6.17.2-1\nmesa 1:25.2-1 -> 1:25.3-1\n\n");
        assert_eq!(u.len(), 2);
        assert_eq!(u[0], Update { name: "linux".into(), old: "6.17.1-1".into(), new: "6.17.2-1".into() });
        assert!(!bar_item(&[]).visible);
    }

    #[test]
    fn parses_nyxos_cache() {
        let json = r#"{
            "time": 1790000000,
            "targets": [
                {"id": "system", "name": "NyxOS", "installed": "26.05.1", "available": "26.05.2"},
                {"id": "firefox", "name": "Firefox", "installed": "133.0", "available": "133.0"},
                {"id": "fw", "name": "UEFI", "installed": null, "available": "1.2.3"}
            ]
        }"#;
        let u = parse_nyxos_json(json).unwrap();
        assert_eq!(u.len(), 2);
        assert_eq!(u[0], Update { name: "NyxOS".into(), old: "26.05.1".into(), new: "26.05.2".into() });
        assert_eq!(u[1], Update { name: "UEFI".into(), old: "-".into(), new: "1.2.3".into() });
    }
}
