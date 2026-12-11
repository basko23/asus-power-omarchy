// SPDX-License-Identifier: GPL-3.0-only

use crate::{Result, command, number, read, write_value};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const ASUSCTL: &str = "/usr/bin/asusctl";
const SUPERGFXCTL: &str = "/usr/bin/supergfxctl";
const CARDWIRE: &str = "/usr/bin/cardwire";
const LED: &str = "/sys/class/leds/asus::kbd_backlight/brightness";
const LEGACY_PLATFORM: &str = "/sys/firmware/acpi/platform_profile";
const CLASS_PLATFORM: &str = "/sys/class/platform-profile";

#[derive(Serialize)]
pub(crate) struct Laptop {
    model: Option<String>,
    profile: Option<String>,
    battery: Option<u32>,
    charge_limit: Option<u32>,
    ac: Option<bool>,
    asusctl: bool,
    aura: bool,
    aura_modes: Vec<&'static str>,
    aura_zones: Vec<u64>,
    keyboard: Option<u32>,
    fans: Vec<String>,
    fan_rpms: std::collections::BTreeMap<String, u32>,
    gpu_backend: Option<&'static str>,
    cardwire: bool,
    gpu_mux: bool,
    igpu_only: bool,
    overdrive: Option<u32>,
    adaptive_backlight: Option<u32>,
    dynamic_boost: Option<crate::Limit>,
    gpu_temp_target: Option<crate::Limit>,
    fast_ppt: Option<crate::Limit>,
    apu_ppt: Option<crate::Limit>,
    platform_ppt: Option<crate::Limit>,
}

pub(crate) fn power_supply(kind: &str) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = fs::read_dir("/sys/class/power_supply")
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            read::<String>(path.join("type")).as_deref() == Some(kind)
                && read::<String>(path.join("scope")).as_deref() != Some("Device")
        })
        .collect();
    paths.sort();
    paths
}

pub(crate) fn ac() -> Option<bool> {
    let mains = power_supply("Mains")
        .into_iter()
        .filter_map(|path| read::<u32>(path.join("online")))
        .collect::<Vec<_>>();
    (!mains.is_empty()).then(|| mains.contains(&1))
}

pub(crate) fn charge_limit() -> Option<u32> {
    power_supply("Battery")
        .into_iter()
        .find_map(|path| read(path.join("charge_control_end_threshold")))
}

/// Locate the active kernel platform_profile sysfs file, supporting both the
/// legacy `/sys/firmware/acpi/platform_profile` path and the modern Linux 6.14+
/// `/sys/class/platform-profile/*/profile` class interface.
pub(crate) fn platform_profile_path() -> Option<PathBuf> {
    let legacy = Path::new(LEGACY_PLATFORM);
    if legacy.exists() {
        return Some(legacy.to_path_buf());
    }
    let mut entries: Vec<PathBuf> = fs::read_dir(CLASS_PLATFORM)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.join("profile").exists())
        .collect();
    entries.sort();
    let preferred = entries.iter().find(|path| {
        read::<String>(path.join("name"))
            .is_some_and(|n| n.eq_ignore_ascii_case("asus-wmi") || n.eq_ignore_ascii_case("asus_wmi"))
    });
    preferred
        .or_else(|| entries.first())
        .map(|path| path.join("profile"))
}

pub(crate) fn platform_profile() -> Option<String> {
    read(platform_profile_path()?)
}

pub(crate) fn set_platform_profile(value: &str) -> Result<()> {
    let path = platform_profile_path().ok_or("Platform profile control is unavailable.")?;
    fs::write(&path, format!("{value}\n"))
        .map_err(|error| format!("{}: {error}", path.display()))
}

fn firmware_flag(name: &str) -> Option<u32> {
    read(Path::new(crate::ARMOURY).join(name).join("current_value"))
}

fn panel_power_savings_path() -> Option<PathBuf> {
    let mut paths: Vec<PathBuf> = fs::read_dir("/sys/class/drm")
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path().join("amdgpu/panel_power_savings"))
        .filter(|path| path.is_file())
        .collect();
    paths.sort();
    paths
        .iter()
        .find(|p| p.to_string_lossy().contains("eDP"))
        .cloned()
        .or_else(|| paths.into_iter().next())
}

pub(crate) fn adaptive_backlight() -> Option<u32> {
    read(panel_power_savings_path()?)
}

