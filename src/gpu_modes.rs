// SPDX-License-Identifier: GPL-3.0-only
// Firmware Eco, Optimized, MUX and Cardwire selection follow ASUS Power's GPU policy.

use crate::{Result, command, integration, json, laptop, read};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

const STORE: &str = "/var/lib/asus-power-omarchy/gpu.json";
const PCI: &str = "/sys/bus/pci/devices";
const NVIDIA_SERVICES: [&str; 2] = ["nvidia-powerd.service", "nvidia-persistenced.service"];
const NVIDIA_MODULES: [&str; 5] = [
    "nvidia_drm",
    "nvidia_uvm",
    "nvidia_modeset",
    "nvidia_peermem",
    "nvidia",
];
const CARDWIRE: &str = "/usr/bin/cardwire";

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Engine {
    Firmware,
    Cardwire,
    Supergfx,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Mode {
    Eco,
    #[default]
    Standard,
    Optimized,
    Ultimate,
    Smart,
}

#[derive(Clone, Copy, Default, PartialEq, Debug, Deserialize, Serialize)]
#[serde(default)]
struct Settings {
    engine: Option<Engine>,
    target: Option<Mode>,
    powerd_paused_on_battery: bool,
}

fn load() -> Result<Settings> {
    match fs::read(STORE) {
        Ok(data) => serde_json::from_slice(&data).map_err(|error| error.to_string()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Settings::default()),
        Err(error) => Err(format!("{STORE}: {error}")),
    }
}

fn save(settings: Settings) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(&settings).map_err(|error| error.to_string())?;
    integration::atomic(Path::new(STORE), &bytes)
}

fn attr(name: &str) -> PathBuf {
    Path::new(crate::ARMOURY).join(name).join("current_value")
}
fn firmware(name: &str) -> Option<u32> {
    read(attr(name))
}

fn service(name: &str, action: &str) -> Result<String> {
    command("/usr/bin/systemctl", &[action, name])
}

fn set_service(name: &str, enable: bool) -> Result<()> {
    let action = if enable { "enable" } else { "disable" };
    command("/usr/bin/systemctl", &[action, "--now", name]).map(|_| ())
}

fn enabled(name: &str) -> bool {
    service(name, "is-enabled").is_ok()
}
fn active(name: &str) -> bool {
    service(name, "is-active").is_ok()
}

fn controller(config: Settings) -> Engine {
    if active("supergfxd.service") {
        Engine::Supergfx
    } else if let Some(engine) = config.engine {
        engine
    } else if active("cardwired.service") {
        Engine::Cardwire
    } else {
        Engine::Firmware
    }
}

fn devices() -> Vec<(PathBuf, String)> {
    fs::read_dir(PCI)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let class = read::<String>(path.join("class"))?;
            if read::<String>(path.join("vendor")).as_deref() == Some("0x10de")
                && read::<String>(path.join("removable")).as_deref() != Some("removable")
            {
                Some((path, class))
            } else {
                None
            }
        })
        .collect()
}

fn visible() -> bool {
    devices().iter().any(|(_, class)| class.starts_with("0x03"))
}

fn runtime() -> Option<String> {
    devices().into_iter().find_map(|(path, class)| {
        class
            .starts_with("0x03")
            .then(|| read(path.join("power/runtime_status")))
            .flatten()
    })
}

pub(crate) fn dgpu_active() -> bool {
    runtime().as_deref() == Some("active")
}

fn configured_mode(engine: Engine) -> Mode {
    if firmware("gpu_mux_mode") == Some(0) {
        return Mode::Ultimate;
    }
    match engine {
        Engine::Supergfx => {
            command("/usr/bin/supergfxctl", &["--get"])
                .ok()
                .map_or(Mode::Standard, |result| {
                    if result.trim().eq_ignore_ascii_case("integrated") {
                        Mode::Eco
                    } else {
                        Mode::Standard
                    }
                })
        }
        Engine::Cardwire => command(CARDWIRE, &["get"])
            .ok()
            .map_or(Mode::Standard, |output| {
                let mode = output.lines().next().unwrap_or("").to_ascii_lowercase();
                if mode.contains("smart") {
                    Mode::Smart
                } else if mode.contains("integrated") {
                    Mode::Eco
                } else {
                    Mode::Standard
                }
            }),
        Engine::Firmware if firmware("dgpu_disable") == Some(1) => Mode::Eco,
        _ => Mode::Standard,
    }
}

