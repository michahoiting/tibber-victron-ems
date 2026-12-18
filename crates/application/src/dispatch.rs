//! Track battery dispatch requests and their expiry.
//!
//! A dispatch request describes the desired battery power. A lease is the
//! time for which that request stays valid. The caller supplies elapsed
//! time on a monotonic clock and runs a separate watchdog.
//!
//! # Example
//!
//! Accept a complete command with a 10-second lease. At 10 seconds, a status
//! read reports expiry. The watchdog emits the release requirement once.
//! Reading status does not extend the lease.

use core::num::NonZeroU32;
use tibber_victron_ems_domain::BatteryPower;

const HALF_CLOCK_RANGE: u32 = 1 << 31;

/// Low 32 bits of monotonic milliseconds. Calls must be less than half a
/// counter period apart so forward steps can be distinguished from regressions.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Tick(u32);

impl Tick {
    /// Create a dispatch timestamp from a counter that can wrap.
    pub const fn from_wrapping_millis(millis: u32) -> Self {
        Self(millis)
    }

    /// Calculate elapsed milliseconds and distinguish a legitimate wrap from clock
    /// regression.
    fn elapsed_since(self, prior: Self) -> Option<u32> {
        let elapsed = self.0.wrapping_sub(prior.0);
        (elapsed < HALF_CLOCK_RANGE).then_some(elapsed)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GridCharging {
    Allowed,
    PvOnly,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Renewal {
    CompleteCommandOnly,
    CompleteCommandOrExplicitRenewal,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DispatchLimits {
    pub max_charge_watts: u32,
    pub max_discharge_watts: u32,
    max_lease_ms: NonZeroU32,
    renewal: Renewal,
}

impl DispatchLimits {
    /// Set the maximum charge and discharge power in watts, the lease cap in
    /// milliseconds, and the operations that can renew it.
    ///
    /// Return no limits if the lease cap is zero or too large to compare with the
    /// wrapping clock.
    ///
    /// # Example
    ///
    /// Set a five-second cap and require a complete command for renewal.
    /// The dispatcher caps a ten-second request at five seconds.
    ///
    /// ```
    /// use tibber_victron_ems_application::dispatch::{DispatchLimits, Renewal};
    ///
    /// let limits = DispatchLimits::new(500, 300, 5_000, Renewal::CompleteCommandOnly)
    ///     .unwrap();
    /// assert_eq!(limits.max_discharge_watts, 300);
    /// ```
    pub fn new(
        max_charge_watts: u32,
        max_discharge_watts: u32,
        max_lease_ms: u32,
        renewal: Renewal,
    ) -> Option<Self> {
        let max_lease_ms = NonZeroU32::new(max_lease_ms)?;
        if max_lease_ms.get() >= HALF_CLOCK_RANGE {
            return None;
        }
        Some(Self {
            max_charge_watts,
            max_discharge_watts,
            max_lease_ms,
            renewal,
        })
    }
}

/// A complete command normalized at the input boundary.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DispatchCommand {
    pub target: BatteryPower,
    pub grid_charging: GridCharging,
    pub requested_lease_ms: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DispatchWrite {
    Enable,
    Disable,
    Standby,
    Complete(DispatchCommand),
    Renew,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WriteError {
    Disabled,
    Faulted,
    PendingExpiry,
    ClockRegression,
    TargetOutOfRange,
    InvalidLease,
    RenewalNotAllowed,
    NoActiveCommand,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Health {
    Healthy,
    GxUnavailable,
    InternalFailure,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Fault {
    ClockRegression,
    GxUnavailable,
    InternalFailure,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReleaseRequired {
    LeaseExpired,
    Fault(Fault),
    Disabled,
    Standby,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DispatchStatus {
    Disabled,
    Ready,
    Active {
        target: BatteryPower,
        grid_charging: GridCharging,
        remaining_ms: u32,
    },
    Expired,
    Faulted(Fault),
}

#[derive(Clone, Copy)]
struct ActiveCommand {
    target: BatteryPower,
    grid_charging: GridCharging,
    start: Tick,
    lease_ms: NonZeroU32,
}

impl ActiveCommand {
    /// Return the time left in this lease, subject to the clock checks.
    fn remaining(self, now: Tick) -> u32 {
        now.elapsed_since(self.start)
            .map_or(0, |elapsed| self.lease_ms.get().saturating_sub(elapsed))
    }
}

#[derive(Clone, Copy)]
enum State {
    Disabled,
    Ready,
    Active(ActiveCommand),
    Expired,
    Faulted(Fault),
}

/// Inbound port for explicit dispatch writes.
pub trait WriteDispatch {
    /// Accept and validate a dispatch write using the implementation-specific register
    /// mapping.
    fn write_dispatch(
        &mut self,
        now: Tick,
        write: DispatchWrite,
    ) -> Result<Option<ReleaseRequired>, WriteError>;
}

/// Inbound port for a periodic scheduler. The scheduler calls this even when
/// there are no Modbus requests. A release notification is emitted once.
pub trait TickDispatch {
    /// Update dispatch state with the current time and return its status.
    fn tick_dispatch(&mut self, now: Tick, health: Health) -> Option<ReleaseRequired>;
}

/// Inbound port for nonmutating diagnostics and current intent.
pub trait ReadDispatch {
    /// Report the current dispatch status without changing the lease.
    fn dispatch_status(&self, now: Tick) -> DispatchStatus;
}

/// Volatile dispatch service. Every construction starts disabled.
pub struct Dispatch {
    limits: DispatchLimits,
    state: State,
    last_time: Tick,
    pending_release: Option<ReleaseRequired>,
}

impl Dispatch {
    /// Create dispatch state with no active command.
    pub const fn new(limits: DispatchLimits, now: Tick) -> Self {
        Self {
            limits,
            state: State::Disabled,
            last_time: now,
            pending_release: None,
        }
    }

    /// Reject a target outside the limit for its power direction. Cap the requested lease
    /// at the configured maximum and reject a zero duration.
    fn validate_command(
        &self,
        now: Tick,
        command: DispatchCommand,
    ) -> Result<ActiveCommand, WriteError> {
        let watts = command.target.watts();
        let limit = if watts < 0 {
            self.limits.max_discharge_watts
        } else {
            self.limits.max_charge_watts
        };
        if watts.unsigned_abs() > limit {
            return Err(WriteError::TargetOutOfRange);
        }
        let lease = command
            .requested_lease_ms
            .min(self.limits.max_lease_ms.get());
        Ok(ActiveCommand {
            target: command.target,
            grid_charging: command.grid_charging,
            start: now,
            lease_ms: NonZeroU32::new(lease).ok_or(WriteError::InvalidLease)?,
        })
    }

    /// Enter the fault state and discard the current dispatch intent.
    fn transition_to_fault(&mut self, fault: Fault) -> Option<ReleaseRequired> {
        let was_active = matches!(self.state, State::Active(_));
        self.state = State::Faulted(fault);
        was_active.then_some(ReleaseRequired::Fault(fault))
    }
}

impl WriteDispatch for Dispatch {
    /// Validate the requested operation and apply the qualifying command to dispatch state.
    fn write_dispatch(
        &mut self,
        now: Tick,
        write: DispatchWrite,
    ) -> Result<Option<ReleaseRequired>, WriteError> {
        if matches!(self.state, State::Faulted(_)) {
            return Err(WriteError::Faulted);
        }
        if now.elapsed_since(self.last_time).is_none() {
            self.pending_release = self.transition_to_fault(Fault::ClockRegression);
            return Err(WriteError::ClockRegression);
        }
        self.last_time = now;
        if matches!(self.state, State::Active(command) if command.remaining(now) == 0) {
            // Leave notification ownership with the independent watchdog.
            return Err(WriteError::PendingExpiry);
        }
        let was_active = matches!(self.state, State::Active(_));
        let release = match write {
            DispatchWrite::Enable => {
                if matches!(self.state, State::Disabled) {
                    self.state = State::Ready;
                }
                None
            }
            DispatchWrite::Disable => {
                self.state = State::Disabled;
                was_active.then_some(ReleaseRequired::Disabled)
            }
            DispatchWrite::Standby => {
                if matches!(self.state, State::Disabled) {
                    return Err(WriteError::Disabled);
                }
                self.state = State::Ready;
                was_active.then_some(ReleaseRequired::Standby)
            }
            DispatchWrite::Complete(command) => {
                if matches!(self.state, State::Disabled) {
                    return Err(WriteError::Disabled);
                }
                let validated = self.validate_command(now, command)?;
                self.state = State::Active(validated);
                None
            }
            DispatchWrite::Renew => {
                if self.limits.renewal != Renewal::CompleteCommandOrExplicitRenewal {
                    return Err(WriteError::RenewalNotAllowed);
                }
                let State::Active(command) = &mut self.state else {
                    return Err(WriteError::NoActiveCommand);
                };
                command.start = now;
                None
            }
        };
        Ok(release)
    }
}

impl TickDispatch for Dispatch {
    /// Update the watchdog. A deadline, a clock fault, or an unhealthy GX can end an
    /// active command. Return the release requirement once for the caller to handle.
    fn tick_dispatch(&mut self, now: Tick, health: Health) -> Option<ReleaseRequired> {
        if matches!(self.state, State::Faulted(_)) {
            return self.pending_release.take();
        }
        if now.elapsed_since(self.last_time).is_none() {
            return self.transition_to_fault(Fault::ClockRegression);
        }
        self.last_time = now;
        match health {
            Health::GxUnavailable => return self.transition_to_fault(Fault::GxUnavailable),
            Health::InternalFailure => return self.transition_to_fault(Fault::InternalFailure),
            Health::Healthy => {}
        }
        if matches!(self.state, State::Active(command) if command.remaining(now) == 0) {
            self.state = State::Expired;
            return Some(ReleaseRequired::LeaseExpired);
        }
        None
    }
}

impl ReadDispatch for Dispatch {
    /// Report the current state without renewing the deadline.
    fn dispatch_status(&self, now: Tick) -> DispatchStatus {
        if let State::Faulted(fault) = self.state {
            return DispatchStatus::Faulted(fault);
        }
        if now.elapsed_since(self.last_time).is_none() {
            return DispatchStatus::Faulted(Fault::ClockRegression);
        }
        match self.state {
            State::Disabled => DispatchStatus::Disabled,
            State::Ready => DispatchStatus::Ready,
            State::Expired => DispatchStatus::Expired,
            State::Faulted(fault) => DispatchStatus::Faulted(fault),
            State::Active(command) => {
                let remaining_ms = command.remaining(now);
                if remaining_ms == 0 {
                    DispatchStatus::Expired
                } else {
                    DispatchStatus::Active {
                        target: command.target,
                        grid_charging: command.grid_charging,
                        remaining_ms,
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a timestamp for watchdog tests.
    fn tick(ms: u32) -> Tick {
        Tick::from_wrapping_millis(ms)
    }

    /// Return the limits used by the dispatch tests.
    fn limits(renewal: Renewal) -> DispatchLimits {
        DispatchLimits::new(3000, 2500, 100, renewal).unwrap()
    }

    /// Construct a complete dispatch command for a scenario.
    fn command(watts: i32, requested_lease_ms: u32) -> DispatchWrite {
        DispatchWrite::Complete(DispatchCommand {
            target: BatteryPower::from_watts(watts),
            grid_charging: GridCharging::PvOnly,
            requested_lease_ms,
        })
    }

    /// Extract the active command from a result expected to be active.
    fn active(watts: i32, remaining_ms: u32) -> DispatchStatus {
        DispatchStatus::Active {
            target: BatteryPower::from_watts(watts),
            grid_charging: GridCharging::PvOnly,
            remaining_ms,
        }
    }

    /// Check that enabling, standby, disabling, and restarting cannot revive a previous
    /// command.
    #[test]
    fn enable_standby_disable_and_restart_do_not_restore_a_command() {
        let limits = limits(Renewal::CompleteCommandOnly);
        let mut service = Dispatch::new(limits, tick(0));
        assert_eq!(service.dispatch_status(tick(0)), DispatchStatus::Disabled);
        assert_eq!(
            service.write_dispatch(tick(0), command(1200, 50)),
            Err(WriteError::Disabled)
        );
        assert_eq!(
            service.write_dispatch(tick(0), DispatchWrite::Enable),
            Ok(None)
        );
        assert_eq!(service.dispatch_status(tick(0)), DispatchStatus::Ready);
        assert_eq!(service.write_dispatch(tick(1), command(1200, 50)), Ok(None));
        assert_eq!(
            service.write_dispatch(tick(2), DispatchWrite::Standby),
            Ok(Some(ReleaseRequired::Standby))
        );
        assert_eq!(service.dispatch_status(tick(2)), DispatchStatus::Ready);
        assert_eq!(
            service.write_dispatch(tick(3), command(-1500, 50)),
            Ok(None)
        );
        assert_eq!(
            service.write_dispatch(tick(4), DispatchWrite::Disable),
            Ok(Some(ReleaseRequired::Disabled))
        );
        assert_eq!(service.dispatch_status(tick(4)), DispatchStatus::Disabled);

        service
            .write_dispatch(tick(5), DispatchWrite::Enable)
            .unwrap();
        service.write_dispatch(tick(6), command(1200, 50)).unwrap();
        let restarted = Dispatch::new(limits, tick(0));
        assert_eq!(restarted.dispatch_status(tick(0)), DispatchStatus::Disabled);
    }

    /// Check that the watchdog expires a command once even when no new requests arrive.
    #[test]
    fn watchdog_expires_once_with_no_requests_and_reads_never_renew() {
        for poll in [false, true] {
            let mut service = Dispatch::new(limits(Renewal::CompleteCommandOnly), tick(0));
            service
                .write_dispatch(tick(0), DispatchWrite::Enable)
                .unwrap();
            service
                .write_dispatch(tick(10), command(1200, 1000))
                .unwrap();
            if poll {
                for ms in 10..110 {
                    assert_eq!(service.dispatch_status(tick(ms)), active(1200, 110 - ms));
                }
            }
            assert_eq!(service.tick_dispatch(tick(109), Health::Healthy), None);
            assert_eq!(
                service.tick_dispatch(tick(110), Health::Healthy),
                Some(ReleaseRequired::LeaseExpired)
            );
            assert_eq!(service.tick_dispatch(tick(111), Health::Healthy), None);
            assert_eq!(service.dispatch_status(tick(111)), DispatchStatus::Expired);
            service
                .write_dispatch(tick(112), DispatchWrite::Enable)
                .unwrap();
            assert_eq!(service.dispatch_status(tick(112)), DispatchStatus::Expired);
            service
                .write_dispatch(tick(113), command(1300, 50))
                .unwrap();
            assert_eq!(service.dispatch_status(tick(113)), active(1300, 50));
        }
    }

    /// Check which writes can renew a lease and prevent revival of expired commands.
    #[test]
    fn only_qualifying_writes_renew_and_expired_commands_cannot_be_renewed() {
        for policy in [
            Renewal::CompleteCommandOnly,
            Renewal::CompleteCommandOrExplicitRenewal,
        ] {
            let mut service = Dispatch::new(limits(policy), tick(0));
            service
                .write_dispatch(tick(0), DispatchWrite::Enable)
                .unwrap();
            service.write_dispatch(tick(1), command(1500, 50)).unwrap();
            service
                .write_dispatch(tick(5), DispatchWrite::Enable)
                .unwrap();
            assert_eq!(service.dispatch_status(tick(10)), active(1500, 41));
            // An unchanged complete command is still a qualifying write.
            service.write_dispatch(tick(10), command(1500, 50)).unwrap();
            let expiry = if policy == Renewal::CompleteCommandOrExplicitRenewal {
                assert_eq!(
                    service.write_dispatch(tick(20), DispatchWrite::Renew),
                    Ok(None)
                );
                70
            } else {
                assert_eq!(
                    service.write_dispatch(tick(20), DispatchWrite::Renew),
                    Err(WriteError::RenewalNotAllowed)
                );
                60
            };
            assert_eq!(
                service.dispatch_status(tick(expiry)),
                DispatchStatus::Expired
            );
            assert_eq!(
                service.write_dispatch(tick(expiry), DispatchWrite::Renew),
                Err(WriteError::PendingExpiry)
            );
            assert_eq!(
                service.tick_dispatch(tick(expiry), Health::Healthy),
                Some(ReleaseRequired::LeaseExpired)
            );
            assert_eq!(
                service.dispatch_status(tick(expiry)),
                DispatchStatus::Expired
            );
        }
    }

    /// Check exact deadline handling across counter wrap and fault on clock regression.
    #[test]
    fn wrapping_counter_expires_at_exact_deadline_and_regression_faults() {
        let start = u32::MAX - 3;
        let mut service = Dispatch::new(limits(Renewal::CompleteCommandOnly), tick(start));
        service
            .write_dispatch(tick(start), DispatchWrite::Enable)
            .unwrap();
        service
            .write_dispatch(tick(start), command(-1500, 8))
            .unwrap();
        assert_eq!(service.tick_dispatch(tick(2), Health::Healthy), None);
        assert_eq!(service.dispatch_status(tick(2)), active(-1500, 2));
        assert_eq!(
            service.tick_dispatch(tick(4), Health::Healthy),
            Some(ReleaseRequired::LeaseExpired)
        );

        service.write_dispatch(tick(5), command(1500, 50)).unwrap();
        service.tick_dispatch(tick(10), Health::Healthy);
        assert_eq!(
            service.write_dispatch(tick(9), DispatchWrite::Enable),
            Err(WriteError::ClockRegression)
        );
        assert_eq!(
            service.tick_dispatch(tick(11), Health::Healthy),
            Some(ReleaseRequired::Fault(Fault::ClockRegression))
        );
        assert_eq!(
            service.dispatch_status(tick(11)),
            DispatchStatus::Faulted(Fault::ClockRegression)
        );
        assert_eq!(
            service.write_dispatch(tick(11), command(1000, 20)),
            Err(WriteError::Faulted)
        );
        assert_eq!(service.tick_dispatch(tick(12), Health::Healthy), None);
    }

    /// Check that fault recovery requires new intent before dispatch can become active.
    #[test]
    fn faults_discard_intent_and_recovery_cannot_reactivate_it() {
        for (health, fault) in [
            (Health::GxUnavailable, Fault::GxUnavailable),
            (Health::InternalFailure, Fault::InternalFailure),
        ] {
            let mut service = Dispatch::new(limits(Renewal::CompleteCommandOnly), tick(0));
            service
                .write_dispatch(tick(1), DispatchWrite::Enable)
                .unwrap();
            service.write_dispatch(tick(2), command(1500, 60)).unwrap();
            assert_eq!(
                service.tick_dispatch(tick(3), health),
                Some(ReleaseRequired::Fault(fault))
            );
            assert_eq!(
                service.dispatch_status(tick(3)),
                DispatchStatus::Faulted(fault)
            );
            assert_eq!(service.tick_dispatch(tick(4), Health::Healthy), None);
            assert_eq!(
                service.write_dispatch(tick(5), DispatchWrite::Enable),
                Err(WriteError::Faulted)
            );
        }
    }

    /// Check that an invalid write leaves the previous command and deadline intact.
    #[test]
    fn invalid_commands_leave_previous_intent_and_lease_unchanged() {
        assert!(DispatchLimits::new(1000, 1000, 0, Renewal::CompleteCommandOnly).is_none());
        assert!(
            DispatchLimits::new(1000, 1000, HALF_CLOCK_RANGE, Renewal::CompleteCommandOnly)
                .is_none()
        );
        let mut service = Dispatch::new(limits(Renewal::CompleteCommandOnly), tick(0));
        service
            .write_dispatch(tick(1), DispatchWrite::Enable)
            .unwrap();
        service.write_dispatch(tick(2), command(-2500, 50)).unwrap();
        assert_eq!(
            service.write_dispatch(tick(3), command(-2501, 50)),
            Err(WriteError::TargetOutOfRange)
        );
        assert_eq!(
            service.write_dispatch(tick(4), command(3001, 50)),
            Err(WriteError::TargetOutOfRange)
        );
        assert_eq!(
            service.write_dispatch(tick(5), command(100, 0)),
            Err(WriteError::InvalidLease)
        );
        assert_eq!(service.dispatch_status(tick(6)), active(-2500, 46));
    }
}