pub(crate) fn set_adaptive_backlight(level: u32) -> Result<()> {
    if level > 4 {
        return Err("Adaptive Backlight level must be 0–4.".into());
    }
    let path = panel_power_savings_path()
        .ok_or("Adaptive Backlight (AMD ABM) is unavailable on this display.")?;
    write_value(&path, level)
}

fn igpu_env_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join(".config/uwsm/env.d/80-asus-power-igpu"))
}

fn find_igpu_drm_path() -> Option<String> {
    let entries = fs::read_dir("/dev/dri/by-path").ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.ends_with("-card") {
            continue;
        }
        let Some(pci) = name.strip_prefix("pci-").and_then(|s| s.strip_suffix("-card")) else {
            continue;
        };
        let vendor = read::<String>(format!("/sys/bus/pci/devices/{pci}/vendor"));
        if matches!(vendor.as_deref(), Some("0x1002" | "0x8086")) {
            return Some(format!("/dev/dri/by-path/{name}"));
        }
    }
    None
}

fn format_igpu_env_snippet(by_path: &str) -> String {
    format!(
        "# Generated by ASUS Power — pins Hyprland/Aquamarine to the integrated GPU.\n\
         # Resolves the stable PCI path at login to a colon-free /dev/dri/cardN node\n\
         # because Aquamarine splits AQ_DRM_DEVICES on ':', and selects Mesa EGL so\n\
         # libglvnd does not load 10_nvidia.json into Hyprland (allowing RTX D3cold sleep).\n\
         if [ -e \"{by_path}\" ]; then\n\
           _asus_igpu=\"$(readlink -f \"{by_path}\")\"\n\
           if [ -c \"$_asus_igpu\" ]; then\n\
             case \"$_asus_igpu\" in\n\
               *:*) ;;\n\
               /dev/dri/card*)\n\
                 export AQ_DRM_DEVICES=\"$_asus_igpu\"\n\
                 if [ -f \"/usr/share/glvnd/egl_vendor.d/50_mesa.json\" ]; then\n\
                   export __EGL_VENDOR_LIBRARY_FILENAMES=\"/usr/share/glvnd/egl_vendor.d/50_mesa.json\"\n\
                 fi\n\
                 ;;\n\
             esac\n\
           fi\n\
           unset _asus_igpu\n\
         fi\n"
    )
}