fn nested_mode(value: &serde_json::Value, index: u64, name: &str) -> bool {
    value.as_u64() == Some(index)
        || value
            .as_str()
            .is_some_and(|candidate| candidate.eq_ignore_ascii_case(name))
        || value
            .as_array()
            .is_some_and(|values| values.iter().any(|nested| nested_mode(nested, index, name)))
}

fn cardwire_modes_json() -> Option<serde_json::Value> {
    command(
        "/usr/bin/busctl",
        &[
            "--json=short",
            "call",
            "org.opengamingcollective.cardwire",
            "/org/opengamingcollective/cardwire",
            "org.opengamingcollective.cardwire.Mode",
            "AvailableModes",
        ],
    )
    .ok()
    .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
}

fn cardwire_supports(index: u64, name: &str) -> bool {
    cardwire_modes_json().is_some_and(|response| nested_mode(&response["data"], index, name))
}

pub(crate) fn ensure_eco_display_free() -> Result<()> {
    for output in fs::read_dir("/sys/class/drm")
        .into_iter()
        .flatten()
        .flatten()
    {
        let path = output.path();
        let name = output.file_name();
        let Some((card, _)) = name.to_str().and_then(|name| name.split_once('-')) else {
            continue;
        };
        if read::<String>(Path::new("/sys/class/drm").join(card).join("device/vendor")).as_deref()
            == Some("0x10de")
            && read::<String>(path.join("status")).as_deref() == Some("connected")
        {
            return Err("GPU in use: a display is connected to NVIDIA.".into());
        }
    }
    Ok(())
}

fn cardwire_smart_apps() -> Vec<serde_json::Value> {
    if !active("cardwired.service") {
        return Vec::new();
    }
    let Ok(output) = command(
        "/usr/bin/busctl",
        &[
            "--json=short",
            "call",
            "org.opengamingcollective.cardwire",
            "/org/opengamingcollective/cardwire",
            "org.opengamingcollective.cardwire.SmartPolicy",
            "GetAppPolicies",
        ],
    ) else {
        return Vec::new();
    };
    let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&output) else {
        return Vec::new();
    };
    let Some(map) = parsed["data"].as_array().and_then(|a| a.first()).and_then(|v| v.as_object()) else {
        return Vec::new();
    };
    let mut apps: Vec<serde_json::Value> = map
        .iter()
        .filter_map(|(id, val)| {
            let arr = val.as_array()?;
            let name = arr.first()?.as_str().unwrap_or(id);
            let policy = arr.get(3)?.as_u64().unwrap_or(0);
            Some(serde_json::json!({
                "id": id,
                "name": name,
                "allowed": policy == 1
            }))
        })
        .collect();
    apps.sort_by(|a, b| {
        a["name"]
            .as_str()
            .unwrap_or_default()
            .to_lowercase()
            .cmp(&b["name"].as_str().unwrap_or_default().to_lowercase())
    });
    apps
}

fn set_smart_app(app_id: &str, allow: bool) -> Result<()> {
    let trimmed = app_id.trim();
    if trimmed.is_empty() || trimmed.len() > 80 || trimmed.chars().any(char::is_control) {
        return Err("Enter a valid application ID.".into());
    }
    command(
        "/usr/bin/busctl",
        &[
            "call",
            "org.opengamingcollective.cardwire",
            "/org/opengamingcollective/cardwire",
            "org.opengamingcollective.cardwire.SmartPolicy",
            "SetAppPolicy",
            "si",
            trimmed,
            if allow { "1" } else { "0" },
        ],
    )?;
    let _ = command(CARDWIRE, &["config", "save"]);
    Ok(())
}

