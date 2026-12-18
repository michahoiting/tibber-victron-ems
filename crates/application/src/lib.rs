//! Validate gateway settings and manage write permission.
//!
//! The application defines policy that can run without Linux or a network.
//! A write gate records whether the operator armed physical control.
//! A separate actuator performs any approved operation.
//!
//! # Example
//!
//! Start with the configured site limits. The gate starts in observation mode.
//! After a fault, confirm recovery and release before acknowledging the fault.
//! The operator must then arm again before the actuator can write.

#![no_std]
#![forbid(unsafe_code)]
pub mod control;
pub mod dispatch;

use core::net::{IpAddr, Ipv4Addr, SocketAddr};
use tibber_victron_ems_domain::StateOfCharge;

/// The first supported inverter profile.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InverterProfile {
    MultiRsSolar486000,
}

/// Persistable startup choice. Runtime arming and faults are volatile.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum StartupMode {
    #[default]
    Observation,
    Simulation,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OperatorMode {
    Observation,
    Simulation,
    Armed,
    FaultLatched,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GridLimits {
    /// An aggregate real-power envelope, used by the existing simulator and mock.
    AggregatePower {
        max_import_watts: u32,
        max_export_watts: u32,
    },
    /// Independent limits for each phase at the point of connection.
    CurrentPerPhase {
        max_import_milliamps: u32,
        max_export_milliamps: u32,
        battery_export_allowed: bool,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SiteLimits {
    pub max_charge_watts: u32,
    pub max_discharge_watts: u32,
    pub grid: GridLimits,
    pub min_charge_percent: StateOfCharge,
    pub max_charge_percent: StateOfCharge,
}

impl SiteLimits {
    /// Check that site limits are consistent and suitable for the supported control path.
    pub(crate) fn is_valid(self) -> bool {
        let grid_valid = match self.grid {
            GridLimits::AggregatePower {
                max_import_watts,
                max_export_watts,
            } => i32::try_from(max_import_watts).is_ok() && i32::try_from(max_export_watts).is_ok(),
            GridLimits::CurrentPerPhase {
                max_import_milliamps,
                max_export_milliamps,
                battery_export_allowed,
            } => {
                i32::try_from(max_import_milliamps).is_ok()
                    && i32::try_from(max_export_milliamps).is_ok()
                    && (!battery_export_allowed || max_export_milliamps > 0)
            }
        };
        grid_valid
            && self.min_charge_percent.percent() < self.max_charge_percent.percent()
            && i32::try_from(self.max_charge_watts).is_ok()
            && i32::try_from(self.max_discharge_watts).is_ok()
    }
}

/// Configuration supplied by a platform adapter. Every startup is unarmed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SiteConfig {
    pub startup_mode: StartupMode,
    pub inverter_profile: Option<InverterProfile>,
    pub bridge_listen: Option<SocketAddr>,
    pub gx_endpoint: Option<SocketAddr>,
    pub site_limits: Option<SiteLimits>,
    /// Enables consideration of a later explicit arm request. Defaults to false.
    pub physical_control_enabled: bool,
}

impl Default for SiteConfig {
    /// Return the default startup options with the physical-write gate closed.
    fn default() -> Self {
        Self {
            startup_mode: StartupMode::Observation,
            inverter_profile: None,
            bridge_listen: None,
            gx_endpoint: None,
            site_limits: None,
            physical_control_enabled: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConfigError {
    InvalidBridgeEndpoint,
    InvalidGxEndpoint,
    ConflictingEndpoints,
    InvalidSiteLimits,
    ControlInSimulation,
    MissingControlProfile,
    MissingControlEndpoint,
    MissingControlLimits,
    UnsupportedPerPhaseControl,
}

impl SiteConfig {
    /// Validate the selected configuration and create an application state for its
    /// operating mode.
    pub fn start(self) -> Result<PhysicalWriteGate, ConfigError> {
        if self
            .bridge_listen
            .is_some_and(|endpoint| !valid_endpoint(endpoint))
        {
            return Err(ConfigError::InvalidBridgeEndpoint);
        }
        if self
            .gx_endpoint
            .is_some_and(|endpoint| !valid_endpoint(endpoint))
        {
            return Err(ConfigError::InvalidGxEndpoint);
        }
        if self.bridge_listen.is_some() && self.bridge_listen == self.gx_endpoint {
            return Err(ConfigError::ConflictingEndpoints);
        }
        if self.site_limits.is_some_and(|limits| !limits.is_valid()) {
            return Err(ConfigError::InvalidSiteLimits);
        }

        if self.physical_control_enabled {
            if self.startup_mode == StartupMode::Simulation {
                return Err(ConfigError::ControlInSimulation);
            }
            if self.inverter_profile.is_none() {
                return Err(ConfigError::MissingControlProfile);
            }
            if self.gx_endpoint.is_none() || self.bridge_listen.is_none() {
                return Err(ConfigError::MissingControlEndpoint);
            }
            let limits = self.site_limits.ok_or(ConfigError::MissingControlLimits)?;
            if matches!(limits.grid, GridLimits::CurrentPerPhase { .. }) {
                return Err(ConfigError::UnsupportedPerPhaseControl);
            }
        }

        let mode = match self.startup_mode {
            StartupMode::Observation => OperatorMode::Observation,
            StartupMode::Simulation => OperatorMode::Simulation,
        };
        Ok(PhysicalWriteGate {
            mode,
            enabled_by_config: self.physical_control_enabled,
            site_limits: self.site_limits,
            fault: None,
        })
    }
}

/// Check whether the configured endpoint is valid for this application.
fn valid_endpoint(endpoint: SocketAddr) -> bool {
    let ip = match endpoint.ip() {
        IpAddr::V6(ip) => ip.to_ipv4_mapped().map_or(IpAddr::V6(ip), IpAddr::V4),
        ip => ip,
    };
    endpoint.port() != 0
        && !ip.is_unspecified()
        && !ip.is_multicast()
        && ip != IpAddr::V4(Ipv4Addr::BROADCAST)
}

/// Volatile gate. The configuration layer can only construct unarmed modes.
#[derive(Debug, Eq, PartialEq)]
pub struct PhysicalWriteGate {
    mode: OperatorMode,
    enabled_by_config: bool,
    site_limits: Option<SiteLimits>,
    fault: Option<ControlFault>,
}

/// Site-specific evidence supplied by a local commissioning operator.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ArmEvidence {
    pub exclusive_owner: bool,
    pub site_and_device_verified: bool,
    pub healthy_verified_feedback: bool,
    pub fallback_verified: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArmError {
    NotEnabled,
    FaultLatched,
    AlreadyArmed,
    ControlConflict,
    MissingEvidence,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ControlFault {
    ControlConflict,
    FeedbackUnavailable,
    InternalFailure,
    ReleaseUnconfirmed,
}

impl PhysicalWriteGate {
    /// Return the current operating mode.
    pub const fn mode(&self) -> OperatorMode {
        self.mode
    }

    /// Arm the write gate only when the required mode, evidence, and ownership checks pass.
    pub fn arm(&mut self, evidence: ArmEvidence) -> Result<(), ArmError> {
        if !self.enabled_by_config {
            return Err(ArmError::NotEnabled);
        }
        match self.mode {
            OperatorMode::FaultLatched => return Err(ArmError::FaultLatched),
            OperatorMode::Armed => return Err(ArmError::AlreadyArmed),
            OperatorMode::Simulation => return Err(ArmError::NotEnabled),
            OperatorMode::Observation => {}
        }
        if !evidence.exclusive_owner {
            return Err(ArmError::ControlConflict);
        }
        if !(evidence.site_and_device_verified
            && evidence.healthy_verified_feedback
            && evidence.fallback_verified)
        {
            return Err(ArmError::MissingEvidence);
        }
        self.mode = OperatorMode::Armed;
        Ok(())
    }

    /// Close the active-write gate immediately. The caller handles device release
    /// separately and reports an unconfirmed release as a fault.
    pub fn disarm(&mut self) {
        if self.mode == OperatorMode::Armed {
            self.mode = OperatorMode::Observation;
        }
    }

    /// Record a fault and close the physical-write gate.
    pub fn latch_fault(&mut self, fault: ControlFault) {
        if self.enabled_by_config {
            self.fault = Some(fault);
            self.mode = OperatorMode::FaultLatched;
        }
    }

    /// Return the fault that currently prevents arming, if there is one.
    pub const fn fault(&self) -> Option<ControlFault> {
        self.fault
    }

    /// Acknowledge a fault after recovery and confirmed release. A separate
    /// operator action with fresh commissioning evidence is still required to arm.
    pub fn acknowledge_fault(&mut self, cause_resolved: bool, release_confirmed: bool) -> bool {
        if self.mode != OperatorMode::FaultLatched || !cause_resolved || !release_confirmed {
            return false;
        }
        self.mode = OperatorMode::Observation;
        self.fault = None;
        true
    }

    /// Invoke an active setpoint writer only while the local gate is armed.
    pub fn with_physical_write<T>(&self, write: impl FnOnce() -> T) -> Option<T> {
        self.permits_physical_write().then(write)
    }

    /// Bounds set by the validated site configuration at startup.
    pub const fn site_limits(&self) -> Option<SiteLimits> {
        self.site_limits
    }

    /// Report whether this application state currently authorizes a physical write.
    pub const fn permits_physical_write(&self) -> bool {
        self.enabled_by_config && matches!(self.mode, OperatorMode::Armed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a site configuration with the operating limits used by the tests.
    fn configured_site() -> SiteConfig {
        SiteConfig {
            startup_mode: StartupMode::Observation,
            inverter_profile: Some(InverterProfile::MultiRsSolar486000),
            bridge_listen: Some("192.0.2.1:502".parse().unwrap()),
            gx_endpoint: Some("192.0.2.2:502".parse().unwrap()),
            site_limits: Some(SiteLimits {
                max_charge_watts: 1000,
                max_discharge_watts: 1000,
                grid: GridLimits::AggregatePower {
                    max_import_watts: 1000,
                    max_export_watts: 0,
                },
                min_charge_percent: StateOfCharge::from_percent(20).unwrap(),
                max_charge_percent: StateOfCharge::from_percent(90).unwrap(),
            }),
            physical_control_enabled: true,
        }
    }

    /// Check that default startup and simulation leave the physical-write gate closed.
    #[test]
    fn default_and_simulation_start_with_closed_gate() {
        let config = SiteConfig::default();
        let observation = config.start().unwrap();
        assert_eq!(observation.mode(), OperatorMode::Observation);
        assert!(!observation.permits_physical_write());
        let simulation = SiteConfig {
            startup_mode: StartupMode::Simulation,
            ..config
        }
        .start()
        .unwrap();
        assert_eq!(simulation.mode(), OperatorMode::Simulation);
        assert!(!simulation.permits_physical_write());
    }

    /// Check that configuration alone cannot restore a previously armed session.
    #[test]
    fn configuration_cannot_restore_an_armed_session() {
        let previous_session = PhysicalWriteGate {
            mode: OperatorMode::Armed,
            enabled_by_config: true,
            site_limits: configured_site().site_limits,
            fault: None,
        };
        assert!(previous_session.permits_physical_write());
        let restarted = configured_site().start().unwrap();
        assert_eq!(restarted.mode(), OperatorMode::Observation);
        assert!(!restarted.permits_physical_write());
    }

    /// Check that physical writes need explicit, exclusive authorization after each fault.
    #[test]
    fn physical_writer_requires_explicit_exclusive_arm_after_every_fault() {
        let mut gate = configured_site().start().unwrap();
        let verified = ArmEvidence {
            exclusive_owner: true,
            site_and_device_verified: true,
            healthy_verified_feedback: true,
            fallback_verified: true,
        };
        let mut writes = 0;
        let mut write = || writes += 1;
        assert_eq!(gate.with_physical_write(&mut write), None);
        assert_eq!(
            gate.arm(ArmEvidence {
                exclusive_owner: false,
                ..verified
            }),
            Err(ArmError::ControlConflict)
        );
        assert_eq!(
            gate.arm(ArmEvidence {
                fallback_verified: false,
                ..verified
            }),
            Err(ArmError::MissingEvidence)
        );
        assert_eq!(gate.with_physical_write(&mut write), None);
        gate.arm(verified).unwrap();
        assert_eq!(gate.arm(verified), Err(ArmError::AlreadyArmed));
        assert_eq!(gate.with_physical_write(&mut write), Some(()));
        gate.latch_fault(ControlFault::ControlConflict);
        gate.disarm();
        assert_eq!(gate.fault(), Some(ControlFault::ControlConflict));
        assert_eq!(gate.with_physical_write(&mut write), None);
        assert_eq!(gate.arm(verified), Err(ArmError::FaultLatched));
        assert!(!gate.acknowledge_fault(true, false));
        assert!(!gate.acknowledge_fault(false, true));
        assert!(gate.acknowledge_fault(true, true));
        assert_eq!(gate.with_physical_write(&mut write), None);
        gate.arm(verified).unwrap();
        assert_eq!(gate.with_physical_write(&mut write), Some(()));
        gate.disarm();
        assert_eq!(gate.with_physical_write(&mut write), None);

        let mut simulation = SiteConfig {
            startup_mode: StartupMode::Simulation,
            ..SiteConfig::default()
        }
        .start()
        .unwrap();
        assert_eq!(simulation.arm(verified), Err(ArmError::NotEnabled));
        assert_eq!(simulation.with_physical_write(&mut write), None);
        assert_eq!(writes, 2);
    }

    /// Check that startup rejects invalid endpoints and incompatible modes.
    #[test]
    fn rejects_invalid_endpoints_and_conflicts() {
        let config = configured_site();
        for address in [
            "0.0.0.0:502",
            "224.0.0.1:502",
            "192.0.2.2:0",
            "[::ffff:224.0.0.1]:502",
        ] {
            let invalid = SiteConfig {
                gx_endpoint: Some(address.parse().unwrap()),
                ..config
            };
            assert_eq!(invalid.start(), Err(ConfigError::InvalidGxEndpoint));
        }
        let conflict = SiteConfig {
            bridge_listen: config.gx_endpoint,
            ..config
        };
        assert_eq!(conflict.start(), Err(ConfigError::ConflictingEndpoints));
    }

    /// Check that observation keeps per-phase limits and unsupported control remains
    /// unavailable.
    #[test]
    fn per_phase_limits_are_retained_in_observation_and_block_unsupported_control() {
        let config = configured_site();
        let limits = SiteLimits {
            grid: GridLimits::CurrentPerPhase {
                max_import_milliamps: 25_000,
                max_export_milliamps: 25_000,
                battery_export_allowed: true,
            },
            ..config.site_limits.unwrap()
        };
        let config = SiteConfig {
            site_limits: Some(limits),
            ..config
        };
        let gate = SiteConfig {
            physical_control_enabled: false,
            ..config
        }
        .start()
        .unwrap();
        assert_eq!(gate.site_limits(), Some(limits));
        assert!(!gate.permits_physical_write());
        assert_eq!(config.start(), Err(ConfigError::UnsupportedPerPhaseControl));
    }

    /// Check that arming needs all prerequisites and valid limits.
    #[test]
    fn requires_control_prerequisites_and_valid_limits() {
        let config = configured_site();
        for (invalid, error) in [
            (
                SiteConfig {
                    startup_mode: StartupMode::Simulation,
                    ..config
                },
                ConfigError::ControlInSimulation,
            ),
            (
                SiteConfig {
                    inverter_profile: None,
                    ..config
                },
                ConfigError::MissingControlProfile,
            ),
            (
                SiteConfig {
                    gx_endpoint: None,
                    ..config
                },
                ConfigError::MissingControlEndpoint,
            ),
            (
                SiteConfig {
                    site_limits: None,
                    ..config
                },
                ConfigError::MissingControlLimits,
            ),
        ] {
            assert_eq!(invalid.start(), Err(error));
        }
        let mut limits = config.site_limits.unwrap();
        limits.min_charge_percent = limits.max_charge_percent;
        assert_eq!(
            SiteConfig {
                site_limits: Some(limits),
                ..config
            }
            .start(),
            Err(ConfigError::InvalidSiteLimits)
        );
    }
}
