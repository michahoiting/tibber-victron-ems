//! Test the Multi RS control contract with an in-memory GX.
//!
//! The fixture implements the register interface. It records each request and
//! can inject a fault at a selected exchange. This makes write and release
//! sequences deterministic.
//!
//! # Example
//!
//! Simulate a lost write acknowledgement after the fixture applies a setting.
//! Read the settings before release. If they match one of the known snapshots,
//! the actuator can check ownership before it restores native mode.

extern crate std;

use super::*;
use crate::{service::OPERATIONS, telemetry::Sample};
use core::cell::RefCell;
use std::vec::Vec;
use tibber_victron_ems_application::{
    ArmEvidence, GridLimits, InverterProfile, SiteConfig, SiteLimits, StartupMode,
};
use tibber_victron_ems_domain::{BatteryPower, StateOfCharge};
use tibber_victron_ems_protocol_modbus::{
    Exception, FramingError, RegisterTable, Registers, respond,
};

const MULTI: Service = Service {
    kind: Kind::Multi,
    device_instance: 40,
};
const AC_SYSTEM: Service = Service {
    kind: Kind::AcSystem,
    device_instance: 0,
};
const FW: GxFirmware = GxFirmware {
    major: 3,
    minor_encoded: 0x60,
    beta: 0,
};
const INITIAL: Settings = Settings {
    mode: 1,
    setpoint: 80,
};

/// Create evidence for the test plant and its selected control path.
fn evidence(service: Service, unit: u8) -> InverterEvidence<'static> {
    let mut snapshot = InverterEvidence::from_snapshot(
        service.kind,
        Some(unit),
        &[service],
        Some("mock-multi-rs"),
        Sample {
            value: Some(1),
            sampled_ms: 0,
            quality: Quality::Observed,
        },
    );
    for entry in &mut snapshot.operations {
        if matches!(entry.operation, Operation::Mode | Operation::AcSetpoint) {
            entry.status = Capability::Readable;
        }
    }
    snapshot
}

/// Build the shared mock evidence used by actuator tests.
fn fixture_evidence() -> ActuatorTestEvidence {
    ActuatorTestEvidence {
        gx_firmware: FW,
        ac_connected_units: 1,
        max_import_watts: 1500,
        max_export_watts: 800,
        setpoint_sign: SetpointSign::PositiveImport,
        native_mode: NativeMode::Optimized,
    }
}

/// Construct the test register contract with the selected encoding and operation.
fn contract() -> ControlContract<'static> {
    ControlContract::for_test(&evidence(MULTI, 40), &[MULTI], fixture_evidence()).unwrap()
}

/// Create a control gate with the prerequisites that these tests need.
fn gate(armed: bool, max_export_watts: u32) -> PhysicalWriteGate {
    let mut gate = SiteConfig {
        startup_mode: StartupMode::Observation,
        inverter_profile: Some(InverterProfile::MultiRsSolar486000),
        bridge_listen: Some("192.0.2.1:502".parse().unwrap()),
        gx_endpoint: Some("192.0.2.2:502".parse().unwrap()),
        site_limits: Some(SiteLimits {
            max_charge_watts: 1200,
            max_discharge_watts: 1200,
            grid: GridLimits::AggregatePower {
                max_import_watts: 1200,
                max_export_watts,
            },
            min_charge_percent: StateOfCharge::from_percent(10).unwrap(),
            max_charge_percent: StateOfCharge::from_percent(90).unwrap(),
        }),
        physical_control_enabled: true,
    }
    .start()
    .unwrap();
    if armed {
        gate.arm(ArmEvidence {
            exclusive_owner: true,
            site_and_device_verified: true,
            healthy_verified_feedback: true,
            fallback_verified: true,
        })
        .unwrap();
    }
    gate
}

/// Create a signed test power target in watts.
fn target(grid_watts: i32) -> Setpoint {
    Setpoint {
        grid_watts,
        limited_battery: BatteryPower::from_watts(0),
    }
}

