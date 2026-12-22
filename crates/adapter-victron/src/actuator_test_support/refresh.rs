//! Check mock power feedback and schedule setpoint refreshes.
//!
//! A lease limits how long a dispatch request remains valid. A refresh repeats
//! the last approved setpoint. It keeps the mock inverter informed while the
//! lease is active. The caller supplies elapsed time in milliseconds from a
//! monotonic clock.
//!
//! # Example
//!
//! Start a session and check its first measured power sample. A readback of
//! the requested target alone does not confirm delivery. If the lease expires
//! at the next refresh time, the session releases control at that time.

use super::{Actuator, ActuatorError, ActuatorTestTransport, ControlContract, State};
use crate::telemetry::Sample;
use tibber_victron_ems_application::{
    ControlFault, PhysicalWriteGate,
    control::{Setpoint, Target},
    dispatch::{Dispatch, DispatchStatus, ReadDispatch, Tick},
};
use tibber_victron_ems_domain::BatteryPower;

#[derive(Clone, Copy, Debug)]
pub struct RefreshPolicy {
    interval_ms: u32,
    min_update_interval_ms: u32,
    late_grace_ms: u32,
    settling_ms: u32,
    max_sample_age_ms: u32,
    grid_tolerance_watts: u32,
    battery_tolerance_watts: u32,
}

impl RefreshPolicy {
    /// Validate refresh timing in milliseconds and power tolerances in watts. Return no
    /// policy if the windows overlap incorrectly or a value exceeds its supported range.
    pub fn new(
        interval_ms: u32,
        min_update_interval_ms: u32,
        late_grace_ms: u32,
        settling_ms: u32,
        max_sample_age_ms: u32,
        grid_tolerance_watts: u32,
        battery_tolerance_watts: u32,
    ) -> Option<Self> {
        ((1..=interval_ms).contains(&min_update_interval_ms)
            && settling_ms > 0
            && settling_ms <= interval_ms
            && max_sample_age_ms > 0
            && interval_ms.checked_add(late_grace_ms)? < 1 << 31
            && grid_tolerance_watts <= i32::MAX as u32
            && battery_tolerance_watts <= i32::MAX as u32)
            .then_some(Self {
                interval_ms,
                min_update_interval_ms,
                late_grace_ms,
                settling_ms,
                max_sample_age_ms,
                grid_tolerance_watts,
                battery_tolerance_watts,
            })
    }
}

/// Verified by the fixture from its connected units and phase coverage.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AcTopology {
    pub connected_units: u8,
    /// Bit 0 is L1, bit 1 is L2, bit 2 is L3.
    pub connected_phases: u8,
    /// Changes when the connected-unit identities or their phase assignment changes.
    pub membership_revision: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct ResponseFeedback {
    pub topology: Sample<AcTopology>,
    pub grid_import_watts: Sample<i32>,
    pub battery_power: Sample<BatteryPower>,
}

/// Output of the existing controller for the dispatch intent used in the calculation.
#[derive(Clone, Copy, Debug)]
pub struct ControlPlan {
    pub intent: Target,
    pub setpoint: Setpoint,
}

/// One scheduler observation. The supplied plan and feedback timestamps use the
/// same monotonic clock as the dispatch service.
pub struct Cycle<'a> {
    pub now_ms: u64,
    pub dispatch: &'a Dispatch,
    pub plan: Sample<ControlPlan>,
    pub response: ResponseFeedback,
}

#[derive(Debug, Eq, PartialEq)]
pub enum StopReason<E> {
    OperatorStop,
    NotArmed,
    LeaseInactive,
    DispatchFault,
    ClockRegression,
    UnverifiedPlan,
    FeedbackUnavailable,
    AcDisconnected,
    TopologyChanged,
    RefreshMissed,
    UpdateTooSoon,
    ResponseUnconfirmed,
    Actuator(ActuatorError<E>),
}

#[derive(Debug, Eq, PartialEq)]
pub enum ReleaseStatus<E> {
    NoSession,
    Confirmed,
    Unconfirmed(Option<ActuatorError<E>>),
}

#[derive(Debug, Eq, PartialEq)]
pub enum CycleResult<E> {
    /// Start is explicit. Idle and stopped sessions issue no writes on ticks.
    Inactive,
    AwaitingResponse,
    Tracking,
    Refreshed,
    Stopped {
        reason: StopReason<E>,
        release: ReleaseStatus<E>,
    },
}

