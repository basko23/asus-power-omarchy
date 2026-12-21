// SPDX-License-Identifier: GPL-3.0-only

mod aura;
mod daemon;
mod gpu_modes;
mod integration;
mod keys;
mod laptop;
mod modes;
mod profiles;
mod safety;
mod smu;
mod thermal;

use serde::{Deserialize, Serialize};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::str;

const CPUFREQ: &str = "/sys/devices/system/cpu/cpufreq";
const ARMOURY: &str = "/sys/class/firmware-attributes/asus-armoury/attributes";
const BOOST: &str = "/sys/devices/system/cpu/cpufreq/boost";
const NVIDIA: &str = "/usr/bin/nvidia-smi";
const RYZENADJ: &str = "/usr/bin/ryzenadj";
const LOCAL_RYZENADJ: &str = "/usr/local/bin/ryzenadj";
const POLKIT_ACTION: &str = "/usr/share/polkit-1/actions/io.github.basko23.asus-power.policy";
const POLKIT_RULE: &str = "/etc/polkit-1/rules.d/50-asus-power-omarchy.rules";
const SERVICE_PATH: &str = "/etc/systemd/system/asus-power-omarchy.service";
const POLKIT_ACTION_XML: &str = include_str!("../polkit/io.github.basko23.asus-power.policy");
const POLKIT_RULE_JS: &str = include_str!("../polkit/50-asus-power-omarchy.rules");

type Result<T> = std::result::Result<T, String>;

#[derive(Debug, Serialize)]
struct Limit {
    current: u32,
    min: u32,
    max: u32,
}

impl Limit {
    fn check(&self, value: u32) -> Result<()> {
        if (self.min..=self.max).contains(&value) {
            Ok(())
        } else {
            Err(format!(
                "Value {value} is outside {}–{}.",
                self.min, self.max
            ))
        }
    }
}

#[derive(Serialize)]
struct Status {
    frequency: Option<Limit>,
    frequency_requires_root: bool,
    cpu_temp: Option<f64>,
    cpu_load: Option<f64>,
    total_power_w: Option<f64>,
    power_breakdown: PowerBreakdown,
    boost: Option<bool>,
    governor: Option<String>,
    governors: Vec<String>,
    preference: Option<String>,
    preferences: Vec<String>,
    sustained: Option<Limit>,
    short: Option<Limit>,
    ryzenadj: bool,
    gpu_available: bool,
    gpu_idling: bool,
    gpu_live: Option<Gpu>,
    privileged_helper: bool,
    helper_outdated: bool,
    polkit_configured: bool,
    source_dir: Option<String>,
    deps: serde_json::Value,
    laptop: laptop::Laptop,
    saved_profile: bool,
    thermal_target: Option<u32>,
    thermal_status: Option<serde_json::Value>,
    gpu_state: serde_json::Value,
    named_profiles: Vec<String>,
    aura_profiles: Vec<profiles::KeyboardProfile>,
    active_aura_profile: Option<String>,
    keys: keys::KeyConfig,
}

#[derive(Serialize)]
struct PowerBreakdown {
    apu_w: Option<f64>,
    dgpu_w: Option<f64>,
    other_w: Option<f64>,
    screen_brightness_pct: Option<u32>,
    active_usb: Vec<String>,
}

#[derive(Serialize)]
struct Gpu {
    name: String,
    power: Option<f64>,
    power_limit: Option<f64>,
    default_limit: Option<u32>,
    power_range: Option<Limit>,
    temperature: Option<f64>,
    utilization: Option<u32>,
    clock: Option<u32>,
    max_clock: Option<u32>,
    clock_range: Option<Limit>,
}

fn read<T: str::FromStr>(path: impl AsRef<Path>) -> Option<T> {
    fs::read_to_string(path).ok()?.trim().parse().ok()
}

fn write_value(path: &Path, value: u32) -> Result<()> {
    fs::write(path, format!("{value}\n"))
        .map_err(|error| format!("{}: {error}", path.display()))?;
    if read::<u32>(path) != Some(value) {
        return Err(format!(
            "{} did not retain the requested value.",
            path.display()
        ));
    }
    Ok(())
}

fn policies() -> Vec<PathBuf> {
    fs::read_dir(CPUFREQ)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| {
            entry.file_name().to_str().is_some_and(|name| {
                name.strip_prefix("policy")
                    .is_some_and(|number| number.parse::<u32>().is_ok())
            })
        })
        .map(|entry| entry.path())
        .collect()
}

fn policy_limits(path: &Path) -> Option<Limit> {
    let limit = Limit {
        current: read(path.join("scaling_max_freq"))?,
        min: read(path.join("scaling_min_freq"))?,
        max: read(path.join("cpuinfo_max_freq"))?,
    };
    (limit.min <= limit.max).then_some(limit)
}

fn frequency_limits(paths: &[PathBuf]) -> Option<Limit> {
    let limits = paths
        .iter()
        .map(|path| policy_limits(path))
        .collect::<Option<Vec<_>>>()?;
    let limit = Limit {
        current: limits.iter().map(|limit| limit.current).max()?,
        min: limits.iter().map(|limit| limit.min).max()?,
        max: limits.iter().map(|limit| limit.max).min()?,
    };
    (limit.min <= limit.max).then_some(limit)
}

const FREQ_READBACK_TOLERANCE_KHZ: u32 = 100_000;

fn frequency_readback_ok(
    target_khz: u32,
    actual_khz: u32,
    p_min: u32,
    p_max: u32,
    boost_enabled: Option<bool>,
) -> bool {
    if actual_khz < p_min || actual_khz > p_max {
        return false;
    }
    if boost_enabled == Some(false) {
        // With CPU boost disabled, the driver may clamp scaling_max_freq to the
        // non-boost base clock, which still satisfies a higher requested ceiling.
        actual_khz <= target_khz.saturating_add(FREQ_READBACK_TOLERANCE_KHZ)
    } else {
        actual_khz.abs_diff(target_khz) <= FREQ_READBACK_TOLERANCE_KHZ
    }
}

fn rollback_frequencies(applied: &[(PathBuf, u32)]) {
    for (path, old) in applied.iter().rev() {
        let _ = fs::write(path, format!("{old}\n"));
    }
}

fn set_frequency(mhz: u32) -> Result<()> {
    let khz = mhz.checked_mul(1000).ok_or("Invalid frequency.")?;
    let paths = policies();
    if paths.is_empty() {
        return Err("CPU frequency controls are unavailable.".into());
    }
    apply_frequencies(&paths, |_, _| khz)
}

fn apply_frequencies(paths: &[PathBuf], ceiling: impl Fn(&Path, &Limit) -> u32) -> Result<()> {
    // Validate every policy before the first write. A manual ceiling must fit all
    // policies, while a reset can use each core group's own hardware maximum.
    let previous = paths
        .iter()
        .map(|path| {
            let limit = policy_limits(path).ok_or("CPU frequency controls are unavailable.")?;
            let target = ceiling(path, &limit);
            limit.check(target)?;
            Ok((path.join("scaling_max_freq"), limit, target))
        })
        .collect::<Result<Vec<_>>>()?;

    let boost_enabled = paths
        .first()
        .and_then(|path| read::<u32>(path.parent()?.join("boost")))
        .map(|v| v != 0);
    let mut applied: Vec<(PathBuf, u32)> = Vec::with_capacity(previous.len());
    for (path, limit, target) in &previous {
        if let Err(error) = fs::write(path, format!("{target}\n")) {
            rollback_frequencies(&applied);
            return Err(format!("{}: {error}", path.display()));
        }
        applied.push((path.clone(), limit.current));
        let accepted = |v| frequency_readback_ok(*target, v, limit.min, limit.max, boost_enabled);
        let mut actual = read::<u32>(path);
        if !actual.is_some_and(accepted) {
            std::thread::sleep(std::time::Duration::from_millis(50));
            let _ = fs::write(path, format!("{target}\n"));
            actual = read::<u32>(path);
        }
        if !actual.is_some_and(accepted) {
            rollback_frequencies(&applied);
            return Err(format!(
                "{} did not retain the requested frequency limit ({} MHz).",
                path.display(),
                target / 1000
            ));
        }
    }
    Ok(())
}

fn reset_frequency(paths: &[PathBuf]) -> Result<()> {
    apply_frequencies(paths, |_, limit| limit.max)
}

fn cpu_setting(name: &str) -> Option<String> {
    read(policies().first()?.join(name))
}

