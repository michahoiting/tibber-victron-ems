//! Manage a mock Multi RS control session.
//!
//! A control session owns a grid power target and the inverter mode that lets
//! the fixture apply it. The contract binds the session to a reviewed register
//! pair, a unit ID and the expected device state. The write gate represents
//! the operator's permission. This module is built for mock GX exchanges.
//!
//! # Example
//!
//! A session starts in native mode. Before it enters external mode, it stages
//! the target and reads it back. If a reply is lost, the session keeps the two
//! possible settings snapshots. Release checks those snapshots before it
//! restores native mode.

pub mod refresh;

pub use crate::write::WriteError;
use crate::{
    ReadError, ReadHolding,
    service::{
        Capability, GxFirmware, InverterEvidence, Kind, Operation, ResolveError, Service,
        resolve_unit,
    },
    telemetry::Quality,
    write::WriteRequest,
};
use tibber_victron_ems_application::{
    ControlFault, GridLimits, PhysicalWriteGate, control::Setpoint,
};
use tibber_victron_ems_protocol_modbus::{Adu, Identity};
use tibber_victron_ems_victron_registers::{CodecError, Mapping};

const EXTERNAL: u16 = 3;

#[derive(Clone, Copy, Debug)]
#[repr(u16)]
pub enum NativeMode {
    OptimizedBatteryLife = 0,
    Optimized = 1,
    KeepCharged = 2,
}

#[derive(Clone, Copy, Debug)]
pub enum SetpointSign {
    PositiveImport,
    PositiveExport,
}

#[derive(Clone, Copy, Debug)]
pub struct ActuatorTestEvidence {
    pub gx_firmware: GxFirmware,
    pub ac_connected_units: u8,
    pub max_import_watts: u32,
    pub max_export_watts: u32,
    pub setpoint_sign: SetpointSign,
    /// The observed starting mode and explicitly selected mock release mode.
    pub native_mode: NativeMode,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ContractError {
    UnsupportedService,
    Unit(ResolveError),
    Identity,
    Capability(Operation),
    Firmware,
    Topology,
    Bounds,
    Mapping,
}

#[derive(Debug)]
pub struct ControlContract<'a> {
    service: Service,
    unit: u8,
    inverter_firmware: &'a str,
    gx_firmware: GxFirmware,
    phases: u8,
    ac_connected_units: u8,
    mode: &'static Mapping,
    setpoint: &'static Mapping,
    max_import_watts: u32,
    max_export_watts: u32,
    sign: SetpointSign,
    native_mode: u16,
}

impl<'a> ControlContract<'a> {
    /// Return the service and Modbus unit ID selected by this contract.
    pub fn endpoint(&self) -> (Service, u8) {
        (self.service, self.unit)
    }

    /// Return the inverter firmware label and the GX firmware recorded in the evidence.
    pub fn firmware(&self) -> (&str, GxFirmware) {
        (self.inverter_firmware, self.gx_firmware)
    }

    /// Return the topology recorded when the control path was verified.
    pub fn topology(&self) -> (u8, u8) {
        (self.phases, self.ac_connected_units)
    }

