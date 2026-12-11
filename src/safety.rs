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
pub(crate) const GPU_CLOCK_MIN: u32 = 210;
pub(crate) const CHARGE_MIN: u32 = 40;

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
    }
}