fn cpu_options(name: &str) -> Vec<String> {
    cpu_setting(name)
        .map(|options| options.split_whitespace().map(str::to_owned).collect())
        .unwrap_or_default()
}

fn set_cpu_setting(name: &str, list: &str, value: &str) -> Result<()> {
    let paths = policies();
    if paths.is_empty()
        || paths.iter().any(|path| {
            !read::<String>(path.join(list))
                .is_some_and(|options| options.split_whitespace().any(|option| option == value))
        })
    {
        return Err("The CPU driver does not offer that choice for every policy.".into());
    }
    let previous: Vec<_> = paths
        .iter()
        .map(|path| {
            let path = path.join(name);
            let value = read::<String>(&path).ok_or("Cannot read the existing CPU policy.")?;
            Ok((path, value))
        })
        .collect::<Result<_>>()?;
    for (index, (path, _)) in previous.iter().enumerate() {
        let result = fs::write(path, format!("{value}\n"));
        if result.is_err() || read::<String>(path).as_deref() != Some(value) {
            let failures = previous[..=index]
                .iter()
                .filter(|(path, original)| read::<String>(path).as_ref() != Some(original))
                .filter(|(path, original)| fs::write(path, format!("{original}\n")).is_err())
                .count();
            return Err(format!(
                "CPU driver rejected {value} for {}. Restoring previous policies failed for {failures}.",
                path.display()
            ));
        }
    }
    Ok(())
}

fn armoury_limit(name: &str) -> Option<Limit> {
    let base = Path::new(ARMOURY).join(name);
    let limit = Limit {
        current: read(base.join("current_value"))?,
        min: read(base.join("min_value"))?,
        max: read(base.join("max_value"))?,
    };
    safety::firmware_range(name, limit, read(base.join("default_value"))?)
}

fn set_armoury(name: &str, watts: u32) -> Result<()> {
    armoury_limit(name)
        .ok_or("ASUS firmware does not expose this limit.")?
        .check(watts)?;
    write_value(&Path::new(ARMOURY).join(name).join("current_value"), watts)
}

fn cpu_load() -> Option<f64> {
    let line = fs::read_to_string("/proc/stat").ok()?.lines().next()?.to_owned();
    let vals: Vec<u64> = line
        .split_whitespace()
        .skip(1)
        .filter_map(|s| s.parse().ok())
        .collect();
    if vals.len() < 4 {
        return None;
    }
    let idle = vals[3].saturating_add(vals.get(4).copied().unwrap_or(0));
    let total: u64 = vals.iter().sum();
    let state_path = env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"))
        .join("asus-power-cpu.stat");
    let prev = fs::read_to_string(&state_path).ok().and_then(|s| {
        let mut parts = s.split_whitespace();
        Some((parts.next()?.parse::<u64>().ok()?, parts.next()?.parse::<u64>().ok()?))
    });
    let _ = fs::write(&state_path, format!("{total} {idle}\n"));
    let (prev_total, prev_idle) = prev?;
    let dt = total.saturating_sub(prev_total);
    let di = idle.saturating_sub(prev_idle);
    if dt == 0 {
        return Some(0.0);
    }
    Some(((dt.saturating_sub(di)) as f64 / dt as f64 * 100.0).clamp(0.0, 100.0))
}

fn hwmon_power_w(chip: &str) -> Option<f64> {
    fs::read_dir("/sys/class/hwmon")
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .find_map(|path| {
            (read::<String>(path.join("name")).as_deref() == Some(chip))
                .then(|| read::<u64>(path.join("power1_input")).map(|uw| uw as f64 / 1_000_000.0))
                .flatten()
        })
}

fn total_power_w(gpu_live: Option<&Gpu>) -> Option<f64> {
    for bat in laptop::power_supply("Battery") {
        if let Some(bat_uw) = read::<u64>(bat.join("power_now"))
            && bat_uw > 0
        {
            return Some(bat_uw as f64 / 1_000_000.0);
        }
        if let (Some(curr_ua), Some(volt_uv)) = (
            read::<u64>(bat.join("current_now")),
            read::<u64>(bat.join("voltage_now")),
        ) && curr_ua > 0
            && volt_uv > 0
        {
            return Some((curr_ua as f64 * volt_uv as f64) / 1_000_000_000_000.0);
        }
    }
    let apu = ["amdgpu", "i915", "xe"]
        .into_iter()
        .find_map(hwmon_power_w);
    let dgpu = gpu_live.and_then(|g| g.power);
    match (apu, dgpu) {
        (Some(a), Some(d)) => Some(a + d),
        (Some(a), None) => Some(a),
        (None, Some(d)) => Some(d),
        (None, None) => None,
    }
}

pub(crate) fn cpu_temperature() -> Option<f64> {
    fs::read_dir("/sys/class/hwmon")
        .ok()?
        .flatten()
        .find_map(|entry| {
            let path = entry.path();
            let name = read::<String>(path.join("name"))?;
            match name.as_str() {
                "k10temp" | "zenpower" | "coretemp" => {
                    read::<i32>(path.join("temp1_input")).map(|v| f64::from(v) / 1000.0)
                }
                _ => None,
            }
        })
}

pub(crate) fn cpu_critical_temperature() -> Option<u8> {
    fs::read_dir("/sys/class/hwmon")
        .ok()?
        .flatten()
        .find_map(|entry| {
            let path = entry.path();
            let name = read::<String>(path.join("name"))?;
            match name.as_str() {
                "k10temp" | "zenpower" | "coretemp" => {
                    let milli = read::<i32>(path.join("temp1_crit"))?;
                    let c = (milli / 1000).clamp(0, 150) as u8;
                    (c > 0).then_some(c)
                }
                _ => None,
            }
        })
}

fn armoury_gpu_temp_max() -> Option<u8> {
    read::<u32>(Path::new(ARMOURY).join("nv_temp_target/max_value"))
        .and_then(|v| u8::try_from(v).ok())
}

fn parse_nvidia_crit_temp(output: &str) -> Option<u8> {
    let mut max_op = None;
    let mut slowdown = None;
    for line in output.lines() {
        let trimmed = line.trim();
        let value = if let Some(rest) = trimmed.strip_prefix("GPU Max Operating Temp") {
            rest
        } else if let Some(rest) = trimmed.strip_prefix("GPU Slowdown Temp") {
            rest
        } else {
            continue;
        };
        let parsed = value
            .split(':')
            .nth(1)
            .and_then(|v| v.split_whitespace().next())
            .and_then(|n| n.parse::<u8>().ok());
        if trimmed.starts_with("GPU Max Operating Temp") {
            max_op = parsed;
        } else {
            slowdown = parsed;
        }
    }
    max_op.or(slowdown)
}

pub(crate) fn active_gpu_critical_temperature() -> Option<u8> {
    if !gpu_modes::dgpu_active() || !has_active_nvidia_client() {
        return None;
    }
    let output = command(NVIDIA, &["-q", "-d", "TEMPERATURE"]).ok()?;
    parse_nvidia_crit_temp(&output)
}

pub(crate) fn hardware_thermal_thresholds(cached_gpu_crit: Option<u8>) -> safety::ThermalThresholds {
    let cpu_crit = cpu_critical_temperature();
    let gpu_armoury = armoury_gpu_temp_max();
    let gpu_nv = if gpu_armoury.is_some() {
        None
    } else {
        cached_gpu_crit.or_else(active_gpu_critical_temperature)
    };
    safety::resolve_thermal_thresholds(cpu_crit, gpu_armoury, gpu_nv)
}

fn ryzenadj_path() -> Option<&'static str> {
    [RYZENADJ, LOCAL_RYZENADJ]
        .into_iter()
        .find(|path| Path::new(path).is_file())
}

fn helper_command(program: &str, args: &[&str]) -> Command {
    // Interrupting pacman mid-transaction can leave a partial install.
    let mut cmd = if program == "/usr/bin/pacman" {
        Command::new(program)
    } else {
        let mut timeout = Command::new("/usr/bin/timeout");
        timeout.args(["--kill-after=2s", "8s", program]);
        timeout
    };
    cmd.args(args)
        .env_clear()
        .env("PATH", "/usr/bin")
        .env("LC_ALL", "C")
        .current_dir("/");
    cmd
}

