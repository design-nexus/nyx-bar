//! Comment-preserving TOML layout editor for `~/.config/nyx/bar.toml`.

use crate::{Config, Entry, SECTIONS};
use anyhow::{Context, Result, bail, ensure};
use std::path::Path;
use toml_edit::{Array, DocumentMut, Item, Table, Value};

pub fn normalize_section(name: &str) -> Result<&'static str> {
    match name {
        "left" => Ok("left"),
        "center-begin" | "center_begin" | "centerBegin" => Ok("center-begin"),
        "center" => Ok("center"),
        "center-end" | "center_end" | "centerEnd" => Ok("center-end"),
        "right" => Ok("right"),
        other => bail!("unknown bar section {other:?} (expected left, center-begin, center, center-end, or right)"),
    }
}

fn entry_matches(entry: &Entry, target: &str) -> bool {
    match entry {
        Entry::One(s) => s == target,
        Entry::Group(g) => g.iter().any(|s| s == target),
    }
}

fn remove_entry(sections: &mut [Vec<Entry>; 5], entry_id: &str) {
    for sec in sections.iter_mut() {
        let mut next = Vec::with_capacity(sec.len());
        for e in sec.drain(..) {
            match e {
                Entry::One(s) if s == entry_id => {}
                Entry::Group(mut g) => {
                    g.retain(|s| s != entry_id);
                    if !g.is_empty() {
                        next.push(Entry::Group(g));
                    }
                }
                other => next.push(other),
            }
        }
        *sec = next;
    }
}

fn entries_to_array(entries: &[Entry]) -> Array {
    let mut arr = Array::new();
    for e in entries {
        match e {
            Entry::One(s) => arr.push(s.as_str()),
            Entry::Group(g) => {
                let mut sub = Array::new();
                for s in g {
                    sub.push(s.as_str());
                }
                arr.push(Value::Array(sub));
            }
        }
    }
    arr
}