fn set_igpu_only(enable: bool) -> Result<()> {
    use std::os::unix::fs::FileTypeExt;

    let path = igpu_env_path().ok_or("HOME is not set.")?;
    if !enable {
        if path.exists() {
            fs::remove_file(&path).map_err(|e| e.to_string())?;
        }
        return Ok(());
    }
    let by_path =
        find_igpu_drm_path().ok_or("No AMD or Intel integrated GPU found in /dev/dri/by-path.")?;
    let resolved = fs::canonicalize(&by_path)
        .map_err(|_| format!("Integrated GPU device path is unavailable: {by_path}"))?;
    let resolved_str = resolved.to_string_lossy();
    let is_char = fs::metadata(&resolved)
        .map(|m| m.file_type().is_char_device())
        .unwrap_or(false);
    if !is_char || !resolved_str.starts_with("/dev/dri/card") || resolved_str.contains(':') {
        return Err(format!(
            "Resolved iGPU DRM node is invalid for AQ_DRM_DEVICES: {resolved_str}"
        ));
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    fs::write(&path, format_igpu_env_snippet(&by_path)).map_err(|e| e.to_string())
}

fn service_active(name: &str) -> bool {
    command("/usr/bin/systemctl", &["is-active", "--quiet", name]).is_ok()
}

fn services_active(names: &[&str]) -> Vec<bool> {
    let output = Command::new("/usr/bin/systemctl")
        .arg("is-active")
        .args(names)
        .env("LC_ALL", "C")
        .output();
    let Ok(out) = output else {
        return vec![false; names.len()];
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let lines: Vec<&str> = text.lines().collect();
    (0..names.len())
        .map(|i| lines.get(i).is_some_and(|s| s.trim() == "active"))
        .collect()
}

fn aura_capabilities() -> (Vec<&'static str>, Vec<u64>) {
    let cache_path = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .map(|d| d.join("asus-power-aura-caps.json"));
    if let Some(ref path) = cache_path
        && let Ok(raw) = fs::read_to_string(path)
        && let Ok(val) = serde_json::from_str::<Value>(&raw)
        && let (Some(modes), Some(zones)) = (val["modes"].as_array(), val["zones"].as_array())
    {
        let parsed_modes: Vec<&'static str> = modes
            .iter()
            .filter_map(Value::as_str)
            .filter_map(|m| match m {
                "static" => Some("static"),
                "breathe" => Some("breathe"),
                "rainbow-cycle" => Some("rainbow-cycle"),
                "rainbow-wave" => Some("rainbow-wave"),
                "stars" => Some("stars"),
                "rain" => Some("rain"),
                "highlight" => Some("highlight"),
                "laser" => Some("laser"),
                "ripple" => Some("ripple"),
                "pulse" => Some("pulse"),
                "comet" => Some("comet"),
                "flash" => Some("flash"),
                _ => None,
            })
            .collect();
        let parsed_zones: Vec<u64> = zones.iter().filter_map(Value::as_u64).collect();
        if !parsed_modes.is_empty() {
            return (parsed_modes, parsed_zones);
        }
    }
    let objects =
        command("/usr/bin/busctl", &["--list", "tree", "xyz.ljones.Asusd"]).unwrap_or_default();
    let Some(path) = objects
        .lines()
        .map(str::trim)
        .find(|line| line.starts_with("/xyz/ljones/aura/"))
    else {
        return (Vec::new(), Vec::new());
    };
    let get = |property| {
        let data = command(
            "/usr/bin/busctl",
            &[
                "--json=short",
                "get-property",
                "xyz.ljones.Asusd",
                path,
                "xyz.ljones.Aura",
                property,
            ],
        )
        .unwrap_or_default();
        let data: Value = serde_json::from_str(&data).unwrap_or_default();
        data["data"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_u64)
            .collect::<Vec<_>>()
    };
    let modes: Vec<&'static str> = get("SupportedBasicModes")
        .into_iter()
        .filter_map(|mode| match mode {
            0 => Some("static"),
            1 => Some("breathe"),
            2 => Some("rainbow-cycle"),
            3 => Some("rainbow-wave"),
            4 => Some("stars"),
            5 => Some("rain"),
            6 => Some("highlight"),
            7 => Some("laser"),
            8 => Some("ripple"),
            10 => Some("pulse"),
            11 => Some("comet"),
            12 => Some("flash"),
            _ => None,
        })
        .collect();
    let zones = get("SupportedBasicZones")
        .into_iter()
        .filter(|zone| (1..=4).contains(zone))
        .collect();
    if !modes.is_empty()
        && let Some(ref path) = cache_path
    {
        let _ = fs::write(
            path,
            serde_json::json!({ "modes": modes, "zones": zones }).to_string(),
        );
    }
    (modes, zones)
}

fn fan_rpms() -> std::collections::BTreeMap<String, u32> {
    let hwmon = fs::read_dir("/sys/class/hwmon")
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .find(|path| read::<String>(path.join("name")).as_deref() == Some("asus"));
    let Some(hwmon) = hwmon else {
        return Default::default();
    };
    (1..=3)
        .filter_map(|index| {
            let rpm = read(hwmon.join(format!("fan{index}_input")))?;
            let name = read::<String>(hwmon.join(format!("fan{index}_label")))
                .unwrap_or_else(|| format!("fan{index}"))
                .replace("_fan", "");
            Some((name, rpm))
        })
        .collect()
}

pub(crate) fn status() -> Laptop {
    let active_flags = services_active(&["asusd.service", "cardwired.service", "supergfxd.service"]);
    let asusctl = Path::new(ASUSCTL).is_file() && active_flags[0];
    let cardwire = Path::new(CARDWIRE).is_file() && active_flags[1];
    let supergfx = Path::new(SUPERGFXCTL).is_file() && active_flags[2];
    let fans = fs::read_dir("/sys/class/hwmon")
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .find(|path| read::<String>(path.join("name")).as_deref() == Some("asus_custom_fan_curve"))
        .map(|path| {
            [(1, "cpu"), (2, "gpu"), (3, "mid")]
                .into_iter()
                .filter(|(index, _)| path.join(format!("pwm{index}_auto_point1_temp")).exists())
                .map(|(_, fan)| fan.to_owned())
                .collect()
        })
        .unwrap_or_default();
    let (aura_modes, aura_zones) = if asusctl {
        aura_capabilities()
    } else if crate::aura::available() {
        (
            vec!["static", "breathe", "rainbow-cycle", "rainbow-wave", "pulse"],
            Vec::new(),
        )
    } else {
        (Vec::new(), Vec::new())
    };
    Laptop {
        model: read("/sys/class/dmi/id/product_name"),
        profile: platform_profile(),
        battery: power_supply("Battery")
            .into_iter()
            .find_map(|path| read(path.join("capacity"))),
        charge_limit: charge_limit(),
        ac: ac(),
        asusctl,
        aura: (asusctl || crate::aura::available()) && Path::new(LED).exists(),
        aura_modes,
        aura_zones,
        keyboard: read(LED),
        fans,
        fan_rpms: fan_rpms(),
        gpu_backend: if supergfx {
            Some("supergfxd")
        } else if cardwire {
            Some("cardwire")
        } else if firmware_flag("dgpu_disable").is_some() {
            Some("firmware")
        } else {
            None
        },
        cardwire: cardwire && !supergfx,
        gpu_mux: !cardwire && !supergfx && firmware_flag("gpu_mux_mode").is_some(),
        igpu_only: igpu_env_path().is_some_and(|p| p.is_file()),
        overdrive: firmware_flag("panel_overdrive"),
        adaptive_backlight: adaptive_backlight(),
        dynamic_boost: crate::armoury_limit("nv_dynamic_boost"),
        gpu_temp_target: crate::armoury_limit("nv_temp_target"),
        fast_ppt: crate::armoury_limit("ppt_pl3_fppt"),
        apu_ppt: crate::armoury_limit("ppt_apu_sppt"),
        platform_ppt: crate::armoury_limit("ppt_platform_sppt"),
    }
}

fn asus(args: &[&str]) -> Result<String> {
    command(ASUSCTL, args)
}

fn battery_state() -> Option<String> {
    let mut command = Command::new("/usr/bin/omarchy");
    command.args(["battery", "limit", "status", "--shell"]);
    let state = session_output(command, "Read Omarchy charge limit").ok()?;
    state
        .lines()
        .find_map(|line| line.strip_prefix("state\t").map(str::to_owned))
}

fn charge_once() -> Result<()> {
    match battery_state().as_deref() {
        Some(state) if state != "unsupported" => {
            let mut command = Command::new("/usr/bin/omarchy");
            command.args(["battery", "limit", "once"]);
            session_output(command, "Charge once").map(|_| ())
        }
        _ => asus(&["battery", "oneshot"]).map(|_| ()),
    }
}

pub(crate) fn set_charge(value: u32) -> Result<()> {
    if !(crate::safety::CHARGE_MIN..=100).contains(&value) {
        return Err("Charge limit must be between 40 and 100 percent.".into());
    }
    if battery_state().as_deref() == Some("once") {
        return Err(
            "Turn off one-time charging in Omarchy Power before setting a custom limit.".into(),
        );
    }
    asus(&["battery", "limit", &value.to_string()])?;
    if charge_limit() != Some(value) {
        return Err("Battery firmware did not retain the requested limit.".into());
    }
    let mut refresh = Command::new("/usr/bin/omarchy");
    refresh.args(["shell", "-q", "battery", "refreshChargeLimit"]);
    let _ = session_output(refresh, "Refresh Omarchy charge limit");
    Ok(())
}

fn profile_directory() -> Option<PathBuf> {
    std::env::var_os("OMARCHY_POWERPROFILES_STATE_DIR")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("XDG_STATE_HOME")
                .map(|dir| PathBuf::from(dir).join("omarchy/powerprofiles"))
        })
        .or_else(|| {
            std::env::var_os("HOME")
                .map(|home| PathBuf::from(home).join(".local/state/omarchy/powerprofiles"))
        })
}

