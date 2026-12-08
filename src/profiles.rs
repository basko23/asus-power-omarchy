// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    Result, cpu_temperature, frequency_limits, laptop, policies, read, set_armoury, set_frequency,
    write_value,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

const DIRECTORY: &str = "/var/lib/asus-power-omarchy";
const CONFIG: &str = "/var/lib/asus-power-omarchy/profiles.json";

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct KeyboardProfile {
    pub(crate) name: String,
    pub(crate) effect: String,
    pub(crate) speed: String,
    pub(crate) color1: String,
    pub(crate) color2: Option<String>,
    pub(crate) game: Option<String>,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
struct Settings {
    profiles: BTreeMap<String, Profile>,
    aura: Option<String>,
    aura_profiles: BTreeMap<String, KeyboardProfile>,
    active_aura_profile: Option<String>,
    named: BTreeMap<String, Profile>,
    optimized_gpu: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default)]
struct Profile {
    mhz: Option<u32>,
    boost: Option<bool>,
    governor: Option<String>,
    preference: Option<String>,
    sustained: Option<u32>,
    short: Option<u32>,
    fast: Option<u32>,
    temperature: Option<u32>,
    curves: Vec<laptop::FanCurve>,
}

fn current_key() -> Option<String> {
    let source = if laptop::ac()? { "ac" } else { "battery" };
    let profile = read::<String>(laptop::PLATFORM)?;
    let profile = match profile.as_str() {
        "quiet" | "low-power" => "quiet",
        "balanced" => "balanced",
        "performance" => "performance",
        _ => return None,
    };
    Some(format!("{source}/{profile}"))
}

fn settings() -> Result<Settings> {
    match fs::read_to_string(CONFIG) {
        Ok(data) => serde_json::from_str(&data).map_err(|error| error.to_string()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Settings::default()),
        Err(error) => Err(format!("{CONFIG}: {error}")),
    }
}

fn guard() -> Result<File> {
    fs::create_dir_all(DIRECTORY).map_err(|error| error.to_string())?;
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .mode(0o600)
        .open(format!("{DIRECTORY}/update.lock"))
        .map_err(|error| error.to_string())?;
    file.lock().map_err(|error| error.to_string())?;
    Ok(file)
}

fn update(edit: impl FnOnce(&mut Settings) -> Result<()>) -> Result<()> {
    let _guard = guard()?;
    let mut store = settings()?;
    edit(&mut store)?;
    let staged = format!("{DIRECTORY}/profiles.new");
    let file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .mode(0o644)
        .open(&staged)
        .map_err(|error| error.to_string())?;
    serde_json::to_writer_pretty(&file, &store).map_err(|error| error.to_string())?;
    file.sync_all().map_err(|error| error.to_string())?;
    fs::rename(staged, CONFIG).map_err(|error| error.to_string())
}

pub(crate) fn has_current() -> bool {
    settings()
        .ok()
        .zip(current_key())
        .is_some_and(|(data, key)| data.profiles.contains_key(&key))
}

pub(crate) fn optimized(enabled: bool) -> Result<()> {
    update(|state| {
        state.optimized_gpu = enabled;
        Ok(())
    })
}

pub(crate) fn thermal_target() -> Option<u32> {
    settings().ok()?.profiles.get(&current_key()?)?.temperature
}

pub(crate) fn names() -> Vec<String> {
    settings()
        .map(|settings| settings.named.into_keys().collect())
        .unwrap_or_default()
}

pub(crate) fn aura_profiles() -> Vec<KeyboardProfile> {
    settings()
        .map(|data| data.aura_profiles.into_values().collect())
        .unwrap_or_default()
}

pub(crate) fn active_aura_profile() -> Option<String> {
    settings().ok().and_then(|data| data.active_aura_profile)
}