fn command(program: &str, args: &[&str]) -> Result<String> {
    let result = helper_command(program, args)
        .output()
        .map_err(|error| format!("{program}: {error}"))?;
    let stdout = String::from_utf8_lossy(&result.stdout);
    if result.status.success() {
        return Ok(stdout.into_owned());
    }
    let stderr = String::from_utf8_lossy(&result.stderr);
    let message = if stderr.trim().is_empty() {
        stdout.trim()
    } else {
        stderr.trim()
    };
    if message.is_empty() {
        return Err(format!("{program}: {}", result.status));
    }
    Err(message.chars().take(350).collect())
}

fn screen_brightness_pct() -> Option<u32> {
    let mut entries: Vec<PathBuf> = fs::read_dir("/sys/class/backlight")
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .collect();
    entries.sort();
    entries.into_iter().find_map(|path| {
        let cur = read::<u64>(path.join("brightness"))?;
        let max = read::<u64>(path.join("max_brightness"))?;
        (max > 0).then(|| (((cur.saturating_mul(100)) + max / 2) / max).min(100) as u32)
    })
}

fn active_usb_devices() -> Vec<String> {
    let mut names = Vec::new();
    let Ok(entries) = fs::read_dir("/sys/bus/usb/devices") else {
        return names;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        let Some(fname) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if fname.starts_with("usb") || fname.contains(':') {
            continue;
        }
        if read::<String>(path.join("bDeviceClass")).as_deref() == Some("09") {
            continue;
        }
        if read::<String>(path.join("power/runtime_status")).as_deref() != Some("active") {
            continue;
        }
        let Some(product) = read::<String>(path.join("product")) else {
            continue;
        };
        let label = product.trim();
        if label.is_empty() || label.contains("Host Controller") || label.contains("Root Hub") {
            continue;
        }
        let short: String = label.chars().take(32).collect();
        if !names.contains(&short) {
            names.push(short);
            if names.len() >= 4 {
                break;
            }
        }
    }
    names
}

fn power_breakdown(total_w: Option<f64>, gpu_live: Option<&Gpu>, gpu_active: bool) -> PowerBreakdown {
    let apu_w = ["amdgpu", "i915", "xe"].into_iter().find_map(hwmon_power_w);
    let dgpu_w = if gpu_active {
        gpu_live.and_then(|g| g.power)
    } else {
        Some(0.0)
    };
    let other_w = match (total_w, apu_w, dgpu_w) {
        (Some(total), Some(apu), Some(dgpu)) => {
            let diff = total - apu - dgpu;
            (diff > 0.2).then_some(diff)
        }
        _ => None,
    };
    PowerBreakdown {
        apu_w,
        dgpu_w,
        other_w,
        screen_brightness_pct: screen_brightness_pct(),
        active_usb: active_usb_devices(),
    }
}

fn nvidia_render_node() -> Option<String> {
    for entry in fs::read_dir("/sys/class/drm").into_iter().flatten().flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if !name.starts_with("renderD") {
            continue;
        }
        if read::<String>(entry.path().join("device/vendor")).as_deref() == Some("0x10de") {
            return Some(format!("/dev/dri/{name}"));
        }
    }
    None
}

fn has_active_nvidia_client() -> bool {
    let render_node = nvidia_render_node();
    let self_pid = std::process::id().to_string();
    let Ok(procs) = fs::read_dir("/proc") else {
        return false;
    };
    for entry in procs.flatten() {
        let pid = entry.file_name();
        let Some(pid_str) = pid.to_str() else {
            continue;
        };
        if !pid_str.bytes().all(|b| b.is_ascii_digit()) || pid_str == self_pid {
            continue;
        }
        let Ok(fds) = fs::read_dir(entry.path().join("fd")) else {
            continue;
        };
        for fd in fds.flatten() {
            let Ok(target) = fs::read_link(fd.path()) else {
                continue;
            };
            let Some(path) = target.to_str() else {
                continue;
            };
            if path == "/dev/nvidia0"
                || path == "/dev/nvidia-uvm"
                || render_node.as_deref() == Some(path)
            {
                return true;
            }
        }
    }
    false
}

fn gpu_cooldown_path() -> PathBuf {
    env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"))
        .join("asus-power-gpu-idle.ts")
}

fn now_epoch_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn in_gpu_d3_cooldown(now: u64, until: Option<u64>, has_client: bool) -> bool {
    !has_client && until.is_some_and(|t| now < t)
}

/// Reads NVIDIA GPU temperature only when the dGPU is actively awake with an
/// open client so background thermal monitoring never blocks D3cold sleep.
pub(crate) fn active_gpu_temperature() -> Option<f64> {
    if !gpu_modes::dgpu_active() || !has_active_nvidia_client() {
        return None;
    }
    let output = command(
        NVIDIA,
        &["--query-gpu=temperature.gpu", "--format=csv,noheader,nounits"],
    )
    .ok()?;
    output.lines().next()?.trim().parse::<f64>().ok()
}

fn read_chunk(file: &mut fs::File, buf: &mut [u8]) -> std::io::Result<usize> {
    use std::io::Read;
    let mut filled = 0;
    while filled < buf.len() {
        match file.read(&mut buf[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        }
    }
    Ok(filled)
}

fn binaries_differ(local: &Path, root: &Path) -> bool {
    let (Ok(local_meta), Ok(root_meta)) = (fs::metadata(local), fs::metadata(root)) else {
        return false;
    };
    if local_meta.len() != root_meta.len() {
        return true;
    }
    let (Ok(mut a), Ok(mut b)) = (fs::File::open(local), fs::File::open(root)) else {
        return false;
    };
    let mut buf_a = [0u8; 8192];
    let mut buf_b = [0u8; 8192];
    loop {
        let (Ok(na), Ok(nb)) = (read_chunk(&mut a, &mut buf_a), read_chunk(&mut b, &mut buf_b))
        else {
            return false;
        };
        if na != nb || buf_a[..na] != buf_b[..nb] {
            return true;
        }
        if na == 0 {
            return false;
        }
    }
}

fn status() -> Status {
    let gpu_state = gpu_modes::status();
    let gpu_active = gpu_state["runtime"].as_str() == Some("active");
    let cooldown_file = gpu_cooldown_path();
    let (gpu_live, gpu_idling) = if gpu_active {
        let now = now_epoch_secs();
        let has_client = has_active_nvidia_client();
        let until = read::<u64>(&cooldown_file);
        if in_gpu_d3_cooldown(now, until, has_client) {
            (None, true)
        } else {
            let live = gpu().ok();
            // If the GPU is idle (0% util and no active /dev/nvidia* client), back off
            // nvidia-smi polling for 30s so the NVIDIA driver (~15–20s autosuspend timer)
            // can complete its D3cold transition instead of being kept awake by 3s polls.
            if !has_client
                && live
                    .as_ref()
                    .is_some_and(|g| g.utilization.unwrap_or(0) == 0)
            {
                let _ = fs::write(&cooldown_file, format!("{}\n", now + 30));
            } else {
                let _ = fs::remove_file(&cooldown_file);
            }
            (live, false)
        }
    } else {
        let _ = fs::remove_file(&cooldown_file);
        (None, false)
    };
    let total_w = total_power_w(gpu_live.as_ref());
    let breakdown = power_breakdown(total_w, gpu_live.as_ref(), gpu_active);
    Status {
        frequency: frequency_limits(&policies()),
        frequency_requires_root: policies().iter().any(|path| {
            fs::OpenOptions::new()
                .write(true)
                .open(path.join("scaling_max_freq"))
                .is_err()
        }),
        cpu_temp: cpu_temperature(),
        cpu_load: cpu_load(),
        total_power_w: total_w,
        power_breakdown: breakdown,
        boost: read::<u32>(BOOST).map(|value| value == 1),
        governor: cpu_setting("scaling_governor"),
        governors: cpu_options("scaling_available_governors"),
        preference: cpu_setting("energy_performance_preference"),
        preferences: cpu_options("energy_performance_available_preferences"),
        sustained: armoury_limit("ppt_pl1_spl"),
        short: armoury_limit("ppt_pl2_sppt"),
        ryzenadj: ryzenadj_path().is_some(),
        gpu_available: Path::new(NVIDIA).is_file()
            && Path::new("/proc/driver/nvidia/gpus").is_dir(),
        gpu_idling,
        gpu_live,
        laptop: laptop::status(),
        saved_profile: profiles::has_current(),
        thermal_target: profiles::thermal_target(),
        thermal_status: fs::read("/var/lib/asus-power-omarchy/thermal-status.json")
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok()),
        gpu_state,
        named_profiles: profiles::names(),
        aura_profiles: profiles::aura_profiles(),
        active_aura_profile: profiles::active_aura_profile(),
        keys: keys::load_config(),
        privileged_helper: Path::new("/usr/local/bin/asus-power-omarchy").is_file(),
        helper_outdated: env::current_exe()
            .ok()
            .is_some_and(|local| binaries_differ(&local, Path::new("/usr/local/bin/asus-power-omarchy"))),
        polkit_configured: Path::new(POLKIT_ACTION).is_file(),
        source_dir: env::var_os("HOME").and_then(|home| {
            let p = PathBuf::from(home)
                .join(".config/omarchy/plugins/io.github.basko23.asus-power/.source-dir");
            let dir = fs::read_to_string(p).ok()?.trim().to_owned();
            let path = Path::new(&dir);
            let safe = !dir.is_empty()
                && path.is_absolute()
                && !dir.chars().any(|c| c.is_control() || c == '\'' || c == '\\')
                && path.join("install.sh").is_file();
            safe.then_some(dir)
        }),
        deps: serde_json::json!({
            "asusctl": Path::new("/usr/bin/asusctl").is_file(),
            "cardwire": Path::new("/usr/bin/cardwire").is_file(),
            "supergfxctl": Path::new("/usr/bin/supergfxctl").is_file()
        }),
    }
}