pub(crate) fn remembered_profile(source: &str) -> Option<String> {
    let path = profile_directory()?.join(source);
    read::<String>(path)
        .filter(|name| matches!(name.as_str(), "power-saver" | "balanced" | "performance"))
}

pub(crate) fn remember_profile(source: &str, profile: &str) -> Result<()> {
    let configured =
        profile_directory().ok_or("Cannot find Omarchy's power profile state directory.")?;
    crate::integration::atomic(&configured.join(source), format!("{profile}\n").as_bytes())
}

pub(crate) fn set_profile(source: &str, profile: &str) -> Result<()> {
    let actual = if ac() == Some(false) { "battery" } else { "ac" };
    if source != actual && source != "autodetect" {
        return remember_profile(source, profile);
    }
    let mut cmd = Command::new("/usr/bin/omarchy");
    cmd.args(["powerprofiles", "set", source, profile]);
    session_output(cmd, "Omarchy profile").map(|_| ())
}

fn session_output(mut command: Command, label: &str) -> Result<String> {
    let output = command
        .output()
        .map_err(|error| format!("{label}: {error}"))?;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
    }
    let error = String::from_utf8_lossy(&output.stderr);
    Err(format!(
        "{label}: {}",
        error.trim().chars().take(280).collect::<String>()
    ))
}