#[derive(Clone, Copy)]
struct Active {
    setpoint: Setpoint,
    target_since_ms: u64,
    last_write_ms: u64,
    /// Preserved across target updates until output is observed within tolerance.
    unconfirmed_since_ms: Option<u64>,
}

pub struct ActuatorTestController<'a, 'gate, G> {
    actuator: Actuator<'a, 'gate, G>,
    policy: RefreshPolicy,
    topology: AcTopology,
    active: Option<Active>,
    last_tick_ms: Option<u64>,
    stopped: bool,
}

impl<'a, 'gate, G: ActuatorTestTransport> ActuatorTestController<'a, 'gate, G> {
    /// Create a refresh controller that starts stopped and needs an explicit start.
    pub fn new(
        contract: ControlContract<'a>,
        gate: &'gate mut PhysicalWriteGate,
        gx: G,
        topology: AcTopology,
        policy: RefreshPolicy,
    ) -> Self {
        Self {
            actuator: Actuator::new(contract, gate, gx),
            policy,
            topology,
            active: None,
            last_tick_ms: None,
            stopped: false,
        }
    }

    /// The caller explicitly starts the session after the operator has armed the gate.
    pub fn start(&mut self, cycle: Cycle<'_>) -> CycleResult<G::Error> {
        if self.stopped || self.actuator.state() != State::Idle {
            return CycleResult::Inactive;
        }
        let setpoint = match self.validate(&cycle) {
            Ok(validated) => validated,
            Err(reason) => return self.stop_with(reason),
        };
        if let Err(error) = self.actuator.acquire_control(setpoint) {
            return self.stop_with(StopReason::Actuator(error));
        }
        let now = cycle.now_ms;
        self.last_tick_ms = Some(now);
        self.active = Some(Active {
            setpoint,
            target_since_ms: now,
            last_write_ms: now,
            unconfirmed_since_ms: Some(now),
        });
        CycleResult::AwaitingResponse
    }

    /// Call periodically even when the Bridge sends nothing.
    pub fn tick(&mut self, cycle: Cycle<'_>) -> CycleResult<G::Error> {
        let Some(mut active) = self.active else {
            return CycleResult::Inactive;
        };
        let now = cycle.now_ms;
        if self.last_tick_ms.is_some_and(|last| now < last) {
            return self.stop_with(StopReason::ClockRegression);
        }
        self.last_tick_ms = Some(now);
        let setpoint = match self.validate(&cycle) {
            Ok(validated) => validated,
            Err(reason) => return self.stop_with(reason),
        };
        let since_write = now - active.last_write_ms;
        let interval = u64::from(self.policy.interval_ms);
        if since_write > interval + u64::from(self.policy.late_grace_ms) {
            return self.stop_with(StopReason::RefreshMissed);
        }

        let response_in_time = active.unconfirmed_since_ms.is_none_or(|since| {
            cycle
                .response
                .grid_import_watts
                .sampled_ms
                .max(cycle.response.battery_power.sampled_ms)
                <= since.saturating_add(u64::from(self.policy.settling_ms))
        });
        if response_in_time && self.response_matches(cycle.response, active) {
            active.unconfirmed_since_ms = None;
        } else {
            let since = *active.unconfirmed_since_ms.get_or_insert(now);
            if now - since >= u64::from(self.policy.settling_ms) {
                return self.stop_with(StopReason::ResponseUnconfirmed);
            }
        }

        let refresh_due = since_write >= interval && active.unconfirmed_since_ms.is_none();
        if setpoint != active.setpoint {
            // The new plan no longer authorizes refreshing the previous output.
            if since_write < u64::from(self.policy.min_update_interval_ms) {
                return self.stop_with(StopReason::UpdateTooSoon);
            }
            if let Err(error) = self.actuator.apply_setpoint(setpoint) {
                return self.stop_with(StopReason::Actuator(error));
            }
            active.setpoint = setpoint;
            active.target_since_ms = now;
            active.last_write_ms = now;
            active.unconfirmed_since_ms.get_or_insert(now);
        } else if refresh_due {
            if let Err(error) = self.actuator.apply_setpoint(setpoint) {
                return self.stop_with(StopReason::Actuator(error));
            }
            active.last_write_ms = now;
            self.active = Some(active);
            return CycleResult::Refreshed;
        }

        self.active = Some(active);
        if active.unconfirmed_since_ms.is_some() {
            CycleResult::AwaitingResponse
        } else {
            CycleResult::Tracking
        }
    }