fn watts(value: &str) -> Option<u32> {
    let value = value.parse::<f64>().ok()?;
    (value.is_finite() && (1.0..=1000.0).contains(&value)).then_some(value.floor() as u32)
}

fn gpu() -> Result<Gpu> {
    let fields = command(
        NVIDIA,
        &[
            "-i",
            "0",
            "--query-gpu=name,power.draw,enforced.power.limit,power.default_limit,power.min_limit,power.max_limit,temperature.gpu,utilization.gpu,clocks.current.graphics,clocks.max.graphics",
            "--format=csv,noheader,nounits",
        ],
    )?;
    let fields = fields.trim().split(',').map(str::trim).collect::<Vec<_>>();
    let [
        name,
        power,
        limit,
        default,
        min,
        max,
        temp,
        util,
        clock,
        max_clock,
    ] = fields.as_slice()
    else {
        return Err("Unexpected output from NVIDIA driver.".into());
    };
    Ok(Gpu {
        name: name.chars().take(96).collect(),
        power: power
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && (0.0..=300.0).contains(v)),
        power_limit: limit.parse().ok(),
        default_limit: watts(default),
        power_range: watts(min).zip(watts(max)).zip(watts(default)).and_then(
            |((min, max), default)| {
                safety::gpu_power_range(watts(limit).unwrap_or(default), min, max, default)
            },
        ),
        temperature: temp.parse().ok(),
        utilization: util.parse().ok(),
        clock: clock.parse().ok(),
        max_clock: max_clock.parse().ok(),
        clock_range: max_clock.parse().ok().and_then(safety::gpu_clock_range),
    })
}

fn gpu_power(value: u32) -> Result<()> {
    let gpu = gpu()?;
    gpu.power_range
        .ok_or("NVIDIA does not expose a power range.")?
        .check(value)?;
    command(NVIDIA, &["-i", "0", "--power-limit", &value.to_string()])?;
    if gpu_limit_is(value)? {
        Ok(())
    } else {
        Err("NVIDIA did not retain the requested power ceiling.".into())
    }
}

fn gpu_limit_is(value: u32) -> Result<bool> {
    Ok(gpu()?
        .power_limit
        .is_some_and(|limit| (limit - f64::from(value)).abs() < 0.1))
}

fn gpu_clock(min: u32, max: u32) -> Result<()> {
    let range = gpu()?
        .clock_range
        .ok_or("NVIDIA does not expose a graphics clock range.")?;
    if min != safety::GPU_CLOCK_MIN {
        return Err("The minimum graphics clock must stay at the idle floor.".into());
    }
    range.check(max)?;
    command(
        NVIDIA,
        &["-i", "0", "--lock-gpu-clocks", &format!("{min},{max}")],
    )?;
    Ok(())
}

fn ryzen_limit(kind: &str, value: u32) -> Result<()> {
    let tool = ryzenadj_path().ok_or("RyzenAdj is not installed.")?;
    let (option, label) = match kind {
        "ryzen-slow" | "ryzen-fast" => {
            let (rail, option, label) = if kind == "ryzen-slow" {
                ("ppt_pl1_spl", "--slow-limit", "PPT LIMIT SLOW")
            } else {
                ("ppt_pl2_sppt", "--fast-limit", "PPT LIMIT FAST")
            };
            armoury_limit(rail)
                .ok_or("Firmware has no factory power limit for this setting.")?
                .check(value)?;
            (format!("{option}={}", value * 1000), label)
        }
        "ryzen-temp"
            if (u32::from(safety::CPU_TEMP_MIN)..=u32::from(safety::CPU_TEMP_MAX))
                .contains(&value) =>
        {
            (format!("--tctl-temp={value}"), "THM LIMIT CORE")
        }
        _ => {
            return Err(format!(
                "CPU target must be {}–{} °C.",
                safety::CPU_TEMP_MIN,
                safety::CPU_TEMP_MAX
            ));
        }
    };
    let output = command(tool, &[&option, "--info"])?;
    if !output.contains("Successfully set")
        || !ryzen_value(&output, label)
            .is_some_and(|current| (current - f64::from(value)).abs() < 0.1)
    {
        return Err("RyzenAdj did not verify the requested setting.".into());
    }
    Ok(())
}

fn ryzen_value(output: &str, label: &str) -> Option<f64> {
    output.lines().find_map(|line| {
        let mut fields = line.split('|').skip(1);
        (fields.next()?.trim() == label).then_some(())?;
        fields.next()?.trim().parse().ok()
    })
}

fn number(value: &str) -> Result<u32> {
    value
        .parse()
        .map_err(|_| "Expected an unsigned integer.".into())
}

fn parse_systemd_properties(
    output: &str,
) -> (Option<&str>, Option<&str>, Option<&str>, Option<&str>) {
    let mut load = None;
    let mut active = None;
    let mut sub = None;
    let mut main_pid = None;
    for line in output.lines() {
        if let Some(v) = line.strip_prefix("LoadState=") {
            load = Some(v.trim());
        } else if let Some(v) = line.strip_prefix("ActiveState=") {
            active = Some(v.trim());
        } else if let Some(v) = line.strip_prefix("SubState=") {
            sub = Some(v.trim());
        } else if let Some(v) = line.strip_prefix("MainPID=") {
            main_pid = Some(v.trim());
        }
    }
    (load, active, sub, main_pid)
}

fn service_state_is_stopped(output: &str) -> bool {
    let (_load, active, sub, main_pid) = parse_systemd_properties(output);
    let active_stopped = matches!(active, Some("inactive" | "failed"));
    let sub_stopped = matches!(sub, Some("dead" | "failed"));
    let pid_stopped = main_pid == Some("0");
    active_stopped && sub_stopped && pid_stopped
}

fn service_state_is_active(output: &str) -> bool {
    let (_load, active, sub, _main_pid) = parse_systemd_properties(output);
    active == Some("active") && matches!(sub, Some("running" | "exited"))
}

fn query_service_state() -> Result<String> {
    command(
        "/usr/bin/systemctl",
        &[
            "show",
            "-p",
            "LoadState",
            "-p",
            "ActiveState",
            "-p",
            "SubState",
            "-p",
            "MainPID",
            "asus-power-omarchy.service",
        ],
    )
}

fn stop_service_confirmed() -> Result<()> {
    let before = query_service_state()?;
    if service_state_is_stopped(&before) {
        return Ok(());
    }
    command("/usr/bin/systemctl", &["stop", "asus-power-omarchy.service"])?;
    let after = query_service_state()?;
    if service_state_is_stopped(&after) {
        Ok(())
    } else {
        Err(format!(
            "asus-power-omarchy.service did not confirm stopped state: {}",
            after.lines().collect::<Vec<_>>().join(", ")
        ))
    }
}

fn start_service_confirmed() -> Result<()> {
    command("/usr/bin/systemctl", &["start", "asus-power-omarchy.service"])?;
    let after = query_service_state()?;
    if service_state_is_active(&after) {
        Ok(())
    } else {
        Err(format!(
            "asus-power-omarchy.service did not confirm active state after restart: {}",
            after.lines().collect::<Vec<_>>().join(", ")
        ))
    }
}