#[derive(Clone, Copy)]
enum Injection {
    Offline,
    LoseAck,
    DropWrite,
    Exception,
    Malformed,
    WrongTransaction,
    WrongUnit,
    WrongFunction,
    WrongEchoAddress,
    WrongEchoValue,
    CompetingWriter(Settings),
}

struct MockGx {
    unit: u8,
    base: u16,
    settings: Settings,
    requests: Vec<Adu>,
    inject: Option<(usize, Injection)>,
}

impl MockGx {
    /// Initialize the transport with known settings so tests can check each transition.
    fn new(unit: u8, base: u16) -> Self {
        Self {
            unit,
            base,
            settings: INITIAL,
            requests: Vec::new(),
            inject: None,
        }
    }

    /// Queue a change or error at a specific exchange to exercise fault handling.
    fn inject(&mut self, step: usize, fault: Injection) {
        self.inject = Some((step, fault));
    }

    /// Return the recorded write requests in exchange order.
    fn writes(&self) -> impl Iterator<Item = &Adu> {
        self.requests
            .iter()
            .filter(|request| matches!(request.pdu()[0], 6 | 16))
    }
}

impl Registers for MockGx {
    /// Serve mock settings so the actuator can check its expected state.
    fn read_registers(
        &mut self,
        unit: u8,
        table: RegisterTable,
        address: u16,
        words: &mut [u16],
    ) -> Result<(), Exception> {
        if unit != self.unit {
            return Err(Exception::GatewayTargetUnavailable);
        }
        let [a, b, c, d] = self.settings.setpoint.to_be_bytes();
        match (table, address == self.base, words) {
            (RegisterTable::Holding, true, [mode, high, low]) => {
                *mode = self.settings.mode;
                *high = u16::from_be_bytes([a, b]);
                *low = u16::from_be_bytes([c, d]);
                Ok(())
            }
            _ => Err(Exception::IllegalAddress),
        }
    }

    /// Apply mock writes to the backing settings used for readback.
    fn write_registers(&mut self, unit: u8, address: u16, words: &[u16]) -> Result<(), Exception> {
        if unit != self.unit {
            return Err(Exception::GatewayTargetUnavailable);
        }
        match (address.checked_sub(self.base), words) {
            (Some(0), [mode]) => self.settings.mode = *mode,
            (Some(1), [high, low]) => {
                let [a, b] = high.to_be_bytes();
                let [c, d] = low.to_be_bytes();
                self.settings.setpoint = i32::from_be_bytes([a, b, c, d]);
            }
            _ => return Err(Exception::IllegalAddress),
        }
        Ok(())
    }
}

impl ActuatorTestTransport for &RefCell<MockGx> {
    type Error = ();
    /// Route each request through the mock server and inject the configured exchange
    /// behavior.
    fn exchange(&mut self, request: &Adu) -> Result<Adu, Self::Error> {
        let mut gx = self.borrow_mut();
        gx.requests.push(request.clone());
        let Some((_, fault)) = gx.inject.filter(|(step, _)| *step == gx.requests.len()) else {
            return Ok(respond(request, &mut *gx));
        };
        let mut id = request.identity();
        let reply = match fault {
            Injection::Offline => return Err(()),
            Injection::LoseAck => {
                respond(request, &mut *gx);
                return Err(());
            }
            Injection::CompetingWriter(settings) => {
                gx.settings = settings;
                return Ok(respond(request, &mut *gx));
            }
            Injection::DropWrite => Adu::new(id, &request.pdu()[..5]),
            Injection::Exception => Adu::new(id, &[request.pdu()[0] | 0x80, 2]),
            Injection::Malformed => Adu::new(id, &[request.pdu()[0], 0]),
            Injection::WrongTransaction => {
                let response = respond(request, &mut *gx);
                id.transaction = id.transaction.wrapping_add(1);
                Adu::new(id, response.pdu())
            }
            Injection::WrongUnit => {
                let response = respond(request, &mut *gx);
                id.unit = id.unit.wrapping_add(1);
                Adu::new(id, response.pdu())
            }
            Injection::WrongFunction | Injection::WrongEchoAddress | Injection::WrongEchoValue => {
                let response = respond(request, &mut *gx);
                let mut pdu: [u8; 5] = response.pdu().try_into().unwrap();
                match fault {
                    Injection::WrongFunction => pdu[0] ^= 1,
                    Injection::WrongEchoAddress => pdu[2] ^= 1,
                    Injection::WrongEchoValue => pdu[4] ^= 1,
                    _ => unreachable!(),
                }
                Adu::new(id, &pdu)
            }
        };
        Ok(reply.unwrap())
    }
}

