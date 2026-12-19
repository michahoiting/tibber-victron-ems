//! Test the mock scheduler with an explicit clock.
//!
//! These tests supply time, dispatch intent, topology and measured power
//! directly. A test can move the clock forward without waiting.
//!
//! # Example
//!
//! Advance to an unchanged setpoint refresh. Check that the fixture sends the
//! same power value again. Then advance to the original lease deadline and
//! check that the session returns to native mode.

use super::*;
use crate::actuator_test_support::refresh::{
    AcTopology, ActuatorTestController, ControlPlan, Cycle, CycleResult, RefreshPolicy,
    ReleaseStatus, ResponseFeedback, StopReason,
};
use tibber_victron_ems_application::{
    OperatorMode,
    control::Target,
    dispatch::{
        Dispatch, DispatchCommand, DispatchLimits, DispatchStatus, DispatchWrite, GridCharging,
        Health, ReadDispatch, Renewal, Tick, TickDispatch, WriteDispatch,
    },
};

const START: u64 = 100;
const PERIOD: u64 = 5_000;
const TOPOLOGY: AcTopology = AcTopology {
    connected_units: 1,
    connected_phases: 1,
    membership_revision: 10,
};
const INTENT: Target = Target {
    battery: BatteryPower::from_watts(700),
    grid_charging: GridCharging::Allowed,
};
const ISSUED: Setpoint = Setpoint {
    grid_watts: 900,
    limited_battery: INTENT.battery,
};

/// Make a tick input with the clock and plant data needed for a refresh decision.
fn tick(ms: u64) -> Tick {
    Tick::from_wrapping_millis(ms as u32)
}

/// Build test dispatch state with the planned target and lease.
fn dispatch(start: u64, lease_ms: u32) -> Dispatch {
    let limits = DispatchLimits::new(1200, 1200, 30_000, Renewal::CompleteCommandOnly).unwrap();
    let mut dispatch = Dispatch::new(limits, tick(start));
    dispatch
        .write_dispatch(tick(start), DispatchWrite::Enable)
        .unwrap();
    commit(&mut dispatch, start, INTENT, lease_ms);
    dispatch
}

/// Commit a test command through the same dispatch path used by the cycle tests.
fn commit(dispatch: &mut Dispatch, ms: u64, intent: Target, lease_ms: u32) {
    dispatch
        .write_dispatch(
            tick(ms),
            DispatchWrite::Complete(DispatchCommand {
                target: intent.battery,
                grid_charging: intent.grid_charging,
                requested_lease_ms: lease_ms,
            }),
        )
        .unwrap();
}

/// Return the timing policy shared by the refresh test scenarios.
fn policy() -> RefreshPolicy {
    RefreshPolicy::new(PERIOD as u32, 500, 500, 2_000, 1_000, 20, 25).unwrap()
}

/// Construct a power observation with a known timestamp and value.
fn observed<T>(value: T, ms: u64) -> Sample<T> {
    Sample {
        value: Some(value),
        sampled_ms: ms,
        quality: Quality::Observed,
    }
}

/// Build the controller and actuator fixture for a refresh cycle.
fn cycle(dispatch: &Dispatch, ms: u64) -> Cycle<'_> {
    Cycle {
        now_ms: ms,
        dispatch,
        plan: observed(
            ControlPlan {
                intent: INTENT,
                setpoint: ISSUED,
            },
            ms,
        ),
        response: ResponseFeedback {
            topology: observed(TOPOLOGY, ms),
            grid_import_watts: observed(900, ms),
            battery_power: observed(BatteryPower::from_watts(700), ms),
        },
    }
}

/// Count the Modbus writes recorded so far.
fn write_count(gx: &RefCell<MockGx>) -> usize {
    gx.borrow().writes().count()
}