#[allow(clippy::too_many_arguments)]
fn uninstall_system_with(
    stop_service: bool,
    restore: impl FnOnce() -> Result<()>,
    before_cleanup: impl FnOnce(),
    stop_svc: impl FnOnce() -> Result<()>,
    verify_handoff: impl FnOnce() -> Result<()>,
    restart_svc: impl FnOnce() -> Result<()>,
    on_restart_failure: impl FnOnce(),
    cleanup: impl FnOnce() -> Result<()>,
) -> Result<()> {
    restore()?;
    if stop_service {
        stop_svc()?;
        if let Err(error) = verify_handoff() {
            if let Err(restart_error) = restart_svc() {
                on_restart_failure();
                return Err(format!(
                    "{error}; additionally failed to restart supervision service: {restart_error}"
                ));
            }
            return Err(error);
        }
    } else {
        verify_handoff()?;
    }
    before_cleanup();
    cleanup()
}

pub(crate) fn full_system_uninstall_with_hook(
    stop_service: bool,
    before_cleanup: impl FnOnce(),
) -> Result<()> {
    uninstall_system_with(
        stop_service,
        || modes::restore_defaults(false),
        before_cleanup,
        stop_service_confirmed,
        modes::verify_firmware_fan_handoff,
        start_service_confirmed,
        || {
            modes::persist_recovery_state_if_needed();
            modes::enforce_safe_cooling();
        },
        || {
            modes::remove_installed_deps();
            let _ = command("/usr/bin/systemctl", &["disable", "asus-power-omarchy.service"]);
            for path in [
                SERVICE_PATH,
                "/usr/local/bin/asus-power-omarchy",
                POLKIT_ACTION,
                POLKIT_RULE,
            ] {
                let _ = fs::remove_file(path);
            }
            let _ = fs::remove_dir_all("/var/lib/asus-power-omarchy");
            let _ = fs::remove_dir_all("/etc/asus-power-omarchy");
            let _ = command("/usr/bin/systemctl", &["daemon-reload"]);
            Ok(())
        },
    )
}

pub(crate) fn full_system_uninstall(stop_service: bool) -> Result<()> {
    full_system_uninstall_with_hook(stop_service, || {})
}

const MARKETPLACE_CATALOG_URL: &str = "https://omarchyplugins.com/catalog.json";
const MARKETPLACE_PLUGIN_URL: &str =
    "https://omarchyplugins.com/plugin.html?id=io.github.basko23.asus-power";
const MARKETPLACE_PLUGIN_ID: &str = "io.github.basko23.asus-power";
const UPSTREAM_REPO_URL: &str = "https://github.com/basko23/asus-power-omarchy";
const UPSTREAM_REPO_GIT_URL: &str = "https://github.com/basko23/asus-power-omarchy.git";