/// Check that capability problems stop the actuator before it gains control.
#[test]
fn rejects_missing_ambiguous_or_mismatched_capabilities() {
    // ACT-001–003
    let mut input = evidence(MULTI, 40);
    input.operations = OPERATIONS.map(|operation| crate::service::OperationEvidence {
        operation,
        status: Capability::MappedOnly,
    });
    let error = |input: &InverterEvidence<'_>, inventory: &[Service]| {
        ControlContract::for_test(input, inventory, fixture_evidence()).unwrap_err()
    };
    assert_eq!(
        error(&input, &[MULTI]),
        ContractError::Capability(Operation::Mode)
    );
    let input = evidence(MULTI, 40);
    assert_eq!(
        error(&input, &[MULTI, MULTI]),
        ContractError::Unit(ResolveError::Ambiguous)
    );
    let wrong = Service {
        kind: Kind::Battery,
        device_instance: 40,
    };
    assert_eq!(
        error(&input, &[wrong]),
        ContractError::Unit(ResolveError::WrongService)
    );
    assert_eq!(
        error(&evidence(wrong, 40), &[wrong]),
        ContractError::UnsupportedService
    );
    let mut input = evidence(MULTI, 40);
    input.service = None;
    assert_eq!(error(&input, &[MULTI]), ContractError::Identity);
    let mut input = evidence(MULTI, 40);
    input.reported_firmware = None;
    assert_eq!(error(&input, &[MULTI]), ContractError::Firmware);
    let mut input = evidence(MULTI, 40);
    input.phases.quality = Quality::AmbiguousZero;
    assert_eq!(error(&input, &[MULTI]), ContractError::Topology);
}

/// Check that the actuator submits signed targets atomically and restores the original mode
/// on release.
#[test]
fn sends_atomic_signed_targets_and_restores_native_mode() {
    // ACT-004–006, ACT-020, ACT-023, ACT-025
    let gx = RefCell::new(MockGx::new(40, 4609));
    let mut gate = gate(true, 800);
    let mut actuator = Actuator::new(contract(), &mut gate, &gx);
    actuator.acquire_control(target(1000)).unwrap();
    assert_eq!(actuator.state(), State::Active);
    actuator.apply_setpoint(target(-750)).unwrap();
    actuator.release_control().unwrap();
    assert_eq!(actuator.state(), State::Released);
    assert_eq!(
        actuator.acquire_control(target(0)),
        Err(ActuatorError::State(State::Released))
    );
    let fixture = gx.borrow();
    assert_eq!(
        fixture.settings,
        Settings {
            mode: 1,
            setpoint: -750
        }
    );
    let expected: [&[u8]; 4] = [
        &[16, 0x12, 0x02, 0, 2, 4, 0, 0, 0x03, 0xE8],
        &[6, 0x12, 0x01, 0, 3],
        &[16, 0x12, 0x02, 0, 2, 4, 0xFF, 0xFF, 0xFD, 0x12],
        &[6, 0x12, 0x01, 0, 1],
    ];
    assert!(fixture.writes().map(Adu::pdu).eq(expected));
    for (transaction, request) in (1..).zip(&fixture.requests) {
        assert_eq!(
            request.identity(),
            Identity {
                unit: 40,
                transaction
            }
        );
    }
    drop(actuator);
    assert!(!gate.permits_physical_write());
}