fn snapshot(
    temperature: Option<u32>,
    sustained: Option<u32>,
    curves: Vec<laptop::FanCurve>,
) -> Profile {
    let setting = |name| crate::armoury_limit(name).map(|limit| limit.current);
    Profile {
        mhz: frequency_limits(&policies()).map(|limit| limit.current / 1000),
        boost: read::<u32>(crate::BOOST).map(|value| value == 1),
        governor: crate::cpu_setting("scaling_governor"),
        preference: crate::cpu_setting("energy_performance_preference"),
        sustained: sustained.or_else(|| setting("ppt_pl1_spl")),
        short: setting("ppt_pl2_sppt"),
        fast: setting("ppt_pl3_fppt"),
        temperature,
        curves,
    }
}

fn save_current() -> Result<()> {
    let key = current_key().ok_or("Cannot determine the current power source and profile.")?;
    let curves = key
        .split_once('/')
        .map(|(_, mode)| laptop::curves(mode))
        .unwrap_or_default();
    update(|data| {
        let active = data.profiles.get(&key);
        let target = active.and_then(|profile| profile.temperature);
        let baseline = target.and_then(|_| active.and_then(|profile| profile.sustained));
        data.profiles
            .insert(key, snapshot(target, baseline, curves));
        Ok(())
    })
}

fn edit_named(action: &str, name: &str) -> Result<()> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 32 || name.chars().any(char::is_control) {
        return Err("Enter a profile name with 1–32 printable characters.".into());
    }
    let key = current_key().ok_or("Cannot determine the current profile.")?;
    update(|data| {
        match action {
            "named-save" => {
                if data.named.len() >= 20 && !data.named.contains_key(name) {
                    return Err("A maximum of 20 named profiles can be saved.".into());
                }
                let active = data.profiles.get(&key);
                let target = active.and_then(|profile| profile.temperature);
                let baseline = target.and_then(|_| active.and_then(|profile| profile.sustained));
                let curves = key
                    .split_once('/')
                    .map(|(_, mode)| laptop::curves(mode))
                    .unwrap_or_default();
                data.named
                    .insert(name.to_owned(), snapshot(target, baseline, curves));
            }
            "named-load" => {
                let profile = data.named.get(name).ok_or("Profile not found.")?.clone();
                data.profiles.insert(key, profile);
            }
            "named-delete" => {
                data.named.remove(name);
            }
            _ => unreachable!(),
        }
        Ok(())
    })
}

fn temperature_limit(value: Option<u32>) -> Result<()> {
    if value.is_some_and(|temp| {
        !(u32::from(crate::safety::CPU_TEMP_MIN)..=u32::from(crate::safety::CPU_TEMP_MAX))
            .contains(&temp)
    }) {
        return Err("Select a temperature target between 75 and 85 °C.".into());
    }
    if crate::armoury_limit("ppt_pl1_spl").is_none() {
        return Err("This laptop does not expose a sustained CPU power limit.".into());
    }
    let key = current_key().ok_or("Cannot determine the current profile.")?;
    update(|data| {
        data.profiles
            .entry(key)
            .or_insert_with(|| snapshot(None, None, Vec::new()))
            .temperature = value;
        Ok(())
    })
}

fn regulate(profile: &Profile, allow_recovery: bool) -> Result<()> {
    let Some(target) = profile.temperature.map(|temp| {
        temp.clamp(
            u32::from(crate::safety::CPU_TEMP_MIN),
            u32::from(crate::safety::CPU_TEMP_MAX),
        )
    }) else {
        return Ok(());
    };
    let Some(limits) = crate::armoury_limit("ppt_pl1_spl") else {
        return Ok(());
    };
    let (Some(baseline), Some(measured)) = (profile.sustained, cpu_temperature()) else {
        return Ok(());
    };
    let baseline = baseline.clamp(limits.min, limits.max);
    let next = if measured > f64::from(target) + 1.0 {
        limits.current.saturating_sub(2).clamp(limits.min, baseline)
    } else if allow_recovery && measured < f64::from(target) - 4.0 {
        limits.current.saturating_add(1).clamp(limits.min, baseline)
    } else {
        return Ok(());
    };
    if next != limits.current {
        set_armoury("ppt_pl1_spl", next)?;
    }
    Ok(())
}