    /// Build a mock control contract from inverter identity, service inventory, and evidence.
    /// Check the register mapping, supported topology, firmware, and power bounds.
    pub fn for_test(
        inverter: &InverterEvidence<'a>,
        inventory: &[Service],
        evidence: ActuatorTestEvidence,
    ) -> Result<Self, ContractError> {
        if !matches!(inverter.kind, Kind::Multi | Kind::AcSystem) {
            return Err(ContractError::UnsupportedService);
        }
        let unit = inverter.unit.ok_or(ContractError::Identity)?;
        if unit == 0 {
            return Err(ContractError::Identity);
        }
        let service = resolve_unit(unit, inverter.kind, inventory).map_err(ContractError::Unit)?;
        if inverter.service != Some(service) {
            return Err(ContractError::Identity);
        }
        let inverter_firmware = inverter
            .reported_firmware
            .filter(|value| !value.trim().is_empty())
            .ok_or(ContractError::Firmware)?;
        if matches!(evidence.gx_firmware.major, 0 | 255) {
            return Err(ContractError::Firmware);
        }
        let phases = inverter
            .phases
            .value
            .filter(|phases| (1..=3).contains(phases))
            .filter(|_| inverter.phases.quality == Quality::Observed)
            .ok_or(ContractError::Topology)?;
        if evidence.ac_connected_units == 0
            || (inverter.kind == Kind::Multi && (evidence.ac_connected_units != 1 || phases != 1))
        {
            return Err(ContractError::Topology);
        }
        if [evidence.max_import_watts, evidence.max_export_watts]
            .into_iter()
            .any(|value| value > i32::MAX as u32)
        {
            return Err(ContractError::Bounds);
        }
        let mapping = |operation| {
            let mut capabilities = inverter
                .operations
                .iter()
                .filter(|item| item.operation == operation);
            if !capabilities
                .next()
                .is_some_and(|item| item.status == Capability::Readable)
                || capabilities.next().is_some()
            {
                return Err(ContractError::Capability(operation));
            }
            operation
                .mapping(inverter.kind)
                .ok_or(ContractError::Mapping)
        };
        let mode = mapping(Operation::Mode)?;
        let setpoint = mapping(Operation::AcSetpoint)?;
        mode.numeric::<u16>()
            .and_then(|register| register.writable())
            .map_err(|_| ContractError::Mapping)?;
        setpoint
            .numeric::<i32>()
            .and_then(|register| register.writable())
            .map_err(|_| ContractError::Mapping)?;
        if mode.address.checked_add(1) != Some(setpoint.address)
            || mode.scale != 1.0
            || setpoint.scale != 1.0
        {
            return Err(ContractError::Mapping);
        }
        Ok(Self {
            service,
            unit,
            inverter_firmware,
            gx_firmware: evidence.gx_firmware,
            phases,
            ac_connected_units: evidence.ac_connected_units,
            mode,
            setpoint,
            max_import_watts: evidence.max_import_watts,
            max_export_watts: evidence.max_export_watts,
            sign: evidence.setpoint_sign,
            native_mode: evidence.native_mode as u16,
        })
    }
}