/// Check that an AC-system contract uses one aggregate target with the specified sign.
#[test]
fn ac_system_submits_a_single_aggregate_target_with_contract_polarity() {
    let fixture = RefCell::new(MockGx::new(100, 4921));
    let mut gate = gate(true, 800);
    let contract = ControlContract::for_test(
        &evidence(AC_SYSTEM, 100),
        &[AC_SYSTEM],
        ActuatorTestEvidence {
            ac_connected_units: 2,
            setpoint_sign: SetpointSign::PositiveExport,
            ..fixture_evidence()
        },
    )
    .unwrap();
    let mut actuator = Actuator::new(contract, &mut gate, &fixture);
    actuator.acquire_control(target(1000)).unwrap();
    assert_eq!(fixture.borrow().settings.setpoint, -1000);
    actuator.release_control().unwrap();
}

/// Check that an unarmed gate or a target outside its bounds causes no Modbus traffic.
#[test]
fn bounds_and_arming_are_checked_before_any_exchange() {
    // ACT-007–009, ACT-024
    for (armed, export, watts, error) in [
        (true, 800, 1201, ActuatorError::Bounds),
        (true, 900, -801, ActuatorError::Bounds),
        (true, 0, -1, ActuatorError::Bounds),
        (true, 800, i32::MIN, ActuatorError::Bounds),
        (false, 800, 0, ActuatorError::Authorization),
    ] {
        let gx = RefCell::new(MockGx::new(40, 4609));
        let mut gate = gate(armed, export);
        let mut actuator = Actuator::new(contract(), &mut gate, &gx);
        assert_eq!(actuator.acquire_control(target(watts)), Err(error));
        assert!(gx.borrow().requests.is_empty());
    }
}

/// Check that malformed replies, exceptions, and wrong echoes cannot confirm a write.
#[test]
fn validates_write_identity_function_length_exception_and_echo() {
    // ACT-010–013. Exercise both acknowledgement shapes.
    for stage_step in [2, 4] {
        for (injection, error) in [
            (
                Injection::WrongTransaction,
                WriteError::Frame(FramingError::Transaction),
            ),
            (Injection::WrongUnit, WriteError::Frame(FramingError::Unit)),
            (Injection::Exception, WriteError::Exception(2)),
            (Injection::Malformed, WriteError::Length),
            (Injection::WrongFunction, WriteError::Function),
            (Injection::WrongEchoAddress, WriteError::Echo),
            (Injection::WrongEchoValue, WriteError::Echo),
        ] {
            let gx = RefCell::new(MockGx::new(40, 4609));
            gx.borrow_mut().inject(stage_step, injection);
            let mut gate = gate(true, 800);
            let mut actuator = Actuator::new(contract(), &mut gate, &gx);
            let stage = if stage_step == 2 {
                Stage::Preload
            } else {
                Stage::EnterExternal
            };
            assert_eq!(
                actuator.acquire_control(target(900)),
                Err(transition(stage, Failure::Write(error)))
            );
            assert_eq!(actuator.state(), State::NeedsRelease);
            assert_eq!(gx.borrow().requests.len(), stage_step, "no retry");
            actuator.release_control().unwrap();
            assert_eq!(gx.borrow().settings.mode, INITIAL.mode);
        }
    }
}

