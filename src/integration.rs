// SPDX-License-Identifier: GPL-3.0-only

use crate::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

const ID: &str = "io.github.basko23.asus-power";
const POWER: &str = "omarchy.power";
const REPLACED: &str = "io.github.rawritude.dgpu-control";

#[derive(Deserialize, Serialize)]
struct Widget {
    section: String,
    index: usize,
    entry: Value,
}

pub(crate) fn atomic(path: &Path, data: &[u8]) -> Result<()> {
    let parent = path.parent().ok_or("Missing parent directory.")?;
    fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    let file = path
        .file_name()
        .ok_or("Missing filename.")?
        .to_string_lossy();
    let next = parent.join(format!(".{file}.{}.new", std::process::id()));
    let mut output = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&next)
        .map_err(|error| error.to_string())?;
    let result = (|| {
        if let Ok(info) = fs::metadata(path) {
            output.set_permissions(info.permissions())?;
        }
        output.write_all(data)?;
        output.sync_all()?;
        fs::rename(&next, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&next);
    }
    result.map_err(|error| error.to_string())
}

fn widget_id(widget: &Value) -> &str {
    widget["id"]
        .as_str()
        .or_else(|| widget.as_str())
        .unwrap_or_default()
}

fn layout(shell: &mut Value) -> Result<&mut serde_json::Map<String, Value>> {
    shell["bar"]["layout"]
        .as_object_mut()
        .ok_or_else(|| "The Omarchy bar has no saved layout.".to_owned())
}

fn has(layout: &serde_json::Map<String, Value>, id: &str) -> bool {
    layout
        .values()
        .filter_map(Value::as_array)
        .flatten()
        .any(|entry| widget_id(entry) == id)
}

fn insert_missing(layout: &mut serde_json::Map<String, Value>, widget: &Widget) -> Result<()> {
    if !has(layout, widget_id(&widget.entry)) {
        let rows = layout
            .entry(widget.section.clone())
            .or_insert_with(|| serde_json::json!([]))
            .as_array_mut()
            .ok_or("Invalid bar section.")?;
        rows.insert(widget.index.min(rows.len()), widget.entry.clone());
    }
    Ok(())
}

fn enable(shell: &mut Value, saved: &mut Vec<Widget>) -> Result<()> {
    let layout = layout(shell)?;
    // Older versions replaced the stock Power widget. Restore it once, using
    // its original settings, before leaving its future position to the user.
    if let Some(power) = saved
        .iter()
        .find(|widget| widget_id(&widget.entry) == POWER)
    {
        insert_missing(layout, power)?;
    }

    let mut positioned = has(layout, ID);
    for (section, rows) in layout.iter_mut() {
        let Some(rows) = rows.as_array_mut() else {
            continue;
        };
        let mut updated = Vec::with_capacity(rows.len());
        for (index, row) in rows.drain(..).enumerate() {
            if widget_id(&row) != REPLACED {
                updated.push(row);
                continue;
            }
            if !saved
                .iter()
                .any(|widget| widget_id(&widget.entry) == REPLACED)
            {
                saved.push(Widget {
                    section: section.clone(),
                    index,
                    entry: row,
                });
            }
            if !positioned {
                updated.push(serde_json::json!({ "id": ID }));
                positioned = true;
            }
        }
        *rows = updated;
    }
    if !positioned {
        layout
            .entry("right")
            .or_insert_with(|| serde_json::json!([]))
            .as_array_mut()
            .ok_or("Invalid right bar section.")?
            .push(serde_json::json!({ "id": ID }));
    }
    Ok(())
}

fn restore(shell: &mut Value, saved: &[Widget]) -> Result<()> {
    let layout = layout(shell)?;
    for rows in layout.values_mut().filter_map(Value::as_array_mut) {
        rows.retain(|entry| widget_id(entry) != ID);
    }
    for widget in saved {
        insert_missing(layout, widget)?;
    }
    Ok(())
}