/// One request, one reply. The implementation must not retry writes.
/// Task 6.1 supplies only an in-process fixture for this port.
pub trait ActuatorTestTransport {
    type Error;
    /// Exchange a control request with the configured server. The caller checks the
    /// response before trusting the result.
    fn exchange(&mut self, request: &Adu) -> Result<Adu, Self::Error>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum State {
    Idle,
    Active,
    NeedsRelease,
    Released,
    ReleaseUnconfirmed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Stage {
    AcquireCheck,
    Preload,
    EnterExternal,
    ActiveCheck,
    ApplySetpoint,
    ReleaseCheck,
    RestoreMode,
}

#[derive(Debug, Eq, PartialEq)]
pub enum Failure<E> {
    Transport(E),
    Read(ReadError),
    Write(WriteError),
    Codec(CodecError),
    Readback,
    ControlConflict,
}

#[derive(Debug, Eq, PartialEq)]
pub enum ActuatorError<E> {
    Authorization,
    Bounds,
    State(State),
    Transition { stage: Stage, failure: Failure<E> },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Settings {
    mode: u16,
    setpoint: i32,
}

/// The two register snapshots that may exist after one uncertain write.
#[derive(Clone, Copy)]
struct Expected {
    before: Settings,
    after: Settings,
}

enum Session {
    Idle,
    Active(Settings),
    NeedsRelease(Expected),
    Released,
    ReleaseUnconfirmed,
}

pub struct Actuator<'a, 'gate, G> {
    contract: ControlContract<'a>,
    gate: &'gate mut PhysicalWriteGate,
    gx: G,
    transaction: u16,
    session: Session,
}

impl<'a, 'gate, G: ActuatorTestTransport> Actuator<'a, 'gate, G> {
    /// Create a session with control released. The session needs verified capabilities and
    /// an authorized control gate before it can acquire control.
    pub fn new(contract: ControlContract<'a>, gate: &'gate mut PhysicalWriteGate, gx: G) -> Self {
        Self {
            contract,
            gate,
            gx,
            transaction: 0,
            session: Session::Idle,
        }
    }

    /// Report the current control state. A fault can leave the actual GX state uncertain.
    pub fn state(&self) -> State {
        match self.session {
            Session::Idle => State::Idle,
            Session::Active(_) => State::Active,
            Session::NeedsRelease(_) => State::NeedsRelease,
            Session::Released => State::Released,
            Session::ReleaseUnconfirmed => State::ReleaseUnconfirmed,
        }
    }

    /// Acquire control using the verified native settings and the expected mode transition.
    /// Stop if fresh readback disagrees.
    pub fn acquire_control(&mut self, target: Setpoint) -> Result<(), ActuatorError<G::Error>> {
        if self.state() != State::Idle {
            return Err(ActuatorError::State(self.state()));
        }
        let target = self.authorize(target)?;
        let before = self.read_settings().map_err(|error| {
            self.gate.latch_fault(ControlFault::FeedbackUnavailable);
            transition(Stage::AcquireCheck, error)
        })?;
        if before.mode != self.contract.native_mode {
            self.conflict();
            return Err(transition(Stage::AcquireCheck, Failure::ControlConflict));
        }
        let preloaded = Settings {
            setpoint: target,
            ..before
        };
        self.write_and_check(Stage::Preload, before, preloaded)?;
        let external = Settings {
            mode: EXTERNAL,
            ..preloaded
        };
        self.write_and_check(Stage::EnterExternal, preloaded, external)?;
        self.session = Session::Active(external);
        Ok(())
    }

    /// Apply a signed power target through the verified register contract. Check the
    /// permitted bounds, current state, and readback.
    pub fn apply_setpoint(&mut self, target: Setpoint) -> Result<(), ActuatorError<G::Error>> {
        let Session::Active(expected) = self.session else {
            return Err(ActuatorError::State(self.state()));
        };
        let target = self.authorize(target)?;
        let observed = self.read_settings().map_err(|error| {
            self.gate.latch_fault(ControlFault::FeedbackUnavailable);
            self.session = Session::NeedsRelease(Expected {
                before: expected,
                after: expected,
            });
            transition(Stage::ActiveCheck, error)
        })?;
        if observed != expected {
            self.conflict();
            return Err(transition(Stage::ActiveCheck, Failure::ControlConflict));
        }
        let after = Settings {
            setpoint: target,
            ..expected
        };
        self.write_and_check(Stage::ApplySetpoint, expected, after)?;
        self.session = Session::Active(after);
        Ok(())
    }

    /// Close authorization before the first release exchange. Check the current
    /// settings against the session snapshots before restoring native mode.
    /// An exchange failure leaves release unconfirmed.
    pub fn release_control(&mut self) -> Result<(), ActuatorError<G::Error>> {
        let expected = match self.session {
            Session::Active(active) => Expected {
                before: active,
                after: active,
            },
            Session::NeedsRelease(expected) => expected,
            _ => return Err(ActuatorError::State(self.state())),
        };
        self.gate.disarm();
        self.session = Session::ReleaseUnconfirmed;
        let result = self.restore_mode(expected);
        match &result {
            Ok(()) => self.session = Session::Released,
            Err(ActuatorError::Transition {
                failure: Failure::ControlConflict,
                ..
            }) => {
                self.gate.latch_fault(ControlFault::ControlConflict);
            }
            Err(_) => self.gate.latch_fault(ControlFault::ReleaseUnconfirmed),
        }
        result
    }

    /// Restore the saved native mode and verify it. Use the current settings to avoid
    /// overwriting a competing controller.
    fn restore_mode(&mut self, expected: Expected) -> Result<(), ActuatorError<G::Error>> {
        let observed = self
            .read_settings()
            .map_err(|error| transition(Stage::ReleaseCheck, error))?;
        if observed != expected.before && observed != expected.after {
            return Err(transition(Stage::ReleaseCheck, Failure::ControlConflict));
        }
        if observed.mode == self.contract.native_mode {
            return Ok(());
        }
        let restored = Settings {
            mode: self.contract.native_mode,
            ..observed
        };
        let result = self
            .write_mode(restored.mode)
            .and_then(|()| self.verify(observed, restored));
        result.map_err(|error| transition(Stage::RestoreMode, error))
    }

    /// Check that the gate is armed and that the target fits the site and contract limits.
    /// Convert the target to the contract's sign convention.
    fn authorize(&self, target: Setpoint) -> Result<i32, ActuatorError<G::Error>> {
        let limits = self
            .gate
            .site_limits()
            .filter(|_| self.gate.permits_physical_write())
            .ok_or(ActuatorError::Authorization)?;
        let GridLimits::AggregatePower {
            max_import_watts,
            max_export_watts,
        } = limits.grid
        else {
            return Err(ActuatorError::Authorization);
        };
        let watts = target.grid_watts;
        let bound = if watts < 0 {
            self.contract.max_export_watts.min(max_export_watts)
        } else {
            self.contract.max_import_watts.min(max_import_watts)
        };
        if watts.unsigned_abs() > bound {
            return Err(ActuatorError::Bounds);
        }
        Ok(match self.contract.sign {
            SetpointSign::PositiveImport => watts,
            SetpointSign::PositiveExport => -watts,
        })
    }

    /// Send one write and check both the protocol response and subsequent settings. A
    /// Modbus acknowledgement alone is insufficient.
    fn write_and_check(
        &mut self,
        stage: Stage,
        before: Settings,
        after: Settings,
    ) -> Result<(), ActuatorError<G::Error>> {
        self.session = Session::NeedsRelease(Expected { before, after });
        let write = if stage == Stage::EnterExternal {
            self.write_mode(after.mode)
        } else {
            self.write_setpoint(after.setpoint)
        };
        if let Err(failure) = write.and_then(|()| self.verify(before, after)) {
            if matches!(failure, Failure::ControlConflict) {
                self.conflict();
            } else {
                self.gate.latch_fault(ControlFault::InternalFailure);
            }
            return Err(transition(stage, failure));
        }
        Ok(())
    }

    /// Compare the GX settings with both snapshots. The prior snapshot indicates a
    /// failed transition. A third state indicates a conflict.
    fn verify(&mut self, before: Settings, after: Settings) -> Result<(), Failure<G::Error>> {
        let observed = self.read_settings()?;
        if observed == after {
            Ok(())
        } else if observed == before {
            Err(Failure::Readback)
        } else {
            Err(Failure::ControlConflict)
        }
    }

    /// Record a settings conflict and stop normal dispatch.
    fn conflict(&mut self) {
        self.gate.latch_fault(ControlFault::ControlConflict);
        self.session = Session::ReleaseUnconfirmed;
    }

    /// Allocate the next Modbus transaction identifier, wrapping after the largest
    /// identifier.
    fn next_id(&mut self) -> Identity {
        self.transaction = self.transaction.wrapping_add(1);
        Identity {
            transaction: self.transaction,
            unit: self.contract.unit,
        }
    }

    /// Read the settings required to check control ownership and the target.
    fn read_settings(&mut self) -> Result<Settings, Failure<G::Error>> {
        let id = self.next_id();
        let read = ReadHolding::new(id.transaction, id.unit, self.contract.mode.address, 3)
            .map_err(Failure::Read)?;
        let reply = self
            .gx
            .exchange(&read.request())
            .map_err(Failure::Transport)?;
        let mut words = [0; 3];
        read.decode(&reply, &mut words).map_err(Failure::Read)?;
        let [hi, lo] = words[1].to_be_bytes();
        let [hh, ll] = words[2].to_be_bytes();
        let register = self
            .contract
            .setpoint
            .numeric::<i32>()
            .map_err(Failure::Codec)?;
        let setpoint = register.decode(&[hi, lo, hh, ll]).map_err(Failure::Codec)? as i32;
        Ok(Settings {
            mode: words[0],
            setpoint,
        })
    }

    /// Send a control-mode write through the verified contract.
    fn write_mode(&mut self, mode: u16) -> Result<(), Failure<G::Error>> {
        let id = self.next_id();
        let mut bytes = [0; 2];
        self.contract
            .mode
            .numeric::<u16>()
            .and_then(|register| register.writable())
            .and_then(|register| register.encode(mode.into(), &mut bytes))
            .map_err(Failure::Codec)?;
        self.send_write(WriteRequest::mode(id, self.contract.mode.address, bytes))
    }

    /// Send the signed target in the format and word order defined by the register
    /// contract.
    fn write_setpoint(&mut self, watts: i32) -> Result<(), Failure<G::Error>> {
        let id = self.next_id();
        let mut bytes = [0; 4];
        self.contract
            .setpoint
            .numeric::<i32>()
            .and_then(|register| register.writable())
            .and_then(|register| register.encode(watts.into(), &mut bytes))
            .map_err(Failure::Codec)?;
        self.send_write(WriteRequest::setpoint(
            id,
            self.contract.setpoint.address,
            bytes,
        ))
    }

    /// Send the request and verify its acknowledgement before subsequent settings checks.
    fn send_write(&mut self, write: WriteRequest) -> Result<(), Failure<G::Error>> {
        let reply = self
            .gx
            .exchange(write.request())
            .map_err(Failure::Transport)?;
        write.validate(&reply).map_err(Failure::Write)
    }
}

impl<G> Drop for Actuator<'_, '_, G> {
    /// Latch an unconfirmed-release fault if the session still owns control or needs
    /// release. Dropping the session performs no network operation.
    fn drop(&mut self) {
        if matches!(self.session, Session::Active(_) | Session::NeedsRelease(_)) {
            self.gate.latch_fault(ControlFault::ReleaseUnconfirmed);
        }
    }
}

/// Attach the failing stage to an actuator error so the caller can locate the failure.
fn transition<E>(stage: Stage, failure: Failure<E>) -> ActuatorError<E> {
    ActuatorError::Transition { stage, failure }
}

#[cfg(test)]
mod tests;
