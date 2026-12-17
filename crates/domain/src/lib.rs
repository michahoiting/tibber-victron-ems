//! Hardware-independent battery concepts used by the energy management system.

#![no_std]
#![forbid(unsafe_code)]

/// Battery power in watts. Positive is charging, negative is discharging.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BatteryPower(i32);

impl BatteryPower {
    pub const fn from_watts(watts: i32) -> Self {
        Self(watts)
    }

    pub const fn watts(self) -> i32 {
        self.0
    }

    pub const fn is_charging(self) -> bool {
        self.0 > 0
    }

    pub const fn is_discharging(self) -> bool {
        self.0 < 0
    }
}

/// Battery state of charge as a whole percentage from 0 to 100.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StateOfCharge(u8);

impl StateOfCharge {
    /// Returns `None` if the percentage is outside the physical range.
    pub const fn from_percent(percent: u8) -> Option<Self> {
        if percent <= 100 {
            Some(Self(percent))
        } else {
            None
        }
    }

    pub const fn percent(self) -> u8 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::{BatteryPower, StateOfCharge};

    #[test]
    fn positive_power_is_charging() {
        let power = BatteryPower::from_watts(1500);
        assert!(power.is_charging());
        assert!(!power.is_discharging());
        assert_eq!(power.watts(), 1500);
    }

    #[test]
    fn negative_power_is_discharging() {
        let power = BatteryPower::from_watts(-1500);
        assert!(power.is_discharging());
        assert!(!power.is_charging());
        assert_eq!(power.watts(), -1500);
    }

    #[test]
    fn zero_power_is_idle() {
        let power = BatteryPower::from_watts(0);
        assert!(!power.is_charging());
        assert!(!power.is_discharging());
    }

    #[test]
    fn state_of_charge_accepts_inclusive_bounds() {
        for percent in [0, 100] {
            assert_eq!(
                StateOfCharge::from_percent(percent).map(StateOfCharge::percent),
                Some(percent),
            );
        }
    }

    #[test]
    fn state_of_charge_rejects_out_of_range_percentages() {
        assert_eq!(StateOfCharge::from_percent(101), None);
        assert_eq!(StateOfCharge::from_percent(u8::MAX), None);
    }
}