fn log(result: Result<()>) {
    if let Err(error) = result {
        eprintln!("{error}");
    }
}

fn apply(profile: &Profile, key: &str) {
    if let Some((_, mode)) = key.split_once('/') {
        for curve in &profile.curves {
            log(laptop::restore_curve(mode, curve));
        }
    }
    if let Some(governor) = profile.governor.as_deref() {
        log(crate::set_cpu_setting(
            "scaling_governor",
            "scaling_available_governors",
            governor,
        ));
    }
    if let Some(preference) = profile.preference.as_deref() {
        log(crate::set_cpu_setting(
            "energy_performance_preference",
            "energy_performance_available_preferences",
            preference,
        ));
    }
    if let Some(boost) = profile.boost {
        log(write_value(Path::new(crate::BOOST), u32::from(boost)));
    }
    if let Some(frequency) = profile.mhz {
        log(set_frequency(frequency));
    }
    for (name, value) in [
        ("ppt_pl1_spl", profile.sustained),
        ("ppt_pl2_sppt", profile.short),
        ("ppt_pl3_fppt", profile.fast),
    ] {
        if let Some(value) = value {
            log(set_armoury(name, value));
        }
    }
}

fn blend(stops: &[(f64, [u8; 3])], value: f64) -> [u8; 3] {
    if value <= stops[0].0 {
        return stops[0].1;
    }
    for pair in stops.windows(2) {
        let [(low, left), (high, right)] = pair else {
            continue;
        };
        if value < *high {
            let ratio = (value - low) / (high - low);
            return std::array::from_fn(|i| {
                (f64::from(left[i]) + (f64::from(right[i]) - f64::from(left[i])) * ratio).round()
                    as u8
            });
        }
    }
    stops.last().expect("nonempty anchors").1
}

fn aura_color(mode: &str) -> Option<String> {
    const BLUE: [u8; 3] = [0, 140, 255];
    const GREEN: [u8; 3] = [0, 200, 80];
    const AMBER: [u8; 3] = [255, 170, 0];
    const RED: [u8; 3] = [255, 0, 0];
    let color = match mode {
        "temperature" => blend(
            &[(45.0, BLUE), (60.0, GREEN), (75.0, AMBER), (90.0, RED)],
            cpu_temperature()?,
        ),
        "power" => {
            if laptop::ac()? {
                BLUE
            } else {
                AMBER
            }
        }
        "battery" => {
            let percent = laptop::power_supply("Battery")
                .into_iter()
                .find_map(|path| read::<u32>(path.join("capacity")))?;
            blend(
                &[(15.0, RED), (50.0, AMBER), (100.0, GREEN)],
                percent.into(),
            )
        }
        "gpu" => {
            let state = crate::gpu_modes::status();
            match state["target"]
                .as_str()
                .or_else(|| state["mode"].as_str())?
            {
                "eco" => GREEN,
                "standard" => BLUE,
                "ultimate" => RED,
                "smart" => [180, 80, 255],
                _ => AMBER,
            }
        }
        _ => return None,
    };
    Some(format!("{:02x}{:02x}{:02x}", color[0], color[1], color[2]))
}

