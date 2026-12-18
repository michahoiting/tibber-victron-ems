//! Decode test register writes into portable dispatch commands.
//!
//! A synthetic profile defines the test mode codes, flag values, word order
//! and scale. These inputs let the fixture check the dispatch service under
//! different encodings.
//!
//! # Example
//!
//! Configure 10 W per unit and a high-word-first order. A target with
//! words zero and 300 requests 3000 W. A single target word cannot replace
//! a complete command.

use core::num::NonZeroU32;
use tibber_victron_ems_application::dispatch::{
    Dispatch, DispatchCommand, DispatchLimits, DispatchStatus, DispatchWrite, GridCharging, Health,
    ReadDispatch, ReleaseRequired, Tick, TickDispatch, WriteDispatch, WriteError,
};
use tibber_victron_ems_domain::BatteryPower;
use tibber_victron_ems_protocol_modbus::{Exception, words::decode_scaled_i32};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WordOrder {
    HighWordFirst,
    LowWordFirst,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SyntheticProfile {
    pub word_order: WordOrder,
    pub watts_per_unit: NonZeroU32,
    pub active_mode: u16,
    pub standby_mode: u16,
    pub grid_allowed_flags: u16,
    pub pv_only_flags: u16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProfileError {
    DuplicateModes,
    DuplicateFlags,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SyntheticTarget {
    Complete([u16; 2]),
    Partial,
}

/// One write transaction. Target words from different transactions never combine.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SyntheticWrite {
    Enable,
    Disable,
    Standby {
        mode: u16,
    },
    Commit {
        mode: u16,
        flags: u16,
        target: SyntheticTarget,
        lease_ms: u32,
    },
    Renew,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SyntheticError {
    UnsupportedMode,
    UnsupportedFlags,
    PartialTarget,
    InvalidPower,
    Dispatch(WriteError),
}

pub struct SyntheticDispatch {
    profile: SyntheticProfile,
    service: Dispatch,
}

impl SyntheticDispatch {
    /// Initialize simulated dispatch using the selected register profile and operating
    /// limits.
    pub fn new(
        profile: SyntheticProfile,
        limits: DispatchLimits,
        now: Tick,
    ) -> Result<Self, ProfileError> {
        if profile.active_mode == profile.standby_mode {
            return Err(ProfileError::DuplicateModes);
        }
        if profile.grid_allowed_flags == profile.pv_only_flags {
            return Err(ProfileError::DuplicateFlags);
        }
        Ok(Self {
            profile,
            service: Dispatch::new(limits, now),
        })
    }

    /// Validate and process the virtual write through the simulator register mapping.
    pub fn write(
        &mut self,
        now: Tick,
        input: SyntheticWrite,
    ) -> Result<Option<ReleaseRequired>, SyntheticError> {
        let write = match input {
            SyntheticWrite::Enable => DispatchWrite::Enable,
            SyntheticWrite::Disable => DispatchWrite::Disable,
            SyntheticWrite::Renew => DispatchWrite::Renew,
            SyntheticWrite::Standby { mode } => {
                if mode != self.profile.standby_mode {
                    return Err(SyntheticError::UnsupportedMode);
                }
                DispatchWrite::Standby
            }
            SyntheticWrite::Commit {
                mode,
                flags,
                target,
                lease_ms,
            } => {
                if mode != self.profile.active_mode {
                    return Err(SyntheticError::UnsupportedMode);
                }
                let grid_charging = if flags == self.profile.grid_allowed_flags {
                    GridCharging::Allowed
                } else if flags == self.profile.pv_only_flags {
                    GridCharging::PvOnly
                } else {
                    return Err(SyntheticError::UnsupportedFlags);
                };
                let SyntheticTarget::Complete(mut words) = target else {
                    return Err(SyntheticError::PartialTarget);
                };
                if self.profile.word_order == WordOrder::LowWordFirst {
                    words.swap(0, 1);
                }
                let watts = decode_scaled_i32(words, self.profile.watts_per_unit.get())
                    .map_err(|_| SyntheticError::InvalidPower)?;
                DispatchWrite::Complete(DispatchCommand {
                    target: BatteryPower::from_watts(watts),
                    grid_charging,
                    requested_lease_ms: lease_ms,
                })
            }
        };
        self.service
            .write_dispatch(now, write)
            .map_err(SyntheticError::Dispatch)
    }

    /// The isolated EH1P dispatch fixture uses its own mode, flags and lease.
    pub fn write_registers(
        &mut self,
        now: Tick,
        unit: u8,
        address: u16,
        words: &[u16],
        lease_ms: u32,
    ) -> Result<Option<ReleaseRequired>, Exception> {
        if unit != 1 {
            return Err(Exception::GatewayTargetUnavailable);
        }
        let write = match (address, words) {
            (44100, [0]) => SyntheticWrite::Disable,
            (44100, [1]) => SyntheticWrite::Enable,
            (44105, [mode, 0, 0, 0]) if *mode == self.profile.standby_mode => {
                SyntheticWrite::Standby { mode: *mode }
            }
            (44105, [mode, high, low, flags]) => SyntheticWrite::Commit {
                mode: *mode,
                flags: *flags,
                target: SyntheticTarget::Complete([*high, *low]),
                lease_ms,
            },
            (44100, [_]) => return Err(Exception::IllegalValue),
            _ => return Err(Exception::IllegalAddress),
        };
        self.write(now, write).map_err(|error| match error {
            SyntheticError::Dispatch(WriteError::TargetOutOfRange) => Exception::IllegalValue,
            SyntheticError::Dispatch(_) => Exception::ServerFailure,
            _ => Exception::IllegalValue,
        })
    }

    /// Return the simulated dispatch state.
    pub fn dispatch(&self) -> &Dispatch {
        &self.service
    }

    /// Report the simulator's current status for diagnostics.
    pub fn status(&self, now: Tick) -> DispatchStatus {
        self.service.dispatch_status(now)
    }

    /// Drive this from the simulation clock, independently of client writes and reads.
    /// The release requirement is test evidence only. This harness has no actuator.
    pub fn watchdog_tick(&mut self, now: Tick, health: Health) -> Option<ReleaseRequired> {
        self.service.tick_dispatch(now, health)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tibber_victron_ems_application::dispatch::{Renewal, WriteError};

    /// Build a test timestamp in milliseconds.
    fn tick(ms: u32) -> Tick {
        Tick::from_wrapping_millis(ms)
    }

    /// Create the register profile used by the dispatch tests.
    fn profile(order: WordOrder, scale: u32) -> SyntheticProfile {
        // Deliberately local values. They are not claimed to be Solis mappings.
        SyntheticProfile {
            word_order: order,
            watts_per_unit: NonZeroU32::new(scale).unwrap(),
            active_mode: 9,
            standby_mode: 7,
            grid_allowed_flags: 0x11,
            pv_only_flags: 0x22,
        }
    }

    /// Supply the operating limits for simulated dispatch tests.
    fn limits() -> DispatchLimits {
        DispatchLimits::new(5000, 5000, 100, Renewal::CompleteCommandOnly).unwrap()
    }

    /// Submit a complete test command with the selected wire representation.
    fn commit(mode: u16, flags: u16, target: SyntheticTarget) -> SyntheticWrite {
        SyntheticWrite::Commit {
            mode,
            flags,
            target,
            lease_ms: 50,
        }
    }

    /// Check that target decoding follows the profile's word order and scale.
    #[test]
    fn word_order_and_scale_are_explicit_profile_choices() {
        for (profile, words, expected) in [
            (profile(WordOrder::HighWordFirst, 10), [0, 300], 3000),
            (profile(WordOrder::LowWordFirst, 5), [300, 0], 1500),
            (
                profile(WordOrder::LowWordFirst, 10),
                [0xFF06, 0xFFFF],
                -2500,
            ),
        ] {
            let mut simulation = SyntheticDispatch::new(profile, limits(), tick(0)).unwrap();
            assert_eq!(simulation.write(tick(1), SyntheticWrite::Enable), Ok(None));
            assert_eq!(
                simulation.write(tick(2), commit(9, 0x22, SyntheticTarget::Complete(words))),
                Ok(None)
            );
            assert_eq!(
                simulation.status(tick(2)),
                DispatchStatus::Active {
                    target: BatteryPower::from_watts(expected),
                    grid_charging: GridCharging::PvOnly,
                    remaining_ms: 50,
                }
            );
        }
    }

    /// Check that unsupported, incomplete, and overflowing writes leave the current command
    /// intact.
    #[test]
    fn unsupported_partial_and_overflowing_transactions_preserve_complete_command() {
        let mut simulation =
            SyntheticDispatch::new(profile(WordOrder::HighWordFirst, 10), limits(), tick(0))
                .unwrap();
        simulation.write(tick(1), SyntheticWrite::Enable).unwrap();
        simulation
            .write(
                tick(2),
                commit(9, 0x11, SyntheticTarget::Complete([0, 300])),
            )
            .unwrap();
        for (write, error) in [
            (
                commit(9, 0x11, SyntheticTarget::Partial),
                SyntheticError::PartialTarget,
            ),
            (
                commit(9, 0x33, SyntheticTarget::Complete([0, 301])),
                SyntheticError::UnsupportedFlags,
            ),
            (
                commit(8, 0x11, SyntheticTarget::Complete([0, 301])),
                SyntheticError::UnsupportedMode,
            ),
            (
                commit(9, 0x11, SyntheticTarget::Complete([0x7FFF, 0xFFFF])),
                SyntheticError::InvalidPower,
            ),
            (
                commit(9, 0x11, SyntheticTarget::Complete([0, 501])),
                SyntheticError::Dispatch(WriteError::TargetOutOfRange),
            ),
        ] {
            assert_eq!(simulation.write(tick(3), write), Err(error));
            assert_eq!(
                simulation.status(tick(3)),
                DispatchStatus::Active {
                    target: BatteryPower::from_watts(3000),
                    grid_charging: GridCharging::Allowed,
                    remaining_ms: 49,
                }
            );
        }
        assert_eq!(
            simulation.watchdog_tick(tick(52), Health::Healthy),
            Some(ReleaseRequired::LeaseExpired)
        );
        assert_eq!(simulation.status(tick(52)), DispatchStatus::Expired);
        assert_eq!(simulation.watchdog_tick(tick(53), Health::Healthy), None);
    }

    /// Check that the standby value comes from the chosen profile.
    #[test]
    fn standby_mode_must_match_the_profile() {
        let mut simulation =
            SyntheticDispatch::new(profile(WordOrder::HighWordFirst, 10), limits(), tick(0))
                .unwrap();
        simulation.write(tick(1), SyntheticWrite::Enable).unwrap();
        simulation
            .write(
                tick(2),
                commit(9, 0x11, SyntheticTarget::Complete([0, 200])),
            )
            .unwrap();
        assert_eq!(
            simulation.write(tick(3), SyntheticWrite::Standby { mode: 9 }),
            Err(SyntheticError::UnsupportedMode)
        );
        assert_eq!(
            simulation.write(tick(3), SyntheticWrite::Standby { mode: 7 }),
            Ok(Some(ReleaseRequired::Standby))
        );
        assert_eq!(simulation.status(tick(3)), DispatchStatus::Ready);
    }
}