pub(crate) fn auto_gpu() -> Result<()> {
    if !Path::new("/usr/bin/nvidia-smi").is_file()
        || service_active("supergfxd.service")
        || service_active("cardwired.service")
    {
        return Ok(());
    }
    let Some(disabled) = firmware_flag("dgpu_disable") else {
        return Ok(());
    };
    let Some(ac) = ac() else { return Ok(()) };
    if ac && disabled == 1 {
        return set_firmware_gpu(0);
    }
    if ac
        || disabled != 0
        || !can_park_nvidia()
        || crate::gpu_modes::ensure_eco_display_free().is_err()
    {
        return Ok(());
    }
    set_firmware_gpu(1)
}

fn can_park_nvidia() -> bool {
    let Ok(devices) = fs::read_dir("/proc/driver/nvidia/gpus") else {
        return false;
    };
    let devices = devices.flatten().collect::<Vec<_>>();
    !devices.is_empty()
        && devices.iter().all(|entry| {
            let device = Path::new("/sys/bus/pci/devices").join(entry.file_name());
            read::<String>(device.join("power/runtime_status")).as_deref() == Some("suspended")
        })
}

fn set_firmware_gpu(disabled: u32) -> Result<()> {
    write_value(
        &Path::new(crate::ARMOURY).join("dgpu_disable/current_value"),
        disabled,
    )
}

fn gpu_mode(mode: &str, accept_firmware: bool) -> Result<String> {
    if mode == "integrated" {
        crate::gpu_modes::ensure_eco_display_free()?;
    }
    let info = status();
    match (info.gpu_backend, mode) {
        (Some("supergfxd"), "hybrid" | "integrated") => {
            let mode = if mode == "hybrid" {
                "Hybrid"
            } else {
                "Integrated"
            };
            command(SUPERGFXCTL, &["--mode", mode])
        }
        (Some("cardwire"), "hybrid" | "integrated" | "smart") => command(CARDWIRE, &["set", mode]),
        (Some("firmware"), "hybrid" | "integrated") if accept_firmware => {
            let value = u32::from(mode == "integrated");
            crate::profiles::optimized(false)?;
            set_firmware_gpu(value)?;
            Ok("Firmware mode saved. A reboot may be required.".into())
        }
        (_, "ultimate")
            if accept_firmware
                && !service_active("supergfxd.service")
                && !service_active("cardwired.service")
                && firmware_flag("gpu_mux_mode").is_some() =>
        {
            crate::profiles::optimized(false)?;
            set_firmware_gpu(0)?;
            write_value(
                &Path::new(crate::ARMOURY).join("gpu_mux_mode/current_value"),
                0,
            )?;
            Ok("Firmware mode saved. Reboot to change the display route.".into())
        }
        _ => Err("The active graphics manager does not offer this mode.".into()),
    }
}