    /// Stop future refreshes and request checked release. Further ticks cannot restart the
    /// controller.
    pub fn stop(&mut self) -> CycleResult<G::Error> {
        if self.active.is_none() {
            return CycleResult::Inactive;
        }
        self.stop_with(StopReason::OperatorStop)
    }

    /// Check that dispatch intent, the plan, and fresh measured feedback still support control.
    fn validate(&self, cycle: &Cycle<'_>) -> Result<Setpoint, StopReason<G::Error>> {
        // Use the dispatch service's original deadline, independent of write refreshes.
        let intent = match cycle
            .dispatch
            .dispatch_status(Tick::from_wrapping_millis(cycle.now_ms as u32))
        {
            DispatchStatus::Active {
                target,
                grid_charging,
                ..
            } => Target {
                battery: target,
                grid_charging,
            },
            DispatchStatus::Faulted(_) => return Err(StopReason::DispatchFault),
            _ => return Err(StopReason::LeaseInactive),
        };
        if !self.actuator.gate.permits_physical_write() {
            return Err(StopReason::NotArmed);
        }
        let age = u64::from(self.policy.max_sample_age_ms);
        let plan = cycle
            .plan
            .observed(cycle.now_ms, age)
            .filter(|plan| plan.intent == intent)
            .ok_or(StopReason::UnverifiedPlan)?;
        let response = cycle.response;
        let topology = response
            .topology
            .observed(cycle.now_ms, age)
            .ok_or(StopReason::FeedbackUnavailable)?;
        if topology.connected_units == 0 || topology.connected_phases == 0 {
            return Err(StopReason::AcDisconnected);
        }
        let (phases, units) = self.actuator.contract.topology();
        if topology.connected_units != units
            || topology.connected_phases & !0b111 != 0
            || topology.connected_phases.count_ones() != u32::from(phases)
            || self.topology != topology
        {
            return Err(StopReason::TopologyChanged);
        }
        if response
            .grid_import_watts
            .observed(cycle.now_ms, age)
            .is_none()
            || response.battery_power.observed(cycle.now_ms, age).is_none()
        {
            return Err(StopReason::FeedbackUnavailable);
        }
        Ok(plan.setpoint)
    }

    /// Check whether a fresh post-write observation confirms the expected response within
    /// tolerance.
    fn response_matches(&self, response: ResponseFeedback, active: Active) -> bool {
        response.grid_import_watts.sampled_ms > active.target_since_ms
            && response.battery_power.sampled_ms > active.target_since_ms
            && response.grid_import_watts.value.is_some_and(|actual| {
                actual.abs_diff(active.setpoint.grid_watts) <= self.policy.grid_tolerance_watts
            })
            && response.battery_power.value.is_some_and(|actual| {
                actual
                    .watts()
                    .abs_diff(active.setpoint.limited_battery.watts())
                    <= self.policy.battery_tolerance_watts
            })
    }

    /// Stop with the given reason and keep the result of the release attempt.
    fn stop_with(&mut self, reason: StopReason<G::Error>) -> CycleResult<G::Error> {
        self.stopped = true;
        self.active = None;
        let fault = match reason {
            StopReason::OperatorStop
            | StopReason::NotArmed
            | StopReason::LeaseInactive
            | StopReason::Actuator(_) => None,
            StopReason::AcDisconnected
            | StopReason::TopologyChanged
            | StopReason::UnverifiedPlan
            | StopReason::FeedbackUnavailable
            | StopReason::ResponseUnconfirmed => Some(ControlFault::FeedbackUnavailable),
            StopReason::DispatchFault
            | StopReason::ClockRegression
            | StopReason::RefreshMissed
            | StopReason::UpdateTooSoon => Some(ControlFault::InternalFailure),
        };
        if let Some(fault) = fault {
            self.actuator.gate.latch_fault(fault);
        }
        let release = match self.actuator.state() {
            State::Active | State::NeedsRelease => match self.actuator.release_control() {
                Ok(()) => ReleaseStatus::Confirmed,
                Err(error) => ReleaseStatus::Unconfirmed(Some(error)),
            },
            State::ReleaseUnconfirmed => ReleaseStatus::Unconfirmed(None),
            State::Released => ReleaseStatus::Confirmed,
            State::Idle => {
                self.actuator.gate.disarm();
                ReleaseStatus::NoSession
            }
        };
        CycleResult::Stopped { reason, release }
    }
}