/// Check that an unchanged target refreshes on schedule while the independent command lease
/// keeps its original deadline.
#[test]
fn unchanged_target_refreshes_periodically_and_does_not_extend_the_lease() {
    // All times advance without client traffic. The dispatch clock also wraps.
    let start = u64::from(u32::MAX) - 200;
    let dispatch = dispatch(start, (3 * PERIOD) as u32);
    let gx = RefCell::new(MockGx::new(40, 4609));
    let mut gate = gate(true, 800);
    let mut control = ActuatorTestController::new(contract(), &mut gate, &gx, TOPOLOGY, policy());
    assert_eq!(control.tick(cycle(&dispatch, start)), CycleResult::Inactive);
    assert_eq!(
        control.start(cycle(&dispatch, start)),
        CycleResult::AwaitingResponse
    );
    assert_eq!(
        control.tick(cycle(&dispatch, start + 1_000)),
        CycleResult::Tracking
    );
    assert_eq!(
        control.tick(cycle(&dispatch, start + PERIOD - 1)),
        CycleResult::Tracking
    );
    assert_eq!(write_count(&gx), 2);
    for offset in [PERIOD, PERIOD * 2] {
        assert_eq!(
            control.tick(cycle(&dispatch, start + offset)),
            CycleResult::Refreshed
        );
    }
    assert_eq!(
        dispatch.dispatch_status(tick(start + 2 * PERIOD)),
        DispatchStatus::Active {
            target: INTENT.battery,
            grid_charging: INTENT.grid_charging,
            remaining_ms: PERIOD as u32,
        }
    );
    {
        let requests = gx.borrow();
        let mut targets = requests.writes().filter(|write| write.pdu()[0] == 16);
        let initial = targets.next().unwrap();
        for _ in 0..2 {
            let refresh = targets.next().unwrap();
            assert_eq!(refresh.pdu(), initial.pdu());
            assert_ne!(refresh.identity(), initial.identity());
        }
        assert!(targets.next().is_none());
    }

    assert_eq!(
        control.tick(cycle(&dispatch, start + 3 * PERIOD)),
        CycleResult::Stopped {
            reason: StopReason::LeaseInactive,
            release: ReleaseStatus::Confirmed,
        }
    );
    assert_eq!(write_count(&gx), 5); // Three FC16 targets, enter and restore mode.
    assert_eq!(gx.borrow().settings.mode, INITIAL.mode);
    assert_eq!(
        control.tick(cycle(&dispatch, start + 3 * PERIOD + 1)),
        CycleResult::Inactive
    );
    assert_eq!(write_count(&gx), 5);
    drop(control);
    assert_eq!(gate.mode(), OperatorMode::Observation);
}

/// Check that expired intent or unhealthy dispatch releases control without sending another
/// refresh.
#[test]
fn early_expiry_and_dispatch_health_fault_release_without_an_extra_refresh() {
    for fault in [false, true] {
        let mut dispatch = dispatch(START, 3000);
        let gx = RefCell::new(MockGx::new(40, 4609));
        let mut gate = gate(true, 800);
        let mut control =
            ActuatorTestController::new(contract(), &mut gate, &gx, TOPOLOGY, policy());
        control.start(cycle(&dispatch, START));
        let now = START + 3000;
        if fault {
            dispatch.tick_dispatch(tick(now), Health::GxUnavailable);
        }
        let reason = if fault {
            StopReason::DispatchFault
        } else {
            StopReason::LeaseInactive
        };
        assert_eq!(
            control.tick(cycle(&dispatch, now)),
            CycleResult::Stopped {
                reason,
                release: ReleaseStatus::Confirmed,
            }
        );
        assert_eq!(write_count(&gx), 3);
    }
}

/// Check that missing plant evidence or a changed plant configuration triggers release.
#[test]
fn lost_ac_changed_membership_and_missing_or_ambiguous_feedback_release_control() {
    for case in 0..6 {
        let dispatch = dispatch(START, 20_000);
        let gx = RefCell::new(MockGx::new(40, 4609));
        let mut gate = gate(true, 800);
        let mut control =
            ActuatorTestController::new(contract(), &mut gate, &gx, TOPOLOGY, policy());
        control.start(cycle(&dispatch, START));
        assert_eq!(
            control.tick(cycle(&dispatch, START + 1000)),
            CycleResult::Tracking
        );
        let mut next = cycle(&dispatch, START + PERIOD);
        let reason = match case {
            0 => {
                next.response.topology.value = Some(AcTopology {
                    connected_units: 0,
                    ..TOPOLOGY
                });
                StopReason::AcDisconnected
            }
            1 => {
                next.response.topology.value = Some(AcTopology {
                    membership_revision: 11,
                    ..TOPOLOGY
                });
                StopReason::TopologyChanged
            }
            2 => {
                next.response.topology.value = Some(AcTopology {
                    connected_phases: 2,
                    ..TOPOLOGY
                });
                StopReason::TopologyChanged
            }
            3 => {
                next.response.grid_import_watts.quality = Quality::AmbiguousZero;
                StopReason::FeedbackUnavailable
            }
            4 => {
                next.response.battery_power.sampled_ms = START;
                StopReason::FeedbackUnavailable
            }
            _ => {
                next.response.topology = Sample::missing(next.now_ms);
                StopReason::FeedbackUnavailable
            }
        };
        assert_eq!(
            control.tick(next),
            CycleResult::Stopped {
                reason,
                release: ReleaseStatus::Confirmed,
            }
        );
        assert_eq!(write_count(&gx), 3);
        assert_eq!(
            control.start(cycle(&dispatch, START + PERIOD + 1)),
            CycleResult::Inactive
        );
        drop(control);
        assert_eq!(gate.mode(), OperatorMode::FaultLatched);
    }
}

