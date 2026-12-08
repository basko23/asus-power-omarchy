// SPDX-License-Identifier: GPL-3.0-only
// Temperature feedback and CPU policy ladder ported from asus-power/thermal.py.

use crate::{Result, armoury_limit, cpu_temperature, modes, set_armoury};
use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, Instant};

const RAILS: [&str; 3] = ["ppt_pl1_spl", "ppt_pl2_sppt", "ppt_pl3_fppt"];
const EPP_RUNG: [&str; 4] = [
    "performance",
    "balance_performance",
    "balance_power",
    "power",
];
const fn seconds(n: u64) -> Duration {
    Duration::from_secs(n)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Rung {
    Epp(&'static str),
    BoostOff,
    GovernorDefault,
}

fn ladder(base: &modes::Mode, has_epp: bool, has_boost: bool, has_governor: bool) -> Vec<Rung> {
    let mut rungs = Vec::new();
    if base.cpu_governor.as_deref() == Some("performance") {
        if has_boost && modes::boost(base) {
            rungs.push(Rung::BoostOff);
        }
        if has_governor {
            rungs.push(Rung::GovernorDefault);
            if has_epp {
                rungs.extend(EPP_RUNG[2..].iter().map(|value| Rung::Epp(value)));
            }
        }
    } else {
        if has_epp {
            let from = EPP_RUNG
                .iter()
                .position(|&epp| epp == modes::epp(base))
                .unwrap_or(3)
                + 1;
            rungs.extend(EPP_RUNG[from..].iter().map(|value| Rung::Epp(value)));
        }
        if has_boost && modes::boost(base) {
            rungs.push(Rung::BoostOff);
        }
    }
    rungs
}

struct Rail {
    ceiling: u32,
    written: Option<u32>,
    explicit: bool,
}

pub(crate) struct Controller {
    base: modes::Mode,
    bridge: Option<crate::smu::Bridge>,
    smu_left: Option<u8>,
    target: u8,
    rails: BTreeMap<&'static str, Rail>,
    rungs: Vec<Rung>,
    stage: usize,
    stage_at: Instant,
    last_tick: Option<Instant>,
    cool_since: Option<Instant>,
    floor_since: Option<Instant>,
    over_since: Option<Instant>,
    released: Option<Instant>,
    escalated: Option<Instant>,
    recover_at: Option<Instant>,
    release_dwell: Duration,
    resync: VecDeque<Instant>,
    error: Option<String>,
}

impl Controller {
    pub(crate) fn new(mode: &modes::Mode, now: Instant) -> Option<Self> {
        let target = mode
            .cpu_temp
            .filter(|value| *value < 96)?
            .clamp(crate::safety::CPU_TEMP_MIN, crate::safety::CPU_TEMP_MAX);
        let rails: BTreeMap<_, _> = RAILS
            .into_iter()
            .zip(RAILS.map(armoury_limit))
            .filter_map(|(name, limit)| {
                let limit = limit?;
                (limit.min < limit.max).then(|| {
                    (
                        name,
                        Rail {
                            ceiling: limit.current.clamp(limit.min, limit.max),
                            written: None,
                            explicit: mode.power().any(|(setting, _)| setting == name),
                        },
                    )
                })
            })
            .collect();
        let bridge = crate::smu::Bridge::start(target, now).unwrap_or_else(|error| {
            eprintln!("CPU temperature: SMU unavailable ({error}); using power feedback.");
            None
        });
        if bridge.is_none() && !rails.contains_key(RAILS[0]) {
            return None;
        }
        let rungs = ladder(
            mode,
            crate::cpu_setting("energy_performance_preference").is_some(),
            std::path::Path::new(crate::BOOST).exists(),
            crate::cpu_setting("scaling_governor").is_some(),
        );
        Some(Self {
            base: mode.clone(),
            bridge,
            smu_left: None,
            target,
            rails,
            rungs,
            stage: 0,
            stage_at: now,
            last_tick: None,
            cool_since: None,
            floor_since: None,
            over_since: None,
            released: None,
            escalated: None,
            recover_at: None,
            release_dwell: seconds(20),
            resync: VecDeque::new(),
            error: None,
        })
    }

    fn set_stage(&self, stage: usize) -> Result<()> {
        let mut governor = self.base.cpu_governor.as_deref().unwrap_or("default");
        let mut boost = modes::boost(&self.base);
        let mut epp = modes::epp(&self.base);
        for rung in &self.rungs[..stage] {
            match rung {
                Rung::BoostOff => boost = false,
                Rung::GovernorDefault => {
                    governor = "default";
                    epp = "balance_performance";
                }
                Rung::Epp(value) => epp = value,
            }
        }
        modes::policy(governor, boost, epp)
    }

    fn escalate(&mut self, now: Instant) {
        self.stage_at = now;
        if let Err(error) = self.set_stage(self.stage + 1) {
            eprintln!(
                "CPU temperature: skipped {:?}: {error}",
                self.rungs[self.stage]
            );
            self.rungs.remove(self.stage);
            return;
        }
        self.stage += 1;
        self.escalated = Some(now);
        if let Some(released) = self.released.take() {
            self.release_dwell = if now.duration_since(released) < seconds(60) {
                (self.release_dwell * 2).min(seconds(320))
            } else {
                seconds(20)
            };
        }
    }

    fn floor(&self, name: &str, minimum: u32, ceiling: u32) -> u32 {
        if name == RAILS[0] {
            self.base
                .cpu_temp_floor_w
                .unwrap_or(minimum)
                .min(ceiling)
                .max(minimum)
        } else {
            minimum
        }
    }

    fn move_rails(&mut self, now: Instant, delta: i32) -> Result<bool> {
        let names = if delta < 0 {
            RAILS
        } else {
            [RAILS[2], RAILS[1], RAILS[0]]
        };
        let mut at_floor = true;
        for name in names {
            let Some(rail) = self.rails.get_mut(name) else {
                continue;
            };
            let mut range =
                armoury_limit(name).ok_or("ASUS power controls changed; power caps retained.")?;
            let expected = rail.written.unwrap_or(rail.ceiling);
            if range.current != expected {
                if (range.min..=rail.ceiling).contains(&range.current) {
                    rail.written = (range.current != rail.ceiling).then_some(range.current);
                } else if rail.explicit {
                    while self
                        .resync
                        .front()
                        .is_some_and(|time| now.duration_since(*time) >= seconds(60))
                    {
                        self.resync.pop_front();
                    }
                    if self.resync.len() == 3 {
                        return Err("Power limits changed externally; controller stopped.".into());
                    }
                    self.resync.push_back(now);
                    set_armoury(name, expected)?;
                    range.current = expected;
                } else {
                    rail.ceiling = range.current.clamp(range.min, range.max);
                }
            }
            let ceiling = rail.ceiling;
            let floor = self.floor(name, range.min, ceiling);
            let mut value = range
                .current
                .saturating_add_signed(delta)
                .min(ceiling)
                .max(floor);
            if delta < 0 {
                value = value.min(range.current);
            }
            if value != range.current {
                self.rails.get_mut(name).expect("known rail").written = Some(value);
                set_armoury(name, value)?;
            }
            at_floor &= value <= floor;
        }
        Ok(at_floor)
    }

    fn run_tick(&mut self, now: Instant) -> Result<()> {
        let measured = cpu_temperature()
            .filter(|v| (1.0..=125.0).contains(v))
            .ok_or("CPU temperature sensor unavailable; power caps retained.")?
            .round() as i32;
        let error = measured - i32::from(self.target);
        if error >= 1 {
            self.cool_since = None;
            let at_floor = self.move_rails(now, -(2 * error).clamp(2, 6))?;
            if !at_floor {
                self.floor_since = None;
                self.over_since = None;
                return Ok(());
            }
            let floor_since = *self.floor_since.get_or_insert(now);
            if error < 5 {
                self.over_since = None;
            } else {
                self.over_since.get_or_insert(now);
            }
            if self
                .over_since
                .is_some_and(|time| now.duration_since(time) >= seconds(3))
            {
                while self.rungs[self.stage..].contains(&Rung::BoostOff) {
                    self.escalate(now);
                }
            }
            if self.stage < self.rungs.len()
                && now.duration_since(floor_since) >= seconds(10)
                && now.duration_since(self.stage_at) >= seconds(15)
            {
                self.escalate(now);
            }
        } else if error <= -3 {
            self.floor_since = None;
            self.over_since = None;
            let cool_since = *self.cool_since.get_or_insert(now);
            if self.stage == 0
                && self
                    .recover_at
                    .is_none_or(|t| now.duration_since(t) >= seconds(2))
            {
                self.recover_at = Some(now);
                self.move_rails(now, 2)?;
            } else if self.stage > 0
                && now.duration_since(cool_since) >= seconds(20)
                && now.duration_since(self.stage_at) >= seconds(15)
                && self
                    .escalated
                    .is_none_or(|t| now.duration_since(t) >= self.release_dwell)
            {
                self.stage_at = now;
                self.set_stage(self.stage - 1)?;
                self.stage -= 1;
                self.released = Some(now);
            }
        } else {
            self.cool_since = None;
            self.floor_since = None;
            self.over_since = None;
        }
        Ok(())
    }

    pub(crate) fn tick(&mut self, now: Instant) {
        if let Some(bridge) = self.bridge.as_mut() {
            match bridge.tick(now) {
                Ok(()) => return,
                Err(error) => {
                    eprintln!("CPU temperature: SMU unavailable ({error}); using power feedback.");
                    self.bridge.take().expect("active bridge").stop(false);
                    self.smu_left = Some(self.target);
                }
            }
        }
        if !self.rails.contains_key(RAILS[0]) {
            self.error = Some("ASUS power limits with valid ranges are unavailable.".into());
            return;
        }
        if self.error.is_some()
            || self
                .last_tick
                .is_some_and(|time| now.duration_since(time) < seconds(1))
        {
            return;
        }
        self.last_tick = Some(now);
        if let Err(error) = self.run_tick(now) {
            eprintln!("CPU temperature: {error}");
            self.error = Some(error);
        }
    }

    pub(crate) fn restore(mut self, writes_valid: bool) {
        if let Some(bridge) = self.bridge.take() {
            bridge.stop(true);
        }
        if !writes_valid {
            return;
        }
        for name in RAILS.into_iter().rev() {
            if let Some(rail) = self.rails.get(name)
                && let Some(written) = rail.written
                && armoury_limit(name).is_some_and(|range| {
                    range.current == written
                        && written != rail.ceiling
                        && range.check(rail.ceiling).is_ok()
                })
                && let Err(error) = set_armoury(name, rail.ceiling)
            {
                eprintln!("Restore {name}: {error}");
            }
        }
        if self.stage > 0
            && let Err(error) = self.set_stage(0)
        {
            eprintln!("Restore CPU policy: {error}");
        }
    }

    pub(crate) fn status(&self) -> serde_json::Value {
        serde_json::json!({"target": self.target, "control": if self.bridge.is_some() { "smu-bridge" } else { "power-feedback" },
            "applied": self.bridge.as_ref().map(|_| self.target),
            "smu_left": self.smu_left,
            "state": if self.error.is_some() { "error" } else if self.floor_since.is_some() { "limited" } else { "active" },
            "error": self.error, "stage": self.stage, "stage_max": self.rungs.len(),
            "release_dwell_s": self.release_dwell.as_secs()})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn performance_must_leave_fixed_epp_governor_after_boost_is_disabled() {
        let mut mode = modes::Mode::default();
        mode.cpu_governor = Some("performance".into());
        assert_eq!(
            ladder(&mode, true, true, true),
            [
                Rung::BoostOff,
                Rung::GovernorDefault,
                Rung::Epp("balance_power"),
                Rung::Epp("power")
            ]
        );
        mode.cpu_governor = Some("powersave".into());
        mode.cpu_boost = Some("aggressive".into());
        assert_eq!(
            ladder(&mode, true, true, true),
            [
                Rung::Epp("balance_power"),
                Rung::Epp("power"),
                Rung::BoostOff
            ]
        );
    }
}
