// SPDX-License-Identifier: GPL-3.0-only

use crate::Limit;

// These are conservative application limits, intersected with device limits.
// The firmware's independent thermal protections remain in charge.
pub(crate) const CPU_TEMP_MIN: u8 = 75;
pub(crate) const CPU_TEMP_MAX: u8 = 95;
pub(crate) const FAN_TEMP_MIN: u8 = 20;
pub(crate) const FAN_FULL_TEMP: u8 = 95;
pub(crate) const FAN_MIN_DUTY: u8 = 0;
pub(crate) const FAN_RAMP_START: u8 = 75;
pub(crate) const SAFEGUARD_CPU_DEFAULT: u8 = 97;
pub(crate) const SAFEGUARD_GPU_DEFAULT: u8 = 87;
pub(crate) const GPU_CLOCK_MIN: u32 = 210;
pub(crate) const CHARGE_MIN: u32 = 40;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ThermalThresholds {
    pub cpu_crit: Option<u8>,
    pub cpu_trigger: u8,
    pub cpu_release: u8,
    pub cpu_source: &'static str,
    pub gpu_crit: Option<u8>,
    pub gpu_trigger: u8,
    pub gpu_release: u8,
    pub gpu_source: &'static str,
}

impl Default for ThermalThresholds {
    fn default() -> Self {
        Self {
            cpu_crit: None,
            cpu_trigger: SAFEGUARD_CPU_DEFAULT,
            cpu_release: SAFEGUARD_CPU_DEFAULT - 3,
            cpu_source: "default",
            gpu_crit: None,
            gpu_trigger: SAFEGUARD_GPU_DEFAULT,
            gpu_release: SAFEGUARD_GPU_DEFAULT - 9,
            gpu_source: "default",
        }
    }
}

pub(crate) fn compute_cpu_thresholds(hwmon_crit: Option<u8>) -> (Option<u8>, u8, u8, &'static str) {
    if let Some(crit) = hwmon_crit.filter(|&t| (75..=115).contains(&t)) {
        let trigger = crit.saturating_sub(3).clamp(80, 102);
        (Some(crit), trigger, trigger.saturating_sub(3), "hwmon")
    } else {
        (
            None,
            SAFEGUARD_CPU_DEFAULT,
            SAFEGUARD_CPU_DEFAULT - 3,
            "default",
        )
    }
}

pub(crate) fn compute_gpu_thresholds(
    armoury_max: Option<u8>,
    nvidia_crit: Option<u8>,
) -> (Option<u8>, u8, u8, &'static str) {
    if let Some(max_t) = armoury_max.filter(|&t| (70..=100).contains(&t)) {
        let trigger = max_t.clamp(75, 95);
        (Some(max_t), trigger, trigger.saturating_sub(9), "armoury")
    } else if let Some(crit) = nvidia_crit.filter(|&t| (70..=110).contains(&t)) {
        let trigger = crit.saturating_sub(3).clamp(75, 95);
        (Some(crit), trigger, trigger.saturating_sub(9), "nvidia-smi")
    } else {
        (
            None,
            SAFEGUARD_GPU_DEFAULT,
            SAFEGUARD_GPU_DEFAULT - 9,
            "default",
        )
    }
}

pub(crate) fn resolve_thermal_thresholds(
    cpu_hwmon_crit: Option<u8>,
    gpu_armoury_max: Option<u8>,
    gpu_nvidia_crit: Option<u8>,
) -> ThermalThresholds {
    let (cpu_crit, cpu_trigger, cpu_release, cpu_source) = compute_cpu_thresholds(cpu_hwmon_crit);
    let (gpu_crit, gpu_trigger, gpu_release, gpu_source) =
        compute_gpu_thresholds(gpu_armoury_max, gpu_nvidia_crit);
    ThermalThresholds {
        cpu_crit,
        cpu_trigger,
        cpu_release,
        cpu_source,
        gpu_crit,
        gpu_trigger,
        gpu_release,
        gpu_source,
    }
}

pub(crate) fn firmware_range(name: &str, range: Limit, factory: u32) -> Option<Limit> {
    if factory < range.min || factory > range.max {
        return None;
    }
    let (min, max) = if name == "nv_temp_target" {
        (range.min.max(60), factory.min(85))
    } else {
        (range.min, factory)
    };
    (min <= max).then_some(Limit {
        current: range.current,
        min,
        max,
    })
}

pub(crate) fn gpu_power_range(
    current: u32,
    reported_min: u32,
    reported_max: u32,
    factory: u32,
) -> Option<Limit> {
    if factory < reported_min || factory > reported_max {
        return None;
    }
    // A mobile driver's reported lower bound can be 1 W. Keep a useful
    // reduction window without treating such a sentinel as an operating point.
    let min = reported_min.max(factory.saturating_mul(3).div_ceil(4));
    let max = factory;
    (min <= max).then_some(Limit { current, min, max })
}

pub(crate) fn gpu_clock_range(stock_max: u32) -> Option<Limit> {
    let min = GPU_CLOCK_MIN.max(stock_max.div_ceil(2));
    (stock_max > min).then_some(Limit {
        current: stock_max,
        min,
        max: stock_max,
    })
}