pub(crate) fn status() -> serde_json::Value {
    let config = load().unwrap_or_default();
    let engine = controller(config);
    let installed = Path::new(CARDWIRE).is_file();
    let has_mux = firmware("gpu_mux_mode").is_some();
    let has_firmware_eco =
        firmware("dgpu_disable").is_some() && (visible() || firmware("dgpu_disable") == Some(1));
    let cardwire_modes = (engine == Engine::Cardwire).then(cardwire_modes_json).flatten();
    let eco = match engine {
        Engine::Cardwire => cardwire_modes
            .as_ref()
            .is_some_and(|response| nested_mode(&response["data"], 0, "integrated")),
        Engine::Supergfx => true,
        Engine::Firmware => has_firmware_eco,
    };
    let smart = engine == Engine::Cardwire
        && cardwire_modes
            .as_ref()
            .is_some_and(|response| nested_mode(&response["data"], 3, "smart"));
    let display = ensure_eco_display_free().is_err();
    let excuses = [
        (
            Mode::Eco,
            if display {
                Some("A display is connected to NVIDIA.")
            } else if !eco {
                Some("The current GPU engine does not offer Eco.")
            } else {
                None
            },
        ),
        (Mode::Standard, None),
        (
            Mode::Optimized,
            if engine == Engine::Cardwire {
                Some("Optimized is unavailable with Cardwire.")
            } else if !eco {
                Some("Optimized requires Eco support.")
            } else {
                None
            },
        ),
        (
            Mode::Smart,
            if !installed {
                Some("Smart requires Cardwire, which is not installed.")
            } else if engine != Engine::Cardwire {
                Some("Smart requires the Cardwire engine.")
            } else if !smart {
                Some("Cardwire does not advertise Smart on this device.")
            } else {
                None
            },
        ),
        (
            Mode::Ultimate,
            if !has_mux {
                Some("Firmware exposes no MUX switch.")
            } else if engine == Engine::Supergfx {
                Some("Select Firmware or Cardwire to use the MUX.")
            } else {
                None
            },
        ),
    ];
    let modes = excuses
        .iter()
        .filter_map(|(mode, reason)| reason.is_none().then_some(mode))
        .collect::<Vec<_>>();
    let choices = excuses
        .into_iter()
        .map(|(mode, reason)| {
            serde_json::json!({"mode":mode,"available":reason.is_none(),
        "reason":reason})
        })
        .collect::<Vec<_>>();
    let pending = read::<u32>(Path::new(crate::ARMOURY).join("pending_reboot"))
        .or_else(|| firmware("pending_reboot"));
    serde_json::json!({"engine":engine, "target":config.target, "mode":configured_mode(engine),
        "modes":modes,"choices":choices,"runtime":runtime(),"cardwire_installed":installed,
        "supergfx_installed":Path::new("/usr/bin/supergfxctl").exists(),
        "smart_apps": if engine == Engine::Cardwire { cardwire_smart_apps() } else { Vec::new() },
        "firmware":firmware("dgpu_disable").is_some(),"pending_reboot":pending.unwrap_or(0) != 0})
}

fn users(ignore_services: bool) -> Vec<String> {
    let mut targets = fs::read_dir("/dev")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            entry
                .file_name()
                .to_str()
                .filter(|name| name.starts_with("nvidia"))
                .map(|_| entry.path())
        })
        .collect::<Vec<_>>();
    for device in fs::read_dir("/sys/class/drm")
        .into_iter()
        .flatten()
        .flatten()
    {
        let name = device.file_name();
        let Some(name) = name.to_str() else { continue };
        if !name.starts_with("card") && !name.starts_with("renderD") || name.contains('-') {
            continue;
        }
        if read::<String>(device.path().join("device/vendor")).as_deref() == Some("0x10de") {
            targets.push(Path::new("/dev/dri").join(name));
        }
    }
    let mut users = Vec::new();
    if targets.is_empty() {
        return users;
    }
    for pid in fs::read_dir("/proc").into_iter().flatten().flatten() {
        if !pid
            .file_name()
            .to_str()
            .is_some_and(|id| id.parse::<u32>().is_ok())
        {
            continue;
        }
        let name = read::<String>(pid.path().join("comm")).unwrap_or_default();
        if ignore_services
            && (name.starts_with("nvidia-powerd") || name.starts_with("nvidia-persiste"))
        {
            continue;
        }
        if fs::read_dir(pid.path().join("fd"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|fd| fs::read_link(fd.path()).ok())
            .any(|path| targets.contains(&path))
            && !users.contains(&name)
        {
            users.push(name);
        }
    }
    users
}

