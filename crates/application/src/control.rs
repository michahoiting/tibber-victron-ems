//! Compute a bounded grid power target from battery intent and measurements.
//!
//! A setpoint is a target that a controller sends to an actuator. The
//! controller estimates the grid power required for the request. It then
//! uses measured battery power to correct the estimate within the site and
//! equipment limits.
//!
//! # Example
//!
//! For 800 W of load and 300 W of solar production, the net load is 500 W.
//! A request to charge at 200 W gives an initial grid estimate of 700 W
//! before feedback, constraints and the rate limit apply.

use crate::{GridLimits, SiteLimits, dispatch::GridCharging};
use tibber_victron_ems_domain::{BatteryPower, StateOfCharge};

/// Zero in either direction represents a permission denial.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PowerLimits {
    pub charge_watts: u32,
    pub discharge_watts: u32,
}

#[derive(Clone, Copy)]
pub struct Feedback {
    pub load_watts: u32,
    pub pv_watts: u32,
    pub battery_power: BatteryPower,
    pub grid_watts: i32,
    pub soc: StateOfCharge,
    /// Age of the oldest required reading, including the dynamic limits.
    pub age_ms: u32,
    pub bms: PowerLimits,
    pub inverter: PowerLimits,
}

#[derive(Clone, Copy)]
pub struct Tuning {
    pub proportional_per_mille: u16,
    /// Integral gain per second.
    pub integral_per_mille: u16,
    pub max_correction_watts: u32,
    pub slew_watts_per_second: u32,
    pub max_sample_age_ms: u32,
    pub max_step_ms: u32,
    pub pv_reserve_watts: u32,
    /// Conservative AC/DC bound used to translate a DC discharge ceiling.
    pub min_discharge_efficiency_per_mille: u16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Target {
    pub battery: BatteryPower,
    pub grid_charging: GridCharging,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Release {
    BadFeedback,
    PvImportDetected,
    NoSafeSetpoint,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Setpoint {
    pub grid_watts: i32,
    pub limited_battery: BatteryPower,
}

pub struct Controller {
    site: SiteLimits,
    grid_bounds_watts: (i64, i64),
    tuning: Tuning,
    target: Option<Target>,
    /// Integral correction in microwatts.
    integral: i64,
    last_issued: Option<i32>,
}

impl Controller {
    /// Create a controller for a site with supported aggregate grid power limits.
    /// Reject invalid tuning or unsupported limits before evaluating any setpoint.
    pub fn new(site: SiteLimits, tuning: Tuning) -> Option<Self> {
        let GridLimits::AggregatePower {
            max_import_watts,
            max_export_watts,
        } = site.grid
        else {
            return None;
        };
        (site.is_valid()
            && tuning.slew_watts_per_second > 0
            && tuning.slew_watts_per_second <= i32::MAX as u32
            && (1..=10_000).contains(&tuning.max_step_ms)
            && tuning.max_step_ms <= tuning.max_sample_age_ms
            && (1..=1000).contains(&tuning.min_discharge_efficiency_per_mille))
        .then_some(Self {
            site,
            grid_bounds_watts: (-i64::from(max_export_watts), i64::from(max_import_watts)),
            tuning,
            target: None,
            integral: 0,
            last_issued: None,
        })
    }

    /// Call on loss of control or release. A new session starts from measured grid flow.
    pub fn reset(&mut self) {
        self.target = None;
        self.integral = 0;
        self.last_issued = None;
    }

    /// Evaluate one target against verified feedback and the elapsed step time in milliseconds.
    /// Apply a returned setpoint immediately. On error, the controller clears its
    /// history and tells the caller to release control.
    ///
    /// # Example
    ///
    /// Supply grid power, load, and PV power from the same observation. If the
    /// observation is now too old, the controller returns a release reason instead
    /// of using old grid power to correct the next target.
    pub fn step(
        &mut self,
        target: Target,
        feedback: Option<Feedback>,
        elapsed_ms: u32,
    ) -> Result<Setpoint, Release> {
        let result = self.calculate(target, feedback, elapsed_ms);
        if result.is_err() {
            self.reset();
        }
        result
    }

    /// Calculate the requested power from site demand, feed-forward, and feedback
    /// correction.
    fn calculate(
        &mut self,
        target: Target,
        feedback: Option<Feedback>,
        elapsed_ms: u32,
    ) -> Result<Setpoint, Release> {
        let sample = feedback.ok_or(Release::BadFeedback)?;
        if elapsed_ms == 0
            || elapsed_ms > self.tuning.max_step_ms
            || sample.age_ms > self.tuning.max_sample_age_ms
            || [
                sample.load_watts,
                sample.pv_watts,
                sample.bms.charge_watts,
                sample.bms.discharge_watts,
                sample.inverter.charge_watts,
                sample.inverter.discharge_watts,
            ]
            .into_iter()
            .any(|value| value > i32::MAX as u32)
        {
            return Err(Release::BadFeedback);
        }

        let base = i64::from(sample.load_watts) - i64::from(sample.pv_watts);
        let measured = i64::from(sample.battery_power.watts());
        let measured_ac = i64::from(sample.grid_watts) - base;
        // A synchronized sample cannot show AC and DC exchange in opposite directions.
        // Allow a zero on either side for quantization at very small loads.
        if (measured > 0 && measured_ac < 0) || (measured < 0 && measured_ac > 0) {
            return Err(Release::BadFeedback);
        }
        let mut charge = i64::from(
            self.site
                .max_charge_watts
                .min(sample.bms.charge_watts)
                .min(sample.inverter.charge_watts),
        );
        let mut discharge = i64::from(
            self.site
                .max_discharge_watts
                .min(sample.bms.discharge_watts)
                .min(sample.inverter.discharge_watts),
        );
        if sample.soc.percent() >= self.site.max_charge_percent.percent() {
            charge = 0;
        }
        if sample.soc.percent() <= self.site.min_charge_percent.percent() {
            discharge = 0;
        }

        let requested = i64::from(target.battery.watts());
        let pv_charging = target.grid_charging == GridCharging::PvOnly && requested > 0;
        if pv_charging {
            if measured > 0 && sample.grid_watts > 0 {
                return Err(Release::PvImportDetected);
            }
            charge = charge.min((-base - i64::from(self.tuning.pv_reserve_watts)).max(0));
        }

        let limited = requested.clamp(-discharge, charge);
        // Keep feedback from reversing the requested battery direction. DC limits remain
        // conservative in grid/AC units across the configured conversion efficiency range.
        let min_ac = if limited < 0 {
            -discharge * i64::from(self.tuning.min_discharge_efficiency_per_mille) / 1000
        } else {
            0
        };
        let max_ac = if limited > 0 { charge } else { 0 };
        let lower_grid = (base + min_ac).max(self.grid_bounds_watts.0);
        let upper_grid = (base + max_ac).min(self.grid_bounds_watts.1);
        let previous = i64::from(self.last_issued.unwrap_or(sample.grid_watts));
        let slew = i64::from(self.tuning.slew_watts_per_second) * i64::from(elapsed_ms) / 1000;
        let lower = lower_grid.max(previous - slew);
        let upper = upper_grid.min(previous + slew);
        if lower > upper {
            return Err(Release::NoSafeSetpoint);
        }

        if self.target != Some(target) {
            self.target = Some(target);
            self.integral = 0;
        }
        let error = limited - measured;
        let max_correction = i64::from(self.tuning.max_correction_watts);
        let p = error * i64::from(self.tuning.proportional_per_mille) / 1000;
        let delta = error * i64::from(self.tuning.integral_per_mille) * i64::from(elapsed_ms);
        let integral_limit = max_correction * 1_000_000;
        let candidate = (self.integral + delta).clamp(-integral_limit, integral_limit);
        let feed_forward = base + limited;
        let correction = p + candidate / 1_000_000;
        let candidate_output = feed_forward + correction.clamp(-max_correction, max_correction);
        if !((delta > 0 && (candidate_output > upper || correction > max_correction))
            || (delta < 0 && (candidate_output < lower || correction < -max_correction)))
        {
            self.integral = candidate;
        }
        let correction = (p + self.integral / 1_000_000).clamp(-max_correction, max_correction);
        let grid_watts = (feed_forward + correction).clamp(lower, upper) as i32;
        self.last_issued = Some(grid_watts);
        Ok(Setpoint {
            grid_watts,
            limited_battery: BatteryPower::from_watts(limited as i32),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a validated state of charge for a control test.
    fn soc(percent: u8) -> StateOfCharge {
        StateOfCharge::from_percent(percent).unwrap()
    }

    /// Construct the default test site limits.
    fn site() -> SiteLimits {
        SiteLimits {
            max_charge_watts: 4000,
            max_discharge_watts: 4000,
            grid: GridLimits::AggregatePower {
                max_import_watts: 6000,
                max_export_watts: 6000,
            },
            min_charge_percent: soc(10),
            max_charge_percent: soc(90),
        }
    }

    /// Construct repeatable tuning for the control tests.
    fn tuning() -> Tuning {
        Tuning {
            proportional_per_mille: 0,
            integral_per_mille: 0,
            max_correction_watts: 500,
            slew_watts_per_second: 6000,
            max_sample_age_ms: 10_000,
            max_step_ms: 1000,
            pv_reserve_watts: 50,
            min_discharge_efficiency_per_mille: 950,
        }
    }

    /// Build a timestamped plant observation for the selected test values.
    fn sample() -> Feedback {
        Feedback {
            load_watts: 800,
            pv_watts: 0,
            battery_power: BatteryPower::from_watts(0),
            grid_watts: 800,
            soc: soc(50),
            age_ms: 0,
            bms: PowerLimits {
                charge_watts: 4000,
                discharge_watts: 4000,
            },
            inverter: PowerLimits {
                charge_watts: 4000,
                discharge_watts: 4000,
            },
        }
    }

    /// Extract the power target from a test result expected to allow control.
    fn target(watts: i32) -> Target {
        Target {
            battery: BatteryPower::from_watts(watts),
            grid_charging: GridCharging::Allowed,
        }
    }

    /// Check that signed battery power feeds forward and that PV is counted once.
    #[test]
    fn feed_forward_uses_signed_battery_power_and_counts_pv_once() {
        for (battery, pv_watts, expected) in
            [(3000, 0, 3800), (3000, 2000, 1800), (-3000, 0, -2200)]
        {
            let mut controller = Controller::new(site(), tuning()).unwrap();
            let feedback = Feedback {
                pv_watts,
                grid_watts: 800 - pv_watts as i32,
                ..sample()
            };
            assert_eq!(
                controller
                    .step(target(battery), Some(feedback), 1000)
                    .unwrap()
                    .grid_watts,
                expected
            );
        }
    }

    /// Check that the integrator follows achieved slew and clears its correction when the
    /// target changes.
    #[test]
    fn integrator_respects_actual_slew_and_resets_on_changed_target() {
        let mut controller = Controller::new(
            site(),
            Tuning {
                proportional_per_mille: 300,
                integral_per_mille: 200,
                slew_watts_per_second: 500,
                ..tuning()
            },
        )
        .unwrap();
        for grid in [1300, 1800, 2300, 2800] {
            assert_eq!(
                controller
                    .step(target(3000), Some(sample()), 1000)
                    .unwrap()
                    .grid_watts,
                grid
            );
            assert_eq!(controller.integral, 0);
        }
        let tracking = Feedback {
            battery_power: BatteryPower::from_watts(2800),
            grid_watts: 3750,
            ..sample()
        };
        for _ in 0..10 {
            controller.step(target(3000), Some(tracking), 1000).unwrap();
        }
        assert!(controller.integral > 0);
        let last = controller.last_issued.unwrap();
        let change = controller.step(target(2400), Some(tracking), 1000).unwrap();
        assert_eq!(change.grid_watts, last - 500);
        assert_eq!(controller.integral, 0);
        assert_eq!(
            controller.step(target(2400), None, 1000),
            Err(Release::BadFeedback)
        );
        assert_eq!(
            controller
                .step(target(2400), Some(sample()), 1000)
                .unwrap()
                .grid_watts,
            1300
        );
    }

    /// Check both charge and discharge against the site, inverter, BMS, and state-of-charge
    /// limits.
    #[test]
    fn verified_site_inverter_and_bms_limits_and_soc_bound_both_directions() {
        let limits = SiteLimits {
            grid: GridLimits::AggregatePower {
                max_import_watts: 1100,
                max_export_watts: 0,
            },
            ..site()
        };
        let mut controller = Controller::new(limits, tuning()).unwrap();
        let mut feedback = sample();
        feedback.bms.charge_watts = 0;
        assert_eq!(
            controller
                .step(target(3500), Some(feedback), 1000)
                .unwrap()
                .grid_watts,
            800
        );
        feedback.bms.charge_watts = 500;
        feedback.inverter.charge_watts = 400;
        let command = controller.step(target(3500), Some(feedback), 1000).unwrap();
        assert_eq!(
            (command.grid_watts, command.limited_battery.watts()),
            (1100, 400)
        );
        feedback.soc = soc(90);
        assert_eq!(
            controller
                .step(target(3500), Some(feedback), 1000)
                .unwrap()
                .grid_watts,
            800
        );
        let mut feedback = sample();
        feedback.inverter.discharge_watts = 2000;
        let command = controller
            .step(target(-3500), Some(feedback), 1000)
            .unwrap();
        assert_eq!(
            (command.grid_watts, command.limited_battery.watts()),
            (0, -2000)
        );
        feedback.soc = soc(10);
        assert_eq!(
            controller
                .step(target(-3500), Some(feedback), 1000)
                .unwrap()
                .grid_watts,
            800
        );
        feedback.pv_watts = 1600;
        feedback.grid_watts = -800;
        assert_eq!(
            controller.step(target(-3500), Some(feedback), 1000),
            Err(Release::NoSafeSetpoint)
        );
    }

    /// Check that bad, stale, or contradictory observations prevent dispatch.
    #[test]
    fn invalid_or_stale_feedback_and_wrong_signs_inhibit_dispatch() {
        let mut controller = Controller::new(site(), tuning()).unwrap();
        let mut invalid_limits = sample();
        invalid_limits.bms.charge_watts = u32::MAX;
        for feedback in [
            Feedback {
                age_ms: 10_001,
                ..sample()
            },
            invalid_limits,
            Feedback {
                battery_power: BatteryPower::from_watts(500),
                grid_watts: 0,
                ..sample()
            },
            Feedback {
                battery_power: BatteryPower::from_watts(-500),
                grid_watts: 900,
                ..sample()
            },
        ] {
            assert_eq!(
                controller.step(target(1000), Some(feedback), 1000),
                Err(Release::BadFeedback)
            );
        }
    }

    /// Check that PV-only control protects the reserve and suspends charging if the site
    /// imports power.
    #[test]
    fn pv_only_protects_reserve_and_releases_when_importing_while_charging() {
        let mut controller = Controller::new(site(), tuning()).unwrap();
        let target = Target {
            grid_charging: GridCharging::PvOnly,
            ..target(3000)
        };
        let sunny = Feedback {
            pv_watts: 2000,
            grid_watts: -1200,
            ..sample()
        };
        let command = controller.step(target, Some(sunny), 1000).unwrap();
        assert_eq!(
            (command.grid_watts, command.limited_battery.watts()),
            (-50, 1150)
        );
        let cloud = Feedback {
            pv_watts: 600,
            grid_watts: 200,
            ..sample()
        };
        let importing = Feedback {
            battery_power: BatteryPower::from_watts(500),
            grid_watts: 727,
            ..cloud
        };
        assert_eq!(
            controller.step(target, Some(importing), 1000),
            Err(Release::PvImportDetected)
        );
        let command = controller.step(target, Some(cloud), 1000).unwrap();
        assert_eq!(
            (command.grid_watts, command.limited_battery.watts()),
            (200, 0)
        );
    }
}