fn load_doc(path: &Path) -> Result<DocumentMut> {
    match std::fs::read_to_string(path) {
        Ok(text) => text
            .parse::<DocumentMut>()
            .with_context(|| format!("{} is not valid TOML", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(DocumentMut::new()),
        Err(e) => Err(e.into()),
    }
}

fn section_index(name: &str) -> usize {
    SECTIONS.iter().position(|s| *s == name).expect("valid section")
}

#[allow(clippy::too_many_arguments)]
pub fn move_entry(
    path: &Path,
    layers: &nyx_config::Layers,
    entry_id: &str,
    target_section: &str,
    index: Option<usize>,
    before: Option<&str>,
    after: Option<&str>,
    monitor: Option<&str>,
) -> Result<()> {
    let entry_id = entry_id.trim();
    ensure!(!entry_id.is_empty(), "entry id cannot be empty");
    let target = normalize_section(target_section)?;
    let target_idx = section_index(target);

    let cfg = Config::load_layered(layers).unwrap_or_default();
    let mut sections: [Vec<Entry>; 5] = if let Some(mon_name) = monitor {
        let m = cfg.monitors.get(mon_name);
        let pick = |own: Option<&Option<Vec<Entry>>>, main: &Option<Vec<Entry>>| {
            own.and_then(|o| o.clone()).or_else(|| main.clone()).unwrap_or_default()
        };
        [
            pick(m.map(|m| &m.sections.left), &cfg.sections.left),
            pick(m.map(|m| &m.sections.center_begin), &cfg.sections.center_begin),
            pick(m.map(|m| &m.sections.center), &cfg.sections.center),
            pick(m.map(|m| &m.sections.center_end), &cfg.sections.center_end),
            pick(m.map(|m| &m.sections.right), &cfg.sections.right),
        ]
    } else {
        [
            cfg.sections.left.clone().unwrap_or_default(),
            cfg.sections.center_begin.clone().unwrap_or_default(),
            cfg.sections.center.clone().unwrap_or_default(),
            cfg.sections.center_end.clone().unwrap_or_default(),
            cfg.sections.right.clone().unwrap_or_default(),
        ]
    };

    let had_items: [bool; 5] = std::array::from_fn(|i| !sections[i].is_empty());
    remove_entry(&mut sections, entry_id);

    let list = &mut sections[target_idx];
    let insert_at = if let Some(anchor) = before {
        list.iter()
            .position(|e| entry_matches(e, anchor))
            .with_context(|| format!("{anchor:?} is not in {target}"))?
    } else if let Some(anchor) = after {
        list.iter()
            .position(|e| entry_matches(e, anchor))
            .map(|i| i + 1)
            .with_context(|| format!("{anchor:?} is not in {target}"))?
    } else if let Some(i) = index {
        i.min(list.len())
    } else {
        list.len()
    };
    list.insert(insert_at, Entry::One(entry_id.to_owned()));

    let mut doc = load_doc(path)?;
    let table: &mut Table = if let Some(mon_name) = monitor {
        if !doc.contains_key("monitors") {
            doc["monitors"] = Item::Table(Table::new());
        }
        let monitors_tbl = doc["monitors"]
            .as_table_mut()
            .context("monitors is not a TOML table")?;
        if !monitors_tbl.contains_key(mon_name) {
            monitors_tbl[mon_name] = Item::Table(Table::new());
        }
        monitors_tbl[mon_name]
            .as_table_mut()
            .with_context(|| format!("monitors.{mon_name} is not a TOML table"))?
    } else {
        doc.as_table_mut()
    };

    for (i, sec_name) in SECTIONS.iter().enumerate() {
        let should_write =
            !sections[i].is_empty() || i == target_idx || table.contains_key(sec_name) || had_items[i];
        if should_write {
            table.insert(sec_name, Item::Value(Value::Array(entries_to_array(&sections[i]))));
        }
    }

    nyx_plugin::paths::write_atomic(path, &doc.to_string())?;
    Ok(())
}

fn parse_toml_value(raw: &str) -> Value {
    if let Ok(b) = raw.parse::<bool>() {
        return Value::from(b);
    }
    if let Ok(n) = raw.parse::<i64>() {
        return Value::from(n);
    }
    if let Ok(doc) = format!("v = {raw}").parse::<DocumentMut>()
        && let Some(val) = doc.get("v").and_then(Item::as_value)
    {
        return val.clone();
    }
    Value::from(raw)
}

pub fn set_option(path: &Path, key: &str, raw_value: &str) -> Result<()> {
    let mut doc = load_doc(path)?;
    match key {
        "size" => {
            ensure!(
                matches!(raw_value, "compact" | "default" | "cozy" | "spacious"),
                "size must be compact, default, cozy, or spacious"
            );
            doc["size"] = Item::Value(Value::from(raw_value));
        }
        "height" => {
            let h: i64 = raw_value.parse().context("height must be an integer")?;
            ensure!((20..=64).contains(&h), "height must be between 20 and 64");
            doc["height"] = Item::Value(Value::from(h));
        }
        "hide_for_fullscreen" => {
            let b: bool = raw_value.parse().context("hide_for_fullscreen must be true or false")?;
            doc["hide_for_fullscreen"] = Item::Value(Value::from(b));
        }
        "renderer" => {
            ensure!(matches!(raw_value, "cairo" | "gpu"), "renderer must be cairo or gpu");
            doc["renderer"] = Item::Value(Value::from(raw_value));
        }
        _ if key.starts_with("plugins.") => {
            let rest = key.strip_prefix("plugins.").unwrap();
            let (plugin_id, setting_key) = rest
                .rsplit_once('.')
                .context("expected plugins.<id>.<setting>")?;
            ensure!(!plugin_id.is_empty() && !setting_key.is_empty(), "expected plugins.<id>.<setting>");
            if !doc.contains_key("plugins") {
                doc["plugins"] = Item::Table(Table::new());
            }
            let plugins = doc["plugins"].as_table_mut().context("plugins is not a table")?;
            if !plugins.contains_key(plugin_id) {
                plugins[plugin_id] = Item::Table(Table::new());
            }
            let tbl = plugins[plugin_id].as_table_mut().context("plugin entry is not a table")?;
            tbl[setting_key] = Item::Value(parse_toml_value(raw_value));
        }
        other => bail!("unknown bar option {other:?}"),
    }
    nyx_plugin::paths::write_atomic(path, &doc.to_string())?;
    Ok(())
}

pub fn reset_layout(path: &Path) -> Result<()> {
    nyx_plugin::paths::write_atomic(path, &crate::template())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn layers_in(dir: &Path) -> nyx_config::Layers {
        nyx_config::Layers {
            defaults: dir.join("d"),
            system: dir.join("s"),
            user: dir.join("u"),
        }
    }

    #[test]
    fn moves_entries_across_sections_and_out_of_groups() {
        let tmp = TempDir::new().unwrap();
        let layers = layers_in(tmp.path());
        std::fs::create_dir_all(&layers.user).unwrap();
        let bar_toml = layers.user.join("bar.toml");
        std::fs::write(&bar_toml, "# keep comment\nsize = \"cozy\"\n").unwrap();

        move_entry(&bar_toml, &layers, "nyx.media", "center-begin", None, None, None, None).unwrap();
        let text = std::fs::read_to_string(&bar_toml).unwrap();
        assert!(text.contains("# keep comment"));

        let cfg = Config::load(&bar_toml).unwrap();
        assert_eq!(cfg.sections.center_begin, Some(vec![Entry::One("nyx.media".into())]));

        // Move nyx.weather out of its pill group ["nyx.weather", "nyx.stats"] to right[0]
        move_entry(&bar_toml, &layers, "nyx.weather", "right", Some(0), None, None, None).unwrap();
        let cfg = Config::load(&bar_toml).unwrap();
        let right = cfg.sections.right.unwrap();
        assert_eq!(right[0], Entry::One("nyx.weather".into()));
        assert!(right.contains(&Entry::Group(vec!["nyx.stats".into()])));
    }

    #[test]
    fn sets_options_and_resets_layout() {
        let tmp = TempDir::new().unwrap();
        let bar_toml = tmp.path().join("bar.toml");
        set_option(&bar_toml, "size", "spacious").unwrap();
        set_option(&bar_toml, "height", "44").unwrap();
        set_option(&bar_toml, "plugins.nyx.clock.seconds", "true").unwrap();
        let cfg = Config::load(&bar_toml).unwrap();
        assert_eq!(cfg.height(), 44);
        assert_eq!(cfg.plugins["nyx.clock"]["seconds"], toml::Value::Boolean(true));

        reset_layout(&bar_toml).unwrap();
        let text = std::fs::read_to_string(&bar_toml).unwrap();
        assert!(text.starts_with("# Your bar layout:"));
    }
}
