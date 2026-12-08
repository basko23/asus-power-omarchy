// SPDX-License-Identifier: GPL-3.0-only
// ASUS ROG and Fan special key listener ported from asus-power/keys.py.

use crate::{Result, modes, read};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::Read;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::os::unix::io::AsRawFd;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

const KEYS_STATE: &str = "/var/lib/asus-power-omarchy/keys.json";
const PLATFORM_PROFILE: &str = "/sys/firmware/acpi/platform_profile";
const DEBOUNCE: Duration = Duration::from_millis(500);
const FAN_WAIT: Duration = Duration::from_secs(1);
const RESCAN: Duration = Duration::from_secs(10);
const RETRY: Duration = Duration::from_secs(3);

const O_NONBLOCK: i32 = 0o4000;
const O_CLOEXEC: i32 = 0o2000000;
const POLLIN: i16 = 0x0001;

#[repr(C)]
#[derive(Clone, Copy)]
struct PollFd {
    fd: i32,
    events: i16,
    revents: i16,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct InputEvent {
    tv_sec: i64,
    tv_usec: i64,
    event_type: u16,
    code: u16,
    value: i32,
}

unsafe extern "C" {
    fn poll(fds: *mut PollFd, nfds: usize, timeout: i32) -> i32;
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct KeyConfig {
    pub(crate) rog_key: String,
    pub(crate) fan_key: String,
}

impl Default for KeyConfig {
    fn default() -> Self {
        Self {
            rog_key: "open".into(),
            fan_key: "none".into(),
        }
    }
}

pub(crate) fn load_config() -> KeyConfig {
    fs::read(KEYS_STATE)
        .ok()
        .and_then(|data| serde_json::from_slice::<KeyConfig>(&data).ok())
        .map(|mut cfg| {
            if !matches!(cfg.rog_key.as_str(), "open" | "next" | "none") {
                cfg.rog_key = "open".into();
            }
            if !matches!(cfg.fan_key.as_str(), "next" | "none") {
                cfg.fan_key = "none".into();
            }
            cfg
        })
        .unwrap_or_default()
}

fn save_config(cfg: &KeyConfig) -> Result<()> {
    let dir = Path::new(KEYS_STATE).parent().unwrap();
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let json = serde_json::to_vec_pretty(cfg).map_err(|e| e.to_string())?;
    fs::write(KEYS_STATE, json).map_err(|e| e.to_string())
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum DeviceKind {
    Nkey,
    Wmi,
}

fn device_kind(name: &str) -> Option<DeviceKind> {
    let lower = name.trim().to_ascii_lowercase();
    if lower == "asus keyboard" || lower.starts_with("asustek computer inc. n-key device") {
        Some(DeviceKind::Nkey)
    } else if lower == "asus wmi hotkeys" {
        Some(DeviceKind::Wmi)
    } else {
        None
    }
}

struct InputDevice {
    file: File,
    kind: DeviceKind,
    identity: (u64, u64),
    buf: Vec<u8>,
}

type DiscoveredDevices = BTreeMap<String, (DeviceKind, (u64, u64))>;

fn discover_devices() -> (DiscoveredDevices, bool) {
    let mut found = BTreeMap::new();
    let mut failed = false;
    let Ok(entries) = fs::read_dir("/sys/class/input") else {
        return (found, true);
    };
    for entry in entries.flatten() {
        let name_str = entry.file_name().to_string_lossy().into_owned();
        if !name_str.starts_with("event") {
            continue;
        }
        let event_dir = entry.path();
        let name_path = event_dir.join("device/name");
        let Ok(name) = fs::read_to_string(&name_path) else {
            continue;
        };
        let Some(kind) = device_kind(&name) else {
            continue;
        };
        match fs::metadata(&event_dir) {
            Ok(meta) => {
                found.insert(
                    format!("/dev/input/{name_str}"),
                    (kind, (meta.dev(), meta.ino())),
                );
            }
            Err(_) => failed = true,
        }
    }
    (found, failed)
}

fn toggle_panel() {
    // Find an active graphical user session in /run/user/<uid>
    let Ok(entries) = fs::read_dir("/run/user") else {
        return;
    };
    for entry in entries.flatten() {
        let uid_str = entry.file_name().to_string_lossy().into_owned();
        let Ok(uid) = uid_str.parse::<u32>() else {
            continue;
        };
        if uid < 1000 {
            continue;
        }
        let runtime_dir = entry.path();
        let has_wayland = fs::read_dir(&runtime_dir).is_ok_and(|mut items| {
            items.any(|item| {
                item.ok()
                    .and_then(|e| e.file_name().into_string().ok())
                    .is_some_and(|n| n.starts_with("wayland-") && !n.ends_with(".lock"))
            })
        });
        if !has_wayland {
            continue;
        }
        let _ = Command::new("/usr/bin/runuser")
            .args([
                "-u",
                &format!("#{uid}"),
                "--",
                "/usr/bin/env",
                &format!("XDG_RUNTIME_DIR=/run/user/{uid}"),
                "/usr/share/omarchy/bin/omarchy-shell",
                "ipc",
                "call",
                "io.github.basko23.asus-power",
                "toggle",
            ])
            .status();
        break;
    }
}

fn cycle_next_mode() {
    if let Some(Err(error)) = modes::run(&["mode-cycle"]) {
        eprintln!("keys: mode-cycle failed: {error}");
    }
}

pub(crate) fn watch() {
    let mut devices: BTreeMap<String, InputDevice> = BTreeMap::new();
    let mut next_scan = Instant::now();
    let mut last_rog = Instant::now() - DEBOUNCE;
    let mut last_fan = Instant::now() - DEBOUNCE;
    let mut pending_fan: Option<(Instant, Option<String>)> = None;
    let event_size = std::mem::size_of::<InputEvent>();

    while !crate::daemon::stopping() {
        let now = Instant::now();
        if now >= next_scan {
            let (found, mut failed) = discover_devices();
            devices.retain(|path, dev| {
                found.get(path).is_some_and(|&(k, id)| k == dev.kind && id == dev.identity)
            });
            for (path, (kind, identity)) in found {
                if let std::collections::btree_map::Entry::Vacant(entry) = devices.entry(path) {
                    match OpenOptions::new()
                        .read(true)
                        .custom_flags(O_NONBLOCK | O_CLOEXEC)
                        .open(entry.key())
                    {
                        Ok(file) => {
                            entry.insert(InputDevice {
                                file,
                                kind,
                                identity,
                                buf: Vec::new(),
                            });
                        }
                        Err(_) => failed = true,
                    }
                }
            }
            next_scan = Instant::now()
                + if !devices.is_empty() && !failed {
                    RESCAN
                } else {
                    RETRY
                };
        }

        if let Some((deadline, ref initial_profile)) = pending_fan
            && Instant::now() >= deadline
        {
            let current_profile = read::<String>(PLATFORM_PROFILE);
            if current_profile == *initial_profile {
                let cfg = load_config();
                if cfg.fan_key == "next" {
                    cycle_next_mode();
                }
            }
            pending_fan = None;
        }

        let timeout_ms = {
            let mut wait = Duration::from_secs(1);
            if let Some((deadline, _)) = pending_fan {
                wait = wait.min(deadline.saturating_duration_since(Instant::now()));
            }
            wait = wait.min(next_scan.saturating_duration_since(Instant::now()));
            wait.as_millis().min(1000) as i32
        };

        if devices.is_empty() {
            std::thread::sleep(Duration::from_millis(timeout_ms.max(100) as u64));
            continue;
        }

        let paths: Vec<String> = devices.keys().cloned().collect();
        let mut pollfds: Vec<PollFd> = paths
            .iter()
            .map(|p| PollFd {
                fd: devices[p].file.as_raw_fd(),
                events: POLLIN,
                revents: 0,
            })
            .collect();

        let ready = unsafe { poll(pollfds.as_mut_ptr(), pollfds.len(), timeout_ms) };
        if crate::daemon::stopping() {
            break;
        }
        if ready <= 0 {
            continue;
        }

        let mut to_remove = Vec::new();
        for (idx, path) in paths.iter().enumerate() {
            if pollfds[idx].revents == 0 {
                continue;
            }
            let Some(dev) = devices.get_mut(path) else {
                continue;
            };
            let mut chunk = [0u8; 24 * 32];
            match dev.file.read(&mut chunk) {
                Ok(0) => {
                    to_remove.push(path.clone());
                    continue;
                }
                Ok(n) => dev.buf.extend_from_slice(&chunk[..n]),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => continue,
                Err(_) => {
                    to_remove.push(path.clone());
                    continue;
                }
            }
            let usable = dev.buf.len() - (dev.buf.len() % event_size);
            let kind = dev.kind;
            for frame in dev.buf[..usable].chunks_exact(event_size) {
                let ev: InputEvent =
                    unsafe { std::ptr::read_unaligned(frame.as_ptr() as *const InputEvent) };
                if ev.event_type != 1 || ev.value != 1 {
                    continue;
                }
                let (rog_code, fan_code) = match kind {
                    DeviceKind::Nkey => (148, 203),
                    DeviceKind::Wmi => (202, 470),
                };
                let now = Instant::now();
                if ev.code == rog_code && now.duration_since(last_rog) >= DEBOUNCE {
                    last_rog = now;
                    match load_config().rog_key.as_str() {
                        "open" => toggle_panel(),
                        "next" => cycle_next_mode(),
                        _ => {}
                    }
                } else if ev.code == fan_code && now.duration_since(last_fan) >= DEBOUNCE {
                    last_fan = now;
                    if load_config().fan_key == "next" {
                        pending_fan = Some((now + FAN_WAIT, read::<String>(PLATFORM_PROFILE)));
                    }
                }
            }
            dev.buf.drain(..usable);
        }
        for path in to_remove {
            devices.remove(&path);
            next_scan = next_scan.min(Instant::now() + RETRY);
        }
    }
}

pub(crate) fn run(args: &[&str]) -> Option<Result<()>> {
    Some(match args {
        ["rog-key", action @ ("open" | "next" | "none")] => {
            let mut cfg = load_config();
            cfg.rog_key = (*action).into();
            save_config(&cfg)
        }
        ["fan-key", action @ ("next" | "none")] => {
            let mut cfg = load_config();
            cfg.fan_key = (*action).into();
            save_config(&cfg)
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_asus_input_devices() {
        assert_eq!(device_kind("Asus Keyboard"), Some(DeviceKind::Nkey));
        assert_eq!(
            device_kind("ASUSTeK Computer Inc. N-KEY Device"),
            Some(DeviceKind::Nkey)
        );
        assert_eq!(device_kind("Asus WMI hotkeys"), Some(DeviceKind::Wmi));
        assert_eq!(device_kind("AT Translated Set 2 keyboard"), None);
    }

    #[test]
    fn input_event_matches_64bit_linux_abi() {
        assert_eq!(std::mem::size_of::<InputEvent>(), 24);
    }
}
