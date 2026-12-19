//! Define battery values used throughout the gateway.
//!
//! Battery power uses signed watts. A positive value means charge. A
//! negative value means discharge. State of charge (SoC) is a percentage
//! between 0 and 100.
//!
//! # Example
//!
//! Use the sign of a power value to determine its direction. In this example,
//! the battery supplies 250 W.
//!
//! ```
//! use tibber_victron_ems_domain::BatteryPower;
//!
//! let power = BatteryPower::from_watts(-250);
//! assert!(power.is_discharging());
//! assert_eq!(power.watts(), -250);
//! ```

#![no_std]
#![forbid(unsafe_code)]

/// Battery power in watts. Positive is charging, negative is discharging.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BatteryPower(i32);

impl BatteryPower {
    /// Create a signed battery power value in watts. Positive values mean charging and
    /// negative values mean discharging.
    pub const fn from_watts(watts: i32) -> Self {
        Self(watts)
    }

    /// Return the signed battery power in watts.
    pub const fn watts(self) -> i32 {
        self.0
    }

    /// Return true when the battery power represents charging.
    pub const fn is_charging(self) -> bool {
        self.0 > 0
    }

    /// Return true when the battery power represents discharging.
    pub const fn is_discharging(self) -> bool {
        self.0 < 0
    }
}

/// Battery state of charge as a whole percentage from 0 to 100.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StateOfCharge(u8);

impl StateOfCharge {
    /// Create a state of charge from a whole percentage from 0 to 100.
    ///
    /// # Example
    ///
    /// Check a reading before it enters the control calculation. A reading of 100
    /// means full. A reading of 101 cannot become a state of charge.
    ///
    /// ```
    /// use tibber_victron_ems_domain::StateOfCharge;
    ///
    /// assert_eq!(StateOfCharge::from_percent(100).unwrap().percent(), 100);
    /// assert_eq!(StateOfCharge::from_percent(101), None);
    /// ```
    pub const fn from_percent(percent: u8) -> Option<Self> {
        if percent <= 100 {
            Some(Self(percent))
        } else {
            None
        }
    }

    /// Return the state of charge as a whole percentage.
    pub const fn percent(self) -> u8 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::{BatteryPower, StateOfCharge};

    /// Check that positive power means charging.
    #[test]
    fn positive_power_is_charging() {
        let power = BatteryPower::from_watts(1500);
        assert!(power.is_charging());
        assert!(!power.is_discharging());
        assert_eq!(power.watts(), 1500);
    }

    /// Check that negative power means discharging.
    #[test]
    fn negative_power_is_discharging() {
        let power = BatteryPower::from_watts(-1500);
        assert!(power.is_discharging());
        assert!(!power.is_charging());
        assert_eq!(power.watts(), -1500);
    }

    /// Check that zero power means neither charging nor discharging.
    #[test]
    fn zero_power_is_idle() {
        let power = BatteryPower::from_watts(0);
        assert!(!power.is_charging());
        assert!(!power.is_discharging());
    }

    /// Check that a state of charge includes both 0 and 100 percent.
    #[test]
    fn state_of_charge_accepts_inclusive_bounds() {
        for percent in [0, 100] {
            assert_eq!(
                StateOfCharge::from_percent(percent).map(StateOfCharge::percent),
                Some(percent),
            );
        }
    }

    /// Check that a percentage above 100 cannot produce a state of charge.
    #[test]
    fn state_of_charge_rejects_out_of_range_percentages() {
        assert_eq!(StateOfCharge::from_percent(101), None);
        assert_eq!(StateOfCharge::from_percent(u8::MAX), None);
    }
}