fn set_refresh(which: &str) -> Result<()> {
    let mut monitors = Command::new("/usr/bin/hyprctl");
    monitors.args(["monitors", "-j"]);
    let output = session_output(monitors, "Read monitors")?;
    let list: Vec<Value> = serde_json::from_str(&output).map_err(|err| err.to_string())?;
    let monitor = list
        .iter()
        .find(|monitor| {
            monitor["name"]
                .as_str()
                .is_some_and(|name| name.starts_with("eDP-"))
        })
        .ok_or("Hyprland does not report an active internal display.")?;
    let name = monitor["name"].as_str().ok_or("Missing connector.")?;
    if !name
        .bytes()
        .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
    {
        return Err("Invalid connector name.".into());
    }
    let size = format!("{}x{}", monitor["width"], monitor["height"]);
    let rates = monitor["availableModes"]
        .as_array()
        .ok_or("Missing display modes.")?;
    let choose_low = which == "low" || which == "auto" && ac() == Some(false);
    let rate = rates
        .iter()
        .filter_map(|value| {
            value
                .as_str()?
                .strip_prefix(&size)?
                .strip_prefix('@')?
                .strip_suffix("Hz")?
                .parse::<f64>()
                .ok()
        })
        .reduce(|a, b| if choose_low { a.min(b) } else { a.max(b) })
        .ok_or("No refresh rate is available at the current resolution.")?;
    let mut cmd = Command::new("/usr/bin/omarchy");
    cmd.args([
        "hyprland",
        "monitor",
        "resolution",
        "--monitor",
        name,
        &format!("{size}@{rate:.2}"),
    ]);
    session_output(cmd, "Set display refresh rate")?;
    if which == "auto"
        && let Some(on_ac) = ac()
    {
        let expected = u32::from(on_ac);
        if firmware_flag("panel_overdrive").is_some_and(|value| value != expected) {
            asus(&["armoury", "set", "panel_overdrive", &expected.to_string()])?;
        }
    }
    Ok(())
}

