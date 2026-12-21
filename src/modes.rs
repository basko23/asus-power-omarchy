// SPDX-License-Identifier: GPL-3.0-only
// Mode model and application order ported from ASUS Power by Yusuf Yonturk.

use crate::{
    Result, armoury_limit, integration, json, laptop, read, set_armoury, set_cpu_setting,
    write_value,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Duration;

const STATE: &str = "/var/lib/asus-power-omarchy/modes.json";
const BASELINE: &str = "/var/lib/asus-power-omarchy/baseline.json";
const FACTORY_CACHE: &str = "/var/lib/asus-power-omarchy/factory-curves.json";
const GPU_CLOCK_LOCK: &str = "/var/lib/asus-power-omarchy/gpu-clock.lock";
const SAFEGUARD_STATE: &str = "/var/lib/asus-power-omarchy/safeguard.json";
const FAN_CONTROL_STATE: &str = "/var/lib/asus-power-omarchy/fan-control.json";
const BALANCED: u8 = 0;
const TURBO: u8 = 1;
const SILENT: u8 = 2;
const EXTRA_SILENT: u8 = 3;
const FIRST_CUSTOM: u8 = 4;
const EXTRA_SILENT_NAME: &str = "Extra Silent";
const MAX_MODES: u8 = 20;
const DEFAULT_TEMP: u8 = 96;
const FANS: [&str; 3] = ["cpu", "gpu", "mid"];
pub(crate) const PPT: [&str; 5] = [
    "ppt_pl1_spl",
    "ppt_pl2_sppt",
    "ppt_pl3_fppt",
    "ppt_apu_sppt",
    "ppt_platform_sppt",
];
const NV: [&str; 2] = ["nv_dynamic_boost", "nv_temp_target"];

pub(crate) type Curve = [u8; 16];

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Mode {
    pub(crate) base: u8,
    name: String,
    icon: Option<String>,
    fans_apply: bool,
    power_apply: bool,
    fan_cpu: Option<Curve>,
    fan_gpu: Option<Curve>,
    fan_mid: Option<Curve>,
    ppt: BTreeMap<String, u32>,
    ppt_battery: BTreeMap<String, u32>,
    nv: BTreeMap<String, u32>,
    pub(crate) cpu_temp: Option<u8>,
    pub(crate) cpu_temp_floor_w: Option<u32>,
    pub(crate) cpu_boost: Option<String>,
    pub(crate) cpu_governor: Option<String>,
    pub(crate) cpu_freq_mhz: Option<u32>,
    pub(crate) gpu_clock_max: Option<u32>,
    pub(crate) gpu_mode: Option<String>,
    pub(crate) display_refresh: Option<String>,
    pub(crate) display_overdrive: Option<bool>,
    pub(crate) display_abm: Option<u8>,
    pub(crate) pcie_aspm: Option<String>,
}

fn mode_name(value: &str) -> Result<&str> {
    let name = value.trim();
    if name.is_empty() || name.chars().count() > 40 || name.chars().any(char::is_control) {
        return Err("Enter a mode name with 1–40 printable characters.".into());
    }
    Ok(name)
}

fn require_custom(id: u8) -> Result<()> {
    if id < FIRST_CUSTOM {
        return Err("Built-in modes are read-only. Add a named copy to customize one.".into());
    }
    Ok(())
}

impl Mode {
    fn new(base: u8, name: &str) -> Self {
        Self {
            base,
            name: name.into(),
            ..Self::default()
        }
    }

    fn validate(&mut self, base: u8) -> Result<()> {
        self.base = base;
        self.name = mode_name(&self.name)?.into();
        if let Some(ref icon) = self.icon {
            let trimmed = icon.trim();
            if trimmed.is_empty() {
                self.icon = None;
            } else if trimmed.chars().count() > 4 || trimmed.chars().any(char::is_control) {
                return Err("Invalid mode icon.".into());
            } else {
                self.icon = Some(trimmed.into());
            }
        }
        if self.cpu_temp == Some(DEFAULT_TEMP) {
            self.cpu_temp = None;
        }
        if self.cpu_temp.is_some_and(|temp| {
            !(crate::safety::CPU_TEMP_MIN..=crate::safety::CPU_TEMP_MAX).contains(&temp)
        }) {
            return Err(format!(
                "CPU target must be {}–{} °C.",
                crate::safety::CPU_TEMP_MIN,
                crate::safety::CPU_TEMP_MAX
            ));
        }
        if let Some(floor) = self.cpu_temp_floor_w {
            armoury_limit(PPT[0])
                .ok_or("The CPU power floor is unavailable.")?
                .check(floor)?;
        }
        if self.cpu_boost.as_deref().is_some_and(|value| {
            !matches!(
                value,
                "default" | "disabled" | "efficient" | "balanced" | "aggressive" | "max"
            )
        }) || self
            .cpu_governor
            .as_deref()
            .is_some_and(|value| !matches!(value, "default" | "powersave" | "performance"))
        {
            return Err("Invalid CPU policy.".into());
        }
        if self.ppt.keys().any(|key| !PPT.contains(&key.as_str()))
            || self.ppt_battery.keys().any(|key| !PPT.contains(&key.as_str()))
            || self.nv.keys().any(|key| !NV.contains(&key.as_str()))
        {
            return Err("Unknown mode power attribute.".into());
        }
        for (name, value) in self.ppt.iter().chain(&self.ppt_battery).chain(&self.nv) {
            armoury_limit(name)
                .ok_or_else(|| format!("{name}: firmware has no factory limit."))?
                .check(*value)?;
        }
        if self.cpu_freq_mhz.is_some_and(|mhz| !(400..=8000).contains(&mhz)) {
            return Err("Invalid CPU frequency ceiling.".into());
        }
        if self.gpu_clock_max.is_some_and(|mhz| !(crate::safety::GPU_CLOCK_MIN..=3500).contains(&mhz)) {
            return Err("Invalid GPU graphics clock limit.".into());
        }
        if self.gpu_mode.as_deref().is_some_and(|m| !matches!(m, "eco" | "standard" | "optimized" | "smart")) {
            return Err("Invalid mode GPU setting.".into());
        }
        if self.display_refresh.as_deref().is_some_and(|r| !matches!(r, "low" | "high" | "auto")) {
            return Err("Invalid mode display refresh setting.".into());
        }
        if self.display_abm.is_some_and(|level| level > 4) {
            return Err("Adaptive Backlight level must be 0–4.".into());
        }
        if self.pcie_aspm.as_deref().is_some_and(|p| {
            !matches!(p, "default" | "performance" | "powersave" | "powersupersave")
        }) {
            return Err("Invalid PCIe ASPM policy.".into());
        }
        for curve in [&mut self.fan_cpu, &mut self.fan_gpu, &mut self.fan_mid]
            .into_iter()
            .flatten()
        {
            *curve = fix_curve(*curve);
        }
        Ok(())
    }

    fn hardware_matches(&self, other: &Self) -> bool {
        let mut comparable = self.clone();
        comparable.name.clone_from(&other.name);
        comparable.icon.clone_from(&other.icon);
        comparable.cpu_temp = other.cpu_temp;
        comparable.cpu_temp_floor_w = other.cpu_temp_floor_w;
        &comparable == other
    }

    fn controls_match(&self, other: &Self) -> bool {
        self.cpu_temp == other.cpu_temp
            && self.cpu_temp_floor_w == other.cpu_temp_floor_w
            && self.hardware_matches(other)
    }

    pub(crate) fn power(&self) -> impl Iterator<Item = (&str, u32)> {
        let on_battery = laptop::ac() == Some(false);
        self.ppt
            .iter()
            .map(move |(name, &value)| {
                let chosen = if on_battery {
                    self.ppt_battery.get(name).copied().unwrap_or(value)
                } else {
                    value
                };
                (name.as_str(), chosen)
            })
            .chain(
                self.ppt_battery
                    .iter()
                    .filter(move |(name, _)| on_battery && !self.ppt.contains_key(name.as_str()))
                    .map(|(name, &value)| (name.as_str(), value)),
            )
            .chain(self.nv.iter().map(|(name, &value)| (name.as_str(), value)))
            .filter(|(name, _)| self.power_apply || *name == "nv_temp_target")
    }

    fn curve(&self, fan: &str) -> Option<Curve> {
        match fan {
            "cpu" => self.fan_cpu,
            "gpu" => self.fan_gpu,
            "mid" => self.fan_mid,
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Modes {
    pub(crate) mode: u8,
    pub(crate) mode_ac: u8,
    pub(crate) mode_battery: u8,
    pub(crate) modes: BTreeMap<u8, Mode>,
}

fn extra_silent_mode() -> Mode {
    Mode {
        base: SILENT,
        name: EXTRA_SILENT_NAME.into(),
        icon: Some("󰖔".into()),
        fans_apply: false,
        power_apply: false,
        cpu_boost: Some("balanced".into()),
        cpu_governor: Some("powersave".into()),
        gpu_mode: Some("eco".into()),
        display_refresh: Some("low".into()),
        display_overdrive: Some(false),
        display_abm: Some(2),
        ..Mode::default()
    }
}

impl Default for Modes {
    fn default() -> Self {
        Self {
            mode: BALANCED,
            mode_ac: TURBO,
            mode_battery: SILENT,
            modes: [
                (EXTRA_SILENT, extra_silent_mode()),
                (SILENT, Mode::new(SILENT, "Silent")),
                (BALANCED, Mode::new(BALANCED, "Balanced")),
                (TURBO, Mode::new(TURBO, "Turbo")),
            ]
            .into(),
        }
    }
}

impl Modes {
    fn get(&self, id: u8) -> Result<&Mode> {
        self.modes
            .get(&id)
            .ok_or_else(|| format!("No such mode: {id}"))
    }

    fn unique_name(&self, name: &str, except: Option<u8>) -> Result<String> {
        let name = mode_name(name)?;
        let folded = name.to_lowercase();
        if self
            .modes
            .iter()
            .any(|(id, mode)| Some(*id) != except && mode.name.to_lowercase() == folded)
        {
            return Err("A mode with this name already exists.".into());
        }
        Ok(name.into())
    }

    fn free_slot(&self) -> Option<u8> {
        (FIRST_CUSTOM..MAX_MODES).find(|id| !self.modes.contains_key(id))
    }

    fn add(&mut self, source: u8, name: &str) -> Result<u8> {
        let template = self.get(source)?.clone();
        let name = self.unique_name(name, None)?;
        let id = self.free_slot().ok_or("At most 16 custom modes.")?;
        self.modes.insert(id, Mode { name, ..template });
        Ok(id)
    }

    fn restore_presets(&mut self) -> Result<()> {
        for (id, preset) in Self::default().modes {
            let Some(mut old) = self.modes.insert(id, preset.clone()) else {
                continue;
            };
            if old == preset || (id == EXTRA_SILENT && old.name.eq_ignore_ascii_case(EXTRA_SILENT_NAME)) {
                continue;
            }
            // Older versions let users edit built-ins, including when every custom slot was full.
            let slot = (FIRST_CUSTOM..=u8::MAX)
                .find(|slot| !self.modes.contains_key(slot))
                .ok_or("No room to preserve the previous built-in settings.")?;
            old.name = (0..=self.modes.len())
                .map(|suffix| match suffix {
                    0 => format!("{} (previous)", preset.name),
                    _ => format!("{} (previous {})", preset.name, suffix + 1),
                })
                .find_map(|name| self.unique_name(&name, None).ok())
                .ok_or("Could not name the mode with the previous built-in settings.")?;
            old.base = preset.base;
            self.modes.insert(slot, old);
            for active in [&mut self.mode, &mut self.mode_ac, &mut self.mode_battery] {
                if *active == id {
                    *active = slot;
                }
            }
        }
        Ok(())
    }

    fn remove(&mut self, id: u8) -> Result<()> {
        require_custom(id)?;
        self.get(id)?;
        self.modes.remove(&id);
        for mode in [&mut self.mode, &mut self.mode_ac, &mut self.mode_battery] {
            if *mode == id {
                *mode = BALANCED;
            }
        }
        Ok(())
    }

    fn ordered(&self) -> Vec<u8> {
        [EXTRA_SILENT, SILENT, BALANCED, TURBO]
            .into_iter()
            .chain(self.modes.keys().copied().filter(|id| *id >= FIRST_CUSTOM))
            .collect()
    }

    pub(crate) fn source(&self, ac: bool) -> u8 {
        if ac { self.mode_ac } else { self.mode_battery }
    }

    fn assign(
        &mut self,
        id: u8,
        source_ac: bool,
        current_ac: bool,
        apply_active: impl FnOnce(&Mode) -> Result<()>,
    ) -> Result<()> {
        let mode = self.get(id)?;
        if source_ac == current_ac {
            apply_active(mode)?;
            self.mode = id;
        }
        if source_ac {
            self.mode_ac = id;
        } else {
            self.mode_battery = id;
        }
        Ok(())
    }

    fn select(&mut self, id: u8, ac: bool) -> Result<()> {
        self.get(id)?;
        self.mode = id;
        if ac {
            self.mode_ac = id;
        } else {
            self.mode_battery = id;
        }
        Ok(())
    }
}

fn current_base() -> u8 {
    match laptop::platform_profile().as_deref() {
        Some("quiet" | "low-power") => SILENT,
        Some("performance") => TURBO,
        _ => BALANCED,
    }
}

pub(crate) fn profile(base: u8) -> &'static str {
    match base {
        SILENT => "quiet",
        TURBO => "performance",
        _ => "balanced",
    }
}

fn mode_for_profile(profile: &str) -> Option<u8> {
    match profile {
        "power-saver" => Some(SILENT),
        "balanced" => Some(BALANCED),
        "performance" => Some(TURBO),
        _ => None,
    }
}

fn initial() -> Modes {
    let mut db = Modes::default();
    let base = current_base();
    db.mode = base;
    let on_ac = laptop::ac().unwrap_or(true);
    db.mode_ac = laptop::remembered_profile("ac")
        .as_deref()
        .and_then(mode_for_profile)
        .unwrap_or(if on_ac { base } else { db.mode_ac });
    db.mode_battery = laptop::remembered_profile("battery")
        .as_deref()
        .and_then(mode_for_profile)
        .unwrap_or(if on_ac { db.mode_battery } else { base });
    db
}

pub(crate) fn state_exists() -> bool {
    Path::new(STATE).exists()
}

pub(crate) fn load() -> Result<Option<Modes>> {
    match fs::read(STATE) {
        Ok(data) => {
            let mut db: Modes = serde_json::from_slice(&data).map_err(|error| error.to_string())?;
            db.restore_presets()?;
            Ok(Some(db))
        }
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("{STATE}: {error}")),
    }
}

pub(crate) fn lock() -> Result<File> {
    let dir = Path::new(STATE).parent().expect("fixed path");
    fs::create_dir_all(dir).map_err(|error| error.to_string())?;
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join("mode.lock"))
        .map_err(|error| error.to_string())?;
    file.lock().map_err(|error| error.to_string())?;
    Ok(file)
}

pub(crate) fn save(db: &Modes) -> Result<()> {
    integration::atomic(
        Path::new(STATE),
        &serde_json::to_vec_pretty(db).map_err(|error| error.to_string())?,
    )
}

fn edit<T>(update: impl FnOnce(&mut Modes) -> Result<T>) -> Result<T> {
    let _guard = lock()?;
    let mut db = load()?.unwrap_or_else(initial);
    let response = update(&mut db)?;
    save(&db)?;
    Ok(response)
}

fn summary(db: &Modes) -> serde_json::Value {
    let modes = db.ordered().into_iter().filter_map(|id| {
        let mode = db.modes.get(&id)?;
        Some(serde_json::json!({ "id": id, "name": mode.name, "icon": mode.icon, "base": mode.base, "builtin": id < FIRST_CUSTOM, "display_refresh": mode.display_refresh }))
    }).collect::<Vec<_>>();
    serde_json::json!({ "mode": db.mode, "modes": modes, "mode_ac": db.mode_ac,
        "mode_battery": db.mode_battery })
}

pub(crate) fn status() -> Result<serde_json::Value> {
    Ok(summary(&load()?.unwrap_or_else(initial)))
}

pub(crate) fn fix_curve(curve: Curve) -> Curve {
    crate::safety::guarded_curve(curve)
}

fn factory(base: u8, fan: &str) -> Curve {
    // The fallback curves in ASUS Power's asus-power/fans.py (clamped to 95 °C grid ceiling).
    match (base, fan) {
        (TURBO, "gpu") => [
            30, 63, 68, 72, 76, 80, 84, 95, 22, 31, 38, 45, 57, 71, 85, 95,
        ],
        (TURBO, _) => [
            30, 63, 68, 72, 76, 80, 84, 95, 17, 26, 34, 41, 52, 67, 81, 90,
        ],
        (SILENT, "gpu") => [30, 49, 59, 66, 71, 80, 90, 95, 0, 0, 4, 17, 27, 35, 40, 45],
        (SILENT, _) => [30, 49, 59, 66, 71, 80, 90, 95, 0, 0, 3, 12, 20, 28, 34, 41],
        (_, "gpu") => [
            58, 61, 64, 68, 72, 77, 81, 95, 12, 22, 29, 31, 38, 45, 52, 74,
        ],
        (_, _) => [
            58, 61, 64, 68, 72, 77, 81, 95, 8, 17, 22, 26, 34, 41, 48, 69,
        ],
    }
}

fn read_hwmon_curve(hwmon: &Path, index: usize) -> Option<Curve> {
    let mut curve = [0; 16];
    for p in 1..=8 {
        curve[p - 1] = read(hwmon.join(format!("pwm{index}_auto_point{p}_temp")))?;
        let pwm: u16 = read(hwmon.join(format!("pwm{index}_auto_point{p}_pwm")))?;
        curve[p + 7] = ((pwm.min(255) * 100 + 127) / 255) as u8;
    }
    Some(curve)
}

fn is_purge_flat_curve(curve: &Curve) -> bool {
    curve[8..16].iter().all(|&duty| duty == 100)
}

fn load_factory_cache() -> BTreeMap<String, BTreeMap<String, Curve>> {
    let mut cache: BTreeMap<String, BTreeMap<String, Curve>> = fs::read(FACTORY_CACHE)
        .ok()
        .and_then(|data| serde_json::from_slice(&data).ok())
        .unwrap_or_default();
    for map in cache.values_mut() {
        map.retain(|_, curve| !is_purge_flat_curve(curve));
    }
    cache
}

fn cache_firmware_curves(base: u8) {
    let Some(hwmon) = fan_hwmon() else {
        return;
    };
    let mut cache = load_factory_cache();
    let entry = cache.entry(base.to_string()).or_default();
    let mut updated = false;
    for (idx, fan) in FANS.iter().enumerate() {
        let index = idx + 1;
        let enable_path = hwmon.join(format!("pwm{index}_enable"));
        if read::<u32>(&enable_path) == Some(2)
            && let Some(curve) = read_hwmon_curve(&hwmon, index)
            && !is_purge_flat_curve(&curve)
            && entry.get(*fan) != Some(&curve)
        {
            entry.insert((*fan).to_owned(), curve);
            updated = true;
        }
    }
    if updated && let Ok(bytes) = serde_json::to_vec_pretty(&cache) {
        let _ = integration::atomic(Path::new(FACTORY_CACHE), &bytes);
    }
}

fn cached_or_factory(base: u8, fan: &str) -> Curve {
    if current_base() == base
        && let Some(hwmon) = fan_hwmon()
        && let Some(idx) = FANS.iter().position(|&v| v == fan)
        && read::<u32>(hwmon.join(format!("pwm{}_enable", idx + 1))) == Some(2)
        && let Some(curve) = read_hwmon_curve(&hwmon, idx + 1)
        && !is_purge_flat_curve(&curve)
    {
        return curve;
    }
    load_factory_cache()
        .get(&base.to_string())
        .and_then(|m| m.get(fan).copied())
        .unwrap_or_else(|| factory(base, fan))
}

fn spread_duplicate_temps(mut curve: Curve) -> Curve {
    // ASUS BIOS firmware curves often pad the final 2–3 points at the same plateau
    // temperature (e.g. [55, 62, 66, 70, 74, 78, 78, 78]). Spread duplicate tail
    // temperatures evenly up to 95 °C while preserving exact duties so all 8 points
    // are distinct and draggable on the 20..95 °C grid.
    let top = crate::safety::FAN_FULL_TEMP;
    let last_temp = curve[7].min(top);
    let mut run_start = 7;
    while run_start > 0 && curve[run_start - 1] == last_temp {
        run_start -= 1;
    }
    let tail_steps = 7 - run_start;
    if tail_steps > 0 && top > last_temp {
        let span = u16::from(top - last_temp);
        for offset in 1..=tail_steps {
            curve[run_start + offset] =
                last_temp + ((span * offset as u16 + (tail_steps as u16) / 2) / tail_steps as u16) as u8;
        }
    }
    // Ensure strictly ascending temperatures across all 8 points (min 1 °C apart).
    for i in 1..8 {
        if curve[i] <= curve[i - 1] {
            curve[i] = curve[i - 1].saturating_add(1).min(top);
        }
    }
    for i in (0..7).rev() {
        if curve[i] >= curve[i + 1] {
            curve[i] = curve[i + 1]
                .saturating_sub(1)
                .max(crate::safety::FAN_TEMP_MIN);
        }
    }
    curve
}

fn mode_detail(db: &Modes, id: u8) -> Result<serde_json::Value> {
    let mode = db.get(id)?;
    let fan_curves = FANS
        .into_iter()
        .map(|fan| {
            let curve = if let Some(custom) = mode.curve(fan) {
                spread_duplicate_temps(fix_curve(custom))
            } else {
                let stock = spread_duplicate_temps(cached_or_factory(mode.base, fan));
                if mode.fans_apply {
                    fix_curve(stock)
                } else {
                    stock
                }
            };
            (fan, curve)
        })
        .collect::<BTreeMap<_, _>>();
    let attrs = PPT
        .into_iter()
        .chain(NV)
        .filter_map(|attr| armoury_limit(attr).map(|limit| (attr, limit)))
        .collect::<BTreeMap<_, _>>();
    let thresholds = crate::hardware_thermal_thresholds(None);
    Ok(
        serde_json::json!({"id":id, "mode":mode, "curves":fan_curves,"attrs":attrs,
        "safety": {"cpu_temp_min":crate::safety::CPU_TEMP_MIN, "cpu_temp_max":crate::safety::CPU_TEMP_MAX,
            "fan_temp_min":crate::safety::FAN_TEMP_MIN, "fan_full_temp":crate::safety::FAN_FULL_TEMP,
            "fan_min_duty":crate::safety::FAN_MIN_DUTY, "fan_ramp_start":crate::safety::FAN_RAMP_START,
            "cpu_crit_temp":thresholds.cpu_crit, "cpu_trigger_temp":thresholds.cpu_trigger,
            "cpu_release_temp":thresholds.cpu_release, "cpu_temp_source":thresholds.cpu_source,
            "gpu_crit_temp":thresholds.gpu_crit, "gpu_trigger_temp":thresholds.gpu_trigger,
            "gpu_release_temp":thresholds.gpu_release, "gpu_temp_source":thresholds.gpu_source}}),
    )
}

pub(crate) fn boost(mode: &Mode) -> bool {
    mode.cpu_boost.as_deref() != Some("disabled")
}

pub(crate) fn epp(mode: &Mode) -> &'static str {
    match mode.cpu_boost.as_deref() {
        Some("disabled" | "efficient") => "power",
        Some("balanced") => "balance_power",
        Some("aggressive") => "balance_performance",
        Some("max") => "performance",
        _ => match mode.base {
            SILENT => "power",
            TURBO => "performance",
            _ => "balance_power",
        },
    }
}

