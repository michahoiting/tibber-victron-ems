//! Portable configuration and startup policy for the gateway.
#![no_std]
#![forbid(unsafe_code)]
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
pub struct SiteLimits {
    pub max_charge_watts: u32,
    pub max_discharge_watts: u32,
    pub max_grid_import_watts: u32,
    /// Zero prohibits export.
    pub max_grid_export_watts: u32,
    pub min_charge_percent: StateOfCharge,
    pub max_charge_percent: StateOfCharge,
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
}

impl SiteConfig {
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
        if self.site_limits.is_some_and(|limits| {
            limits.min_charge_percent.percent() >= limits.max_charge_percent.percent()
                || [
                    limits.max_charge_watts,
                    limits.max_discharge_watts,
                    limits.max_grid_import_watts,
                    limits.max_grid_export_watts,
                ]
                .into_iter()
                .any(|watts| i32::try_from(watts).is_err())
        }) {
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
            if self.site_limits.is_none() {
                return Err(ConfigError::MissingControlLimits);
            }
        }

        let mode = match self.startup_mode {
            StartupMode::Observation => OperatorMode::Observation,
            StartupMode::Simulation => OperatorMode::Simulation,
        };
        Ok(PhysicalWriteGate {
            mode,
            enabled_by_config: self.physical_control_enabled,
        })
    }
}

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
}

impl PhysicalWriteGate {
    pub const fn mode(&self) -> OperatorMode {
        self.mode
    }

    pub const fn permits_physical_write(&self) -> bool {
        self.enabled_by_config && matches!(self.mode, OperatorMode::Armed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn configured_site() -> SiteConfig {
        SiteConfig {
            startup_mode: StartupMode::Observation,
            inverter_profile: Some(InverterProfile::MultiRsSolar486000),
            bridge_listen: Some("192.0.2.1:502".parse().unwrap()),
            gx_endpoint: Some("192.0.2.2:502".parse().unwrap()),
            site_limits: Some(SiteLimits {
                max_charge_watts: 1000,
                max_discharge_watts: 1000,
                max_grid_import_watts: 1000,
                max_grid_export_watts: 0,
                min_charge_percent: StateOfCharge::from_percent(20).unwrap(),
                max_charge_percent: StateOfCharge::from_percent(90).unwrap(),
            }),
            physical_control_enabled: true,
        }
    }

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

    #[test]
    fn configuration_cannot_restore_an_armed_session() {
        let previous_session = PhysicalWriteGate {
            mode: OperatorMode::Armed,
            enabled_by_config: true,
        };
        assert!(previous_session.permits_physical_write());
        let restarted = configured_site().start().unwrap();
        assert_eq!(restarted.mode(), OperatorMode::Observation);
        assert!(!restarted.permits_physical_write());
    }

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