fn uptime() -> Option<f64> {
    fs::read_to_string("/proc/uptime")
        .ok()?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

fn apply_keyboard_profile(profile: &KeyboardProfile) -> Result<()> {
    if matches!(
        profile.effect.as_str(),
        "temperature" | "battery" | "power" | "gpu"
    ) {
        if let Some(hex) = aura_color(&profile.effect)
            && let Ok(rgb) = crate::aura::parse_hex(&hex)
            && crate::aura::apply_hidraw("static", "normal", rgb, None, 0, false).is_err()
        {
            laptop::run(&["aura", "static", &hex]).transpose()?;
        }
        return Ok(());
    }
    let c1 = match profile.effect.as_str() {
        "rainbow-cycle" | "rainbow-wave" | "rain" => [0, 0, 0],
        _ => crate::aura::parse_hex(&profile.color1)?,
    };
    let c2 = profile
        .color2
        .as_deref()
        .map(crate::aura::parse_hex)
        .transpose()?;
    if crate::aura::apply_hidraw(&profile.effect, &profile.speed, c1, c2, 0, true).is_ok() {
        return Ok(());
    }
    let mut args = vec![
        "aura-effect",
        profile.effect.as_str(),
        profile.speed.as_str(),
        profile.color1.as_str(),
    ];
    if let Some(c2) = profile.color2.as_deref() {
        args.push(c2);
    }
    laptop::run(&args).transpose()?;
    Ok(())
}

fn running_game_profile(store: &Settings) -> Option<&KeyboardProfile> {
    let candidates: Vec<&KeyboardProfile> = store
        .aura_profiles
        .values()
        .filter(|p| p.game.as_deref().is_some_and(|g| !g.is_empty()))
        .collect();
    if candidates.is_empty() {
        return None;
    }
    let entries = fs::read_dir("/proc").ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let pid = name.to_string_lossy();
        if !pid.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let Ok(comm) = fs::read_to_string(entry.path().join("comm")) else {
            continue;
        };
        let comm = comm.trim();
        if let Some(found) = candidates.iter().find(|p| p.game.as_deref() == Some(comm)) {
            return Some(*found);
        }
    }
    None
}

fn watch() -> Result<()> {
    let mut seen = None;
    let mut applied = None;
    let mut settled = Instant::now();
    let mut last_uptime = uptime();
    let mut color = None;
    let mut active_game: Option<String> = None;
    let mut last_profile = None;
    let mut last_recovery = Instant::now();
    let mut last_gpu = Instant::now();
    while !crate::daemon::stopping() {
        let key = current_key();
        let now = uptime();
        let resumed = last_uptime
            .zip(now)
            .is_some_and(|(last, now)| now - last > 12.0);
        last_uptime = now;
        if seen != key || resumed {
            seen = key.clone();
            applied = None;
            last_profile = None;
            settled = Instant::now();
        }
        if resumed {
            color = None;
            active_game = None;
        }
        let store = settings()?;
        let active = if !crate::modes::state_exists() {
            key.as_ref().and_then(|key| store.profiles.get(key))
        } else {
            None
        };
        if settled.elapsed() >= Duration::from_secs(3)
            && (applied != key || last_profile.as_ref() != active)
        {
            if let Some(mode) = active {
                let _guard = guard()?;
                if current_key() == key
                    && settings()?.profiles.get(key.as_deref().unwrap_or_default()) == Some(mode)
                {
                    apply(mode, key.as_deref().unwrap_or_default());
                }
            }
            applied = key;
            last_profile = active.cloned();
        }
        if let Some(mode) =
            active.filter(|mode| last_profile.as_ref() == Some(*mode) && mode.temperature.is_some())
        {
            let _guard = guard()?;
            if current_key() == seen
                && settings()?
                    .profiles
                    .get(seen.as_deref().unwrap_or_default())
                    == Some(mode)
            {
                let recover = last_recovery.elapsed() >= Duration::from_secs(10);
                log(regulate(mode, recover));
                if recover {
                    last_recovery = Instant::now();
                }
            }
        }
        if store.optimized_gpu && last_gpu.elapsed() >= Duration::from_secs(8) {
            let _guard = guard()?;
            if settings()?.optimized_gpu {
                log(laptop::auto_gpu());
            }
            last_gpu = Instant::now();
        }
        let has_game_bindings = store.aura_profiles.values().any(|p| p.game.is_some());
        let game_match = if has_game_bindings {
            running_game_profile(&store).cloned()
        } else {
            None
        };
        if let Some(ref gp) = game_match {
            if active_game.as_deref() != Some(gp.name.as_str()) {
                log(apply_keyboard_profile(gp));
                active_game = Some(gp.name.clone());
                color = None;
            }
        } else {
            if active_game.take().is_some() {
                if let Some(base_name) = store.active_aura_profile.as_deref()
                    && let Some(base_prof) = store.aura_profiles.get(base_name)
                {
                    log(apply_keyboard_profile(base_prof));
                }
                color = None;
            }
            let next = store.aura.as_deref().and_then(aura_color);
            if color != next {
                if let Some(next) = next.as_deref() {
                    let hid_ok = crate::aura::parse_hex(next).is_ok_and(|rgb| {
                        crate::aura::apply_hidraw("static", "normal", rgb, None, 0, false).is_ok()
                    });
                    if !hid_ok {
                        log(laptop::run(&["aura", "static", next]).expect("known Aura command"));
                    }
                }
                color = next;
            }
        }
        let sleep_s = if has_game_bindings || store.aura.is_some() || active.is_some() {
            2
        } else {
            4
        };
        thread::sleep(Duration::from_secs(sleep_s));
    }
    Ok(())
}