fn write_at(path: &Path, value: &str) -> Result<()> {
    fs::write(path, format!("{value}\n")).map_err(|error| format!("{}: {error}", path.display()))
}

fn journal_indicates_dc_power_limits_unsupported(log: &str) -> bool {
    log.lines().any(|line| {
        let lower = line.to_ascii_lowercase();
        lower.contains("dc power limits") && lower.contains("not supported")
    })
}

fn powerd_dc_unsupported() -> bool {
    command(
        "/usr/bin/journalctl",
        &["-b", "-u", "nvidia-powerd.service", "--no-pager", "-n", "40", "-q"],
    )
    .ok()
    .is_some_and(|log| journal_indicates_dc_power_limits_unsupported(&log))
}

fn mark_powerd_paused(paused: bool) -> Result<()> {
    let mut config = load()?;
    if config.powerd_paused_on_battery != paused {
        config.powerd_paused_on_battery = paused;
        save(config)?;
    }
    Ok(())
}

pub(crate) fn restore_paused_powerd() {
    let Ok(mut config) = load() else {
        return;
    };
    if !config.powerd_paused_on_battery {
        return;
    }
    if !enabled("nvidia-powerd.service") {
        config.powerd_paused_on_battery = false;
        let _ = save(config);
        return;
    }
    if visible() && (active("nvidia-powerd.service") || service("nvidia-powerd.service", "start").is_ok()) {
        config.powerd_paused_on_battery = false;
        let _ = save(config);
    }
}

struct PowerdContext {
    paused: bool,
    ac: Option<bool>,
    in_eco: bool,
    enabled: bool,
    active: bool,
}

fn reconcile_powerd_state(
    ctx: PowerdContext,
    dc_unsupported: impl FnOnce() -> bool,
    mut persist_paused: impl FnMut(bool) -> Result<()>,
    stop_service: impl FnOnce() -> bool,
    start_service: impl FnOnce() -> bool,
) -> bool {
    if !ctx.enabled {
        if ctx.paused {
            return persist_paused(false).is_err();
        }
        return false;
    }
    if ctx.in_eco {
        return ctx.paused;
    }
    if ctx.ac == Some(false) {
        if ctx.active && dc_unsupported() {
            // Persist recovery obligation BEFORE stopping the service so a failed write
            // or crash can never strand nvidia-powerd stopped without a retry record.
            if persist_paused(true).is_err() {
                return ctx.paused;
            }
            if stop_service() {
                return true;
            }
            if !ctx.paused {
                return persist_paused(false).is_err();
            }
            return true;
        }
        return ctx.paused;
    }
    if ctx.ac == Some(true) && ctx.paused {
        if ctx.active || start_service() {
            return persist_paused(false).is_err();
        }
        return true;
    }
    ctx.paused
}

fn reattach() -> Result<()> {
    for _ in 0..5 {
        write_at(Path::new("/sys/bus/pci/rescan"), "1")?;
        if visible() {
            break;
        }
        thread::sleep(Duration::from_secs(1));
    }
    let _ = command("/usr/bin/modprobe", &["nvidia_drm"]);
    let on_battery = laptop::ac() == Some(false);
    for name in NVIDIA_SERVICES {
        if enabled(name) {
            if name == "nvidia-powerd.service"
                && on_battery
                && powerd_dc_unsupported()
                && mark_powerd_paused(true).is_ok()
            {
                continue;
            }
            if service(name, "start").is_ok() && name == "nvidia-powerd.service" {
                let _ = mark_powerd_paused(false);
            }
        }
    }
    if !visible() {
        return Err("The NVIDIA device has not reappeared on the PCI bus.".into());
    }
    Ok(())
}