fn color(value: &str) -> Result<&str> {
    if value.len() == 6 && value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        Ok(value)
    } else {
        Err("Enter a six-digit RGB color.".into())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub(crate) struct FanCurve {
    fan: String,
    pwm: Vec<u8>,
    temp: Vec<u8>,
    enabled: bool,
}

fn parse_curves(output: &str) -> Vec<FanCurve> {
    let list = |value: &str| {
        value
            .trim_matches(&['(', ')', ','][..])
            .split(',')
            .map(|part| part.trim().parse::<u8>())
            .collect::<std::result::Result<Vec<_>, _>>()
            .unwrap_or_default()
    };
    let mut result = Vec::new();
    let mut curve = FanCurve::default();
    for line in output.lines().map(str::trim) {
        if line == "(" {
            curve = FanCurve::default();
        } else if let Some(value) = line.strip_prefix("fan: ") {
            curve.fan = value.trim_end_matches(',').to_ascii_lowercase();
        } else if let Some(value) = line.strip_prefix("pwm: ") {
            curve.pwm = list(value);
        } else if let Some(value) = line.strip_prefix("temp: ") {
            curve.temp = list(value);
        } else if let Some(value) = line.strip_prefix("enabled: ") {
            curve.enabled = value == "true,";
        } else if line == ")," && valid_curve(&curve) {
            result.push(std::mem::take(&mut curve));
        }
    }
    result
}

fn valid_curve(curve: &FanCurve) -> bool {
    matches!(curve.fan.as_str(), "cpu" | "gpu" | "mid")
        && curve.temp.len() == 8
        && curve.pwm.len() == 8
}

pub(crate) fn curves(profile: &str) -> Vec<FanCurve> {
    if !matches!(profile, "quiet" | "balanced" | "performance") {
        return Vec::new();
    }
    asus(&["fan-curve", "--mod-profile", profile])
        .map(|text| parse_curves(&text))
        .unwrap_or_default()
}

pub(crate) fn restore_curve(profile: &str, curve: &FanCurve) -> Result<()> {
    if !matches!(profile, "quiet" | "balanced" | "performance") || !valid_curve(curve) {
        return Err("Invalid stored fan curve.".into());
    }
    let mut points = [0; 16];
    points[..8].copy_from_slice(&curve.temp);
    for (index, &pwm) in curve.pwm.iter().enumerate() {
        points[index + 8] = ((u16::from(pwm) * 100 + 127) / 255) as u8;
    }
    let points = crate::safety::guarded_curve(points);
    let data = fan_data(points);
    asus(&[
        "fan-curve",
        "--mod-profile",
        profile,
        "--fan",
        &curve.fan,
        "--data",
        &data,
    ])?;
    let enabled = if curve.enabled { "true" } else { "false" };
    asus(&[
        "fan-curve",
        "--mod-profile",
        profile,
        "--fan",
        &curve.fan,
        "--enable-fan-curve",
        enabled,
    ])
    .map(|_| ())
}

fn aura_effect(effect: &str, speed: &str, primary: &str, secondary: Option<&str>) -> Result<()> {
    let speed = match speed {
        "slow" => "low",
        "normal" => "med",
        "fast" => "high",
        _ => return Err("Invalid keyboard speed.".into()),
    };
    let mut args = vec!["aura", "effect", effect];
    match effect {
        "static" | "breathe" | "stars" | "pulse" | "highlight" | "laser" | "ripple" | "comet"
        | "flash" => args.extend(["--colour", color(primary)?]),
        "rainbow-cycle" | "rainbow-wave" | "rain" => (),
        _ => return Err("Unknown Aura effect.".into()),
    }
    if matches!(effect, "breathe" | "stars") {
        args.extend(["--colour2", color(secondary.unwrap_or(primary))?]);
    }
    if effect == "rainbow-wave" {
        args.extend(["--direction", "right"]);
    }
    if !matches!(effect, "static" | "pulse" | "comet" | "flash") {
        args.extend(["--speed", speed]);
    }
    if asus(&args).is_ok() {
        return Ok(());
    }
    let c1 = match effect {
        "rainbow-cycle" | "rainbow-wave" | "rain" => [0, 0, 0],
        _ => crate::aura::parse_hex(primary)?,
    };
    let c2 = if matches!(effect, "breathe" | "stars") {
        Some(crate::aura::parse_hex(secondary.unwrap_or(primary))?)
    } else {
        None
    };
    let hid_speed = match speed {
        "low" => "slow",
        "med" => "normal",
        "high" => "fast",
        _ => "normal",
    };
    crate::aura::apply_hidraw(effect, hid_speed, c1, c2, 0, true)
}

fn fan_data(points: [u8; 16]) -> String {
    (0..8)
        .map(|p| format!("{}c:{}%", points[p], points[p + 8]))
        .collect::<Vec<_>>()
        .join(",")
}

fn fan_curve(value: &str) -> Result<String> {
    let values = value
        .split(',')
        .map(|point| {
            let (temp, pwm) = point
                .trim()
                .split_once(':')
                .ok_or("Use eight T:P points.")?;
            let temp = number(temp)?;
            let pwm = number(pwm)?;
            if !(20..=105).contains(&temp) || pwm > 100 {
                return Err("Each point needs 20–105 °C and 0–100 percent duty.".into());
            }
            Ok((temp, pwm))
        })
        .collect::<Result<Vec<_>>>()?;
    if values.len() != 8
        || values
            .windows(2)
            .any(|p| p[0].0 > p[1].0 || p[0].1 > p[1].1)
    {
        return Err("Use eight points in ascending order for temperature and duty.".into());
    }
    let mut points = [0; 16];
    for (index, (temp, duty)) in values.into_iter().enumerate() {
        points[index] = temp as u8;
        points[index + 8] = duty as u8;
    }
    Ok(fan_data(crate::safety::guarded_curve(points)))
}

pub(crate) fn run(args: &[&str]) -> Option<Result<()>> {
    let result = match args {
        ["charge", value] => number(value).and_then(set_charge),
        ["charge-once"] => charge_once(),
        [
            "profile",
            source @ ("ac" | "battery" | "autodetect"),
            profile @ ("power-saver" | "balanced" | "performance"),
        ] => set_profile(source, profile),
        ["keyboard", value @ ("off" | "low" | "med" | "high")] => {
            asus(&["leds", "set", value]).map(|_| ())
        }
        ["aura-effect", effect, speed, primary] => aura_effect(effect, speed, primary, None),
        ["aura-effect", effect, speed, primary, secondary] => {
            aura_effect(effect, speed, primary, Some(secondary))
        }
        ["aura-zone", zone @ ("1" | "2" | "3" | "4"), value] => color(value)
            .and_then(|value| {
                asus(&[
                    "aura", "effect", "static", "--colour", value, "--zone", zone,
                ])
            })
            .map(|_| ()),
        ["aura", "static", value] => color(value)
            .and_then(|value| asus(&["aura", "effect", "static", "--colour", value]))
            .map(|_| ()),
        ["aura", effect @ ("breathe" | "stars"), a, b] => color(a)
            .and_then(|a| {
                color(b).and_then(|b| {
                    asus(&[
                        "aura",
                        "effect",
                        effect,
                        "--colour",
                        a,
                        "--colour2",
                        b,
                        "--speed",
                        "med",
                    ])
                })
            })
            .map(|_| ()),
        ["aura", effect @ ("rainbow-cycle" | "rain" | "rainbow-wave")] => {
            let mut args = vec!["aura", "effect", effect, "--speed", "med"];
            if *effect == "rainbow-wave" {
                args.extend(["--direction", "right"]);
            }
            asus(&args).map(|_| ())
        }
        [
            "aura",
            effect @ ("pulse" | "highlight" | "laser" | "ripple" | "comet" | "flash"),
            value,
        ] => color(value)
            .and_then(|value| {
                let mut args = vec!["aura", "effect", effect, "--colour", value];
                if matches!(*effect, "highlight" | "laser" | "ripple") {
                    args.extend(["--speed", "med"]);
                }
                asus(&args)
            })
            .map(|_| ()),
        [
            "fan",
            profile @ ("quiet" | "balanced" | "performance"),
            fan @ ("cpu" | "gpu" | "mid"),
            curve,
        ] => fan_curve(curve)
            .and_then(|curve| {
                asus(&[
                    "fan-curve",
                    "--mod-profile",
                    profile,
                    "--fan",
                    fan,
                    "--data",
                    &curve,
                ])?;
                asus(&[
                    "fan-curve",
                    "--mod-profile",
                    profile,
                    "--fan",
                    fan,
                    "--enable-fan-curve",
                    "true",
                ])
            })
            .map(|_| ()),
        [
            "fan-off",
            profile @ ("quiet" | "balanced" | "performance"),
            fan @ ("cpu" | "gpu" | "mid"),
        ] => asus(&[
            "fan-curve",
            "--mod-profile",
            profile,
            "--fan",
            fan,
            "--enable-fan-curve",
            "false",
        ])
        .map(|_| ()),
        ["fan-info", profile @ ("quiet" | "balanced" | "performance")] => {
            asus(&["fan-curve", "--mod-profile", profile]).map(|data| print!("{data}"))
        }
        ["igpu-only", state @ ("on" | "off")] => set_igpu_only(*state == "on"),
        ["gpu-mode", mode] | ["gpu-mode", mode, "firmware"] => {
            gpu_mode(mode, args.len() == 3).map(|notice| print!("{notice}"))
        }
        ["refresh", mode @ ("low" | "high" | "auto")] => set_refresh(mode),
        ["overdrive", value @ ("0" | "1")] => number(value).and_then(|value| {
            write_value(
                &Path::new(crate::ARMOURY).join("panel_overdrive/current_value"),
                value,
            )
        }),
        ["adaptive-backlight", value @ ("0" | "1" | "2" | "3" | "4")] => {
            number(value).and_then(set_adaptive_backlight)
        }
        _ => return None,
    };
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn igpu_env_snippet_resolves_colon_free_card_node() {
        let snippet = format_igpu_env_snippet("/dev/dri/by-path/pci-0000:06:00.0-card");
        assert!(!snippet.contains("export AQ_DRM_DEVICES=\"/dev/dri/by-path"));
        assert!(snippet.contains("readlink -f \"/dev/dri/by-path/pci-0000:06:00.0-card\""));
        assert!(snippet.contains("export AQ_DRM_DEVICES=\"$_asus_igpu\""));
        assert!(snippet.contains("export __EGL_VENDOR_LIBRARY_FILENAMES=\"/usr/share/glvnd/egl_vendor.d/50_mesa.json\""));
    }

    #[test]
    fn reads_current_asus_fan_format() {
        let data = "Fan curves for Quiet\n[\n(\nfan: CPU,\npwm: (2, 12, 22, 35, 45, 58, 79, 79),\ntemp: (55, 62, 66, 70, 74, 78, 82, 82),\nenabled: true,\n),\n]";
        let curves = parse_curves(data);
        assert_eq!(curves.len(), 1);
        assert_eq!(curves[0].fan, "cpu");
        assert_eq!(curves[0].pwm[1], 12);
        assert!(curves[0].enabled);
    }

    #[test]
    fn rejects_falling_or_incomplete_fan_curves() {
        assert!(fan_curve("40:20,45:21,50:25,55:30,60:40,65:50,70:70,80:100").is_ok());
        assert!(fan_curve("40:20,45:19,50:25,55:30,60:40,65:50,70:70,80:100").is_err());
        assert!(fan_curve("40:20").is_err());
    }
}