/// Check that settings readback and samples from before the command cannot confirm its
/// measured effect.
#[test]
fn readback_cannot_confirm_actual_response_or_prewrite_samples() {
    for (grid_tracks, battery_tracks) in [(true, false), (false, true)] {
        let dispatch = dispatch(START, 20_000);
        let gx = RefCell::new(MockGx::new(40, 4609));
        let mut gate = gate(true, 800);
        let mut control =
            ActuatorTestController::new(contract(), &mut gate, &gx, TOPOLOGY, policy());
        assert_eq!(
            control.start(cycle(&dispatch, START)),
            CycleResult::AwaitingResponse
        );
        assert_eq!(gx.borrow().settings.setpoint, ISSUED.grid_watts);
        assert_eq!(
            control.tick(cycle(&dispatch, START)),
            CycleResult::AwaitingResponse
        );
        for ms in [START + 1_000, START + 2_000] {
            let mut input = cycle(&dispatch, ms);
            if !grid_tracks {
                input.response.grid_import_watts.value = Some(700);
            }
            if !battery_tracks {
                input.response.battery_power.value = Some(BatteryPower::from_watts(400));
            }
            let expected = if ms == START + 1_000 {
                CycleResult::AwaitingResponse
            } else {
                CycleResult::Stopped {
                    reason: StopReason::ResponseUnconfirmed,
                    release: ReleaseStatus::Confirmed,
                }
            };
            assert_eq!(control.tick(input), expected);
        }
        assert_eq!(write_count(&gx), 3);
    }
}

/// Check both response timing and the outcome of an unsuccessful release.
#[test]
fn settles_only_within_the_window_and_preserves_a_failed_release() {
    for late_by in [0, 1] {
        let dispatch = dispatch(START, 20_000);
        let gx = RefCell::new(MockGx::new(40, 4609));
        let mut gate = gate(true, 800);
        let mut control =
            ActuatorTestController::new(contract(), &mut gate, &gx, TOPOLOGY, policy());
        control.start(cycle(&dispatch, START));
        let step = gx.borrow().requests.len() + 2;
        gx.borrow_mut().inject(step, Injection::Offline);
        let result = control.tick(cycle(&dispatch, START + 2000 + late_by));
        if late_by == 0 {
            assert_eq!(result, CycleResult::Tracking);
        } else {
            assert_eq!(
                result,
                CycleResult::Stopped {
                    reason: StopReason::ResponseUnconfirmed,
                    release: ReleaseStatus::Unconfirmed(Some(transition(
                        Stage::RestoreMode,
                        Failure::Transport(())
                    ))),
                }
            );
            assert_eq!(gx.borrow().settings.mode, EXTERNAL);
            assert_eq!(
                control.tick(cycle(&dispatch, START + PERIOD)),
                CycleResult::Inactive
            );
            drop(control);
            assert_eq!(gate.fault(), Some(ControlFault::ReleaseUnconfirmed));
        }
    }
}

/// Check that a missed deadline or regressing clock stops the cycle without replaying
/// writes.
#[test]
fn misses_beyond_grace_and_regressing_clock_never_catch_up_with_a_write() {
    for (next, expected) in [
        (START + PERIOD + 501, StopReason::RefreshMissed),
        (START + 999, StopReason::ClockRegression),
    ] {
        let dispatch = dispatch(START, 20_000);
        let gx = RefCell::new(MockGx::new(40, 4609));
        let mut gate = gate(true, 800);
        let mut control =
            ActuatorTestController::new(contract(), &mut gate, &gx, TOPOLOGY, policy());
        control.start(cycle(&dispatch, START));
        control.tick(cycle(&dispatch, START + 1000));
        assert_eq!(
            control.tick(cycle(&dispatch, next)),
            CycleResult::Stopped {
                reason: expected,
                release: ReleaseStatus::Confirmed,
            }
        );
        assert_eq!(write_count(&gx), 3);
    }
}