/// Check that failure at each acquisition step prevents the actuator from continuing.
#[test]
fn acquisition_checks_each_read_and_each_write_before_continuing() {
    // ACT-014–017
    for (step, injection, stage, failure) in [
        (
            1,
            Injection::Offline,
            Stage::AcquireCheck,
            Failure::Transport(()),
        ),
        (
            2,
            Injection::Offline,
            Stage::Preload,
            Failure::Transport(()),
        ),
        (
            3,
            Injection::Offline,
            Stage::Preload,
            Failure::Transport(()),
        ),
        (
            4,
            Injection::LoseAck,
            Stage::EnterExternal,
            Failure::Transport(()),
        ),
        (
            5,
            Injection::Offline,
            Stage::EnterExternal,
            Failure::Transport(()),
        ),
        (2, Injection::DropWrite, Stage::Preload, Failure::Readback),
        (
            4,
            Injection::DropWrite,
            Stage::EnterExternal,
            Failure::Readback,
        ),
    ] {
        let gx = RefCell::new(MockGx::new(40, 4609));
        gx.borrow_mut().inject(step, injection);
        let mut gate = gate(true, 800);
        let mut actuator = Actuator::new(contract(), &mut gate, &gx);
        assert_eq!(
            actuator.acquire_control(target(900)),
            Err(transition(stage, failure))
        );
        if step == 1 {
            assert_eq!(gx.borrow().writes().count(), 0);
            assert_eq!(
                actuator.acquire_control(target(900)),
                Err(ActuatorError::Authorization)
            );
        } else {
            assert_eq!(actuator.state(), State::NeedsRelease);
            assert_eq!(
                actuator.apply_setpoint(target(10)),
                Err(ActuatorError::State(State::NeedsRelease))
            );
            if matches!(injection, Injection::LoseAck) {
                assert_eq!(gx.borrow().settings.mode, EXTERNAL);
            }
            actuator.release_control().unwrap();
            assert_eq!(gx.borrow().settings.mode, INITIAL.mode);
            assert_eq!(
                actuator.acquire_control(target(900)),
                Err(ActuatorError::State(State::Released))
            );
        }
        drop(actuator);
        assert!(gate.fault().is_some());
    }
}

/// Check that a fault stops dispatch and still allows the operator to attempt checked
/// release.
#[test]
fn active_faults_stop_dispatch_and_allow_explicit_checked_release() {
    // ACT-018, ACT-023
    for (step, injection, stage, failure) in [
        (
            6,
            Injection::Offline,
            Stage::ActiveCheck,
            Failure::Transport(()),
        ),
        (
            7,
            Injection::LoseAck,
            Stage::ApplySetpoint,
            Failure::Transport(()),
        ),
        (
            8,
            Injection::Offline,
            Stage::ApplySetpoint,
            Failure::Transport(()),
        ),
        (
            7,
            Injection::DropWrite,
            Stage::ApplySetpoint,
            Failure::Readback,
        ),
    ] {
        let gx = RefCell::new(MockGx::new(40, 4609));
        let mut gate = gate(true, 800);
        let mut actuator = Actuator::new(contract(), &mut gate, &gx);
        actuator.acquire_control(target(900)).unwrap();
        gx.borrow_mut().inject(step, injection);
        assert_eq!(
            actuator.apply_setpoint(target(750)),
            Err(transition(stage, failure))
        );
        assert_eq!(actuator.state(), State::NeedsRelease);
        actuator.release_control().unwrap();
        assert_eq!(gx.borrow().settings.mode, INITIAL.mode);
    }
}

/// Check that changes from another writer stop the sequence in each control phase.
#[test]
fn a_competing_writer_stops_writes_during_acquire_apply_or_release() {
    // ACT-019, including a conflict during recovery from an uncertain write.
    for stage in [Stage::AcquireCheck, Stage::ActiveCheck, Stage::ReleaseCheck] {
        let gx = RefCell::new(MockGx::new(40, 4609));
        let mut gate = gate(true, 800);
        let mut actuator = Actuator::new(contract(), &mut gate, &gx);
        if stage != Stage::AcquireCheck {
            actuator.acquire_control(target(900)).unwrap();
        }
        let foreign = Settings {
            mode: EXTERNAL,
            setpoint: 456,
        };
        gx.borrow_mut().settings = foreign;
        let writes = gx.borrow().writes().count();
        let result = match stage {
            Stage::AcquireCheck => actuator.acquire_control(target(900)),
            Stage::ActiveCheck => actuator.apply_setpoint(target(750)),
            Stage::ReleaseCheck => actuator.release_control(),
            _ => unreachable!(),
        };
        assert_eq!(result, Err(transition(stage, Failure::ControlConflict)));
        assert_eq!(actuator.state(), State::ReleaseUnconfirmed);
        assert_eq!(gx.borrow().settings, foreign);
        assert_eq!(gx.borrow().writes().count(), writes);
        assert_eq!(
            actuator.release_control(),
            Err(ActuatorError::State(State::ReleaseUnconfirmed))
        );
        drop(actuator);
        assert_eq!(gate.fault(), Some(ControlFault::ControlConflict));
    }
}

