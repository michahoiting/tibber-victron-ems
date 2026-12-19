//! Read command-line options for the Linux simulator.
//!
//! The configuration selects the ports, Solis profile and simulation mode.
//! It checks whether the addresses for an isolated Bridge test are valid.
//! The parser completes before the command opens any listener.
//!
//! # Example
//!
//! Run the simulator with the default options. Both listeners use loopback,
//! the address for connections on the same host. A LAN Bridge test requires
//! both a bind address and one permitted peer address.

use std::{io, net::Ipv4Addr};

use tibber_victron_ems_plant_simulator::GxFault;
use tibber_victron_ems_protocol_solis::Profile;

pub const HELP: &str = "\
Usage: tibber-victron-ems-linux-simulator <serve-simulator|diagnose-simulator> [options]

Options
  --solis-port PORT          Solis port (default 1502)
  --bridge-test-bind IP      Private IPv4 address for an isolated EH1P simulation
  --bridge-test-peer IP      Sole allowed client IPv4 address (requires --bridge-test-bind)
  --gx-port PORT             Loopback simulated GX port (default 1503)
  --max-clients COUNT        Combined connection limit, 1–64 (default 8)
  --profile eh1p|eh3p        Experimental profile (default eh1p)
  --test-id IDENTIFIER       Local identity suffix (default lab-01)
  --target-watts WATTS       Synthetic battery target (default 0)
  --gx-fault KIND            none, timeout, disconnect or unavailable
  --test-registers           Store test writes in the Solis register bank
  --simulate-dispatch        Apply test dispatch to the modeled battery
  --log-modbus-frames        Include full Modbus ADUs at TRACE (serve-simulator only)
  --verbose                  Default to DEBUG logs (RUST_LOG takes precedence)
  --help                     Show this help
";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Invoked {
    Serve,
    Diagnostics,
    Help,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BridgeTest {
    pub bind_ip: Ipv4Addr,
    pub peer_ip: Ipv4Addr,
}

#[derive(Clone, Debug)]
pub struct SimulatorConfig {
    pub solis_port: u16,
    pub bridge_test: Option<BridgeTest>,
    pub gx_port: u16,
    pub max_clients: usize,
    pub profile: Profile,
    pub test_id: String,
    pub target_watts: i32,
    pub fault: GxFault,
    pub test_registers: bool,
    pub simulate_dispatch: bool,
    pub verbose: bool,
    pub log_modbus_frames: bool,
}

impl Default for SimulatorConfig {
    /// Return the default simulation configuration with local listening.
    fn default() -> Self {
        Self {
            solis_port: 1502,
            bridge_test: None,
            gx_port: 1503,
            max_clients: 8,
            profile: Profile::SinglePhase,
            test_id: String::from("lab-01"),
            target_watts: 0,
            fault: GxFault::None,
            test_registers: false,
            simulate_dispatch: false,
            verbose: false,
            log_modbus_frames: false,
        }
    }
}

impl SimulatorConfig {
    /// Parse simulation options and check that the selected profile, bind address, and peer
    /// are compatible.
    pub fn parse(args: impl IntoIterator<Item = String>) -> io::Result<(Invoked, Self)> {
        let mut args = args.into_iter().peekable();
        let invoked = match args.peek().map(String::as_str) {
            Some("serve-simulator") => {
                args.next();
                Invoked::Serve
            }
            Some("diagnose-simulator") => {
                args.next();
                Invoked::Diagnostics
            }
            Some("--help" | "-h") => Invoked::Help,
            _ => {
                return Err(invalid(
                    "expected serve-simulator or diagnose-simulator; use --help",
                ));
            }
        };
        let mut config = Self::default();
        let mut bridge_bind = None;
        let mut bridge_peer = None;
        while let Some(flag) = args.next() {
            let mut value = || {
                args.next()
                    .ok_or_else(|| invalid(&format!("missing value for {flag}")))
            };
            match flag.as_str() {
                "--help" | "-h" => return Ok((Invoked::Help, config)),
                "--solis-port" => config.solis_port = parse_number(&value()?, &flag)?,
                "--bridge-test-bind" => bridge_bind = Some(parse_ipv4(&value()?, &flag)?),
                "--bridge-test-peer" => bridge_peer = Some(parse_ipv4(&value()?, &flag)?),
                "--gx-port" => config.gx_port = parse_number(&value()?, &flag)?,
                "--max-clients" => config.max_clients = parse_number(&value()?, &flag)?,
                "--target-watts" => config.target_watts = parse_number(&value()?, &flag)?,
                "--test-id" => config.test_id = value()?,
                "--profile" => {
                    config.profile = match value()?.as_str() {
                        "eh1p" => Profile::SinglePhase,
                        "eh3p" => Profile::ThreePhase,
                        _ => return Err(invalid("profile must be eh1p or eh3p")),
                    }
                }
                "--gx-fault" => {
                    config.fault = match value()?.as_str() {
                        "none" => GxFault::None,
                        "timeout" => GxFault::Timeout,
                        "disconnect" => GxFault::Disconnect,
                        "unavailable" => GxFault::UnavailableTelemetry,
                        _ => {
                            return Err(invalid(
                                "GX fault must be none, timeout, disconnect or unavailable",
                            ));
                        }
                    }
                }
                "--test-registers" => config.test_registers = true,
                "--simulate-dispatch" => config.simulate_dispatch = true,
                "--verbose" => config.verbose = true,
                "--log-modbus-frames" => config.log_modbus_frames = true,
                _ => return Err(invalid("unknown option; use --help")),
            }
        }
        config.bridge_test = match (bridge_bind, bridge_peer) {
            (None, None) => None,
            (Some(bind_ip), Some(peer_ip)) => {
                if invoked != Invoked::Serve || config.profile != Profile::SinglePhase {
                    return Err(invalid(
                        "Bridge test requires serve-simulator with the eh1p profile",
                    ));
                }
                if !(bind_ip.is_private() && peer_ip.is_private()
                    || bind_ip.is_loopback() && peer_ip.is_loopback())
                {
                    return Err(invalid(
                        "Bridge test requires two private IPv4 addresses or two loopback addresses",
                    ));
                }
                Some(BridgeTest { bind_ip, peer_ip })
            }
            _ => {
                return Err(invalid(
                    "Bridge test requires both bind and peer IPv4 addresses",
                ));
            }
        };
        if config.solis_port != 0 && config.solis_port == config.gx_port {
            return Err(invalid("Solis and simulated GX require distinct ports"));
        }
        if !(1..=64).contains(&config.max_clients) {
            return Err(invalid("max clients must be between 1 and 64"));
        }
        if config.simulate_dispatch
            && (config.test_registers || config.target_watts != 0 || invoked != Invoked::Serve)
        {
            return Err(invalid(
                "--simulate-dispatch requires serve-simulator and a neutral initial target, with --test-registers off",
            ));
        }
        if config.log_modbus_frames && invoked != Invoked::Serve {
            return Err(invalid("--log-modbus-frames requires serve-simulator"));
        }
        Ok((invoked, config))
    }
}