#[derive(Deserialize)]
struct MarketplaceCatalog {
    plugins: Vec<MarketplaceCatalogPlugin>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MarketplaceCatalogPlugin {
    id: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    repo: String,
    #[serde(default)]
    verification_status: String,
    #[serde(default)]
    verification_snapshot_status: String,
    #[serde(default)]
    verification_commit: String,
    #[serde(default)]
    upstream_check_status: String,
}

#[derive(Debug, PartialEq, Eq)]
struct MarketplaceSnapshot {
    version: String,
    commit: String,
}

fn is_valid_commit_sha(sha: &str) -> bool {
    sha.len() == 40 && sha.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn parse_semver(s: &str) -> Option<(u32, u32, u32)> {
    let mut parts = s.trim().trim_start_matches('v').split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

fn parse_marketplace_snapshot(json_bytes: &[u8]) -> Result<MarketplaceSnapshot> {
    let catalog: MarketplaceCatalog =
        serde_json::from_slice(json_bytes).map_err(|e| format!("Invalid Marketplace catalog: {e}"))?;
    let plugin = catalog
        .plugins
        .into_iter()
        .find(|p| p.id == MARKETPLACE_PLUGIN_ID)
        .ok_or("ASUS Power Management was not found in the Omarchy Plugin Marketplace catalog.")?;
    if plugin.verification_status != "verified" || plugin.verification_snapshot_status != "verified"
    {
        return Err("Marketplace snapshot is not currently verified.".into());
    }
    if plugin.upstream_check_status == "failed" {
        return Err("Marketplace snapshot failed upstream compatibility checks.".into());
    }
    if plugin.repo.trim_end_matches('/') != UPSTREAM_REPO_URL {
        return Err("Marketplace entry points to an unexpected repository URL.".into());
    }
    if !is_valid_commit_sha(&plugin.verification_commit) {
        return Err("Marketplace snapshot has an invalid verification commit SHA.".into());
    }
    if parse_semver(&plugin.version).is_none() {
        return Err("Marketplace snapshot has an invalid version string.".into());
    }
    Ok(MarketplaceSnapshot {
        version: plugin.version.trim().trim_start_matches('v').to_owned(),
        commit: plugin.verification_commit,
    })
}

fn fetch_verified_marketplace_snapshot() -> Result<MarketplaceSnapshot> {
    let output = Command::new("/usr/bin/curl")
        .args([
            "-fsSL",
            "--compressed",
            "--proto",
            "=https",
            "--tlsv1.2",
            "--max-time",
            "15",
            MARKETPLACE_CATALOG_URL,
        ])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("Could not query Omarchy Plugin Marketplace: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let msg = stderr.trim();
        return Err(if msg.is_empty() {
            "Could not reach Omarchy Plugin Marketplace.".into()
        } else {
            format!("Could not query Omarchy Plugin Marketplace: {msg}")
        });
    }
    parse_marketplace_snapshot(&output.stdout)
}

fn evaluate_marketplace_update(
    current_version: &str,
    current_commit: &str,
    snapshot: &MarketplaceSnapshot,
) -> (bool, String) {
    let latest_sem = parse_semver(&snapshot.version).unwrap_or((0, 0, 0));
    let current_sem = parse_semver(current_version).unwrap_or((0, 0, 0));
    if latest_sem > current_sem {
        (true, format!("v{}", snapshot.version))
    } else if latest_sem == current_sem
        && is_valid_commit_sha(current_commit)
        && snapshot.commit != current_commit
    {
        (
            true,
            format!("v{} ({})", snapshot.version, &snapshot.commit[..7]),
        )
    } else {
        (false, format!("v{}", snapshot.version))
    }
}

fn check_update() -> Result<serde_json::Value> {
    let current = env!("CARGO_PKG_VERSION");
    let current_commit = env!("ASUS_POWER_GIT_SHA");
    let snapshot = fetch_verified_marketplace_snapshot()?;
    let (update_available, tag) = evaluate_marketplace_update(current, current_commit, &snapshot);
    Ok(serde_json::json!({
        "current": current,
        "current_commit": current_commit,
        "latest": snapshot.version,
        "tag": tag,
        "verified_commit": snapshot.commit,
        "update_available": update_available,
        "source": "marketplace"
    }))
}

fn is_upstream_repo_url(url: &str) -> bool {
    matches!(
        url.trim().trim_end_matches('/'),
        "https://github.com/basko23/asus-power-omarchy"
            | "https://github.com/basko23/asus-power-omarchy.git"
            | "git@github.com:basko23/asus-power-omarchy"
            | "git@github.com:basko23/asus-power-omarchy.git"
    )
}

fn is_valid_upstream_clone(dir: &Path) -> bool {
    if !dir.join(".git").exists() || !dir.join("install.sh").is_file() {
        return false;
    }
    let Some(dir_str) = dir.to_str() else {
        return false;
    };
    command("/usr/bin/git", &["-C", dir_str, "remote", "get-url", "origin"])
        .is_ok_and(|url| is_upstream_repo_url(&url))
}

#[derive(Debug, PartialEq, Eq)]
enum UpdateSource {
    Existing(PathBuf),
    CloneInto(PathBuf),
}

fn resolve_update_source(home: &Path, data_home: &Path) -> Result<UpdateSource> {
    let plugin_dir = home.join(".config/omarchy/plugins/io.github.basko23.asus-power");
    if is_valid_upstream_clone(&plugin_dir) {
        return Ok(UpdateSource::Existing(plugin_dir));
    }
    if let Ok(raw) = fs::read_to_string(plugin_dir.join(".source-dir"))
        && let Ok(canonical_home) = fs::canonicalize(home)
        && let Ok(candidate) = fs::canonicalize(raw.trim())
        && candidate.starts_with(&canonical_home)
        && is_valid_upstream_clone(&candidate)
    {
        return Ok(UpdateSource::Existing(candidate));
    }
    let cache_dir = data_home.join("asus-power-omarchy/src");
    if is_valid_upstream_clone(&cache_dir) {
        return Ok(UpdateSource::Existing(cache_dir));
    }
    if !cache_dir.exists() {
        return Ok(UpdateSource::CloneInto(cache_dir));
    }
    Err(format!(
        "Refusing to overwrite unexpected existing directory {}.",
        cache_dir.display()
    ))
}

fn shell_single_quote(value: &str) -> Result<String> {
    if value.is_empty() || value.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err("Refusing unsafe control character in path.".into());
    }
    Ok(format!("'{}'", value.replace('\'', "'\\''")))
}

fn marketplace_update_command(source: &UpdateSource, commit: &str) -> Result<String> {
    if !is_valid_commit_sha(commit) {
        return Err("Refusing to update to an invalid commit SHA.".into());
    }
    let dirty_guard = "{ { git diff --quiet && git diff --cached --quiet; } || { echo 'Local uncommitted changes in repo; commit or stash them before updating.' >&2; false; }; }";
    match source {
        UpdateSource::Existing(dir) => {
            let dir_str = dir.to_str().ok_or("Update directory path is not valid UTF-8.")?;
            let quoted = shell_single_quote(dir_str)?;
            Ok(format!(
                "cd {quoted} && {dirty_guard} && git fetch origin && git checkout --detach {commit} && ./install.sh install"
            ))
        }
        UpdateSource::CloneInto(dir) => {
            let dir_str = dir.to_str().ok_or("Update directory path is not valid UTF-8.")?;
            let parent_str = dir
                .parent()
                .and_then(Path::to_str)
                .ok_or("Invalid cache parent directory.")?;
            let quoted_dir = shell_single_quote(dir_str)?;
            let quoted_parent = shell_single_quote(parent_str)?;
            Ok(format!(
                "mkdir -p {quoted_parent} && git clone {UPSTREAM_REPO_GIT_URL} {quoted_dir} && cd {quoted_dir} && git checkout --detach {commit} && ./install.sh install"
            ))
        }
    }
}

fn update_plugin() -> Result<()> {
    let snapshot = fetch_verified_marketplace_snapshot()?;
    let current_sem = parse_semver(env!("CARGO_PKG_VERSION")).unwrap_or((0, 0, 0));
    let latest_sem = parse_semver(&snapshot.version).unwrap_or((0, 0, 0));
    if latest_sem < current_sem {
        return Err("Installed version is newer than the verified Marketplace snapshot.".into());
    }
    let launcher = "/usr/share/omarchy/bin/omarchy-launch-floating-terminal-with-presentation";
    if Path::new(launcher).is_file() {
        let home = env::var_os("HOME")
            .map(PathBuf::from)
            .ok_or("HOME environment variable is not set.")?;
        let data_home = env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| home.join(".local/share"));
        let source = resolve_update_source(&home, &data_home)?;
        let cmd = marketplace_update_command(&source, &snapshot.commit)?;
        let mut path_env = match env::var("PATH") {
            Ok(existing) if existing.split(':').any(|p| p == "/usr/share/omarchy/bin") => existing,
            Ok(existing) if !existing.is_empty() => format!("/usr/share/omarchy/bin:{existing}"),
            _ => "/usr/share/omarchy/bin:/usr/local/bin:/usr/bin:/bin".to_owned(),
        };
        let cargo_bin = home.join(".cargo/bin");
        if cargo_bin.is_dir()
            && let Some(cargo_bin_str) = cargo_bin.to_str()
            && !path_env.split(':').any(|p| p == cargo_bin_str)
        {
            path_env = format!("{cargo_bin_str}:{path_env}");
        }
        Command::new(launcher)
            .env("PATH", path_env)
            .arg(cmd)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?;
        return Ok(());
    }
    if Path::new("/usr/bin/xdg-open").is_file() {
        Command::new("/usr/bin/xdg-open")
            .arg(MARKETPLACE_PLUGIN_URL)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    } else {
        Err(format!(
            "Open {MARKETPLACE_PLUGIN_URL} to view verified update instructions."
        ))
    }
}

fn cardwire_install_command(helper: &str, has_root_helper: bool, already_installed: bool) -> String {
    let record = if has_root_helper && !already_installed {
        " && { sudo /usr/local/bin/asus-power-omarchy record-dep cardwire || true; }"
    } else {
        ""
    };
    // Never fall back to starting cardwired.service directly if gpu-engine refuses
    // or rolls back the transition (e.g. conflicting GPU service or Eco/Ultimate mode).
    let activate = if has_root_helper {
        " && sudo /usr/local/bin/asus-power-omarchy gpu-engine cardwire"
    } else {
        ""
    };
    format!("{helper} -S --needed cardwire{record}{activate}")
}

fn json<T: Serialize>(value: T) -> Result<()> {
    println!(
        "{}",
        serde_json::to_string(&value).map_err(|error| error.to_string())?
    );
    Ok(())
}

fn run(args: &[&str]) -> Result<()> {
    match args {
        ["version"] => {
            println!("{} {}", env!("CARGO_PKG_VERSION"), env!("ASUS_POWER_GIT_SHA"));
            Ok(())
        }
        ["status"] => json(status()),
        ["check-update"] => check_update().and_then(json),
        ["update-plugin"] => update_plugin(),
        ["integrate", "enable"] => integration::set_enabled(true),
        ["integrate", "disable"] => integration::set_enabled(false),
        ["cleanup-user"] => integration::cleanup_user(),
        ["gpu"] => json(gpu()?),
        ["frequency", value] => set_frequency(number(value)?),
        ["boost", value @ ("0" | "1")] => write_value(Path::new(BOOST), number(value)?),
        ["governor", value] => set_cpu_setting("scaling_governor", "scaling_available_governors", value),
        ["preference", value] => set_cpu_setting("energy_performance_preference", "energy_performance_available_preferences", value),
        ["sustained", value] => set_armoury("ppt_pl1_spl", number(value)?),
        ["short", value] => set_armoury("ppt_pl2_sppt", number(value)?),
        ["fast", value] => set_armoury("ppt_pl3_fppt", number(value)?),
        ["apu-ppt", value] => set_armoury("ppt_apu_sppt", number(value)?),
        ["platform-ppt", value] => set_armoury("ppt_platform_sppt", number(value)?),
        ["dynamic-boost", value] => set_armoury("nv_dynamic_boost", number(value)?),
        ["gpu-temperature", value] => set_armoury("nv_temp_target", number(value)?),
        ["gpu-power", value] => gpu_power(number(value)?),
        ["gpu-power-reset"] => gpu_power(gpu()?.default_limit.ok_or("NVIDIA does not report a default power ceiling.")?),
        ["gpu-clock", min, max] => gpu_clock(number(min)?, number(max)?),
        ["gpu-clock-reset"] => command(NVIDIA, &["-i", "0", "--reset-gpu-clocks"]).map(|_| ()),
        [kind @ ("ryzen-slow" | "ryzen-fast" | "ryzen-temp"), value] => ryzen_limit(kind, number(value)?),
        ["install-dep", pkg @ ("asusctl" | "supergfxctl")] => {
            let already_installed = Path::new(&format!("/usr/bin/{pkg}")).is_file();
            command("/usr/bin/pacman", &["-S", "--needed", "--noconfirm", pkg])?;
            if !already_installed {
                let _ = modes::record_installed_dep(pkg);
            }
            if *pkg == "asusctl" {
                let _ = command("/usr/bin/systemctl", &["enable", "--now", "asusd.service"]);
            } else if *pkg == "supergfxctl" {
                let _ = gpu_modes::enable_supergfx_if_safe();
            }
            Ok(())
        }
        ["install-dep-aur", "cardwire"] => {
            let helper = ["/usr/bin/yay", "/usr/bin/paru"]
                .into_iter()
                .find(|p| Path::new(p).is_file())
                .ok_or("Install yay or paru first to install Cardwire from the AUR.")?;
            let launcher = "/usr/share/omarchy/bin/omarchy-launch-floating-terminal-with-presentation";
            if Path::new(launcher).is_file() {
                let has_root_helper = Path::new("/usr/local/bin/asus-power-omarchy").is_file();
                let already_installed = Path::new("/usr/bin/cardwire").is_file();
                let cmd = cardwire_install_command(helper, has_root_helper, already_installed);
                let path_env = match env::var("PATH") {
                    Ok(existing) if existing.split(':').any(|p| p == "/usr/share/omarchy/bin") => {
                        existing
                    }
                    Ok(existing) if !existing.is_empty() => {
                        format!("/usr/share/omarchy/bin:{existing}")
                    }
                    _ => "/usr/share/omarchy/bin:/usr/local/bin:/usr/bin:/bin".to_owned(),
                };
                Command::new(launcher)
                    .env("PATH", path_env)
                    .arg(cmd)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .map_err(|e| e.to_string())?;
                Ok(())
            } else {
                Err(format!("Run `{helper} -S cardwire` in a terminal to install Cardwire."))
            }
        }
        ["system-uninstall"] => full_system_uninstall(true),
        ["polkit-install"] => {
            if let Some(parent) = Path::new(POLKIT_ACTION).parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            if let Some(parent) = Path::new(POLKIT_RULE).parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            fs::write(POLKIT_ACTION, POLKIT_ACTION_XML).map_err(|e| e.to_string())?;
            fs::write(POLKIT_RULE, POLKIT_RULE_JS).map_err(|e| e.to_string())
        }
        ["polkit-remove"] => {
            let _ = fs::remove_file(POLKIT_RULE);
            let _ = fs::remove_file(POLKIT_ACTION);
            Ok(())
        }
        _ => laptop::run(args).or_else(|| modes::run(args)).or_else(|| gpu_modes::run(args)).or_else(|| keys::run(args)).or_else(|| profiles::run(args)).unwrap_or_else(|| Err("Usage: asus-power-omarchy status|gpu|frequency|boost|sustained|short|gpu-power|gpu-power-reset|gpu-clock|gpu-clock-reset|ryzen-slow|ryzen-fast|ryzen-temp".into())),
    }
}

fn main() -> ExitCode {
    let args: Vec<_> = env::args().skip(1).collect();
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_package_transactions_bypass_the_short_timeout() {
        let package = helper_command("/usr/bin/pacman", &["-S", "asusctl"]);
        assert_eq!(package.get_program(), "/usr/bin/pacman");
        assert!(package.get_args().eq(["-S", "asusctl"]));
        assert_eq!(package.get_current_dir(), Some(Path::new("/")));
        let query = helper_command("/usr/bin/systemctl", &["is-active", "asusd"]);
        assert_eq!(query.get_program(), "/usr/bin/timeout");
        assert!(query.get_args().any(|arg| arg == "8s"));
        assert!(package.get_envs().eq(query.get_envs()));
    }

    #[test]
    fn rejects_values_outside_firmware_range() {
        let limit = Limit {
            current: 80,
            min: 65,
            max: 80,
        };
        assert!(limit.check(65).is_ok());
        assert!(limit.check(35).is_err());
        assert!(limit.check(81).is_err());
    }

    #[test]
    fn gpu_d3_cooldown_skips_idle_poll_but_yields_to_active_clients() {
        assert!(in_gpu_d3_cooldown(100, Some(115), false));
        assert!(!in_gpu_d3_cooldown(115, Some(115), false));
        assert!(!in_gpu_d3_cooldown(100, Some(115), true));
        assert!(!in_gpu_d3_cooldown(100, None, false));
    }

    #[test]
    fn unavailable_nvidia_power_is_not_a_zero_limit() {
        assert_eq!(watts("[N/A]"), None);
        assert_eq!(watts("NaN"), None);
        assert_eq!(watts("80.00"), Some(80));
    }

    #[test]
    fn bounded_frequency_readback_accepts_cppc_rounding_and_rejects_ignored_writes() {
        let min = 403_488;
        let max = 4_465_261;
        // Exact match and minor CPPC rounding within tolerance succeed.
        assert!(frequency_readback_ok(3_000_000, 3_000_000, min, max, Some(true)));
        assert!(frequency_readback_ok(3_000_000, 3_012_000, min, max, Some(true)));
        // Rejected write (driver kept old 4.46 GHz limit when 2.5 GHz was requested) fails.
        assert!(!frequency_readback_ok(2_500_000, 4_465_000, min, max, Some(true)));
        // Out-of-bounds readback always fails.
        assert!(!frequency_readback_ok(3_000_000, 200_000, min, max, Some(true)));
        // With boost disabled, driver clamping a higher ceiling to base clock (3.3 GHz) is allowed,
        // while exceeding the requested ceiling (2.5 GHz) still fails.
        assert!(frequency_readback_ok(4_465_000, 3_301_000, min, max, Some(false)));
        assert!(!frequency_readback_ok(2_500_000, 3_301_000, min, max, Some(false)));
    }

    #[test]
    fn cardwire_install_command_never_bypasses_gpu_engine_guard() {
        let with_helper = cardwire_install_command("/usr/bin/yay", true, false);
        assert!(with_helper.starts_with("/usr/bin/yay -S --needed cardwire && "));
        assert!(with_helper.contains("record-dep cardwire"));
        assert!(with_helper.ends_with(" && sudo /usr/local/bin/asus-power-omarchy gpu-engine cardwire"));
        assert!(!with_helper.contains("cardwired.service"));
        assert!(!with_helper.contains("|| sudo systemctl"));
        assert!(!with_helper.contains('"'));

        let without_helper = cardwire_install_command("/usr/bin/paru", false, false);
        assert_eq!(without_helper, "/usr/bin/paru -S --needed cardwire");

        let already = cardwire_install_command("/usr/bin/yay", true, true);
        assert_eq!(
            already,
            "/usr/bin/yay -S --needed cardwire && sudo /usr/local/bin/asus-power-omarchy gpu-engine cardwire"
        );
    }

    #[test]
    fn binaries_differ_compares_content_not_mtime() {
        let dir = env::temp_dir().join(format!("asus-power-bin-cmp-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a");
        let b = dir.join("b");
        fs::write(&a, b"same-content").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(&b, b"same-content").unwrap();
        assert!(!binaries_differ(&a, &b));

        fs::write(&b, b"diff-content").unwrap();
        assert!(binaries_differ(&a, &b));

        fs::write(&b, b"shorter").unwrap();
        assert!(binaries_differ(&a, &b));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_verified_marketplace_snapshot_and_rejects_unverified_or_tampered_entries() {
        let sha = "2bb73491002f605771be8c0ccdaf2291b303ab98";
        let valid = serde_json::json!({
            "plugins": [{
                "id": "io.github.basko23.asus-power",
                "version": "1.0.13",
                "repo": "https://github.com/basko23/asus-power-omarchy",
                "verificationStatus": "verified",
                "verificationSnapshotStatus": "verified",
                "verificationCommit": sha,
                "upstreamCheckStatus": "passed"
            }]
        });
        let snap = parse_marketplace_snapshot(valid.to_string().as_bytes()).unwrap();
        assert_eq!(snap.version, "1.0.13");
        assert_eq!(snap.commit, sha);

        // Reject unverified snapshot.
        let mut unverified = valid.clone();
        unverified["plugins"][0]["verificationStatus"] = serde_json::json!("pending");
        assert!(parse_marketplace_snapshot(unverified.to_string().as_bytes()).is_err());

        // Reject failed upstream check.
        let mut failed = valid.clone();
        failed["plugins"][0]["upstreamCheckStatus"] = serde_json::json!("failed");
        assert!(parse_marketplace_snapshot(failed.to_string().as_bytes()).is_err());

        // Reject tampered repo URL.
        let mut wrong_repo = valid.clone();
        wrong_repo["plugins"][0]["repo"] =
            serde_json::json!("https://github.com/evil/asus-power-omarchy");
        assert!(parse_marketplace_snapshot(wrong_repo.to_string().as_bytes()).is_err());

        // Reject non-40-char or shell-injected commit SHA.
        let mut bad_sha = valid;
        bad_sha["plugins"][0]["verificationCommit"] = serde_json::json!("2bb7349; id");
        assert!(parse_marketplace_snapshot(bad_sha.to_string().as_bytes()).is_err());
    }

    #[test]
    fn evaluates_marketplace_update_by_semver_and_verified_commit() {
        let snap_13 = MarketplaceSnapshot {
            version: "1.0.13".into(),
            commit: "2bb73491002f605771be8c0ccdaf2291b303ab98".into(),
        };
        let snap_14 = MarketplaceSnapshot {
            version: "1.0.14".into(),
            commit: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into(),
        };

        // Newer semver always offers update with clean version tag.
        assert_eq!(
            evaluate_marketplace_update(
                "1.0.13",
                "2bb73491002f605771be8c0ccdaf2291b303ab98",
                &snap_14
            ),
            (true, "v1.0.14".into())
        );

        // Same semver with a newer verified commit offers snapshot update with short SHA.
        assert_eq!(
            evaluate_marketplace_update(
                "1.0.13",
                "e33264a2db0f26e81859767cde4163e6c108b846",
                &snap_13
            ),
            (true, "v1.0.13 (2bb7349)".into())
        );

        // Exact same semver and commit is up to date.
        assert_eq!(
            evaluate_marketplace_update(
                "1.0.13",
                "2bb73491002f605771be8c0ccdaf2291b303ab98",
                &snap_13
            ),
            (false, "v1.0.13".into())
        );

        // Newer local semver never downgrades to older Marketplace snapshot.
        assert_eq!(
            evaluate_marketplace_update(
                "1.1.0",
                "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
                &snap_13
            ),
            (false, "v1.0.13".into())
        );
    }

    #[test]
    fn marketplace_update_command_pins_verified_commit_and_quotes_paths() {
        let sha = "2bb73491002f605771be8c0ccdaf2291b303ab98";
        let existing = marketplace_update_command(
            &UpdateSource::Existing(PathBuf::from("/home/u/my 'repo'/asus")),
            sha,
        )
        .unwrap();
        assert!(existing.starts_with("cd '/home/u/my '\\''repo'\\''/asus' && "));
        assert!(existing.contains(&format!("git checkout --detach {sha} && ./install.sh install")));
        assert!(existing.contains("git diff --quiet && git diff --cached --quiet"));
        assert!(!existing.contains('"'));
        assert!(!existing.contains("exit 1"));

        let fresh = marketplace_update_command(
            &UpdateSource::CloneInto(PathBuf::from("/home/u/.local/share/asus-power-omarchy/src")),
            sha,
        )
        .unwrap();
        assert!(fresh.contains("git clone https://github.com/basko23/asus-power-omarchy.git "));
        assert!(fresh.ends_with(&format!("git checkout --detach {sha} && ./install.sh install")));
        assert!(!fresh.contains('"'));

        // Rejects invalid commit SHA and control characters in paths.
        assert!(
            marketplace_update_command(&UpdateSource::Existing(PathBuf::from("/home/u/a")), "main")
                .is_err()
        );
        assert!(
            marketplace_update_command(
                &UpdateSource::Existing(PathBuf::from("/home/u/bad\npath")),
                sha
            )
            .is_err()
        );

        assert!(is_upstream_repo_url("https://github.com/basko23/asus-power-omarchy"));
        assert!(is_upstream_repo_url("https://github.com/basko23/asus-power-omarchy.git"));
        assert!(is_upstream_repo_url("git@github.com:basko23/asus-power-omarchy.git"));
        assert!(!is_upstream_repo_url("https://github.com/evil/asus-power-omarchy.git"));
        assert!(!is_upstream_repo_url(
            "https://github.com/basko23/asus-power-omarchy.evil.git"
        ));
    }

    #[test]
    fn parses_nvidia_max_operating_and_slowdown_temps() {
        let sample = "
Temperature
    GPU Current Temp                      : 58 C
    GPU Slowdown Temp                     : 91 C
    GPU Max Operating Temp                : 87 C
";
        assert_eq!(parse_nvidia_crit_temp(sample), Some(87));

        let slowdown_only = "
    GPU Slowdown Temp                     : 93 C
";
        assert_eq!(parse_nvidia_crit_temp(slowdown_only), Some(93));
        assert_eq!(parse_nvidia_crit_temp("GPU Current Temp : 45 C"), None);
    }

    #[test]
    fn parses_systemd_service_stop_and_active_states() {
        assert!(service_state_is_stopped(
            "LoadState=loaded\nActiveState=inactive\nSubState=dead\nMainPID=0\n"
        ));
        assert!(service_state_is_stopped(
            "LoadState=loaded\nActiveState=failed\nSubState=failed\nMainPID=0\n"
        ));
        assert!(service_state_is_stopped(
            "LoadState=not-found\nActiveState=inactive\nSubState=dead\nMainPID=0\n"
        ));
        assert!(!service_state_is_stopped(
            "LoadState=loaded\nActiveState=deactivating\nSubState=stop-sigterm\nMainPID=421\n"
        ));
        assert!(!service_state_is_stopped(
            "LoadState=loaded\nActiveState=active\nSubState=running\nMainPID=421\n"
        ));
        assert!(!service_state_is_stopped(
            "LoadState=loaded\nActiveState=inactive\nSubState=dead\nMainPID=421\n"
        ));
        assert!(!service_state_is_stopped(
            "LoadState=loaded\nActiveState=inactive\nSubState=dead\n"
        ));
        assert!(service_state_is_active(
            "LoadState=loaded\nActiveState=active\nSubState=running\nMainPID=421\n"
        ));
        assert!(!service_state_is_active(
            "LoadState=loaded\nActiveState=failed\nSubState=failed\nMainPID=0\n"
        ));
    }

    #[test]
    fn uninstall_aborts_on_restore_stop_handoff_or_restart_failure() {
        // 1. Restore failure aborts before stop or cleanup.
        let mut stopped = false;
        let mut restarted = false;
        let mut cleaned = false;
        let err = uninstall_system_with(
            true,
            || Err("firmware handoff failed".into()),
            || panic!("before_cleanup must not run on restore failure"),
            || {
                stopped = true;
                Ok(())
            },
            || Ok(()),
            || {
                restarted = true;
                Ok(())
            },
            || panic!("on_restart_failure must not run when restart was not attempted"),
            || {
                cleaned = true;
                Ok(())
            },
        )
        .expect_err("uninstall must abort if restore_defaults fails");
        assert!(err.contains("firmware handoff"));
        assert!(!stopped);
        assert!(!restarted);
        assert!(!cleaned);

        // 2. Unconfirmed service stop aborts BEFORE verify_handoff or cleanup.
        let mut verified = false;
        let mut cleaned = false;
        let err = uninstall_system_with(
            true,
            || Ok(()),
            || panic!("before_cleanup must not run if service did not stop"),
            || Err("service still deactivating".into()),
            || {
                verified = true;
                Ok(())
            },
            || panic!("restart must not run when stop failed"),
            || panic!("on_restart_failure must not run when stop failed"),
            || {
                cleaned = true;
                Ok(())
            },
        )
        .expect_err("uninstall must abort if service stop cannot be confirmed");
        assert!(err.contains("deactivating"));
        assert!(!verified);
        assert!(!cleaned);

        // 3. Post-stop verification failure restarts supervision and preserves state.
        let mut stopped = false;
        let mut restarted = false;
        let mut cleaned = false;
        let err = uninstall_system_with(
            true,
            || Ok(()),
            || panic!("before_cleanup must not run when verification fails"),
            || {
                stopped = true;
                Ok(())
            },
            || Err("post-stop handoff failed".into()),
            || {
                restarted = true;
                Ok(())
            },
            || panic!("on_restart_failure must not run when restart succeeded"),
            || {
                cleaned = true;
                Ok(())
            },
        )
        .expect_err("uninstall must abort if post-stop handoff fails");
        assert!(err.contains("post-stop"));
        assert!(stopped);
        assert!(restarted);
        assert!(!cleaned);

        // 4. If restart ALSO fails after post-stop handoff failure, invoke safe-cooling
        // fallback and propagate BOTH failures without running cleanup.
        let mut fallback_ran = false;
        let mut cleaned = false;
        let err = uninstall_system_with(
            true,
            || Ok(()),
            || panic!("before_cleanup must not run when restart fails"),
            || Ok(()),
            || Err("post-stop handoff failed".into()),
            || Err("systemd start refused".into()),
            || fallback_ran = true,
            || {
                cleaned = true;
                Ok(())
            },
        )
        .expect_err("uninstall must report both handoff and restart failure");
        assert!(err.contains("post-stop handoff failed"));
        assert!(err.contains("systemd start refused"));
        assert!(fallback_ran);
        assert!(!cleaned);

        // 5. Confirmed stop + confirmed handoff runs cleanup cleanly.
        let mut hook_ran = false;
        let mut cleaned = false;
        uninstall_system_with(
            true,
            || Ok(()),
            || hook_ran = true,
            || Ok(()),
            || Ok(()),
            || panic!("restart must not run on success"),
            || panic!("on_restart_failure must not run on success"),
            || {
                cleaned = true;
                Ok(())
            },
        )
        .unwrap();
        assert!(hook_ran);
        assert!(cleaned);
    }
}