/// Check that disabled modes and failed preflight send no physical requests.
#[test]
fn no_write_modes_and_invalid_preflight_produce_zero_requests() {
    let dispatch = dispatch(START, 20_000);
    for mut gate in [
        gate(false, 800),
        SiteConfig {
            startup_mode: StartupMode::Simulation,
            ..SiteConfig::default()
        }
        .start()
        .unwrap(),
    ] {
        let gx = RefCell::new(MockGx::new(40, 4609));
        let mut control =
            ActuatorTestController::new(contract(), &mut gate, &gx, TOPOLOGY, policy());
        assert_eq!(
            control.start(cycle(&dispatch, START)),
            CycleResult::Stopped {
                reason: StopReason::NotArmed,
                release: ReleaseStatus::NoSession,
            }
        );
        assert_eq!(
            control.tick(cycle(&dispatch, START + PERIOD)),
            CycleResult::Inactive
        );
        assert!(gx.borrow().requests.is_empty());
    }
    let gx = RefCell::new(MockGx::new(40, 4609));
    let mut gate = gate(true, 800);
    let mut control = ActuatorTestController::new(contract(), &mut gate, &gx, TOPOLOGY, policy());
    let mut input = cycle(&dispatch, START);
    input.response.topology.value = Some(AcTopology {
        membership_revision: 20,
        ..TOPOLOGY
    });
    assert_eq!(
        control.start(input),
        CycleResult::Stopped {
            reason: StopReason::TopologyChanged,
            release: ReleaseStatus::NoSession,
        }
    );
    assert!(gx.borrow().requests.is_empty());
}

/// Check that lease renewal also needs a fresh matching controller plan.
#[test]
fn renewed_intent_requires_a_matching_fresh_controller_plan() {
    let mut dispatch = dispatch(START, 20_000);
    let gx = RefCell::new(MockGx::new(40, 4609));
    let mut gate = gate(true, 800);
    let mut control = ActuatorTestController::new(contract(), &mut gate, &gx, TOPOLOGY, policy());
    control.start(cycle(&dispatch, START));
    control.tick(cycle(&dispatch, START + 1000));
    let now = START + PERIOD;
    commit(
        &mut dispatch,
        now,
        Target {
            grid_charging: GridCharging::PvOnly,
            ..INTENT
        },
        20_000,
    );
    assert_eq!(
        control.tick(cycle(&dispatch, now)),
        CycleResult::Stopped {
            reason: StopReason::UnverifiedPlan,
            release: ReleaseStatus::Confirmed,
        }
    );
    assert_eq!(write_count(&gx), 3);
}

/// Check that loss of a write acknowledgement ends the refresh cycle.
#[test]
fn acknowledgement_failure_during_refresh_stops_future_refreshes() {
    let dispatch = dispatch(START, 20_000);
    let gx = RefCell::new(MockGx::new(40, 4609));
    let mut gate = gate(true, 800);
    let mut control = ActuatorTestController::new(contract(), &mut gate, &gx, TOPOLOGY, policy());
    control.start(cycle(&dispatch, START));
    control.tick(cycle(&dispatch, START + 1000));
    let step = gx.borrow().requests.len() + 2;
    gx.borrow_mut().inject(step, Injection::LoseAck);
    assert_eq!(
        control.tick(cycle(&dispatch, START + PERIOD)),
        CycleResult::Stopped {
            reason: StopReason::Actuator(transition(Stage::ApplySetpoint, Failure::Transport(()))),
            release: ReleaseStatus::Confirmed,
        }
    );
    assert_eq!(gx.borrow().settings.mode, INITIAL.mode);
    assert_eq!(
        control.tick(cycle(&dispatch, START + 2 * PERIOD)),
        CycleResult::Inactive
    );
    assert_eq!(write_count(&gx), 4);
}

/// Check that target changes cannot keep moving the response deadline forward indefinitely.
#[test]
fn moving_setpoints_do_not_postpone_unconfirmed_response_indefinitely() {
    let dispatch = dispatch(START, 20_000);
    let gx = RefCell::new(MockGx::new(40, 4609));
    let mut gate = gate(true, 800);
    let mut control = ActuatorTestController::new(contract(), &mut gate, &gx, TOPOLOGY, policy());
    control.start(cycle(&dispatch, START));
    for elapsed in [500, 1000, 1500, 2000] {
        let mut next = cycle(&dispatch, START + elapsed);
        next.plan.value.as_mut().unwrap().setpoint.grid_watts += (elapsed / 10) as i32;
        next.response.battery_power.value = Some(BatteryPower::from_watts(100));
        let result = control.tick(next);
        if elapsed < 2000 {
            assert_eq!(result, CycleResult::AwaitingResponse);
        } else {
            assert_eq!(
                result,
                CycleResult::Stopped {
                    reason: StopReason::ResponseUnconfirmed,
                    release: ReleaseStatus::Confirmed,
                }
            );
        }
    }
}