pub(crate) fn fan_floor(temp: u8) -> u8 {
    (FAN_MIN_DUTY + temp.saturating_sub(FAN_RAMP_START).min(20) * 2).min(100)
}

pub(crate) fn guarded_curve(mut curve: [u8; 16]) -> [u8; 16] {
    for index in 0..8 {
        curve[index] = curve[index].clamp(FAN_TEMP_MIN, FAN_FULL_TEMP);
        if index > 0 {
            curve[index] = curve[index].max(curve[index - 1]);
        }
        let floor = fan_floor(curve[index]);
        curve[index + 8] = curve[index + 8].clamp(floor, 100);
        if index > 0 {
            curve[index + 8] = curve[index + 8].max(curve[index + 7]);
        }
    }
    curve
}

/// Hardware fallback when the background thermal safeguard daemon is not active:
/// guarantees full 100% cooling at the hottest curve point so a quiet custom
/// curve can never leave the laptop without high-temperature protection.
pub(crate) fn guarded_curve_standalone(curve: [u8; 16]) -> [u8; 16] {
    let mut curve = guarded_curve(curve);
    curve[7] = FAN_FULL_TEMP;
    curve[15] = 100;
    curve
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn firmware_ceiling_never_exceeds_factory_and_ignores_invalid_metadata() {
        let limits = |min, max| Limit {
            current: 35,
            min,
            max,
        };
        assert_eq!(
            firmware_range("ppt_pl1_spl", limits(15, 80), 35)
                .unwrap()
                .max,
            35
        );
        assert!(firmware_range("ppt_pl1_spl", limits(15, 80), 0).is_none());
        assert_eq!(
            firmware_range("nv_temp_target", limits(50, 95), 87)
                .unwrap()
                .max,
            85
        );
    }

    #[test]
    fn ga503qm_gpu_does_not_accept_the_one_watt_or_dynamic_boost_endpoints() {
        let range = gpu_power_range(80, 1, 95, 80).unwrap();
        assert_eq!((range.min, range.max), (60, 80));
        assert!(range.check(1).is_err());
        assert!(range.check(95).is_err());
    }

    #[test]
    fn custom_fan_curve_meets_thermal_floor_and_allows_non_100_final_point() {
        let guarded = guarded_curve([30, 40, 50, 60, 70, 80, 90, 110, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(&guarded[8..], &[0, 0, 0, 0, 0, 10, 30, 40]);
        assert_eq!(guarded[7], 95);
        // Stock Silent/Balanced/Turbo presets keep their natural peak duty instead of forcing 100%.
        let balanced = guarded_curve([55, 62, 66, 70, 74, 78, 78, 78, 1, 9, 18, 27, 36, 60, 60, 60]);
        assert_eq!(balanced[15], 60);

        // Standalone hardware fallback (when the daemon watchdog is not running) enforces 100% at 95 °C.
        let standalone = guarded_curve_standalone([0; 16]);
        assert_eq!(standalone[7], FAN_FULL_TEMP);
        assert_eq!(standalone[15], 100);
        assert!(standalone[8..].windows(2).all(|pair| pair[0] <= pair[1]));
    }

    #[test]
    fn resolves_hardware_thermal_thresholds_with_safe_fallbacks() {
        // Intel coretemp reporting 100 C crit -> trigger at 97 C, release at 94 C.
        let intel = resolve_thermal_thresholds(Some(100), Some(87), None);
        assert_eq!(intel.cpu_crit, Some(100));
        assert_eq!(intel.cpu_trigger, 97);
        assert_eq!(intel.cpu_release, 94);
        assert_eq!(intel.cpu_source, "hwmon");
        assert_eq!(intel.gpu_crit, Some(87));
        assert_eq!(intel.gpu_trigger, 87);
        assert_eq!(intel.gpu_release, 78);
        assert_eq!(intel.gpu_source, "armoury");

        // AMD k10temp with no crit file + sleeping dGPU -> safe defaults (97 / 94 C, GPU 87 / 78 C).
        let ryzen_idle = resolve_thermal_thresholds(None, None, None);
        assert_eq!(ryzen_idle.cpu_trigger, 97);
        assert_eq!(ryzen_idle.cpu_release, 94);
        assert_eq!(ryzen_idle.cpu_source, "default");
        assert_eq!(ryzen_idle.gpu_trigger, 87);
        assert_eq!(ryzen_idle.gpu_release, 78);
        assert_eq!(ryzen_idle.gpu_source, "default");

        // Active NVIDIA GPU reporting 91 C slowdown/max operating temp -> trigger at 88 C.
        let nv = resolve_thermal_thresholds(Some(105), None, Some(91));
        assert_eq!(nv.cpu_trigger, 102);
        assert_eq!(nv.gpu_crit, Some(91));
        assert_eq!(nv.gpu_trigger, 88);
        assert_eq!(nv.gpu_release, 79);
        assert_eq!(nv.gpu_source, "nvidia-smi");
    }
}