/// Parse an option value as a literal IPv4 address.
fn parse_ipv4(value: &str, flag: &str) -> io::Result<Ipv4Addr> {
    value
        .parse()
        .map_err(|_| invalid(&format!("invalid IPv4 address for {flag}")))
}

/// Parse the next argument as the numeric type required by the option.
fn parse_number<T: std::str::FromStr>(value: &str, flag: &str) -> io::Result<T> {
    value
        .parse()
        .map_err(|_| invalid(&format!("invalid number for {flag}")))
}

/// Build an input error suitable for reporting on the command line.
fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Check that a LAN bridge test requires explicit local and peer addresses and the EH1P
    /// profile.
    #[test]
    fn bridge_test_requires_an_explicit_local_address_and_peer_on_eh1p_serve() {
        let bind = "--bridge-test-bind";
        let peer = "--bridge-test-peer";
        let host = "192.168.10.20";
        let bridge = "192.168.10.30";
        let parse = |args: &[&str]| SimulatorConfig::parse(args.iter().map(|arg| (*arg).into()));

        let (_, config) = parse(&["serve-simulator", bind, host, peer, bridge]).unwrap();
        assert_eq!(
            config.bridge_test,
            Some(BridgeTest {
                bind_ip: host.parse().unwrap(),
                peer_ip: bridge.parse().unwrap(),
            })
        );
        assert!(parse(&["serve-simulator", bind, "127.0.0.1", peer, "127.0.0.2"]).is_ok());

        for args in [
            vec!["serve-simulator", bind, host],
            vec!["serve-simulator", peer, bridge],
            vec!["serve-simulator", bind, "0.0.0.0", peer, bridge],
            vec!["serve-simulator", bind, "8.8.8.8", peer, bridge],
            vec!["serve-simulator", bind, host, peer, "8.8.8.8"],
            vec!["serve-simulator", bind, host, peer, "127.0.0.1"],
            vec!["serve-simulator", bind, host, peer, "not-an-address"],
            vec![
                "serve-simulator",
                bind,
                host,
                peer,
                bridge,
                "--profile",
                "eh3p",
            ],
            vec!["diagnose-simulator", bind, host, peer, bridge],
        ] {
            assert!(parse(&args).is_err(), "{args:?}");
        }
    }

    /// Check local defaults and rejection of invalid options.
    #[test]
    fn configuration_defaults_are_local_and_invalid_options_are_rejected() {
        let (_, defaults) = SimulatorConfig::parse(["serve-simulator".into()]).unwrap();
        assert_eq!(
            (defaults.solis_port, defaults.gx_port, defaults.max_clients),
            (1502, 1503, 8)
        );
        assert_eq!(defaults.bridge_test, None);
        assert!(!defaults.test_registers);
        assert!(!defaults.simulate_dispatch);
        assert!(
            SimulatorConfig::parse(["serve-simulator", "--simulate-dispatch"].map(String::from))
                .unwrap()
                .1
                .simulate_dispatch
        );
        assert!(
            SimulatorConfig::parse(
                ["serve-simulator", "--simulate-dispatch", "--test-registers"].map(String::from)
            )
            .is_err()
        );
        assert!(
            SimulatorConfig::parse(
                [
                    "serve-simulator",
                    "--simulate-dispatch",
                    "--target-watts",
                    "600"
                ]
                .map(String::from)
            )
            .is_err()
        );
        assert!(
            SimulatorConfig::parse(["diagnose-simulator", "--simulate-dispatch"].map(String::from))
                .is_err()
        );
        for args in [
            ["--max-clients", "0"],
            ["--max-clients", "65"],
            ["--gx-port", "1502"],
            ["--profile", "unknown"],
            ["--gx-fault", "unknown"],
        ] {
            assert!(
                SimulatorConfig::parse(
                    ["serve-simulator"]
                        .into_iter()
                        .chain(args)
                        .map(String::from)
                )
                .is_err()
            );
        }
    }
}