/// Check that rapid plan changes cause release before the next permitted update.
#[test]
fn rapid_plan_changes_release_instead_of_issuing_an_early_update() {
    let dispatch = dispatch(START, 20_000);
    let gx = RefCell::new(MockGx::new(40, 4609));
    let mut gate = gate(true, 800);
    let mut control = ActuatorTestController::new(contract(), &mut gate, &gx, TOPOLOGY, policy());
    control.start(cycle(&dispatch, START));
    let mut next = cycle(&dispatch, START + 499);
    next.plan.value.as_mut().unwrap().setpoint.grid_watts -= 100;
    assert_eq!(
        control.tick(next),
        CycleResult::Stopped {
            reason: StopReason::UpdateTooSoon,
            release: ReleaseStatus::Confirmed,
        }
    );
    assert_eq!(write_count(&gx), 3);
}

/// Check that the stopped controller stays stopped on later ticks.
#[test]
fn explicit_stop_never_refreshes_or_reacquires_on_later_ticks() {
    let dispatch = dispatch(START, 20_000);
    let gx = RefCell::new(MockGx::new(40, 4609));
    let mut gate = gate(true, 800);
    let mut control = ActuatorTestController::new(contract(), &mut gate, &gx, TOPOLOGY, policy());
    assert_eq!(control.stop(), CycleResult::Inactive);
    control.start(cycle(&dispatch, START));
    control.tick(cycle(&dispatch, START + 1000));
    assert_eq!(
        control.stop(),
        CycleResult::Stopped {
            reason: StopReason::OperatorStop,
            release: ReleaseStatus::Confirmed,
        }
    );
    assert_eq!(
        control.tick(cycle(&dispatch, START + PERIOD)),
        CycleResult::Inactive
    );
    assert_eq!(
        control.start(cycle(&dispatch, START + PERIOD)),
        CycleResult::Inactive
    );
    assert_eq!(write_count(&gx), 3);
}

/// Check that invalid timing and response tolerance settings are rejected before use.
#[test]
fn policy_rejects_invalid_timing_and_unbounded_tolerances() {
    assert!(RefreshPolicy::new(5, 6, 0, 3, 5, 20, 25).is_none());
    assert!(RefreshPolicy::new(5, 4, u32::MAX, 3, 5, 20, 25).is_none());
    assert!(RefreshPolicy::new(5, 4, 0, 6, 5, 20, 25).is_none());
    assert!(RefreshPolicy::new(5, 4, 0, 3, 0, 20, 25).is_none());
    assert!(RefreshPolicy::new(5, 4, 0, 3, 5, u32::MAX, 25).is_none());
}

/// Check that small scheduler delays are tolerated only when the output still agrees with
/// the command.
#[test]
fn refresh_grace_allows_jitter_but_never_refreshes_inconsistent_output() {
    for responds in [false, true] {
        let dispatch = dispatch(START, 20_000);
        let gx = RefCell::new(MockGx::new(40, 4609));
        let mut gate = gate(true, 800);
        let mut control =
            ActuatorTestController::new(contract(), &mut gate, &gx, TOPOLOGY, policy());
        control.start(cycle(&dispatch, START));
        control.tick(cycle(&dispatch, START + 1_000));
        let delayed_tick = START + PERIOD + 500;
        let mut next = cycle(&dispatch, delayed_tick);
        if responds {
            assert_eq!(control.tick(next), CycleResult::Refreshed);
            assert_eq!(write_count(&gx), 3);
            control.stop();
        } else {
            next.response.grid_import_watts.value = Some(650);
            assert_eq!(control.tick(next), CycleResult::AwaitingResponse);
            assert_eq!(write_count(&gx), 2);
            assert_eq!(
                control.tick(cycle(&dispatch, delayed_tick + 1)),
                CycleResult::Stopped {
                    reason: StopReason::RefreshMissed,
                    release: ReleaseStatus::Confirmed,
                }
            );
            assert_eq!(write_count(&gx), 3);
        }
    }
}