pub(crate) fn set_enabled(enabled: bool) -> Result<()> {
    let home = env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or("HOME is unset.")?;
    let state_base = env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local/state"));
    let shell_path = home.join(".config/omarchy/shell.json");
    let state = state_base.join("asus-power-omarchy/widgets.json");
    let shell_path = shell_path
        .canonicalize()
        .map_err(|error| error.to_string())?;
    let raw = fs::read(&shell_path).map_err(|error| error.to_string())?;
    let mut shell = serde_json::from_slice::<Value>(&raw).map_err(|error| error.to_string())?;
    let mut saved = match fs::read(&state) {
        Ok(raw) => {
            serde_json::from_slice::<Vec<Widget>>(&raw).map_err(|error| error.to_string())?
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(error.to_string()),
    };
    if enabled {
        enable(&mut shell, &mut saved)?;
        // Keep the legacy Power entry in the backup until the bar config is written.
        atomic(
            &state,
            &serde_json::to_vec_pretty(&saved).map_err(|error| error.to_string())?,
        )?;
    } else {
        restore(&mut shell, &saved)?;
    }
    let mut json = serde_json::to_vec_pretty(&shell).map_err(|error| error.to_string())?;
    json.push(b'\n');
    atomic(&shell_path, &json)?;
    if enabled && saved.iter().any(|widget| widget_id(&widget.entry) == POWER) {
        saved.retain(|widget| widget_id(&widget.entry) != POWER);
        atomic(
            &state,
            &serde_json::to_vec_pretty(&saved).map_err(|error| error.to_string())?,
        )?;
    } else if !enabled && state.exists() {
        fs::remove_file(&state).map_err(|error| error.to_string())?;
        if let Some(parent) = state.parent() {
            let _ = fs::remove_dir(parent);
        }
    }
    Ok(())
}

pub(crate) fn cleanup_user() -> Result<()> {
    let _ = set_enabled(false);
    let home = env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or("HOME is unset.")?;
    let state_base = env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local/state"));
    let data_base = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local/share"));
    let runtime_base = env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"));

    for file in [
        home.join(".local/bin/asus-power-omarchy"),
        home.join(".config/uwsm/env.d/80-asus-power-igpu"),
        runtime_base.join("asus-power-aura-caps.json"),
        runtime_base.join("asus-power-cpu.stat"),
        runtime_base.join("asus-power-gpu-idle.ts"),
    ] {
        let _ = fs::remove_file(file);
    }
    for dir in [
        state_base.join("asus-power-omarchy"),
        data_base.join("asus-power-omarchy"),
    ] {
        let _ = fs::remove_dir_all(dir);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn restores_widget_settings_and_positions_without_discarding_new_widgets() {
        let mut shell = json!({"bar": {"layout": {"right": [
            {"id":"omarchy.audio"}, {"id":"io.github.rawritude.dgpu-control"},
            {"id":"omarchy.power","showPercentage":true}
        ]}}});
        let mut saved = Vec::new();
        enable(&mut shell, &mut saved).unwrap();
        assert_eq!(shell["bar"]["layout"]["right"][1]["id"], ID);
        assert_eq!(
            shell["bar"]["layout"]["right"][2],
            json!({"id":POWER,"showPercentage":true})
        );
        shell["bar"]["layout"]["right"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"new.widget"}));
        restore(&mut shell, &saved).unwrap();
        assert_eq!(
            shell["bar"]["layout"]["right"],
            json!([
                {"id":"omarchy.audio"}, {"id":"io.github.rawritude.dgpu-control"},
                {"id":"omarchy.power","showPercentage":true}, {"id":"new.widget"}
            ])
        );
    }
    #[test]
    fn migrates_the_old_power_backup_without_moving_an_existing_widget() {
        let mut shell = json!({"bar":{"layout":{"right":[{"id":"display"},{"id":ID}]}}});
        let mut saved = vec![Widget {
            section: "right".into(),
            index: 2,
            entry: json!({"id":POWER,"showPercentage":false}),
        }];
        enable(&mut shell, &mut saved).unwrap();
        enable(&mut shell, &mut saved).unwrap();
        assert_eq!(
            shell["bar"]["layout"]["right"],
            json!([{"id":"display"},{"id":ID},{"id":POWER,"showPercentage":false}])
        );
    }
}