/// Check that a conflict retains the unexpected settings returned by the GX.
#[test]
fn an_unexpected_post_write_snapshot_is_preserved_in_every_phase() {
    for (step, stage) in [
        (3, Stage::Preload),
        (5, Stage::EnterExternal),
        (8, Stage::ApplySetpoint),
        (8, Stage::RestoreMode),
    ] {
        let gx = RefCell::new(MockGx::new(40, 4609));
        let mut gate = gate(true, 800);
        let mut actuator = Actuator::new(contract(), &mut gate, &gx);
        let foreign = Settings {
            mode: 2,
            setpoint: 456,
        };
        gx.borrow_mut()
            .inject(step, Injection::CompetingWriter(foreign));
        let result = if step < 6 {
            actuator.acquire_control(target(900))
        } else {
            actuator.acquire_control(target(900)).unwrap();
            if stage == Stage::ApplySetpoint {
                actuator.apply_setpoint(target(750))
            } else {
                actuator.release_control()
            }
        };
        assert_eq!(result, Err(transition(stage, Failure::ControlConflict)));
        assert_eq!(actuator.state(), State::ReleaseUnconfirmed);
        assert_eq!(
            actuator.release_control(),
            Err(ActuatorError::State(State::ReleaseUnconfirmed))
        );
        assert_eq!(gx.borrow().settings, foreign);
        assert_eq!(gx.borrow().requests.len(), step);
    }
}

/// Check that losing release confirmation stays a fault even when the mock applied the
/// write.
#[test]
fn failed_release_remains_unconfirmed_even_if_native_mode_was_applied() {
    // ACT-021–023
    for (step, injection, stage, failure) in [
        (
            6,
            Injection::Offline,
            Stage::ReleaseCheck,
            Failure::Transport(()),
        ),
        (
            7,
            Injection::Offline,
            Stage::RestoreMode,
            Failure::Transport(()),
        ),
        (
            7,
            Injection::LoseAck,
            Stage::RestoreMode,
            Failure::Transport(()),
        ),
        (
            7,
            Injection::DropWrite,
            Stage::RestoreMode,
            Failure::Readback,
        ),
        (
            8,
            Injection::Offline,
            Stage::RestoreMode,
            Failure::Transport(()),
        ),
    ] {
        let gx = RefCell::new(MockGx::new(40, 4609));
        let mut gate = gate(true, 800);
        let mut actuator = Actuator::new(contract(), &mut gate, &gx);
        actuator.acquire_control(target(900)).unwrap();
        gx.borrow_mut().inject(step, injection);
        assert_eq!(actuator.release_control(), Err(transition(stage, failure)));
        assert_eq!(actuator.state(), State::ReleaseUnconfirmed);
        let writes = gx.borrow().writes().count();
        assert_eq!(
            actuator.acquire_control(target(900)),
            Err(ActuatorError::State(State::ReleaseUnconfirmed))
        );
        assert_eq!(gx.borrow().writes().count(), writes);
        drop(actuator);
        assert_eq!(gate.fault(), Some(ControlFault::ReleaseUnconfirmed));
    }
}

/// Check that dropping an active session sends no write and does not restore authorization.
#[test]
fn dropping_an_active_session_never_sends_blind_release_or_rearms() {
    let gx = RefCell::new(MockGx::new(40, 4609));
    let mut gate = gate(true, 800);
    {
        let mut actuator = Actuator::new(contract(), &mut gate, &gx);
        actuator.acquire_control(target(900)).unwrap();
    }
    assert_eq!(gx.borrow().writes().count(), 2);
    assert_eq!(gate.fault(), Some(ControlFault::ReleaseUnconfirmed));
    let mut next = Actuator::new(contract(), &mut gate, &gx);
    assert_eq!(
        next.acquire_control(target(900)),
        Err(ActuatorError::Authorization)
    );
}

mod refresh_cycles;