pub(crate) fn run(args: &[&str]) -> Option<Result<()>> {
    Some(match args {
        ["profile-save"] => save_current(),
        [
            action @ ("named-save" | "named-load" | "named-delete"),
            name,
        ] => edit_named(action, name),
        ["thermal-target", "off"] => temperature_limit(None),
        ["thermal-target", value] => {
            crate::number(value).and_then(|temp| temperature_limit(Some(temp)))
        }
        ["profile-forget"] => update(|data| {
            let key = current_key().ok_or("Cannot determine the current profile.")?;
            data.profiles.remove(&key);
            Ok(())
        }),
        [
            "aura-auto",
            mode @ ("off" | "temperature" | "power" | "battery" | "gpu"),
        ] => update(|data| {
            data.aura = (*mode != "off").then(|| mode.to_string());
            data.active_aura_profile = None;
            Ok(())
        }),
        ["aura-profile-save", name, effect, speed, color1]
        | ["aura-profile-save", name, effect, speed, color1, _] => {
            let trimmed = name.trim();
            if trimmed.is_empty() || trimmed.chars().count() > 40 {
                return Some(Err("Enter a profile name (1-40 characters).".into()));
            }
            let color2 = args.get(5).map(|s| (*s).to_string());
            update(|data| {
                let existing_game = data
                    .aura_profiles
                    .get(trimmed)
                    .and_then(|p| p.game.clone());
                let profile = KeyboardProfile {
                    name: trimmed.into(),
                    effect: (*effect).into(),
                    speed: (*speed).into(),
                    color1: (*color1).into(),
                    color2,
                    game: existing_game,
                };
                data.aura_profiles.insert(trimmed.into(), profile);
                Ok(())
            })
        }
        ["aura-profile-apply", name] => {
            let trimmed = name.trim();
            let store = settings();
            let found = store.ok().and_then(|s| s.aura_profiles.get(trimmed).cloned());
            match found {
                Some(profile) => {
                    let is_sensor = matches!(
                        profile.effect.as_str(),
                        "temperature" | "battery" | "power" | "gpu"
                    );
                    let res = apply_keyboard_profile(&profile);
                    if res.is_ok() {
                        let _ = update(|data| {
                            data.aura = is_sensor.then(|| profile.effect.clone());
                            data.active_aura_profile = Some(trimmed.into());
                            Ok(())
                        });
                    }
                    res
                }
                None => Err("Unknown keyboard profile.".into()),
            }
        }
        ["aura-profile-delete", name] => update(|data| {
            let trimmed = name.trim();
            data.aura_profiles.remove(trimmed);
            if data.active_aura_profile.as_deref() == Some(trimmed) {
                data.active_aura_profile = None;
            }
            Ok(())
        }),
        ["aura-game-bind", name, proc_name] => update(|data| {
            let trimmed = name.trim();
            let prof = data
                .aura_profiles
                .get_mut(trimmed)
                .ok_or("Unknown keyboard profile.")?;
            let p = proc_name.trim();
            prof.game = (p != "off" && !p.is_empty()).then(|| p.to_string());
            Ok(())
        }),
        ["gpu-auto", value @ ("on" | "off")] => optimized(*value == "on"),
        ["watch"] => crate::daemon::serve(watch),
        _ => return None,
    })
}