fn detach() -> Result<()> {
    let in_use = users(true);
    if !in_use.is_empty() {
        return Err(format!("GPU in use: {}", in_use.join(", ")));
    }
    let running = NVIDIA_SERVICES
        .into_iter()
        .filter(|name| active(name))
        .collect::<Vec<_>>();
    let result = (|| {
        for name in &running {
            service(name, "stop")?;
        }
        let remaining = users(false);
        if !remaining.is_empty() {
            return Err(format!("GPU in use: {}", remaining.join(", ")));
        }
        for module in NVIDIA_MODULES {
            if Path::new("/sys/module").join(module).exists() {
                command("/usr/bin/modprobe", &["-r", module])?;
            }
        }
        let mut devices = devices();
        // Keep only the display function and its companion functions on that PCI slot.
        let slots = devices
            .iter()
            .filter(|(_, class)| class.starts_with("0x03"))
            .filter_map(|(path, _)| {
                path.file_name()?
                    .to_str()?
                    .rsplit_once('.')
                    .map(|(slot, _)| slot.to_owned())
            })
            .collect::<Vec<_>>();
        devices.sort_by(|(a, _), (b, _)| b.cmp(a));
        for (path, _) in devices {
            if path
                .file_name()
                .and_then(|name| name.to_str())
                .and_then(|name| name.rsplit_once('.'))
                .is_some_and(|(slot, _)| slots.iter().any(|known| known == slot))
            {
                write_at(&path.join("remove"), "1")?;
            }
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = reattach();
        for name in running {
            let _ = service(name, "start");
        }
    }
    result
}

fn wake_bridges() -> BTreeMap<PathBuf, String> {
    let mut saved = BTreeMap::new();
    for bridge in fs::read_dir(PCI)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
    {
        if !bridge.join("secondary_bus_number").exists() {
            continue;
        }
        let bridge = bridge.canonicalize().unwrap_or(bridge);
        let occupied = fs::read_dir(&bridge)
            .into_iter()
            .flatten()
            .flatten()
            .any(|child| child.path().join("vendor").is_file());
        if occupied {
            continue;
        }
        let control = bridge.join("power/control");
        if let Some(old) = read::<String>(&control)
            && old != "on"
            && write_at(&control, "on").is_ok()
        {
            saved.insert(control, old);
        }
    }
    saved
}

fn eco(yes: bool) -> Result<()> {
    let disabled = firmware("dgpu_disable");
    let Some(disabled) = disabled else {
        return if yes {
            Err("Firmware Eco is unsupported.".into())
        } else {
            Ok(())
        };
    };
    if disabled == u32::from(yes) {
        return Ok(());
    }
    if yes {
        if !visible() {
            return Err("Firmware Eco requires a built-in NVIDIA dGPU.".into());
        }
        detach()?;
        if let Err(error) = crate::write_value(&attr("dgpu_disable"), 1) {
            return match reattach() {
                Ok(()) => Err(error),
                Err(rollback) => Err(format!("{error}; {rollback}")),
            };
        }
    } else {
        let saved = wake_bridges();
        let result = crate::write_value(&attr("dgpu_disable"), 0).and_then(|()| reattach());
        for (path, old) in saved {
            let _ = write_at(&path, &old);
        }
        result?;
    }
    Ok(())
}

fn change(engine: Engine, mode: Mode, explicit: bool) -> Result<Option<&'static str>> {
    let want_eco = mode == Mode::Eco || mode == Mode::Optimized && laptop::ac() == Some(false);
    if want_eco {
        ensure_eco_display_free()?;
    }
    if engine != Engine::Supergfx {
        let mux = firmware("gpu_mux_mode");
        if mode == Mode::Ultimate && mux.is_none() {
            return Err("The firmware does not expose a MUX.".into());
        }
        if let Some(mux) = mux {
            if (mux == 0) != (mode == Mode::Ultimate) {
                if !explicit {
                    return Ok(None);
                }
                if mode == Mode::Ultimate {
                    if engine == Engine::Cardwire {
                        command(CARDWIRE, &["set", "hybrid"])?;
                    } else {
                        eco(false)?;
                    }
                }
                crate::write_value(&attr("gpu_mux_mode"), u32::from(mode != Mode::Ultimate))?;
                return Ok(Some("Reboot required for the display route to change."));
            }
            if mode == Mode::Ultimate {
                return Ok(None);
            }
        }
    }
    match engine {
        Engine::Supergfx => {
            if matches!(mode, Mode::Smart | Mode::Ultimate) {
                return Err("This mode requires another GPU engine.".into());
            }
            let target = if want_eco { "Integrated" } else { "Hybrid" };
            command("/usr/bin/supergfxctl", &["--mode", target])?;
        }
        Engine::Cardwire => {
            if mode == Mode::Optimized {
                return Err("Cardwire does not offer Optimized.".into());
            }
            if mode == Mode::Smart && !cardwire_supports(3, "smart") {
                return Err("Cardwire does not advertise Smart on this device.".into());
            }
            if mode == Mode::Eco && !cardwire_supports(0, "integrated") {
                return Err("Cardwire does not advertise Integrated mode.".into());
            }
            let target = match mode {
                Mode::Eco => "integrated",
                Mode::Smart => "smart",
                _ => "hybrid",
            };
            command(CARDWIRE, &["set", target])?;
        }
        Engine::Firmware => {
            if mode == Mode::Smart {
                return Err("Smart mode requires Cardwire.".into());
            }
            eco(want_eco)?;
        }
    }
    Ok(None)
}

fn select_unlocked(mode: Mode, quiet: bool) -> Result<()> {
    let mut config = load()?;
    let engine = controller(config);
    if quiet && config.target == Some(mode) && configured_mode(engine) == mode {
        return Ok(());
    }
    match change(engine, mode, true) {
        Ok(notice) => {
            let mut latest = load().unwrap_or(config);
            latest.target = Some(mode);
            save(latest)?;
            if !quiet && let Some(notice) = notice {
                println!("{notice}");
            }
            Ok(())
        }
        Err(error) if error.starts_with("GPU in use:") => {
            config.target = Some(mode);
            save(config)?;
            if !quiet {
                println!("Eco postponed. {error}");
            }
            Ok(())
        }
        Err(error) => Err(error),
    }
}

pub(crate) fn apply_from_mode(value: &str) -> Result<()> {
    let mode: Mode =
        serde_json::from_value(serde_json::Value::String(value.into())).map_err(|e| e.to_string())?;
    select_unlocked(mode, true)
}

fn select(mode: Mode) -> Result<()> {
    let _guard = crate::modes::lock()?;
    select_unlocked(mode, false)
}

pub(crate) fn enable_supergfx_if_safe() -> Result<()> {
    let _guard = crate::modes::lock()?;
    if !Path::new("/usr/bin/supergfxctl").exists() {
        return Err("Install supergfxctl first.".into());
    }
    let cardwire_state = command(
        "/usr/bin/systemctl",
        &[
            "show",
            "-p",
            "ActiveState",
            "-p",
            "SubState",
            "-p",
            "MainPID",
            "-p",
            "UnitFileState",
            "cardwired.service",
        ],
    )?;
    let cardwire_inactive = cardwire_state.lines().any(|l| {
        matches!(
            l.trim(),
            "ActiveState=inactive" | "ActiveState=failed"
        )
    }) && cardwire_state
        .lines()
        .any(|l| matches!(l.trim(), "SubState=dead" | "SubState=failed"))
        && cardwire_state.lines().any(|l| l.trim() == "MainPID=0")
        && !cardwire_state.lines().any(|l| {
            matches!(
                l.trim(),
                "UnitFileState=enabled" | "UnitFileState=enabled-runtime"
            )
        });
    if !cardwire_inactive || matches!(firmware("dgpu_disable"), Some(1)) {
        return Ok(());
    }
    set_service("supergfxd.service", true)
}

fn select_engine(engine: Engine) -> Result<()> {
    let _guard = crate::modes::lock()?;
    let old = load()?;
    let mut config = old;
    // Validate target engine prerequisites before stopping/disabling any
    // currently active GPU service so a refused switch leaves services intact.
    match engine {
        Engine::Cardwire => {
            if !Path::new(CARDWIRE).exists() {
                return Err("Install Cardwire first.".into());
            }
            if matches!(firmware("dgpu_disable"), Some(1)) || firmware("gpu_mux_mode") == Some(0) {
                return Err("Leave firmware Eco or Ultimate before selecting Cardwire.".into());
            }
        }
        Engine::Supergfx => {
            if !Path::new("/usr/bin/supergfxctl").exists() {
                return Err("Install supergfxctl first.".into());
            }
        }
        Engine::Firmware => {}
    }
    if engine != Engine::Supergfx
        && (active("supergfxd.service") || enabled("supergfxd.service"))
    {
        if active("supergfxd.service") && configured_mode(Engine::Supergfx) == Mode::Eco {
            let _ = command("/usr/bin/supergfxctl", &["--mode", "Hybrid"]);
        }
        set_service("supergfxd.service", false)?;
    }
    if engine != Engine::Cardwire
        && (active("cardwired.service") || enabled("cardwired.service"))
    {
        if active("cardwired.service") {
            change(Engine::Cardwire, Mode::Standard, true)?;
        }
        set_service("cardwired.service", false)?;
    }
    match engine {
        Engine::Cardwire => {
            let already_running = active("cardwired.service");
            if !already_running || !enabled("cardwired.service") {
                set_service("cardwired.service", true)?;
            }
            let target = match config.target {
                Some(Mode::Eco | Mode::Smart) => config.target.unwrap_or_default(),
                _ => Mode::Standard,
            };
            let switched = change(engine, target, true);
            if switched.is_err() && !already_running {
                let _ = set_service("cardwired.service", false);
            }
            switched?;
            config.target = Some(target);
        }
        Engine::Supergfx => {
            if matches!(firmware("dgpu_disable"), Some(1)) {
                eco(false)?;
            }
            if !active("supergfxd.service") || !enabled("supergfxd.service") {
                set_service("supergfxd.service", true)?;
            }
            config.target = Some(configured_mode(engine));
        }
        Engine::Firmware => {
            config.target = Some(configured_mode(engine));
        }
    }
    config.engine = Some(engine);
    save(config)
}

pub(crate) fn watch() {
    let mut last = None;
    let mut deadline = Instant::now();
    let mut powerd_dc_unsupported_cache: Option<bool> = None;
    while !crate::daemon::stopping() {
        let ac = laptop::ac();
        if let Ok(config) = load() {
            let current = (config.engine, config.target, config.powerd_paused_on_battery, ac);
            if Some(current) != last || Instant::now() >= deadline {
                if let Ok(_guard) = crate::modes::lock()
                    && let Ok(mut latest) = load()
                    && latest.target == config.target
                    && latest.engine == config.engine
                {
                    let engine = controller(latest);
                    if let Some(target) = latest.target {
                        let actual = configured_mode(engine);
                        let desired = if target == Mode::Optimized {
                            if ac == Some(false) {
                                Mode::Eco
                            } else {
                                Mode::Standard
                            }
                        } else {
                            target
                        };
                        if actual != desired
                            && let Err(error) = change(engine, target, false)
                            && !error.starts_with("GPU in use:")
                        {
                            eprintln!("GPU mode: {error}");
                        }
                        if let Ok(refreshed) = load() {
                            latest.powerd_paused_on_battery = refreshed.powerd_paused_on_battery;
                        }
                    }
                    let final_mode = configured_mode(engine);
                    let svc_enabled = enabled("nvidia-powerd.service");
                    let svc_active = svc_enabled && active("nvidia-powerd.service");
                    let next_paused = reconcile_powerd_state(
                        PowerdContext {
                            paused: latest.powerd_paused_on_battery,
                            ac,
                            in_eco: final_mode == Mode::Eco,
                            enabled: svc_enabled,
                            active: svc_active,
                        },
                        || match powerd_dc_unsupported_cache {
                            Some(true) => true,
                            _ => {
                                let detected = powerd_dc_unsupported();
                                if detected {
                                    powerd_dc_unsupported_cache = Some(true);
                                }
                                detected
                            }
                        },
                        |paused| {
                            latest.powerd_paused_on_battery = paused;
                            save(latest)
                        },
                        || service("nvidia-powerd.service", "stop").is_ok(),
                        || service("nvidia-powerd.service", "start").is_ok()
                            && active("nvidia-powerd.service"),
                    );
                    last = Some((latest.engine, latest.target, next_paused, ac));
                }
                deadline = Instant::now() + Duration::from_secs(15);
            }
        }
        crate::daemon::sleep_interruptible(Duration::from_secs(2));
    }
}

pub(crate) fn run(args: &[&str]) -> Option<Result<()>> {
    Some(match args {
        ["gpu-status"] => json(status()),
        ["gpu-select", value] => serde_json::from_value(serde_json::Value::String((*value).into()))
            .map_err(|error| error.to_string())
            .and_then(select),
        ["gpu-engine", "firmware"] => select_engine(Engine::Firmware),
        ["gpu-engine", "cardwire"] => select_engine(Engine::Cardwire),
        ["gpu-engine", "supergfx"] => select_engine(Engine::Supergfx),
        ["smart-app", app_id, action @ ("allow" | "block")] => {
            set_smart_app(app_id, *action == "allow")
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn cardwire_capabilities_use_the_advertised_enum_or_name() {
        assert!(nested_mode(&json!([[0, 1, 3]]), 3, "smart"));
        assert!(nested_mode(&json!(["Integrated", "Smart"]), 3, "smart"));
        assert!(!nested_mode(&json!([[0, 1, 2]]), 3, "smart"));
    }

    #[test]
    fn detects_nvidia_powerd_dc_power_limits_unsupported() {
        let log = "nvidia-powerd[63651]: DBus Connection is established\n\
                   nvidia-powerd[63651]: ERROR! DC power limits table is not supported\n";
        assert!(journal_indicates_dc_power_limits_unsupported(log));
        assert!(!journal_indicates_dc_power_limits_unsupported(
            "nvidia-powerd[123]: DBus Connection is established\n"
        ));
    }

    #[test]
    fn powerd_pause_state_persists_before_stop_and_recovers_on_ac() {
        let events = std::cell::RefCell::new(Vec::new());
        // Persist happens strictly BEFORE stop_service is called.
        let paused = reconcile_powerd_state(
            PowerdContext {
                paused: false,
                ac: Some(false),
                in_eco: false,
                enabled: true,
                active: true,
            },
            || true,
            |p| {
                events.borrow_mut().push(if p { "save(true)" } else { "save(false)" });
                Ok(())
            },
            || {
                events.borrow_mut().push("stop");
                true
            },
            || false,
        );
        assert!(paused);
        assert_eq!(*events.borrow(), vec!["save(true)", "stop"]);

        // Failed state write prevents stopping the service.
        let mut stopped = false;
        let unchanged = reconcile_powerd_state(
            PowerdContext {
                paused: false,
                ac: Some(false),
                in_eco: false,
                enabled: true,
                active: true,
            },
            || true,
            |_| Err("disk full".into()),
            || {
                stopped = true;
                true
            },
            || false,
        );
        assert!(!unchanged);
        assert!(!stopped);

        // Entering Eco keeps paused state until actually restored on AC.
        let still_paused_in_eco = reconcile_powerd_state(
            PowerdContext {
                paused,
                ac: Some(false),
                in_eco: true,
                enabled: true,
                active: false,
            },
            || true,
            |_| Ok(()),
            || false,
            || false,
        );
        assert!(still_paused_in_eco);

        // Failed start on AC keeps paused=true so watch() retries.
        let retry_after_failure = reconcile_powerd_state(
            PowerdContext {
                paused: still_paused_in_eco,
                ac: Some(true),
                in_eco: false,
                enabled: true,
                active: false,
            },
            || true,
            |_| Ok(()),
            || false,
            || false,
        );
        assert!(retry_after_failure);

        // Successful start on AC clears paused=false.
        let restored = reconcile_powerd_state(
            PowerdContext {
                paused: retry_after_failure,
                ac: Some(true),
                in_eco: false,
                enabled: true,
                active: false,
            },
            || true,
            |_| Ok(()),
            || false,
            || true,
        );
        assert!(!restored);

        // Settings JSON round-trips powerd_paused_on_battery.
        let settings = Settings {
            engine: Some(Engine::Firmware),
            target: Some(Mode::Standard),
            powerd_paused_on_battery: true,
        };
        let encoded = serde_json::to_string(&settings).unwrap();
        let decoded: Settings = serde_json::from_str(&encoded).unwrap();
        assert!(decoded.powerd_paused_on_battery);
    }
}