pub(crate) fn policy(governor: &str, boost: bool, epp: &str) -> Result<()> {
    let governors = crate::cpu_options("scaling_available_governors");
    let governor = if governor == "default" {
        ["schedutil", "powersave"]
            .into_iter()
            .find(|candidate| governors.iter().any(|value| value == candidate))
    } else {
        Some(governor)
    };
    if let Some(governor) = governor {
        set_cpu_setting("scaling_governor", "scaling_available_governors", governor)?;
    }
    if Path::new(crate::BOOST).exists() {
        let boost_val = u32::from(boost);
        let changed = crate::read::<u32>(crate::BOOST) != Some(boost_val);
        write_value(Path::new(crate::BOOST), boost_val)?;
        if changed {
            // Allow amd_pstate_epp to propagate boost limits across all CPU policies.
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    if governor != Some("performance") {
        let available = crate::cpu_options("energy_performance_available_preferences");
        if let Some(epp) = [
            epp,
            "balance_power",
            "balance_performance",
            "default",
            "performance",
            "power",
        ]
        .into_iter()
        .find(|candidate| available.iter().any(|value| value == candidate))
        {
            set_cpu_setting(
                "energy_performance_preference",
                "energy_performance_available_preferences",
                epp,
            )?;
        }
    }
    Ok(())
}

fn find_hwmon_in(root: &Path, target: &str) -> Result<Option<PathBuf>> {
    let entries = fs::read_dir(root)
        .map_err(|error| format!("Could not read {}: {error}", root.display()))?;
    for entry in entries {
        let entry = entry
            .map_err(|error| format!("Could not inspect {}: {error}", root.display()))?;
        let path = entry.path();
        if read::<String>(path.join("name")).as_deref() == Some(target) {
            return Ok(Some(path));
        }
    }
    Ok(None)
}

fn asus_hwmon_strict() -> Result<Option<PathBuf>> {
    find_hwmon_in(Path::new("/sys/class/hwmon"), "asus")
}

fn fan_hwmon_strict() -> Result<Option<PathBuf>> {
    find_hwmon_in(Path::new("/sys/class/hwmon"), "asus_custom_fan_curve")
}

fn fan_hwmon() -> Option<PathBuf> {
    fan_hwmon_strict().ok().flatten()
}

fn current_factory(fan: &str) -> Option<Curve> {
    let hwmon = fan_hwmon()?;
    let index = FANS.iter().position(|&value| value == fan)? + 1;
    let mut curve = [0; 16];
    fs::write(hwmon.join(format!("pwm{index}_enable")), b"3\n").ok()?;
    for p in 1..=8 {
        curve[p - 1] = read(hwmon.join(format!("pwm{index}_auto_point{p}_temp")))?;
        let pwm: u16 = read(hwmon.join(format!("pwm{index}_auto_point{p}_pwm")))?;
        curve[p + 7] = ((pwm.min(255) * 100 + 127) / 255) as u8;
    }
    Some(curve)
}

fn effective_curve(curve: Curve, daemon_supervised: bool) -> Curve {
    if daemon_supervised {
        fix_curve(curve)
    } else {
        crate::safety::guarded_curve_standalone(curve)
    }
}

fn write_fan_curve_points_only(hwmon: &Path, index: usize, curve: Curve) -> Result<()> {
    for point in 0..8 {
        write_value(
            &hwmon.join(format!("pwm{index}_auto_point{}_temp", point + 1)),
            u32::from(curve[point]),
        )?;
        let pwm = (u32::from(curve[point + 8]) * 255).div_ceil(100);
        write_value(
            &hwmon.join(format!("pwm{index}_auto_point{}_pwm", point + 1)),
            pwm,
        )?;
    }
    Ok(())
}

fn write_fan_points(hwmon: &Path, index: usize, curve: Curve, daemon_supervised: bool) -> Result<()> {
    let curve = effective_curve(curve, daemon_supervised);
    // Keep firmware in control until the complete, validated curve is present.
    write_value(&hwmon.join(format!("pwm{index}_enable")), 2)?;
    write_fan_curve_points_only(hwmon, index, curve)
}

fn write_fans(curves: [Option<Curve>; 3]) -> Result<()> {
    if curves.iter().all(Option::is_none) {
        return handoff_fans_to_firmware_required(false, false);
    }
    let mut tracked = load_fan_control_state();
    let active_tracking = tracked.is_active() || load_safeguard_record().is_some();
    let Some(hwmon) = fan_hwmon_strict()? else {
        if active_tracking {
            return Err("Custom fan curve hwmon interface is unavailable.".into());
        }
        return Ok(());
    };
    for &ch in &tracked.curve_channels {
        if !hwmon.join(format!("pwm{ch}_enable")).exists() {
            return Err(format!("fan_hwmon pwm{ch}_enable is unavailable"));
        }
    }
    let supervised = crate::daemon::active();
    let mut curve_channels = Vec::new();
    // Write all fan curves first while firmware control (2) is active, then enable
    // custom curves (1) together so resetting pwm2_enable=2 cannot clear pwm1_enable=1.
    for (idx, curve) in curves.iter().enumerate() {
        let index = idx + 1;
        let enable = hwmon.join(format!("pwm{index}_enable"));
        if !enable.exists() {
            continue;
        }
        if let Some(curve) = curve {
            curve_channels.push(index);
            write_fan_points(&hwmon, index, *curve, supervised)?;
        }
    }
    if curve_channels.is_empty() && active_tracking {
        return Err("No custom fan curve channel is available.".into());
    }
    if !curve_channels.is_empty() {
        record_fan_control_channels(&curve_channels, &[]);
        tracked = load_fan_control_state();
    }
    for (idx, curve) in curves.iter().enumerate() {
        let index = idx + 1;
        let enable = hwmon.join(format!("pwm{index}_enable"));
        if !enable.exists() {
            continue;
        }
        if curve.is_some() {
            write_value(&enable, 1)?;
            if read::<u32>(&enable) != Some(1) {
                return Err(format!("fan_hwmon pwm{index}_enable did not confirm 1"));
            }
        } else if tracked.curve_channels.contains(&index) || read::<u32>(&enable) != Some(2) {
            // Reload factory curve points (3) best-effort before returning to
            // firmware auto (2), and always issue the firmware reset write for
            // tracked channels rather than trusting cached pwm_enable == 2.
            let _ = fs::write(&enable, b"3\n");
            write_value(&enable, 2)?;
            if read::<u32>(&enable) != Some(2) {
                return Err(format!("fan_hwmon pwm{index}_enable did not confirm 2"));
            }
            tracked.curve_channels.retain(|&ch| ch != index);
            let _ = save_fan_control_state_at(Path::new(FAN_CONTROL_STATE), &tracked);
        }
    }
    Ok(())
}

fn requires_fans_board() -> bool {
    read::<String>("/sys/class/dmi/id/board_name").is_some_and(|board| {
        [
            "GA402X", "GU604", "G513", "G713R", "G713P", "GU605", "GA605", "G634J", "G834J",
            "G614J", "G814J", "FX507V", "FX507Z", "FX608", "FA608P", "G614F", "G614R", "G733",
            "H7606",
        ]
        .iter()
        .any(|part| board.contains(part))
    })
}

fn uses_custom_fans(mode: &Mode) -> bool {
    let thermal_enabled = mode.cpu_temp.is_some_and(|temp| temp < DEFAULT_TEMP);
    mode.fans_apply || (requires_fans_board() && (mode.power_apply || thermal_enabled))
}

fn mode_fan_curves(mode: &Mode) -> [Option<Curve>; 3] {
    let active = uses_custom_fans(mode);
    FANS.map(|fan| {
        if active {
            Some(fix_curve(
                mode.curve(fan).unwrap_or_else(|| factory(mode.base, fan)),
            ))
        } else {
            None
        }
    })
}

/// Only low-ceiling custom curves (< 100% at the hottest point) need active
/// daemon supervision; curves that already reach 100% or BIOS-controlled modes
/// require no background intervention.
fn needs_fan_safeguard(mode: &Mode) -> bool {
    if !uses_custom_fans(mode) {
        return false;
    }
    mode_fan_curves(mode)
        .into_iter()
        .flatten()
        .any(|curve| curve[15] < 100)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
struct SafeguardRecord {
    cpu_triggered: bool,
    gpu_triggered: bool,
    #[serde(default)]
    override_pending: bool,
    #[serde(default)]
    engaged: bool,
}

fn load_safeguard_record_at(path: &Path) -> Option<SafeguardRecord> {
    match fs::read(path) {
        Ok(data) => match serde_json::from_slice::<SafeguardRecord>(&data) {
            Ok(rec)
                if rec.cpu_triggered
                    || rec.gpu_triggered
                    || rec.override_pending
                    || rec.engaged =>
            {
                Some(rec)
            }
            Ok(_) => None,
            Err(_) => Some(SafeguardRecord {
                cpu_triggered: false,
                gpu_triggered: false,
                override_pending: true,
                engaged: false,
            }),
        },
        Err(error) if error.kind() == ErrorKind::NotFound => None,
        Err(_) => Some(SafeguardRecord {
            cpu_triggered: false,
            gpu_triggered: false,
            override_pending: true,
            engaged: false,
        }),
    }
}

fn load_safeguard_record() -> Option<SafeguardRecord> {
    load_safeguard_record_at(Path::new(SAFEGUARD_STATE))
}

fn save_safeguard_record_at(path: &Path, record: SafeguardRecord) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let bytes = serde_json::to_vec(&record).map_err(|error| error.to_string())?;
    integration::atomic(path, &bytes)
}

fn save_safeguard_record(record: SafeguardRecord) {
    if let Err(error) = save_safeguard_record_at(Path::new(SAFEGUARD_STATE), record) {
        eprintln!("ASUS Power safeguard: could not persist recovery state: {error}");
    }
}

fn clear_safeguard_record_at(path: &Path) {
    let _ = fs::remove_file(path);
}

fn clear_safeguard_record() {
    clear_safeguard_record_at(Path::new(SAFEGUARD_STATE));
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
struct FanControlState {
    #[serde(default)]
    curve_channels: Vec<usize>,
    #[serde(default)]
    direct_channels: Vec<usize>,
    #[serde(skip)]
    corrupted: bool,
}

impl FanControlState {
    fn is_active(&self) -> bool {
        self.corrupted || !self.curve_channels.is_empty() || !self.direct_channels.is_empty()
    }
}

fn load_fan_control_state_at(path: &Path) -> FanControlState {
    match fs::read(path) {
        Ok(data) => serde_json::from_slice::<FanControlState>(&data).unwrap_or(FanControlState {
            corrupted: true,
            ..FanControlState::default()
        }),
        Err(error) if error.kind() == ErrorKind::NotFound => FanControlState::default(),
        Err(_) => FanControlState {
            corrupted: true,
            ..FanControlState::default()
        },
    }
}

fn load_fan_control_state() -> FanControlState {
    load_fan_control_state_at(Path::new(FAN_CONTROL_STATE))
}

fn save_fan_control_state_at(path: &Path, state: &FanControlState) -> Result<()> {
    if !state.is_active() {
        let _ = fs::remove_file(path);
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let bytes = serde_json::to_vec(state).map_err(|error| error.to_string())?;
    integration::atomic(path, &bytes)
}

fn record_fan_control_channels(curve_channels: &[usize], direct_channels: &[usize]) {
    let path = Path::new(FAN_CONTROL_STATE);
    let mut state = load_fan_control_state_at(path);
    for &ch in curve_channels {
        if !state.curve_channels.contains(&ch) {
            state.curve_channels.push(ch);
        }
    }
    for &ch in direct_channels {
        if !state.direct_channels.contains(&ch) {
            state.direct_channels.push(ch);
        }
    }
    state.curve_channels.sort_unstable();
    state.direct_channels.sort_unstable();
    if let Err(error) = save_fan_control_state_at(path, &state) {
        eprintln!("ASUS Power safeguard: could not persist fan control state: {error}");
    }
}

fn clear_direct_fan_control_channels() {
    let path = Path::new(FAN_CONTROL_STATE);
    let mut state = load_fan_control_state_at(path);
    if !state.direct_channels.is_empty() {
        state.direct_channels.clear();
        let _ = save_fan_control_state_at(path, &state);
    }
}

fn clear_fan_control_state() {
    let _ = fs::remove_file(FAN_CONTROL_STATE);
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct HandoffRequirements {
    require_curve: bool,
    require_direct: bool,
    require_any: bool,
    curve_channels: Vec<usize>,
    direct_channels: Vec<usize>,
}

fn current_handoff_requirements(
    extra_require_curve: bool,
    extra_require_direct: bool,
) -> HandoffRequirements {
    let fc = load_fan_control_state();
    let has_safeguard = load_safeguard_record().is_some();
    let mode_uses_custom = load()
        .ok()
        .flatten()
        .and_then(|db| db.get(db.mode).ok().cloned())
        .is_some_and(|mode| uses_custom_fans(&mode));
    let require_curve =
        extra_require_curve || fc.corrupted || !fc.curve_channels.is_empty() || mode_uses_custom;
    let require_direct = extra_require_direct || !fc.direct_channels.is_empty();
    let require_any = has_safeguard || fc.corrupted || require_curve || require_direct;
    HandoffRequirements {
        require_curve,
        require_direct,
        require_any,
        curve_channels: fc.curve_channels,
        direct_channels: fc.direct_channels,
    }
}

pub(crate) fn persist_recovery_state_if_needed() {
    let existing = load_safeguard_record();
    let fc_active = load_fan_control_state().is_active();
    let active_custom = load()
        .ok()
        .flatten()
        .and_then(|db| db.get(db.mode).ok().cloned())
        .is_some_and(|mode| needs_fan_safeguard(&mode));
    if existing.is_some() || fc_active || active_custom {
        let mut record = existing.unwrap_or_default();
        record.override_pending = true;
        record.engaged = false;
        save_safeguard_record(record);
    }
}

pub(crate) fn enforce_safe_cooling() {
    if let Err(error) = apply_full_cooling_override() {
        eprintln!("ASUS Power safeguard: safe cooling fallback did not confirm all channels: {error}");
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct CoolingRequirements {
    require_curve: bool,
    require_direct: bool,
    curve_channels: Vec<usize>,
    direct_channels: Vec<usize>,
}

fn apply_full_cooling_with(
    fan_dir: Option<&Path>,
    direct_dir: Option<&Path>,
    reqs: &CoolingRequirements,
    mut write_enable: impl FnMut(&Path, u32) -> Result<()>,
) -> Result<()> {
    const MAX_CURVE: Curve = [
        20, 30, 40, 50, 60, 70, 80, 95, 100, 100, 100, 100, 100, 100, 100, 100,
    ];
    let mut confirmed_curves = 0usize;
    let mut confirmed_direct = 0usize;
    let mut failures = Vec::new();
    let must_confirm_curves = reqs.require_curve || !reqs.curve_channels.is_empty();
    let must_confirm_direct = reqs.require_direct || !reqs.direct_channels.is_empty();

    if let Some(hwmon) = fan_dir {
        let mut present = Vec::new();
        for idx in 1..=3 {
            if hwmon.join(format!("pwm{idx}_enable")).exists() {
                present.push(idx);
            } else if reqs.curve_channels.contains(&idx) {
                failures.push(format!("fan_hwmon pwm{idx}_enable is unavailable"));
            }
        }
        // Stage 100% curve points directly in the driver buffer (avoiding a
        // prerequisite pwm_enable=2 write that may be failing), then commit each
        // staged channel to EC via an explicit pwm_enable=1 write and verify
        // readback. Staging points alone without a successful enable=1 write is
        // never treated as applied cooling.
        let mut points_ok = [false; 3];
        for &idx in &present {
            match write_fan_curve_points_only(hwmon, idx, MAX_CURVE) {
                Ok(()) => points_ok[idx - 1] = true,
                Err(error) => failures.push(format!("fan_hwmon pwm{idx} curve: {error}")),
            }
        }
        for &idx in &present {
            if !points_ok[idx - 1] {
                continue;
            }
            let enable = hwmon.join(format!("pwm{idx}_enable"));
            let top_pwm = hwmon.join(format!("pwm{idx}_auto_point8_pwm"));
            match write_enable(&enable, 1) {
                Ok(()) => {
                    if read::<u32>(&enable) == Some(1) && read::<u32>(&top_pwm) == Some(255) {
                        confirmed_curves += 1;
                    } else {
                        failures.push(format!(
                            "fan_hwmon pwm{idx} did not confirm enable=1 and point8_pwm=255"
                        ));
                    }
                }
                Err(error) => failures.push(format!("fan_hwmon pwm{idx}_enable: {error}")),
            }
        }
        if must_confirm_curves && confirmed_curves == 0 && failures.is_empty() {
            failures.push("No custom fan curve channel confirmed 100% cooling.".into());
        }
    } else if must_confirm_curves {
        failures.push(
            "Custom fan curve hwmon interface is unavailable; cannot confirm 100% cooling.".into(),
        );
    }

    if let Some(direct) = direct_dir {
        let mut direct_failures = 0usize;
        for idx in 1..=3 {
            let enable = direct.join(format!("pwm{idx}_enable"));
            if !enable.exists() {
                if reqs.direct_channels.contains(&idx) {
                    failures.push(format!("asus_hwmon pwm{idx}_enable is unavailable"));
                    direct_failures += 1;
                }
                continue;
            }
            match write_enable(&enable, 0) {
                Ok(()) => {
                    if read::<u32>(&enable) == Some(0) {
                        confirmed_direct += 1;
                    } else {
                        failures.push(format!("asus_hwmon pwm{idx}_enable did not confirm 0"));
                        direct_failures += 1;
                    }
                }
                Err(error) => {
                    failures.push(format!("asus_hwmon pwm{idx}_enable: {error}"));
                    direct_failures += 1;
                }
            }
        }
        if must_confirm_direct && confirmed_direct == 0 && direct_failures == 0 {
            failures.push("No direct fan control channel confirmed 100% cooling.".into());
        }
    } else if must_confirm_direct {
        failures.push(
            "Direct fan control hwmon interface is unavailable; cannot confirm 100% cooling."
                .into(),
        );
    }

    if !failures.is_empty() {
        Err(failures.join("; "))
    } else if confirmed_curves + confirmed_direct == 0 {
        Err("No controllable fan interface available.".into())
    } else {
        Ok(())
    }
}

fn apply_full_cooling_in(
    fan_dir: Option<&Path>,
    direct_dir: Option<&Path>,
    reqs: &CoolingRequirements,
) -> Result<()> {
    apply_full_cooling_with(fan_dir, direct_dir, reqs, write_value)
}

fn apply_full_cooling_override() -> Result<()> {
    let mut tracked = load_fan_control_state();
    let mode_uses_custom = load()
        .ok()
        .flatten()
        .and_then(|db| db.get(db.mode).ok().cloned())
        .is_some_and(|mode| uses_custom_fans(&mode));
    let fan = fan_hwmon_strict()?;
    let direct = asus_hwmon_strict()?;
    let present_curve: Vec<usize> = fan
        .as_deref()
        .map(|hwmon| {
            (1..=3)
                .filter(|idx| hwmon.join(format!("pwm{idx}_enable")).exists())
                .collect()
        })
        .unwrap_or_default();
    let present_direct: Vec<usize> = direct
        .as_deref()
        .map(|hwmon| {
            (1..=3)
                .filter(|idx| hwmon.join(format!("pwm{idx}_enable")).exists())
                .collect()
        })
        .unwrap_or_default();
    if !present_curve.is_empty() || !present_direct.is_empty() {
        record_fan_control_channels(&present_curve, &present_direct);
        for &ch in &present_curve {
            if !tracked.curve_channels.contains(&ch) {
                tracked.curve_channels.push(ch);
            }
        }
        for &ch in &present_direct {
            if !tracked.direct_channels.contains(&ch) {
                tracked.direct_channels.push(ch);
            }
        }
        tracked.curve_channels.sort_unstable();
        tracked.direct_channels.sort_unstable();
    }
    let reqs = CoolingRequirements {
        require_curve: tracked.corrupted || !tracked.curve_channels.is_empty() || mode_uses_custom,
        require_direct: !tracked.direct_channels.is_empty(),
        curve_channels: tracked.curve_channels,
        direct_channels: tracked.direct_channels,
    };
    apply_full_cooling_in(fan.as_deref(), direct.as_deref(), &reqs)
}

fn clear_direct_fan_override_with(
    direct_dir: Option<&Path>,
    require_direct: bool,
    force_write_present: bool,
    recorded_channels: &[usize],
    mut write_enable: impl FnMut(&Path, u32) -> Result<()>,
) -> Result<usize> {
    let mut failures = Vec::new();
    let mut confirmed = 0usize;
    let must_confirm = require_direct || !recorded_channels.is_empty();
    let Some(direct) = direct_dir else {
        if must_confirm {
            return Err(
                "Direct fan control hwmon interface is unavailable; cannot confirm override release."
                    .into(),
            );
        }
        return Ok(0);
    };
    for idx in 1..=3 {
        let enable = direct.join(format!("pwm{idx}_enable"));
        let required = recorded_channels.contains(&idx);
        if !enable.exists() {
            if required {
                failures.push(format!("asus_hwmon pwm{idx}_enable is unavailable"));
            }
            continue;
        }
        let current = read::<u32>(&enable);
        // Always perform a firmware write for tracked/required channels rather than
        // trusting readback == 2, because the driver can report cached 2 after a
        // failed WMI write.
        if must_confirm || force_write_present || matches!(current, Some(0) | None) {
            match write_enable(&enable, 2) {
                Ok(()) => {
                    if read::<u32>(&enable) == Some(2) {
                        confirmed += 1;
                    } else {
                        failures.push(format!(
                            "asus_hwmon pwm{idx}_enable did not confirm 2"
                        ));
                    }
                }
                Err(error) => failures.push(format!("asus_hwmon pwm{idx}_enable: {error}")),
            }
        } else if current == Some(2) {
            confirmed += 1;
        }
    }
    if !failures.is_empty() {
        Err(failures.join("; "))
    } else if must_confirm && confirmed == 0 {
        Err("No direct fan control channel confirmed firmware automatic control.".into())
    } else {
        Ok(confirmed)
    }
}

fn clear_direct_fan_override_required(extra_require_direct: bool) -> Result<()> {
    let fc = load_fan_control_state();
    let direct = asus_hwmon_strict()?;
    let require_direct = extra_require_direct || !fc.direct_channels.is_empty();
    clear_direct_fan_override_with(
        direct.as_deref(),
        require_direct,
        require_direct || load_safeguard_record().is_some(),
        &fc.direct_channels,
        write_value,
    )?;
    clear_direct_fan_control_channels();
    Ok(())
}

fn handoff_fans_to_firmware_with(
    fan_dir: Option<&Path>,
    direct_dir: Option<&Path>,
    reqs: &HandoffRequirements,
    mut write_enable: impl FnMut(&Path, u32) -> Result<()>,
) -> Result<()> {
    let mut failures = Vec::new();
    let mut confirmed_curves = 0usize;
    let must_confirm_curves = reqs.require_curve || !reqs.curve_channels.is_empty();
    let force_firmware_reset = must_confirm_curves || reqs.require_any;

    if let Some(hwmon) = fan_dir {
        for idx in 1..=3 {
            let enable = hwmon.join(format!("pwm{idx}_enable"));
            let required = reqs.curve_channels.contains(&idx);
            if !enable.exists() {
                if required {
                    failures.push(format!("fan_hwmon pwm{idx}_enable is unavailable"));
                }
                continue;
            }
            // In Linux asus-wmi, a failed pwm_enable=2/3 write (or staged curve
            // edit) leaves data->enabled=false so sysfs reads back 2 even when
            // the firmware operation failed. Always require a successful write of
            // 2 on tracked/required channels rather than trusting readback == 2.
            if force_firmware_reset || read::<u32>(&enable) != Some(2) {
                let _ = write_enable(&enable, 3);
                match write_enable(&enable, 2) {
                    Ok(()) => {
                        if read::<u32>(&enable) == Some(2) {
                            confirmed_curves += 1;
                        } else {
                            failures.push(format!(
                                "fan_hwmon pwm{idx}_enable did not confirm 2"
                            ));
                        }
                    }
                    Err(error) => failures.push(format!("fan_hwmon pwm{idx}_enable: {error}")),
                }
            } else {
                confirmed_curves += 1;
            }
        }
    } else if must_confirm_curves {
        failures.push(
            "Custom fan curve hwmon interface is unavailable; cannot confirm firmware handoff."
                .into(),
        );
    }

    if must_confirm_curves && confirmed_curves == 0 && failures.is_empty() {
        failures.push("No custom fan curve channel confirmed firmware automatic control.".into());
    }
    if !failures.is_empty() {
        // Never release direct 100% cooling while any custom fan curve channel
        // failed to return to firmware automatic control.
        return Err(failures.join("; "));
    }

    let confirmed_direct = clear_direct_fan_override_with(
        direct_dir,
        reqs.require_direct,
        reqs.require_any,
        &reqs.direct_channels,
        write_enable,
    )?;
    if reqs.require_any && confirmed_curves == 0 && confirmed_direct == 0 {
        return Err(
            "No controllable fan interface available to confirm firmware handoff.".into(),
        );
    }
    Ok(())
}

fn handoff_fans_to_firmware_in(
    fan_dir: Option<&Path>,
    direct_dir: Option<&Path>,
    reqs: &HandoffRequirements,
) -> Result<()> {
    handoff_fans_to_firmware_with(fan_dir, direct_dir, reqs, write_value)
}

fn handoff_fans_to_firmware_required(
    extra_require_curve: bool,
    extra_require_direct: bool,
) -> Result<()> {
    let reqs = current_handoff_requirements(extra_require_curve, extra_require_direct);
    let fan = fan_hwmon_strict()?;
    let direct = asus_hwmon_strict()?;
    handoff_fans_to_firmware_in(fan.as_deref(), direct.as_deref(), &reqs)?;
    clear_fan_control_state();
    Ok(())
}

pub(crate) fn verify_firmware_fan_handoff() -> Result<()> {
    let _guard = lock()?;
    if let Err(error) = handoff_fans_to_firmware_required(false, false) {
        persist_recovery_state_if_needed();
        enforce_safe_cooling();
        return Err(error);
    }
    clear_safeguard_record();
    Ok(())
}

const SAFEGUARD_HOLD: Duration = Duration::from_secs(2);
const SAFEGUARD_COOLDOWN: Duration = Duration::from_secs(5);

#[derive(Debug, Default, PartialEq, Eq)]
enum SafeguardAction {
    #[default]
    None,
    Engage {
        cpu_hot: bool,
        gpu_hot: bool,
    },
    Release,
}

#[derive(Default)]
struct FanSafeguard {
    engaged: bool,
    override_pending: bool,
    cpu_triggered: bool,
    gpu_triggered: bool,
    hot_since: Option<std::time::Instant>,
    cool_since: Option<std::time::Instant>,
    cached_gpu_crit: Option<u8>,
}

impl FanSafeguard {
    fn from_record(record: Option<SafeguardRecord>) -> Self {
        let mut sg = Self::default();
        if let Some(rec) = record {
            sg.override_pending = true;
            sg.cpu_triggered = rec.cpu_triggered;
            sg.gpu_triggered = rec.gpu_triggered;
        }
        sg
    }

    fn from_persisted() -> Self {
        Self::from_record(load_safeguard_record())
    }

    fn is_active(&self) -> bool {
        self.engaged || self.override_pending
    }

    fn record(&self) -> SafeguardRecord {
        SafeguardRecord {
            cpu_triggered: self.cpu_triggered,
            gpu_triggered: self.gpu_triggered,
            override_pending: self.override_pending,
            engaged: self.engaged,
        }
    }

    fn reset(&mut self) {
        self.engaged = false;
        self.override_pending = false;
        self.cpu_triggered = false;
        self.gpu_triggered = false;
        self.hot_since = None;
        self.cool_since = None;
    }

    /// Marks an active override as needing hardware re-confirmation (for
    /// example after a power/profile/resume transition or partial write
    /// failure) while preserving which sensors must report cool before release.
    fn require_reconfirm(&mut self) {
        if self.is_active() {
            self.engaged = false;
            self.override_pending = true;
            self.hot_since = None;
            self.cool_since = None;
        }
    }

    /// Marks recovery as pending (for example when firmware fan handoff fails
    /// on shutdown) while preserving any already-recorded triggering sensors.
    fn mark_recovery_pending(&mut self) {
        self.engaged = false;
        self.override_pending = true;
        self.hot_since = None;
        self.cool_since = None;
    }

    fn confirm_engaged(&mut self, cpu_hot: bool, gpu_hot: bool) {
        self.engaged = true;
        self.override_pending = false;
        self.cpu_triggered |= cpu_hot;
        self.gpu_triggered |= gpu_hot;
        self.hot_since = None;
        self.cool_since = None;
    }

    fn confirm_released(&mut self) {
        self.reset();
    }

    fn evaluate(
        &mut self,
        now: std::time::Instant,
        cpu_temp: Option<f64>,
        gpu_temp: Option<f64>,
        thresholds: crate::safety::ThermalThresholds,
    ) -> SafeguardAction {
        let cpu_hot = cpu_temp.is_some_and(|t| t >= f64::from(thresholds.cpu_trigger));
        let gpu_hot = gpu_temp.is_some_and(|t| t >= f64::from(thresholds.gpu_trigger));
        let hot = cpu_hot || gpu_hot;
        if self.override_pending {
            self.cpu_triggered |= cpu_hot;
            self.gpu_triggered |= gpu_hot;
            self.cool_since = None;
            return SafeguardAction::Engage {
                cpu_hot: self.cpu_triggered,
                gpu_hot: self.gpu_triggered,
            };
        }
        if !self.engaged {
            if hot {
                let since = *self.hot_since.get_or_insert(now);
                if now.duration_since(since) >= SAFEGUARD_HOLD {
                    // Transition into pending override immediately and record the
                    // triggering sensors so a failed first write (or sensor drop
                    // before retry) cannot lose the pending override.
                    self.override_pending = true;
                    self.cpu_triggered |= cpu_hot;
                    self.gpu_triggered |= gpu_hot;
                    self.hot_since = None;
                    self.cool_since = None;
                    return SafeguardAction::Engage {
                        cpu_hot: self.cpu_triggered,
                        gpu_hot: self.gpu_triggered,
                    };
                }
            } else {
                self.hot_since = None;
            }
            return SafeguardAction::None;
        }

        if cpu_hot {
            self.cpu_triggered = true;
        }
        if gpu_hot {
            self.gpu_triggered = true;
        }

        // Never treat a missing reading from a triggering sensor (or both sensors)
        // as evidence that the hardware cooled down.
        let has_reading = cpu_temp.is_some() || gpu_temp.is_some();
        let cpu_cool = if self.cpu_triggered {
            cpu_temp.is_some_and(|t| t <= f64::from(thresholds.cpu_release))
        } else {
            cpu_temp.is_none_or(|t| t <= f64::from(thresholds.cpu_release))
        };
        let gpu_cool = if self.gpu_triggered {
            gpu_temp.is_some_and(|t| t <= f64::from(thresholds.gpu_release))
        } else {
            gpu_temp.is_none_or(|t| t <= f64::from(thresholds.gpu_release))
        };
        if has_reading && cpu_cool && gpu_cool {
            let since = *self.cool_since.get_or_insert(now);
            if now.duration_since(since) >= SAFEGUARD_COOLDOWN {
                // Keep self.engaged true until confirm_released() succeeds.
                return SafeguardAction::Release;
            }
        } else {
            self.cool_since = None;
        }
        SafeguardAction::None
    }
}

/// Applies `mode` to hardware. When `retain_override` is true, skips writing the
/// mode's low-duty custom fan curves and re-applies full 100% cooling instead,
/// returning whether every required cooling channel confirmed the override.
fn apply_mode(mode: &Mode, switch_platform: bool, retain_override: bool) -> Result<bool> {
    if switch_platform && current_base() != mode.base {
        let power_profile = if mode.base == SILENT {
            "power-saver"
        } else {
            profile(mode.base)
        };
        if crate::command("/usr/bin/powerprofilesctl", &["set", power_profile]).is_err()
            || current_base() != mode.base
        {
            laptop::set_platform_profile(profile(mode.base))?;
        }
        if current_base() != mode.base {
            return Err("Firmware did not retain the selected platform profile.".into());
        }
        // Let asusd's async platform_profile watcher finish before applying custom curves/EPP.
        std::thread::sleep(Duration::from_millis(300));
    }
    cache_firmware_curves(current_base());
    let mut override_confirmed = false;
    if retain_override {
        match apply_full_cooling_override() {
            Ok(()) => override_confirmed = true,
            Err(error) => {
                persist_recovery_state_if_needed();
                eprintln!(
                    "ASUS Power safeguard: could not confirm 100% cooling after transition (will retry): {error}"
                );
            }
        }
    } else if uses_custom_fans(mode) {
        let fan_curves = mode_fan_curves(mode);
        if let Err(error) = write_fans(fan_curves) {
            if load_safeguard_record().is_some() {
                persist_recovery_state_if_needed();
                enforce_safe_cooling();
            }
            return Err(error);
        }
        if clear_direct_fan_override_required(false).is_ok() && !needs_fan_safeguard(mode) {
            clear_safeguard_record();
        }
    } else {
        if let Err(error) = handoff_fans_to_firmware_required(false, false) {
            persist_recovery_state_if_needed();
            enforce_safe_cooling();
            return Err(error);
        }
        clear_safeguard_record();
    }
    let power = mode.power().collect::<Vec<_>>();
    if !power.is_empty() {
        std::thread::sleep(Duration::from_millis(500));
    }
    for (name, value) in power {
        if let Some(limit) = armoury_limit(name).filter(|limit| limit.min < limit.max) {
            set_armoury(name, value.clamp(limit.min, limit.max))?;
        }
    }
    if let Some(ref gpu_target) = mode.gpu_mode {
        let _ = crate::gpu_modes::apply_from_mode(gpu_target);
    }
    if let Some(overdrive) = mode.display_overdrive {
        let _ = crate::laptop::run(&["overdrive", if overdrive { "1" } else { "0" }]);
    }
    if let Some(abm) = mode.display_abm {
        let _ = crate::laptop::set_adaptive_backlight(u32::from(abm));
    } else if mode == &Mode::new(mode.base, &mode.name)
        && crate::laptop::adaptive_backlight().is_some_and(|v| v > 0)
    {
        let _ = crate::laptop::set_adaptive_backlight(0);
    }
    if crate::gpu_modes::status()["runtime"].as_str() == Some("active") {
        if let Some(mhz) = mode.gpu_clock_max {
            if crate::command(
                crate::NVIDIA,
                &[
                    "-i",
                    "0",
                    "--lock-gpu-clocks",
                    &format!("{},{mhz}", crate::safety::GPU_CLOCK_MIN),
                ],
            )
            .is_ok()
            {
                let _ = fs::write(GPU_CLOCK_LOCK, format!("{mhz}\n"));
            }
        } else if Path::new(GPU_CLOCK_LOCK).exists()
            && crate::command(crate::NVIDIA, &["-i", "0", "--reset-gpu-clocks"]).is_ok()
        {
            let _ = fs::remove_file(GPU_CLOCK_LOCK);
        }
    }
    policy(
        mode.cpu_governor.as_deref().unwrap_or("default"),
        boost(mode),
        epp(mode),
    )?;
    // Apply CPU frequency ceiling after policy() because toggling boost on amd_pstate_epp
    // resets scaling_max_freq back to cpuinfo_max_freq.
    if let Some(mhz) = mode.cpu_freq_mhz {
        crate::set_frequency(mhz)?;
    } else {
        crate::reset_frequency(&crate::policies())?;
    }
    let aspm_path = Path::new("/sys/module/pcie_aspm/parameters/policy");
    if aspm_path.exists() {
        let aspm = mode.pcie_aspm.as_deref().unwrap_or("default");
        let _ = fs::write(aspm_path, format!("{aspm}\n"));
    }
    Ok(override_confirmed)
}

pub(crate) fn apply(mode: &Mode, switch_platform: bool) -> Result<()> {
    let retain_override = needs_fan_safeguard(mode) && load_safeguard_record().is_some();
    apply_mode(mode, switch_platform, retain_override).map(|_| ())
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
struct Baseline {
    platform_profile: Option<String>,
    power_profile: Option<String>,
    cpu_governor: Option<String>,
    cpu_epp: Option<String>,
    cpu_boost: Option<u32>,
    cpu_max_freq_mhz: Option<u32>,
    cpu_max_freq_khz_by_policy: BTreeMap<String, u32>,
    pcie_aspm: Option<String>,
    overdrive: Option<u32>,
    adaptive_backlight: Option<u32>,
    charge_limit: Option<u32>,
    user_home: Option<String>,
    installed_deps: Vec<String>,
}

fn snapshot_frequencies(paths: &[PathBuf]) -> BTreeMap<String, u32> {
    paths
        .iter()
        .filter_map(|path| {
            let name = path.file_name()?.to_str()?.to_owned();
            Some((name, read(path.join("scaling_max_freq"))?))
        })
        .collect()
}

impl Baseline {
    fn restore_frequencies(&self, paths: &[PathBuf]) -> Result<()> {
        // Older snapshots only recorded the highest ceiling across all policies.
        let legacy = self
            .cpu_max_freq_mhz
            .filter(|_| self.cpu_max_freq_khz_by_policy.is_empty())
            .and_then(|mhz| mhz.checked_mul(1000));
        crate::apply_frequencies(paths, |path, limit| {
            path.file_name()
                .and_then(|name| self.cpu_max_freq_khz_by_policy.get(name.to_str()?))
                .copied()
                .or(legacy)
                .unwrap_or(limit.max)
                .clamp(limit.min, limit.max)
        })
    }
}

pub(crate) fn detect_user_home() -> Option<String> {
    let target_uid = std::env::var("PKEXEC_UID").ok();
    let target_user = std::env::var("SUDO_USER").ok();
    if target_uid.is_none() && target_user.is_none() {
        return None;
    }
    let passwd = fs::read_to_string("/etc/passwd").ok()?;
    for line in passwd.lines() {
        let mut cols = line.split(':');
        let user = cols.next()?;
        let _pw = cols.next()?;
        let uid = cols.next()?;
        let _gid = cols.next()?;
        let _gecos = cols.next()?;
        let home = cols.next()?;
        if (target_uid.as_deref() == Some(uid) || target_user.as_deref() == Some(user))
            && home.starts_with("/home/")
            && fs::symlink_metadata(home).is_ok_and(|m| m.file_type().is_dir())
        {
            return Some(home.to_owned());
        }
    }
    None
}

fn current_aspm() -> Option<String> {
    let raw = fs::read_to_string("/sys/module/pcie_aspm/parameters/policy").ok()?;
    raw.split_whitespace()
        .find_map(|tok| tok.strip_prefix('[').and_then(|s| s.strip_suffix(']')))
        .map(str::to_owned)
}

pub(crate) fn snapshot_baseline() -> Result<()> {
    let path = Path::new(BASELINE);
    if path.exists() {
        // Ensure user_home is recorded on existing baselines from earlier versions.
        if let Ok(data) = fs::read(path)
            && let Ok(mut existing) = serde_json::from_slice::<Baseline>(&data)
            && existing.user_home.is_none()
            && let Some(home) = detect_user_home()
        {
            existing.user_home = Some(home);
            if let Ok(bytes) = serde_json::to_vec_pretty(&existing) {
                let _ = integration::atomic(path, &bytes);
            }
        }
        return Ok(());
    }
    let power_profile = crate::command("/usr/bin/powerprofilesctl", &["get"])
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
    let policies = crate::policies();
    let policy0 = policies.first();
    let cpu_max_freq_khz_by_policy = snapshot_frequencies(&policies);
    let baseline = Baseline {
        platform_profile: laptop::platform_profile(),
        power_profile,
        cpu_governor: policy0.and_then(|p| read::<String>(p.join("scaling_governor"))),
        cpu_epp: policy0.and_then(|p| read::<String>(p.join("energy_performance_preference"))),
        cpu_boost: read::<u32>(crate::BOOST),
        cpu_max_freq_mhz: cpu_max_freq_khz_by_policy
            .values()
            .max()
            .map(|khz| khz / 1000),
        cpu_max_freq_khz_by_policy,
        pcie_aspm: current_aspm(),
        overdrive: read::<u32>(Path::new(crate::ARMOURY).join("panel_overdrive/current_value")),
        adaptive_backlight: laptop::adaptive_backlight(),
        charge_limit: laptop::charge_limit(),
        user_home: detect_user_home(),
        installed_deps: Vec::new(),
    };
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let bytes = serde_json::to_vec_pretty(&baseline).map_err(|e| e.to_string())?;
    integration::atomic(path, &bytes)
}

pub(crate) fn baseline_user_home() -> Option<String> {
    fs::read(BASELINE)
        .ok()
        .and_then(|data| serde_json::from_slice::<Baseline>(&data).ok())
        .and_then(|b| b.user_home)
}

fn user_uid_for_home(target_home: &str) -> Option<u32> {
    if !target_home.starts_with("/home/") {
        return None;
    }
    let passwd = fs::read_to_string("/etc/passwd").ok()?;
    for line in passwd.lines() {
        let mut cols = line.split(':');
        let _user = cols.next()?;
        let _pw = cols.next()?;
        let uid: u32 = cols.next()?.parse().ok()?;
        let _gid = cols.next()?;
        let _gecos = cols.next()?;
        let home = cols.next()?;
        if home == target_home && uid >= 1000 {
            return Some(uid);
        }
    }
    None
}

pub(crate) fn record_installed_dep(pkg: &str) -> Result<()> {
    if !matches!(pkg, "asusctl" | "supergfxctl" | "cardwire") {
        return Err("Unknown package.".into());
    }
    let _guard = lock()?;
    let path = Path::new(BASELINE);
    let mut baseline: Baseline = fs::read(path)
        .ok()
        .and_then(|data| serde_json::from_slice(&data).ok())
        .unwrap_or_default();
    if !baseline.installed_deps.iter().any(|p| p == pkg) {
        baseline.installed_deps.push(pkg.to_owned());
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let bytes = serde_json::to_vec_pretty(&baseline).map_err(|e| e.to_string())?;
        integration::atomic(path, &bytes)?;
    }
    Ok(())
}

pub(crate) fn restore_defaults(remove_deps: bool) -> Result<()> {
    let _guard = lock()?;
    let baseline: Baseline = fs::read(BASELINE)
        .ok()
        .and_then(|data| serde_json::from_slice(&data).ok())
        .unwrap_or_default();

    // 1. Restore the exact platform / power profile active before installation (fallback: balanced)
    let pp = baseline.power_profile.as_deref().unwrap_or("balanced");
    if crate::command("/usr/bin/powerprofilesctl", &["set", pp]).is_err() {
        let plat = baseline.platform_profile.as_deref().unwrap_or("balanced");
        let _ = laptop::set_platform_profile(plat);
    }

    // 2. Hand all fans back to ASUS firmware automatic control (pwm_enable = 2).
    // Preserve recovery state, enforce safe cooling, and abort restore if
    // firmware handoff cannot be confirmed.
    if let Err(error) = handoff_fans_to_firmware_required(false, false) {
        persist_recovery_state_if_needed();
        enforce_safe_cooling();
        return Err(format!(
            "Could not restore firmware automatic fan control: {error}"
        ));
    }
    clear_safeguard_record();

    // 3. Restore CPU governor, boost, EPP, and frequency ceiling from pre-install baseline
    let gov = baseline.cpu_governor.as_deref().unwrap_or("default");
    let boost_on = baseline.cpu_boost.map(|v| v != 0).unwrap_or(true);
    let epp_val = baseline.cpu_epp.as_deref().unwrap_or("balance_performance");
    let _ = policy(gov, boost_on, epp_val);
    if let Err(error) = baseline.restore_frequencies(&crate::policies()) {
        eprintln!("Restore CPU frequency limits: {error}");
    }

    // 4. Restore PCIe ASPM policy from baseline (fallback: default)
    let aspm_path = Path::new("/sys/module/pcie_aspm/parameters/policy");
    if aspm_path.exists() {
        let aspm = baseline.pcie_aspm.as_deref().unwrap_or("default");
        let _ = fs::write(aspm_path, format!("{aspm}\n"));
    }

    // 5. Restore Panel Overdrive and battery charge limit if captured
    if let Some(od) = baseline.overdrive {
        let _ = crate::laptop::run(&["overdrive", if od != 0 { "1" } else { "0" }]);
    }
    if let Some(abm) = baseline.adaptive_backlight {
        let _ = crate::laptop::set_adaptive_backlight(abm);
    }
    if let Some(limit) = baseline.charge_limit {
        for bat in laptop::power_supply("Battery") {
            let threshold = bat.join("charge_control_end_threshold");
            if threshold.exists() {
                let _ = write_value(&threshold, limit);
            }
        }
    }

    // 6. Reset NVIDIA GPU clock lock if active and restore nvidia-powerd if paused on battery
    if Path::new(GPU_CLOCK_LOCK).exists()
        && crate::gpu_modes::status()["runtime"].as_str() == Some("active")
        && crate::command(crate::NVIDIA, &["-i", "0", "--reset-gpu-clocks"]).is_ok()
    {
        let _ = fs::remove_file(GPU_CLOCK_LOCK);
    }
    crate::gpu_modes::restore_paused_powerd();

    // 7. Remove optional system packages that were installed by this plugin (only on full uninstall)
    if remove_deps {
        remove_installed_deps_from(&baseline);
    }
    Ok(())
}

fn remove_installed_deps_from(baseline: &Baseline) {
    for pkg in &baseline.installed_deps {
        if !matches!(pkg.as_str(), "asusctl" | "supergfxctl" | "cardwire") {
            continue;
        }
        let svc = match pkg.as_str() {
            "asusctl" => Some("asusd.service"),
            "supergfxctl" => Some("supergfxd.service"),
            "cardwire" => Some("cardwired.service"),
            _ => None,
        };
        if let Some(svc) = svc {
            let _ = crate::command("/usr/bin/systemctl", &["disable", "--now", svc]);
        }
        let _ = crate::command("/usr/bin/pacman", &["-Rs", "--noconfirm", pkg]);
    }
}

pub(crate) fn remove_installed_deps() {
    let baseline: Baseline = fs::read(BASELINE)
        .ok()
        .and_then(|data| serde_json::from_slice(&data).ok())
        .unwrap_or_default();
    remove_installed_deps_from(&baseline);
}

fn fan_purge(value: &str) -> Result<()> {
    let secs: u64 = value
        .parse()
        .ok()
        .filter(|s| matches!(s, 20 | 30 | 60))
        .ok_or("Purge duration must be 20, 30, or 60 seconds.")?;
    let _guard = lock()?;
    let hwmon = fan_hwmon_strict()?;
    let direct_hwmon = asus_hwmon_strict()?;
    if hwmon.is_none() && direct_hwmon.is_none() {
        return Err("Fan curve control is unavailable.".into());
    }
    let max_curve: Curve = [
        20, 30, 40, 50, 60, 70, 80, 95, 100, 100, 100, 100, 100, 100, 100, 100,
    ];
    let mut active_fans = [false; 3];
    let mut curves: [Option<Curve>; 3] = [None, None, None];
    if let Some(ref hwmon) = hwmon {
        for (idx, _) in FANS.iter().enumerate() {
            if hwmon.join(format!("pwm{}_enable", idx + 1)).exists() {
                curves[idx] = Some(max_curve);
                active_fans[idx] = true;
            }
        }
        if active_fans.iter().any(|&v| v) {
            write_fans(curves)?;
        }
    }
    // Also engage direct EC full-speed mode (pwm*_enable = 0 on `asus` hwmon) when available
    // so both CPU and GPU fans spin up immediately without thermal curve ramp delay.
    let mut direct_channels = Vec::new();
    if let Some(ref direct) = direct_hwmon {
        for (idx, _) in FANS.iter().enumerate() {
            let index = idx + 1;
            let enable = direct.join(format!("pwm{index}_enable"));
            if enable.exists() {
                direct_channels.push(index);
            }
        }
    }
    if !direct_channels.is_empty() {
        record_fan_control_channels(&[], &direct_channels);
    }
    let mut direct_used = [false; 3];
    if let Some(ref direct) = direct_hwmon {
        for &index in &direct_channels {
            let enable = direct.join(format!("pwm{index}_enable"));
            if write_value(&enable, 0).is_ok() {
                direct_used[index - 1] = true;
            }
        }
    }
    if !active_fans.iter().any(|&v| v) && !direct_used.iter().any(|&v| v) {
        return Err("No controllable fans found.".into());
    }
    std::thread::sleep(Duration::from_secs(secs));
    // Never release 100% cooling when an active thermal safeguard is engaged.
    if load_safeguard_record().is_some() {
        let _ = apply_full_cooling_override();
        return Ok(());
    }
    if let Err(error) = handoff_fans_to_firmware_required(false, false) {
        persist_recovery_state_if_needed();
        enforce_safe_cooling();
        return Err(format!(
            "Could not restore firmware fan control after purge: {error}"
        ));
    }
    let _ = load()
        .ok()
        .flatten()
        .and_then(|db| db.get(db.mode).ok().cloned())
        .map(|mode| apply(&mode, false));
    Ok(())
}

fn id(value: &str) -> Result<u8> {
    value.parse().map_err(|_| "Invalid mode ID.".into())
}

pub(crate) fn run(args: &[&str]) -> Option<Result<()>> {
    Some(match args {
        ["mode-share", value] | ["mode-share", value, "current" | "ac" | "battery"] => id(value)
            .and_then(|id| {
                let db = load()?.unwrap_or_else(initial);
                let base = db.get(id)?.base;
                let name = if base == SILENT {
                    "power-saver"
                } else {
                    profile(base)
                };
                let source = match args.get(2) {
                    Some(&"ac") => "ac",
                    Some(&"battery") => "battery",
                    _ if laptop::ac() == Some(false) => "battery",
                    _ => "ac",
                };
                laptop::remember_profile(source, name)
            }),
        ["mode-list"] => status().and_then(json),
        ["mode-get", value] => id(value)
            .and_then(|id| mode_detail(&load()?.unwrap_or_else(initial), id))
            .and_then(json),
        ["snapshot-baseline"] => snapshot_baseline(),
        ["record-dep", pkg] => record_installed_dep(pkg),
        ["restore-defaults"] => restore_defaults(false),
        ["restore-defaults", "--remove-deps"] => restore_defaults(true),
        ["fan-purge", value] => fan_purge(value),
        ["mode-factory", value, "base", base_val @ ("0" | "1" | "2")] => {
            id(value).and_then(|mode_id| {
                require_custom(mode_id)?;
                let base_id = id(base_val)?;
                let curves = FANS
                    .into_iter()
                    .map(|fan| {
                        (
                            fan,
                            fix_curve(spread_duplicate_temps(cached_or_factory(base_id, fan))),
                        )
                    })
                    .collect::<BTreeMap<_, _>>();
                json(curves)
            })
        }
        ["mode-factory", value] | ["mode-factory", value, "firmware"] => id(value).and_then(|id| {
            let _guard = if args.len() == 3 {
                require_custom(id)?;
                Some(lock()?)
            } else {
                None
            };
            let db = load()?.unwrap_or_else(initial);
            let mode = db.get(id)?;
            let firmware = args.len() == 3
                && current_base() == mode.base
                && fan_hwmon().is_some()
                && load_safeguard_record().is_none();
            let curves = FANS
                .into_iter()
                .map(|fan| {
                    (
                        fan,
                        fix_curve(spread_duplicate_temps(if firmware {
                            current_factory(fan).unwrap_or_else(|| factory(mode.base, fan))
                        } else {
                            factory(mode.base, fan)
                        })),
                    )
                })
                .collect::<BTreeMap<_, _>>();
            if firmware {
                apply(db.get(db.mode)?, false)?;
            }
            json(curves)
        }),
        ["mode-add", _] => Err("Give the new mode a name.".into()),
        ["mode-add", value, name] => id(value)
            .and_then(|id| {
                mode_name(name)?;
                edit(|db| db.add(id, name))
            })
            .and_then(|id| json(serde_json::json!({ "mode": id }))),
        ["mode-remove", value] => id(value).and_then(|id| {
            require_custom(id)?;
            edit(|db| {
                let current = db.mode;
                db.remove(id)?;
                if current == id {
                    let mode = db.get(db.mode)?;
                    apply(mode, true)?;
                }
                Ok(())
            })
        }),
        ["mode-select", value]
        | ["mode-select", value, "current" | "ac" | "battery"]
        | ["mode-select", value, "current" | "ac" | "battery", _, _] => id(value).and_then(|id| {
            let current = laptop::ac().unwrap_or(true);
            let source = match args.get(2) {
                Some(&"ac") => true,
                Some(&"battery") => false,
                _ => current,
            };
            let _guard = lock()?;
            let mut db = if let Some(db) = load()? {
                db
            } else {
                let mut db = initial();
                if let [_, _, _, ac, battery] = args {
                    let ac = self::id(ac)?;
                    let battery = self::id(battery)?;
                    if ac < FIRST_CUSTOM && battery < FIRST_CUSTOM {
                        db.mode_ac = ac;
                        db.mode_battery = battery;
                    }
                }
                db
            };
            db.assign(id, source, current, |mode| apply(mode, true))?;
            save(&db)
        }),
        ["mode-cycle"] | ["mode-cycle", "back"] => edit(|db| {
            let options = db.ordered();
            let index = options.iter().position(|id| id == &db.mode).unwrap_or(0);
            let step = if args.len() == 2 {
                options.len() - 1
            } else {
                1
            };
            let id = options[(index + step) % options.len()];
            apply(db.get(id)?, true)?;
            db.select(id, laptop::ac().unwrap_or(true))
        }),
        ["mode-update", value, data] => id(value).and_then(|id| {
            require_custom(id)?;
            if data.len() > 12000 {
                return Err("Mode data is too large.".into());
            }
            let mut mode = serde_json::from_str::<Mode>(data).map_err(|error| error.to_string())?;
            edit(|db| {
                let previous = db.get(id)?;
                mode.validate(previous.base)?;
                mode.name = db.unique_name(&mode.name, Some(id))?;
                if db.mode == id {
                    let hardware_changed = !previous.hardware_matches(&mode);
                    if hardware_changed {
                        apply(&mode, true)?;
                    }
                }
                db.modes.insert(id, mode);
                Ok(())
            })
        }),
        _ => return None,
    })
}

fn uptime() -> Option<f64> {
    fs::read_to_string("/proc/uptime")
        .ok()?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

fn state_stamp() -> Option<(std::time::SystemTime, u64)> {
    let meta = fs::metadata(STATE).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

fn watch_loop(fan_safeguard: &mut FanSafeguard, applied: &mut Option<(u8, Mode)>) -> Result<()> {
    let mut observed = None;
    let mut controller: Option<crate::thermal::Controller> = None;
    let mut next_retry = std::time::Instant::now();
    let mut previous_uptime = uptime();
    let mut pending_source = None;
    let mut last_stamp = None;
    let mut last_thermal_json: Option<Vec<u8>> = None;
    let mut last_ac_apply: Option<std::time::Instant> = None;
    let mut plugin_missing_since: Option<std::time::Instant> = None;
    let mut next_plugin_check = std::time::Instant::now() + Duration::from_secs(10);
    while !crate::daemon::stopping() {
        let now_check = std::time::Instant::now();
        if now_check >= next_plugin_check {
            next_plugin_check = now_check + Duration::from_secs(5);
            if let Some(home) = baseline_user_home() {
                let plugins_root = Path::new(&home).join(".config/omarchy/plugins");
                let plugin_dir = plugins_root.join("io.github.basko23.asus-power");
                if plugins_root.is_dir() && !plugin_dir.exists() {
                    let since = *plugin_missing_since.get_or_insert(now_check);
                    if now_check.duration_since(since) >= Duration::from_secs(15) {
                        eprintln!("ASUS Power plugin removed externally; restoring baseline and cleaning up.");
                        match crate::full_system_uninstall_with_hook(false, || {
                            if let Some(previous) = controller.take() {
                                previous.restore(true);
                            }
                            if let Some(uid) = user_uid_for_home(&home) {
                                let _ = std::process::Command::new("/usr/bin/runuser")
                                    .args([
                                        "-u",
                                        &format!("#{uid}"),
                                        "--",
                                        "/usr/bin/env",
                                        &format!("HOME={home}"),
                                        &format!("XDG_RUNTIME_DIR=/run/user/{uid}"),
                                        "/usr/local/bin/asus-power-omarchy",
                                        "cleanup-user",
                                    ])
                                    .status();
                            }
                        }) {
                            Ok(()) => std::process::exit(0),
                            Err(error) => {
                                eprintln!(
                                    "ASUS Power uninstall deferred; keeping supervision active: {error}"
                                );
                                if fan_safeguard.is_active()
                                    || applied
                                        .as_ref()
                                        .is_some_and(|(_, mode)| needs_fan_safeguard(mode))
                                {
                                    fan_safeguard.mark_recovery_pending();
                                    save_safeguard_record(fan_safeguard.record());
                                    enforce_safe_cooling();
                                }
                            }
                        }
                    }
                } else {
                    plugin_missing_since = None;
                }
            }
        }
        let current_uptime = uptime();
        let resumed = previous_uptime
            .zip(current_uptime)
            .is_some_and(|(old, now)| now - old > 9.0);
        previous_uptime = current_uptime;
        if resumed {
            observed = None;
            last_stamp = None;
            // Do not clear an engaged override across resume without cooldown evidence;
            // require re-confirmation once hardware is restored.
            if fan_safeguard.is_active() {
                fan_safeguard.require_reconfirm();
                save_safeguard_record(fan_safeguard.record());
            }
            if let Some(previous) = controller.take() {
                previous.restore(false);
            }
        }
        let stamp = state_stamp();
        let now = std::time::Instant::now();
        if stamp.is_some() {
            let ac = laptop::ac().unwrap_or(true);
            let base = current_base();
            let ac_changed = observed.is_some_and(|(last_ac, _)| last_ac != ac);
            let in_ac_grace = last_ac_apply
                .is_some_and(|since| now.duration_since(since) < Duration::from_secs(6));
            let base_changed = !in_ac_grace
                && observed.is_some_and(|(last_ac, last_base)| last_ac == ac && last_base != base);
            let needs_reload = observed.is_none() || ac_changed || base_changed || stamp != last_stamp;
            if needs_reload {
                let _guard = lock()?;
                if let Some(mut db) = load()? {
                    if ac_changed && pending_source.is_none_or(|(source, _)| source != ac) {
                        pending_source = Some((ac, now));
                    }
                    if ac_changed
                        && pending_source
                            .is_some_and(|(_, since)| now.duration_since(since) < Duration::from_secs(2))
                    {
                        drop(_guard);
                        std::thread::sleep(Duration::from_millis(500));
                        continue;
                    }
                    if !ac_changed {
                        pending_source = None;
                    }
                    if observed.is_none_or(|(last_ac, _)| last_ac != ac) && now >= next_retry {
                        let id = db.source(ac);
                        if let Some(previous) = controller.take() {
                            previous.restore(true);
                        }
                        match db.get(id).cloned().and_then(|mode| {
                            let retain = fan_safeguard.is_active() && needs_fan_safeguard(&mode);
                            apply_mode(&mode, true, retain).map(|confirmed| (mode, retain, confirmed))
                        }) {
                            Ok((mode, retain, confirmed)) => {
                                if retain {
                                    if confirmed {
                                        let rec = fan_safeguard.record();
                                        fan_safeguard.confirm_engaged(
                                            rec.cpu_triggered,
                                            rec.gpu_triggered,
                                        );
                                        save_safeguard_record(fan_safeguard.record());
                                    } else {
                                        fan_safeguard.require_reconfirm();
                                        save_safeguard_record(fan_safeguard.record());
                                    }
                                } else if fan_safeguard.is_active() {
                                    let handoff_ok = if uses_custom_fans(&mode) {
                                        clear_direct_fan_override_required(false).is_ok()
                                    } else {
                                        handoff_fans_to_firmware_required(true, false).is_ok()
                                    };
                                    if handoff_ok {
                                        clear_safeguard_record();
                                        fan_safeguard.reset();
                                    }
                                }
                                db.mode = id;
                                save(&db)?;
                                controller = crate::thermal::Controller::new(&mode, now);
                                *applied = Some((id, mode));
                                observed = Some((ac, current_base()));
                                last_ac_apply = Some(now);
                                last_stamp = state_stamp();
                            }
                            Err(error) => {
                                if fan_safeguard.is_active() {
                                    fan_safeguard.require_reconfirm();
                                    save_safeguard_record(fan_safeguard.record());
                                }
                                eprintln!("Could not restore the mode for the power source: {error}");
                                next_retry = now + Duration::from_secs(15);
                            }
                        }
                    } else if base_changed {
                        if let Some(previous) = controller.take() {
                            previous.restore(false);
                        }
                        let id = if db.get(db.mode).is_ok_and(|mode| mode.base == base) {
                            db.mode
                        } else {
                            base
                        };
                        let mode = db.get(id)?.clone();
                        let retain = fan_safeguard.is_active() && needs_fan_safeguard(&mode);
                        let confirmed = match apply_mode(&mode, false, retain) {
                            Ok(confirmed) => confirmed,
                            Err(error) => {
                                if fan_safeguard.is_active() {
                                    fan_safeguard.require_reconfirm();
                                    save_safeguard_record(fan_safeguard.record());
                                }
                                return Err(error);
                            }
                        };
                        if retain {
                            if confirmed {
                                let rec = fan_safeguard.record();
                                fan_safeguard.confirm_engaged(
                                    rec.cpu_triggered,
                                    rec.gpu_triggered,
                                );
                                save_safeguard_record(fan_safeguard.record());
                            } else {
                                fan_safeguard.require_reconfirm();
                                save_safeguard_record(fan_safeguard.record());
                            }
                        } else if fan_safeguard.is_active() {
                            let handoff_ok = if uses_custom_fans(&mode) {
                                clear_direct_fan_override_required(false).is_ok()
                            } else {
                                handoff_fans_to_firmware_required(true, false).is_ok()
                            };
                            if handoff_ok {
                                clear_safeguard_record();
                                fan_safeguard.reset();
                            }
                        }
                        db.select(id, ac)?;
                        save(&db)?;
                        controller = crate::thermal::Controller::new(&mode, now);
                        *applied = Some((id, mode));
                        observed = Some((ac, current_base()));
                        last_stamp = state_stamp();
                    } else if observed.is_some_and(|(last_ac, _)| last_ac == ac) {
                        let mode = db.get(db.mode)?;
                        if applied.as_ref().is_none_or(|(id, previous)| {
                            *id != db.mode || !previous.controls_match(mode)
                        }) {
                            if fan_safeguard.is_active() && needs_fan_safeguard(mode) {
                                // Preserve the engaged override across custom-mode reloads
                                // until valid cooldown readings allow safe release.
                                match apply_full_cooling_override() {
                                    Ok(()) => {
                                        let rec = fan_safeguard.record();
                                        fan_safeguard.confirm_engaged(
                                            rec.cpu_triggered,
                                            rec.gpu_triggered,
                                        );
                                        save_safeguard_record(fan_safeguard.record());
                                    }
                                    Err(error) => {
                                        eprintln!(
                                            "ASUS Power safeguard: could not confirm 100% cooling after mode change (will retry): {error}"
                                        );
                                        fan_safeguard.require_reconfirm();
                                        save_safeguard_record(fan_safeguard.record());
                                    }
                                }
                            } else if fan_safeguard.is_active() {
                                let handoff_ok = if uses_custom_fans(mode) {
                                    clear_direct_fan_override_required(false).is_ok()
                                } else {
                                    handoff_fans_to_firmware_required(true, false).is_ok()
                                };
                                if handoff_ok {
                                    clear_safeguard_record();
                                    fan_safeguard.reset();
                                }
                            }
                            if let Some(previous) = controller.take() {
                                previous.restore(
                                    applied.as_ref().is_some_and(|(id, old)| {
                                        id == &db.mode && old.hardware_matches(mode)
                                    }),
                                );
                            }
                            controller = crate::thermal::Controller::new(mode, now);
                            *applied = Some((db.mode, mode.clone()));
                        }
                        last_stamp = state_stamp();
                    }
                }
            }
            if let Some(controller) = controller.as_mut() {
                controller.tick(now);
                let runtime =
                    serde_json::to_vec(&controller.status()).map_err(|error| error.to_string())?;
                if last_thermal_json.as_deref() != Some(runtime.as_slice()) {
                    integration::atomic(
                        Path::new("/var/lib/asus-power-omarchy/thermal-status.json"),
                        &runtime,
                    )?;
                    last_thermal_json = Some(runtime);
                }
            } else if last_thermal_json.take().is_some()
                || Path::new("/var/lib/asus-power-omarchy/thermal-status.json").exists()
            {
                let _ = fs::remove_file("/var/lib/asus-power-omarchy/thermal-status.json");
            }
            let monitoring_custom_fans = applied
                .as_ref()
                .is_some_and(|(_, mode)| needs_fan_safeguard(mode));
            if monitoring_custom_fans {
                let cpu_t = crate::cpu_temperature();
                let gpu_t = crate::active_gpu_temperature();
                let thresholds = crate::hardware_thermal_thresholds(fan_safeguard.cached_gpu_crit);
                if fan_safeguard.cached_gpu_crit.is_none() && thresholds.gpu_source == "nvidia-smi"
                {
                    fan_safeguard.cached_gpu_crit = thresholds.gpu_crit;
                }
                let prev_record = fan_safeguard.record();
                let was_active = fan_safeguard.is_active();
                let action = fan_safeguard.evaluate(now, cpu_t, gpu_t, thresholds);
                if fan_safeguard.is_active()
                    && (!was_active || fan_safeguard.record() != prev_record)
                {
                    // Persist pending override and triggering sensors before the
                    // hardware write so a failed first attempt or sensor dropout
                    // cannot lose the retry.
                    save_safeguard_record(fan_safeguard.record());
                }
                match action {
                    SafeguardAction::Engage { cpu_hot, gpu_hot } => {
                        if let Ok(_guard) = lock() {
                            match apply_full_cooling_override() {
                                Ok(()) => {
                                    fan_safeguard.confirm_engaged(cpu_hot, gpu_hot);
                                    save_safeguard_record(fan_safeguard.record());
                                    eprintln!(
                                        "ASUS Power safeguard: forcing 100% fan cooling (CPU={cpu_t:?}/{} °C [{}], GPU={gpu_t:?}/{} °C [{}])",
                                        thresholds.cpu_trigger,
                                        thresholds.cpu_source,
                                        thresholds.gpu_trigger,
                                        thresholds.gpu_source
                                    );
                                }
                                Err(error) => {
                                    eprintln!(
                                        "ASUS Power safeguard: failed to apply 100% fan cooling (will retry): {error}"
                                    );
                                }
                            }
                        }
                    }
                    SafeguardAction::Release => {
                        if let Ok(_guard) = lock()
                            && let Some((_, mode)) = applied.as_ref()
                        {
                            if let Err(error) = clear_direct_fan_override_required(false) {
                                eprintln!(
                                    "ASUS Power safeguard: failed to clear direct fan override (will retry): {error}"
                                );
                                fan_safeguard.require_reconfirm();
                                save_safeguard_record(fan_safeguard.record());
                            } else if let Err(error) = write_fans(mode_fan_curves(mode)) {
                                eprintln!(
                                    "ASUS Power safeguard: failed to restore custom fan curves (will retry): {error}"
                                );
                                fan_safeguard.require_reconfirm();
                                save_safeguard_record(fan_safeguard.record());
                            } else {
                                clear_safeguard_record();
                                fan_safeguard.confirm_released();
                            }
                        }
                    }
                    SafeguardAction::None => {}
                }
            } else if fan_safeguard.is_active() {
                if let Some((_, mode)) = applied.as_ref() {
                    if let Ok(_guard) = lock() {
                        let handoff_ok = if uses_custom_fans(mode) {
                            clear_direct_fan_override_required(false).is_ok()
                        } else {
                            handoff_fans_to_firmware_required(true, false).is_ok()
                        };
                        if handoff_ok {
                            clear_safeguard_record();
                            fan_safeguard.reset();
                        }
                    }
                } else if fan_safeguard.override_pending
                    && let Ok(_guard) = lock()
                {
                    match apply_full_cooling_override() {
                        Ok(()) => {
                            let rec = fan_safeguard.record();
                            fan_safeguard.confirm_engaged(rec.cpu_triggered, rec.gpu_triggered);
                            save_safeguard_record(fan_safeguard.record());
                        }
                        Err(error) => {
                            eprintln!(
                                "ASUS Power safeguard: failed to confirm 100% cooling during recovery (will retry): {error}"
                            );
                        }
                    }
                }
            } else {
                fan_safeguard.reset();
            }
        } else if fan_safeguard.is_active()
            && let Ok(_guard) = lock()
            && handoff_fans_to_firmware_required(true, false).is_ok()
        {
            clear_safeguard_record();
            fan_safeguard.reset();
        }
        let fast_poll = controller.is_some()
            || fan_safeguard.is_active()
            || applied
                .as_ref()
                .is_some_and(|(_, mode)| needs_fan_safeguard(mode));
        crate::daemon::sleep_interruptible(Duration::from_secs(if fast_poll { 2 } else { 3 }));
    }
    if let Some(controller) = controller {
        controller.restore(true);
    }
    let _ = fs::remove_file("/var/lib/asus-power-omarchy/thermal-status.json");
    Ok(())
}

fn run_shutdown_handoff(
    fan_safeguard: &mut FanSafeguard,
    needs_supervision: bool,
) -> Result<()> {
    let require_curve = needs_supervision || fan_safeguard.is_active();
    shutdown_fan_handoff(
        fan_safeguard,
        needs_supervision,
        Path::new(SAFEGUARD_STATE),
        || {
            let mut last_error = None;
            for attempt in 0..3 {
                match lock().and_then(|_guard| handoff_fans_to_firmware_required(require_curve, false)) {
                    Ok(()) => return Ok(()),
                    Err(error) => {
                        last_error = Some(error);
                        if attempt < 2 {
                            std::thread::sleep(Duration::from_millis(150));
                        }
                    }
                }
            }
            Err(last_error.unwrap_or_else(|| "Firmware fan handoff failed.".into()))
        },
        || {
            let _guard = lock();
            apply_full_cooling_override()
        },
    )
}

/// Hands custom fan curves back to firmware automatic control on daemon shutdown.
/// Preserves durable recovery state, enforces safe cooling, and returns an error
/// whenever firmware handoff cannot be confirmed.
fn shutdown_fan_handoff(
    fan_safeguard: &mut FanSafeguard,
    needs_supervision: bool,
    safeguard_path: &Path,
    handoff: impl FnOnce() -> Result<()>,
    enforce_cooling: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let had_persisted = load_safeguard_record_at(safeguard_path).is_some();
    if !fan_safeguard.is_active() && !needs_supervision && !had_persisted {
        return Ok(());
    }
    match handoff() {
        Ok(()) => {
            if fan_safeguard.is_active() {
                // Firmware auto control is confirmed while the daemon is stopped,
                // but keep durable recovery state with override_pending=true so a
                // service restart does not resume a low-duty custom curve without
                // valid cooldown confirmation.
                fan_safeguard.require_reconfirm();
                let _ = save_safeguard_record_at(safeguard_path, fan_safeguard.record());
            } else if had_persisted {
                clear_safeguard_record_at(safeguard_path);
            }
            Ok(())
        }
        Err(error) => {
            // Firmware handoff failed: preserve recovery state, enforce safe 100%
            // cooling so no low-duty curve is left unsupervised, and propagate
            // the failure rather than exiting cleanly.
            fan_safeguard.mark_recovery_pending();
            let _ = save_safeguard_record_at(safeguard_path, fan_safeguard.record());
            let cooling_note = match enforce_cooling() {
                Ok(()) => "safe 100% cooling confirmed".to_owned(),
                Err(cooling_err) => format!("safe cooling fallback incomplete: {cooling_err}"),
            };
            let message = format!(
                "ASUS Power safeguard: firmware fan handoff failed on shutdown ({error}); recovery state preserved ({cooling_note})"
            );
            eprintln!("{message}");
            Err(message)
        }
    }
}

pub(crate) fn watch() -> Result<()> {
    let mut fan_safeguard = FanSafeguard::from_persisted();
    let mut applied: Option<(u8, Mode)> = None;
    while !crate::daemon::stopping() {
        if let Err(error) = watch_loop(&mut fan_safeguard, &mut applied) {
            eprintln!("ASUS Power modes: {error}");
        }
        crate::daemon::sleep_interruptible(Duration::from_secs(5));
    }
    let needs_supervision = applied
        .as_ref()
        .is_some_and(|(_, mode)| needs_fan_safeguard(mode))
        || load_fan_control_state().is_active()
        || load()
            .ok()
            .flatten()
            .and_then(|db| db.get(db.mode).ok().cloned())
            .is_some_and(|mode| needs_fan_safeguard(&mode));
    run_shutdown_handoff(&mut fan_safeguard, needs_supervision)
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_changes_leave_hardware_and_thermal_controls_untouched() {
        let mode = Mode::new(SILENT, "Custom");
        let mut edited = mode.clone();
        edited.name = "Work".into();
        edited.icon = Some("󰖔".into());
        assert!(mode.hardware_matches(&edited));
        assert!(mode.controls_match(&edited));
        edited.cpu_temp = Some(80);
        assert!(mode.hardware_matches(&edited));
        assert!(!mode.controls_match(&edited));
        edited.cpu_freq_mhz = Some(2500);
        assert!(!mode.hardware_matches(&edited));
    }

    #[test]
    fn heterogeneous_frequency_limits_reset_restore_and_roll_back_per_policy() {
        let dir = std::env::temp_dir().join(format!("asus-freq-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let paths = [dir.join("policy0"), dir.join("policy8")];
        for (path, max, current) in [
            (&paths[0], "4465261", "4000123"),
            (&paths[1], "3200000", "2900000"),
        ] {
            fs::create_dir(path).unwrap();
            fs::write(path.join("cpuinfo_max_freq"), max).unwrap();
            fs::write(path.join("scaling_min_freq"), "400000").unwrap();
            fs::write(path.join("scaling_max_freq"), current).unwrap();
        }
        let saved = Baseline {
            cpu_max_freq_khz_by_policy: snapshot_frequencies(&paths),
            ..Baseline::default()
        };
        let current = || {
            paths
                .each_ref()
                .map(|p| read::<u32>(p.join("scaling_max_freq")).unwrap())
        };
        assert!(crate::apply_frequencies(&paths, |_, _| 4_000_000).is_err());
        assert_eq!(current(), [4_000_123, 2_900_000]);
        crate::reset_frequency(&paths).unwrap();
        assert_eq!(current(), [4_465_261, 3_200_000]);
        let legacy: Baseline = serde_json::from_str(r#"{"cpu_max_freq_mhz":4200}"#).unwrap();
        legacy.restore_frequencies(&paths).unwrap();
        assert_eq!(current(), [4_200_000, 3_200_000]);
        saved.restore_frequencies(&paths).unwrap();
        assert_eq!(current(), [4_000_123, 2_900_000]);

        // Make the second policy unwritable after its old value has been read.
        let result = crate::apply_frequencies(&paths, |path, _| {
            if path == paths[1] {
                let file = path.join("scaling_max_freq");
                fs::remove_file(&file).unwrap();
                fs::create_dir(file).unwrap();
            }
            2_500_000
        });
        assert!(result.is_err());
        assert_eq!(
            read::<u32>(paths[0].join("scaling_max_freq")),
            Some(4_000_123)
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn assigning_inactive_battery_preserves_the_ac_mode_and_skips_hardware() {
        let mut db = Modes::default();
        db.select(TURBO, true).unwrap();
        db.assign(BALANCED, false, true, |_| {
            panic!("inactive source must not apply")
        })
        .unwrap();
        assert_eq!(db.mode, TURBO);
        assert_eq!(db.source(true), TURBO);
        assert_eq!(db.source(false), BALANCED);
    }

    #[test]
    fn assigning_active_ac_applies_only_that_source() {
        let mut db = Modes::default();
        db.assign(BALANCED, true, true, |mode| {
            assert_eq!(mode.base, BALANCED);
            Ok(())
        })
        .unwrap();
        assert_eq!(db.mode, BALANCED);
        assert_eq!(db.source(true), BALANCED);
        assert_eq!(db.source(false), SILENT);
    }

    #[test]
    fn built_ins_are_read_only_and_named_copies_require_a_unique_name() {
        let mut db = Modes::default();
        for id in 0..FIRST_CUSTOM {
            assert!(require_custom(id).is_err());
        }
        assert!(db.add(SILENT, "   ").is_err());
        assert!(db.add(SILENT, "sILent").is_err());
        assert!(db.add(EXTRA_SILENT, "extra silent").is_err());
        let custom = db.add(SILENT, " Battery cool ").unwrap();
        assert_eq!(db.get(custom).unwrap().name, "Battery cool");
        assert!(db.add(TURBO, "battery cool").is_err());
    }

    #[test]
    fn an_edited_legacy_preset_is_preserved_as_a_custom_mode() {
        let mut db = Modes::default();
        db.modes.get_mut(&SILENT).unwrap().cpu_temp = Some(79);
        db.mode_battery = SILENT;
        db.restore_presets().unwrap();
        assert_eq!(db.get(SILENT).unwrap().cpu_temp, None);
        let custom = db.get(db.mode_battery).unwrap();
        assert_eq!(custom.base, SILENT);
        assert_eq!(custom.cpu_temp, Some(79));
        assert_eq!(custom.name, "Silent (previous)");
    }

    #[test]
    fn clone_and_delete_preserve_source_assignments_with_asus_power_fallback() {
        let mut db = Modes::default();
        let id = db.add(TURBO, "Quiet games").unwrap();
        assert_eq!(id, FIRST_CUSTOM);
        assert_eq!(db.get(id).unwrap().base, TURBO);
        assert_eq!(db.ordered(), [EXTRA_SILENT, SILENT, BALANCED, TURBO, FIRST_CUSTOM]);
        db.select(id, false).unwrap();
        db.remove(id).unwrap();
        assert_eq!(db.source(false), BALANCED);
        assert_eq!(db.mode, BALANCED);
        assert!(db.remove(BALANCED).is_err());
        assert!(db.remove(EXTRA_SILENT).is_err());
    }

    #[test]
    fn extra_silent_is_builtin_read_only_and_targets_minimum_power() {
        let db = Modes::default();
        assert_eq!(db.ordered()[0], EXTRA_SILENT);
        assert!(require_custom(EXTRA_SILENT).is_err());
        let mode = db.get(EXTRA_SILENT).unwrap();
        assert_eq!(mode.name, EXTRA_SILENT_NAME);
        assert_eq!(mode.base, SILENT);
        assert_eq!(mode.icon.as_deref(), Some("󰖔"));
        assert_eq!(mode.cpu_governor.as_deref(), Some("powersave"));
        assert_eq!(mode.cpu_boost.as_deref(), Some("balanced"));
        assert_eq!(mode.cpu_temp, None);
        assert_eq!(mode.cpu_freq_mhz, None);
        assert_eq!(mode.gpu_mode.as_deref(), Some("eco"));
        assert_eq!(mode.display_refresh.as_deref(), Some("low"));
        assert_eq!(mode.display_overdrive, Some(false));
        assert_eq!(mode.pcie_aspm, None);
        assert!(!mode.power_apply);
        assert!(!mode.fans_apply);
    }

    #[test]
    fn curves_are_monotonic_and_respect_thermal_floor_without_forcing_100() {
        let curve = fix_curve([30, 20, 45, 50, 68, 72, 80, 82, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(curve[1], 30);
        assert_eq!(curve[14], 10);
        assert_eq!(curve[15], 14);
        assert!(curve[8..].windows(2).all(|p| p[0] <= p[1]));
    }

    #[test]
    fn duplicate_bios_tail_temps_spread_cleanly_to_95_c() {
        let balanced = spread_duplicate_temps([55, 62, 66, 70, 74, 78, 78, 78, 1, 9, 18, 27, 36, 60, 60, 60]);
        assert_eq!(&balanced[0..8], &[55, 62, 66, 70, 74, 78, 87, 95]);
        assert_eq!(&balanced[8..16], &[1, 9, 18, 27, 36, 60, 60, 60]);
        let silent = spread_duplicate_temps([55, 62, 66, 70, 74, 78, 82, 82, 1, 5, 9, 14, 18, 23, 31, 31]);
        assert_eq!(&silent[0..8], &[55, 62, 66, 70, 74, 78, 82, 95]);
        assert_eq!(&silent[8..16], &[1, 5, 9, 14, 18, 23, 31, 31]);
    }

    #[test]
    fn fan_safeguard_engages_on_sustained_high_temp_and_releases_with_hysteresis() {
        let t0 = std::time::Instant::now();
        let thresholds = crate::safety::ThermalThresholds::default();
        let mut sg = FanSafeguard::default();
        // Below 97 C does not trigger.
        assert_eq!(sg.evaluate(t0, Some(96.0), None, thresholds), SafeguardAction::None);
        assert_eq!(
            sg.evaluate(t0 + Duration::from_secs(3), Some(96.5), None, thresholds),
            SafeguardAction::None
        );
        // Brief spike >= 97 C does not trigger immediately.
        assert_eq!(
            sg.evaluate(t0 + Duration::from_secs(4), Some(97.5), None, thresholds),
            SafeguardAction::None
        );
        assert!(!sg.engaged);
        // Sustained >= 97 C requests engagement but does not mark engaged until confirmed.
        assert_eq!(
            sg.evaluate(t0 + Duration::from_secs(6), Some(97.2), None, thresholds),
            SafeguardAction::Engage {
                cpu_hot: true,
                gpu_hot: false
            }
        );
        assert!(!sg.engaged);
        // Without confirm_engaged(), the next poll retries Engage immediately.
        assert_eq!(
            sg.evaluate(t0 + Duration::from_secs(8), Some(97.3), None, thresholds),
            SafeguardAction::Engage {
                cpu_hot: true,
                gpu_hot: false
            }
        );
        sg.confirm_engaged(true, false);
        assert!(sg.engaged);
        // Missing reading from the triggering CPU sensor must retain full cooling.
        assert_eq!(
            sg.evaluate(t0 + Duration::from_secs(10), None, Some(60.0), thresholds),
            SafeguardAction::None
        );
        assert_eq!(
            sg.evaluate(t0 + Duration::from_secs(18), None, None, thresholds),
            SafeguardAction::None
        );
        assert!(sg.engaged);
        // Hysteresis band (95 C) stays engaged.
        assert_eq!(
            sg.evaluate(t0 + Duration::from_secs(20), Some(95.0), None, thresholds),
            SafeguardAction::None
        );
        assert!(sg.engaged);
        // Cooled to <= 94 C must hold for 5s before requesting release.
        assert_eq!(
            sg.evaluate(t0 + Duration::from_secs(22), Some(94.0), Some(75.0), thresholds),
            SafeguardAction::None
        );
        assert_eq!(
            sg.evaluate(t0 + Duration::from_secs(27), Some(93.5), Some(74.0), thresholds),
            SafeguardAction::Release
        );
        // Stays engaged until confirm_released() succeeds.
        assert!(sg.engaged);
        sg.confirm_released();
        assert!(!sg.engaged);
        // GPU overheating (>= 87 C) also triggers full cooling and requires GPU reading to release.
        assert_eq!(
            sg.evaluate(t0 + Duration::from_secs(30), Some(70.0), Some(87.5), thresholds),
            SafeguardAction::None
        );
        assert_eq!(
            sg.evaluate(t0 + Duration::from_secs(32), Some(72.0), Some(87.2), thresholds),
            SafeguardAction::Engage {
                cpu_hot: false,
                gpu_hot: true
            }
        );
        sg.confirm_engaged(false, true);
        // Missing GPU reading while GPU triggered must NOT release even if CPU is cool.
        assert_eq!(
            sg.evaluate(t0 + Duration::from_secs(40), Some(55.0), None, thresholds),
            SafeguardAction::None
        );
        assert_eq!(
            sg.evaluate(t0 + Duration::from_secs(48), Some(55.0), None, thresholds),
            SafeguardAction::None
        );
        assert!(sg.engaged);
        // Valid cool GPU reading held for 5s allows release.
        assert_eq!(
            sg.evaluate(t0 + Duration::from_secs(50), Some(55.0), Some(77.0), thresholds),
            SafeguardAction::None
        );
        assert_eq!(
            sg.evaluate(t0 + Duration::from_secs(55), Some(55.0), Some(76.0), thresholds),
            SafeguardAction::Release
        );
        sg.confirm_released();
        assert!(!sg.engaged);
    }

    #[test]
    fn fan_safeguard_skips_curves_that_already_reach_full_cooling() {
        let mut adequate = Mode::new(BALANCED, "Full Curve");
        adequate.fans_apply = true;
        let full = [30, 40, 50, 60, 70, 80, 88, 95, 0, 0, 10, 20, 35, 55, 80, 100];
        adequate.fan_cpu = Some(full);
        adequate.fan_gpu = Some(full);
        adequate.fan_mid = Some(full);
        assert!(!needs_fan_safeguard(&adequate));

        let mut quiet = adequate.clone();
        quiet.fan_cpu = Some([30, 40, 50, 60, 70, 80, 88, 95, 0, 0, 5, 10, 15, 25, 35, 45]);
        assert!(needs_fan_safeguard(&quiet));

        let mut bios_only = quiet;
        bios_only.fans_apply = false;
        assert!(!needs_fan_safeguard(&bios_only));
    }

    #[test]
    fn standalone_curve_enforces_full_cooling_when_daemon_is_inactive() {
        let quiet = [30, 40, 50, 60, 70, 80, 88, 95, 0, 0, 5, 10, 15, 25, 35, 40];
        assert_eq!(effective_curve(quiet, true)[15], 40);
        let fallback = effective_curve(quiet, false);
        assert_eq!(fallback[7], 95);
        assert_eq!(fallback[15], 100);
    }

    #[test]
    fn full_cooling_override_requires_every_channel_to_confirm_before_succeeding() {
        use std::os::unix::fs::PermissionsExt;

        let base = std::env::temp_dir().join(format!("asus-power-sg-chan-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let fan_dir = base.join("curve");
        let direct_dir = base.join("direct");
        fs::create_dir_all(&fan_dir).unwrap();
        fs::create_dir_all(&direct_dir).unwrap();

        for idx in 1..=2 {
            fs::write(fan_dir.join(format!("pwm{idx}_enable")), "2\n").unwrap();
            for p in 1..=8 {
                fs::write(fan_dir.join(format!("pwm{idx}_auto_point{p}_temp")), "50\n").unwrap();
                fs::write(fan_dir.join(format!("pwm{idx}_auto_point{p}_pwm")), "0\n").unwrap();
            }
            fs::write(direct_dir.join(format!("pwm{idx}_enable")), "2\n").unwrap();
        }

        // Make one direct channel read-only so other channels succeed while pwm2 fails.
        let blocked = direct_dir.join("pwm2_enable");
        fs::set_permissions(&blocked, fs::Permissions::from_mode(0o444)).unwrap();

        let reqs = CoolingRequirements {
            require_curve: true,
            require_direct: true,
            curve_channels: vec![1, 2],
            direct_channels: vec![1, 2],
        };
        let err = apply_full_cooling_in(Some(&fan_dir), Some(&direct_dir), &reqs)
            .expect_err("partial channel failure must not report override as engaged");
        assert!(err.contains("pwm2_enable"), "unexpected error: {err}");
        // Working channels still received full cooling while the error forces a retry.
        assert_eq!(read::<u32>(fan_dir.join("pwm1_enable")), Some(1));
        assert_eq!(read::<u32>(fan_dir.join("pwm2_enable")), Some(1));
        assert_eq!(read::<u32>(direct_dir.join("pwm1_enable")), Some(0));

        // Once the failing channel becomes writable, all channels confirm cleanly.
        fs::set_permissions(&blocked, fs::Permissions::from_mode(0o644)).unwrap();
        apply_full_cooling_in(Some(&fan_dir), Some(&direct_dir), &reqs).unwrap();
        assert_eq!(read::<u32>(fan_dir.join("pwm1_auto_point8_pwm")), Some(255));
        assert_eq!(read::<u32>(fan_dir.join("pwm2_auto_point8_pwm")), Some(255));
        assert_eq!(read::<u32>(direct_dir.join("pwm2_enable")), Some(0));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn full_cooling_fails_when_any_previously_tracked_fan_control_is_missing() {
        let base = std::env::temp_dir().join(format!("asus-power-sg-missing-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let fan_dir = base.join("curve");
        let direct_dir = base.join("direct");
        fs::create_dir_all(&fan_dir).unwrap();
        fs::create_dir_all(&direct_dir).unwrap();

        // Only pwm1 exists on fan_dir, while previously tracked curve_channels had [1, 2].
        fs::write(fan_dir.join("pwm1_enable"), "1\n").unwrap();
        for p in 1..=8 {
            fs::write(fan_dir.join(format!("pwm1_auto_point{p}_temp")), "50\n").unwrap();
            fs::write(fan_dir.join(format!("pwm1_auto_point{p}_pwm")), "64\n").unwrap();
        }
        fs::write(direct_dir.join("pwm1_enable"), "2\n").unwrap();
        fs::write(direct_dir.join("pwm2_enable"), "2\n").unwrap();

        let reqs = CoolingRequirements {
            require_curve: true,
            require_direct: true,
            curve_channels: vec![1, 2],
            direct_channels: vec![1, 2],
        };

        // Case 1: Missing tracked curve channel pwm2 while pwm1 and direct_dir succeed.
        let err = apply_full_cooling_in(Some(&fan_dir), Some(&direct_dir), &reqs)
            .expect_err("missing tracked fan_hwmon pwm2 must keep retry active");
        assert!(err.contains("fan_hwmon pwm2_enable is unavailable"), "{err}");
        // Available channels still received 100% cooling while error keeps retry active.
        assert_eq!(read::<u32>(fan_dir.join("pwm1_auto_point8_pwm")), Some(255));
        assert_eq!(read::<u32>(direct_dir.join("pwm1_enable")), Some(0));
        assert_eq!(read::<u32>(direct_dir.join("pwm2_enable")), Some(0));

        // Case 2: Entire curve hwmon missing while direct_dir succeeds.
        fs::write(direct_dir.join("pwm1_enable"), "2\n").unwrap();
        let err = apply_full_cooling_in(None, Some(&direct_dir), &reqs)
            .expect_err("missing tracked fan_hwmon interface must keep retry active");
        assert!(err.contains("Custom fan curve hwmon interface is unavailable"), "{err}");
        assert_eq!(read::<u32>(direct_dir.join("pwm1_enable")), Some(0));

        // Case 3: Tracked direct channel missing while fan_dir succeeds.
        fs::write(fan_dir.join("pwm2_enable"), "1\n").unwrap();
        for p in 1..=8 {
            fs::write(fan_dir.join(format!("pwm2_auto_point{p}_temp")), "50\n").unwrap();
            fs::write(fan_dir.join(format!("pwm2_auto_point{p}_pwm")), "64\n").unwrap();
        }
        fs::remove_file(direct_dir.join("pwm2_enable")).unwrap();
        let err = apply_full_cooling_in(Some(&fan_dir), Some(&direct_dir), &reqs)
            .expect_err("missing tracked direct pwm2 must keep retry active");
        assert!(err.contains("asus_hwmon pwm2_enable is unavailable"), "{err}");
        assert_eq!(read::<u32>(fan_dir.join("pwm2_auto_point8_pwm")), Some(255));

        // Case 4: Entire direct hwmon missing while fan_dir succeeds.
        let err = apply_full_cooling_in(Some(&fan_dir), None, &reqs)
            .expect_err("missing tracked direct hwmon must keep retry active");
        assert!(err.contains("Direct fan control hwmon interface is unavailable"), "{err}");

        // Once all tracked controls reappear, cooling confirms cleanly.
        fs::write(direct_dir.join("pwm2_enable"), "2\n").unwrap();
        apply_full_cooling_in(Some(&fan_dir), Some(&direct_dir), &reqs).unwrap();
        assert_eq!(read::<u32>(direct_dir.join("pwm2_enable")), Some(0));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn fan_safeguard_retains_override_across_transitions_until_valid_cooldown() {
        let t0 = std::time::Instant::now();
        let thresholds = crate::safety::ThermalThresholds::default();
        let mut sg = FanSafeguard::default();

        // Trigger and confirm engagement on CPU >= 97 C.
        assert_eq!(sg.evaluate(t0, Some(97.5), None, thresholds), SafeguardAction::None);
        assert_eq!(
            sg.evaluate(t0 + Duration::from_secs(2), Some(97.5), None, thresholds),
            SafeguardAction::Engage {
                cpu_hot: true,
                gpu_hot: false
            }
        );
        sg.confirm_engaged(true, false);
        assert!(sg.engaged);

        // Simulate a power/profile/resume transition where full cooling must be re-confirmed.
        sg.require_reconfirm();
        assert!(sg.is_active());
        assert!(!sg.engaged);
        assert!(sg.override_pending);

        // Even with missing readings or cool temp, pending override immediately retries Engage
        // instead of clearing back to the custom curve.
        assert_eq!(
            sg.evaluate(t0 + Duration::from_secs(4), None, None, thresholds),
            SafeguardAction::Engage {
                cpu_hot: true,
                gpu_hot: false
            }
        );
        assert_eq!(
            sg.evaluate(t0 + Duration::from_secs(6), Some(80.0), None, thresholds),
            SafeguardAction::Engage {
                cpu_hot: true,
                gpu_hot: false
            }
        );

        // After re-confirmation succeeds, missing CPU reading still retains full cooling.
        sg.confirm_engaged(true, false);
        assert!(sg.engaged);
        assert!(!sg.override_pending);
        assert_eq!(
            sg.evaluate(t0 + Duration::from_secs(12), None, Some(60.0), thresholds),
            SafeguardAction::None
        );

        // Only a valid cool reading from the triggering CPU sensor held for 5s releases.
        assert_eq!(
            sg.evaluate(t0 + Duration::from_secs(14), Some(90.0), None, thresholds),
            SafeguardAction::None
        );
        assert_eq!(
            sg.evaluate(t0 + Duration::from_secs(19), Some(89.0), None, thresholds),
            SafeguardAction::Release
        );
        sg.confirm_released();
        assert!(!sg.is_active());
    }

    #[test]
    fn failed_first_engage_keeps_pending_override_and_triggers_when_sensor_disappears() {
        let dir = std::env::temp_dir().join(format!("asus-power-sg-persist-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let state = dir.join("safeguard.json");

        let t0 = std::time::Instant::now();
        let thresholds = crate::safety::ThermalThresholds::default();
        let mut sg = FanSafeguard::default();

        // Hold CPU >= 97 C for 2s to trigger first engage attempt.
        assert_eq!(sg.evaluate(t0, Some(97.5), None, thresholds), SafeguardAction::None);
        assert_eq!(
            sg.evaluate(t0 + Duration::from_secs(2), Some(97.5), None, thresholds),
            SafeguardAction::Engage {
                cpu_hot: true,
                gpu_hot: false
            }
        );
        assert!(!sg.engaged);
        assert!(sg.override_pending);
        assert!(sg.cpu_triggered);
        assert!(!sg.gpu_triggered);

        // Persist pending state before hardware write, then simulate write failure
        // (do NOT call confirm_engaged).
        save_safeguard_record_at(&state, sg.record()).unwrap();
        let persisted = load_safeguard_record_at(&state).expect("pending state must be persisted");
        assert!(persisted.override_pending);
        assert!(persisted.cpu_triggered);
        assert!(!persisted.engaged);

        // Triggering sensor disappears before retry: retry MUST NOT be lost.
        assert_eq!(
            sg.evaluate(t0 + Duration::from_secs(4), None, None, thresholds),
            SafeguardAction::Engage {
                cpu_hot: true,
                gpu_hot: false
            }
        );

        // Service restart while retry is still pending restores the pending override
        // and triggering sensor from durable state.
        let mut restarted = FanSafeguard::from_record(load_safeguard_record_at(&state));
        assert!(restarted.override_pending);
        assert!(restarted.cpu_triggered);
        assert!(!restarted.engaged);
        assert_eq!(
            restarted.evaluate(t0 + Duration::from_secs(6), None, Some(60.0), thresholds),
            SafeguardAction::Engage {
                cpu_hot: true,
                gpu_hot: false
            }
        );

        // Once cooling confirms, missing CPU sensor still prevents release.
        restarted.confirm_engaged(true, false);
        assert!(restarted.engaged);
        assert!(!restarted.override_pending);
        assert_eq!(
            restarted.evaluate(t0 + Duration::from_secs(12), None, Some(60.0), thresholds),
            SafeguardAction::None
        );

        // Valid cool CPU reading held 5s allows release.
        assert_eq!(
            restarted.evaluate(t0 + Duration::from_secs(14), Some(88.0), Some(60.0), thresholds),
            SafeguardAction::None
        );
        assert_eq!(
            restarted.evaluate(t0 + Duration::from_secs(19), Some(88.0), Some(60.0), thresholds),
            SafeguardAction::Release
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn handoff_rejects_unavailable_fan_controls_when_custom_control_is_active() {
        let base = std::env::temp_dir().join(format!("asus-power-sg-unavail-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let empty_fan = base.join("empty-curve");
        fs::create_dir_all(&empty_fan).unwrap();

        // Missing hwmon root must error instead of silently returning None.
        let missing_root = base.join("does-not-exist");
        assert!(find_hwmon_in(&missing_root, "asus_custom_fan_curve").is_err());

        // Active custom curves require curve hwmon to be present and confirm == 2.
        let curve_reqs = HandoffRequirements {
            require_curve: true,
            require_direct: false,
            require_any: true,
            curve_channels: vec![1, 2],
            direct_channels: vec![],
        };
        assert!(handoff_fans_to_firmware_in(None, None, &curve_reqs).is_err());
        assert!(handoff_fans_to_firmware_in(Some(&empty_fan), None, &curve_reqs).is_err());

        // Missing a previously recorded channel fails even if another channel confirms 2.
        fs::write(empty_fan.join("pwm1_enable"), "2\n").unwrap();
        let err = handoff_fans_to_firmware_in(Some(&empty_fan), None, &curve_reqs)
            .expect_err("missing recorded pwm2_enable must fail handoff");
        assert!(err.contains("pwm2_enable"));

        // Active direct override requires direct hwmon to be present and confirm == 2.
        fs::write(empty_fan.join("pwm2_enable"), "2\n").unwrap();
        let direct_reqs = HandoffRequirements {
            require_curve: true,
            require_direct: true,
            require_any: true,
            curve_channels: vec![1, 2],
            direct_channels: vec![1],
        };
        assert!(handoff_fans_to_firmware_in(Some(&empty_fan), None, &direct_reqs).is_err());

        // Safeguard-only requirement with no controllable hwmon must also fail.
        let sg_only = HandoffRequirements {
            require_curve: false,
            require_direct: false,
            require_any: true,
            curve_channels: vec![],
            direct_channels: vec![],
        };
        assert!(handoff_fans_to_firmware_in(None, None, &sg_only).is_err());

        // When no custom fan control or safeguard was ever active, absent hwmon succeeds.
        assert!(handoff_fans_to_firmware_in(None, None, &HandoffRequirements::default()).is_ok());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn shutdown_handoff_preserves_recovery_state_enforces_safe_cooling_and_errors_on_failure() {
        use std::os::unix::fs::PermissionsExt;

        let base = std::env::temp_dir().join(format!("asus-power-sg-handoff-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let fan_dir = base.join("curve");
        let direct_dir = base.join("direct");
        let state = base.join("safeguard.json");
        fs::create_dir_all(&fan_dir).unwrap();
        fs::create_dir_all(&direct_dir).unwrap();

        fs::write(fan_dir.join("pwm1_enable"), "1\n").unwrap();
        for p in 1..=8 {
            fs::write(fan_dir.join(format!("pwm1_auto_point{p}_temp")), "50\n").unwrap();
            fs::write(fan_dir.join(format!("pwm1_auto_point{p}_pwm")), "64\n").unwrap();
        }
        // Start with direct override inactive (2) on a cool low-duty curve;
        // make fan_hwmon/pwm1_enable unwritable so firmware handoff fails.
        fs::write(direct_dir.join("pwm1_enable"), "2\n").unwrap();
        let blocked = fan_dir.join("pwm1_enable");
        fs::set_permissions(&blocked, fs::Permissions::from_mode(0o444)).unwrap();

        let reqs = HandoffRequirements {
            require_curve: true,
            require_direct: false,
            require_any: true,
            curve_channels: vec![1],
            direct_channels: vec![],
        };
        let mut sg = FanSafeguard::default();
        let cooling_reqs = CoolingRequirements {
            require_curve: true,
            require_direct: false,
            curve_channels: vec![1],
            direct_channels: vec![],
        };
        let res = shutdown_fan_handoff(
            &mut sg,
            true,
            &state,
            || handoff_fans_to_firmware_in(Some(&fan_dir), Some(&direct_dir), &reqs),
            || apply_full_cooling_in(Some(&fan_dir), Some(&direct_dir), &cooling_reqs),
        );
        assert!(res.is_err(), "failed firmware handoff must return Err");
        // Safe cooling must have been enforced on both curve points and direct channel
        // even though pwm1_enable rejected writes!
        assert_eq!(read::<u32>(fan_dir.join("pwm1_auto_point8_pwm")), Some(255));
        assert_eq!(read::<u32>(direct_dir.join("pwm1_enable")), Some(0));
        // Recovery state must be persisted so the next start recovers.
        let rec = load_safeguard_record_at(&state).expect("recovery state must be preserved");
        assert!(rec.override_pending);
        assert!(!rec.engaged);

        // Make fan_hwmon writable: firmware handoff succeeds on every channel.
        fs::set_permissions(&blocked, fs::Permissions::from_mode(0o644)).unwrap();
        let mut active_overheat = FanSafeguard::default();
        active_overheat.confirm_engaged(true, false);
        let mut cooling_called = false;
        let res = shutdown_fan_handoff(
            &mut active_overheat,
            true,
            &state,
            || handoff_fans_to_firmware_in(Some(&fan_dir), Some(&direct_dir), &reqs),
            || {
                cooling_called = true;
                Ok(())
            },
        );
        assert!(res.is_ok());
        assert!(!cooling_called);
        assert_eq!(read::<u32>(fan_dir.join("pwm1_enable")), Some(2));
        assert_eq!(read::<u32>(direct_dir.join("pwm1_enable")), Some(2));
        // Active uncooled overheat still retains pending recovery state across restart.
        let rec = load_safeguard_record_at(&state).expect("uncooled overheat must survive restart");
        assert!(rec.override_pending);
        assert!(rec.cpu_triggered);

        // Cool shutdown with no active overheat clears stale recovery state once handoff succeeds.
        fs::write(fan_dir.join("pwm1_enable"), "1\n").unwrap();
        let mut cool_sg = FanSafeguard::default();
        let res = shutdown_fan_handoff(
            &mut cool_sg,
            true,
            &state,
            || handoff_fans_to_firmware_in(Some(&fan_dir), Some(&direct_dir), &reqs),
            || panic!("safe cooling fallback must not run when handoff succeeds"),
        );
        assert!(res.is_ok());
        assert_eq!(read::<u32>(fan_dir.join("pwm1_enable")), Some(2));
        assert!(load_safeguard_record_at(&state).is_none());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn failed_firmware_reset_that_reads_back_2_is_never_treated_as_success_on_retry() {
        let base = std::env::temp_dir().join(format!("asus-power-sg-readback2-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let fan_dir = base.join("curve");
        let direct_dir = base.join("direct");
        let state = base.join("safeguard.json");
        fs::create_dir_all(&fan_dir).unwrap();
        fs::create_dir_all(&direct_dir).unwrap();

        let fan_enable = fan_dir.join("pwm1_enable");
        let direct_enable = direct_dir.join("pwm1_enable");
        fs::write(&fan_enable, "1\n").unwrap();
        for p in 1..=8 {
            fs::write(fan_dir.join(format!("pwm1_auto_point{p}_temp")), "50\n").unwrap();
            fs::write(fan_dir.join(format!("pwm1_auto_point{p}_pwm")), "64\n").unwrap();
        }
        fs::write(&direct_enable, "0\n").unwrap();

        let reqs = HandoffRequirements {
            require_curve: true,
            require_direct: true,
            require_any: true,
            curve_channels: vec![1],
            direct_channels: vec![1],
        };

        // Simulate Linux asus-wmi: writing 2 updates the driver's in-memory flag
        // (so sysfs immediately reads back 2) even though the firmware WMI call fails.
        let mut fan_reset_writes = 0usize;
        let mut direct_writes = 0usize;
        for _attempt in 0..3 {
            let err = handoff_fans_to_firmware_with(
                Some(&fan_dir),
                Some(&direct_dir),
                &reqs,
                |path, val| {
                    if path == fan_enable {
                        if val == 2 {
                            fan_reset_writes += 1;
                            // Driver updates in-memory flag to 2 before failing WMI call.
                            fs::write(path, "2\n").unwrap();
                            return Err("EIO: firmware WMI reset failed".into());
                        }
                        return write_value(path, val);
                    }
                    if path == direct_enable {
                        direct_writes += 1;
                        return write_value(path, val);
                    }
                    write_value(path, val)
                },
            )
            .expect_err("failed firmware write reading back 2 must fail every retry");
            assert!(err.contains("firmware WMI reset failed"));
            // Sysfs already reads back 2, yet direct 100% cooling must NOT be released.
            assert_eq!(read::<u32>(&fan_enable), Some(2));
            assert_eq!(read::<u32>(&direct_enable), Some(0));
        }
        assert_eq!(
            fan_reset_writes, 3,
            "every retry must re-issue the firmware reset write instead of trusting readback == 2"
        );
        assert_eq!(
            direct_writes, 0,
            "direct cooling must not be touched while custom curve reset fails"
        );

        // Now simulate shutdown_fan_handoff seeing the same failed-reset-reading-2 path:
        // recovery state must stay persisted and shutdown must return Err.
        let mut sg = FanSafeguard::default();
        sg.confirm_engaged(true, false);
        save_safeguard_record_at(&state, sg.record()).unwrap();
        let res = shutdown_fan_handoff(
            &mut sg,
            true,
            &state,
            || {
                handoff_fans_to_firmware_with(
                    Some(&fan_dir),
                    Some(&direct_dir),
                    &reqs,
                    |path, val| {
                        if path == fan_enable && val == 2 {
                            fs::write(path, "2\n").unwrap();
                            return Err("EIO: firmware WMI reset failed".into());
                        }
                        write_value(path, val)
                    },
                )
            },
            || {
                apply_full_cooling_in(
                    Some(&fan_dir),
                    Some(&direct_dir),
                    &CoolingRequirements {
                        require_curve: true,
                        require_direct: true,
                        curve_channels: vec![1],
                        direct_channels: vec![1],
                    },
                )
            },
        );
        assert!(res.is_err());
        assert_eq!(read::<u32>(&fan_enable), Some(1));
        assert_eq!(read::<u32>(fan_dir.join("pwm1_auto_point8_pwm")), Some(255));
        assert_eq!(read::<u32>(&direct_enable), Some(0));
        let rec = load_safeguard_record_at(&state).expect("recovery state must be preserved");
        assert!(rec.override_pending);
        assert!(rec.cpu_triggered);

        // Simulate direct-channel reset failing after writing cached 2: retry must also
        // refuse to treat readback == 2 as success.
        let mut direct_reset_writes = 0usize;
        for _attempt in 0..2 {
            let err = handoff_fans_to_firmware_with(
                Some(&fan_dir),
                Some(&direct_dir),
                &reqs,
                |path, val| {
                    if path == direct_enable && val == 2 {
                        direct_reset_writes += 1;
                        fs::write(path, "2\n").unwrap();
                        return Err("EIO: direct reset failed".into());
                    }
                    write_value(path, val)
                },
            )
            .expect_err("failed direct reset reading back 2 must fail every retry");
            assert!(err.contains("direct reset failed"));
            assert_eq!(read::<u32>(&direct_enable), Some(2));
        }
        assert_eq!(direct_reset_writes, 2);

        // Once both firmware writes genuinely succeed, handoff confirms cleanly even when
        // both files already read back 2 beforehand.
        let mut final_fan_writes = 0usize;
        let mut final_direct_writes = 0usize;
        handoff_fans_to_firmware_with(
            Some(&fan_dir),
            Some(&direct_dir),
            &reqs,
            |path, val| {
                if path == fan_enable && val == 2 {
                    final_fan_writes += 1;
                } else if path == direct_enable && val == 2 {
                    final_direct_writes += 1;
                }
                write_value(path, val)
            },
        )
        .unwrap();
        assert_eq!(final_fan_writes, 1);
        assert_eq!(final_direct_writes, 1);

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn full_cooling_commits_staged_curve_via_enable_1_without_direct_override() {
        let base = std::env::temp_dir().join(format!("asus-power-sg-commit1-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let fan_dir = base.join("curve");
        fs::create_dir_all(&fan_dir).unwrap();

        let fan_enable = fan_dir.join("pwm1_enable");
        fs::write(&fan_enable, "2\n").unwrap();
        for p in 1..=8 {
            fs::write(fan_dir.join(format!("pwm1_auto_point{p}_temp")), "50\n").unwrap();
            fs::write(fan_dir.join(format!("pwm1_auto_point{p}_pwm")), "64\n").unwrap();
        }

        // System with NO direct override (direct_dir = None) where pwm_enable=2 fails
        // while pwm_enable=1 succeeds: staging MAX_CURVE + enable=1 must apply 100% curve.
        let reqs = CoolingRequirements {
            require_curve: true,
            require_direct: false,
            curve_channels: vec![1],
            direct_channels: vec![],
        };
        let mut wrote_enable_1 = false;
        apply_full_cooling_with(Some(&fan_dir), None, &reqs, |path, val| {
            if val == 2 {
                return Err("EIO: pwm_enable=2 unsupported/failing".into());
            }
            if path == fan_enable && val == 1 {
                wrote_enable_1 = true;
            }
            write_value(path, val)
        })
        .unwrap();
        assert!(wrote_enable_1);
        assert_eq!(read::<u32>(&fan_enable), Some(1));
        assert_eq!(read::<u32>(fan_dir.join("pwm1_auto_point8_pwm")), Some(255));

        // If pwm_enable=1 also fails, staging curve points alone must NEVER succeed.
        let err = apply_full_cooling_with(Some(&fan_dir), None, &reqs, |path, val| {
            if path == fan_enable && val == 1 {
                return Err("EIO: enable=1 failed".into());
            }
            write_value(path, val)
        })
        .expect_err("staging points without successful enable=1 must fail");
        assert!(err.contains("enable=1 failed"));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn corrupted_safeguard_file_fails_closed_as_pending_override() {
        let dir = std::env::temp_dir().join(format!("asus-power-sg-corrupt-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let state = dir.join("safeguard.json");

        assert!(load_safeguard_record_at(&state).is_none());
        fs::write(&state, b"{not valid json").unwrap();
        let rec = load_safeguard_record_at(&state)
            .expect("corrupted safeguard file must fail closed as active recovery");
        assert!(rec.override_pending);
        assert!(!rec.engaged);

        let fc_path = dir.join("fan-control.json");
        assert!(!load_fan_control_state_at(&fc_path).is_active());
        fs::write(&fc_path, b"corrupt").unwrap();
        let fc = load_fan_control_state_at(&fc_path);
        assert!(fc.is_active());
        assert!(fc.corrupted);

        let _ = fs::remove_dir_all(&dir);
    }
}
