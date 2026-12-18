use std::io;

use tibber_victron_ems_protocol_solis::Profile;
use tibber_victron_ems_simulator::GxFault;

pub const HELP: &str = "\
Usage: tibber-victron-ems-linux [serve|diagnose|observe-gx|validate-site-limits] [options]

Options
  --solis-port PORT          Loopback Solis port (default 1502)
  --gx-port PORT             Loopback fake GX port (default 1503)
  --max-clients COUNT        Combined connection limit, 1–64 (default 8)
  --profile eh1p|eh3p        Experimental profile (default eh1p)
  --test-id IDENTIFIER       Local identity suffix (default lab-01)
  --target-watts WATTS       Synthetic battery target (default 0)
  --gx-fault KIND            none, timeout, disconnect or unavailable
  --test-registers           Expose virtual dispatch storage in the Solis bank
  --simulate-dispatch        Apply lab-only dispatch to the simulated battery
  --verbose                  Default to DEBUG logs (RUST_LOG takes precedence)
  --help                     Show this help
";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Invoked {
    Serve,
    Diagnostics,
    Help,
}

#[derive(Clone, Debug)]
pub struct Config {
    pub solis_port: u16,
    pub gx_port: u16,
    pub max_clients: usize,
    pub profile: Profile,
    pub test_id: String,
    pub target_watts: i32,
    pub fault: GxFault,
    pub test_registers: bool,
    pub simulate_dispatch: bool,
    pub verbose: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            solis_port: 1502,
            gx_port: 1503,
            max_clients: 8,
            profile: Profile::SinglePhase,
            test_id: String::from("lab-01"),
            target_watts: 0,
            fault: GxFault::None,
            test_registers: false,
            simulate_dispatch: false,
            verbose: false,
        }
    }
}

impl Config {
    pub fn parse(args: impl IntoIterator<Item = String>) -> io::Result<(Invoked, Self)> {
        let mut args = args.into_iter().peekable();
        let invoked = match args.peek().map(String::as_str) {
            Some("serve") => {
                args.next();
                Invoked::Serve
            }
            Some("diagnose") => {
                args.next();
                Invoked::Diagnostics
            }
            _ => Invoked::Serve,
        };
        let mut config = Self::default();
        while let Some(flag) = args.next() {
            let mut value = || {
                args.next()
                    .ok_or_else(|| invalid(&format!("missing value for {flag}")))
            };
            match flag.as_str() {
                "--help" | "-h" => return Ok((Invoked::Help, config)),
                "--solis-port" => config.solis_port = parse_number(&value()?, &flag)?,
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
                _ => return Err(invalid("unknown option; use --help")),
            }
        }
        if config.solis_port != 0 && config.solis_port == config.gx_port {
            return Err(invalid("Solis and fake GX require distinct loopback ports"));
        }
        if !(1..=64).contains(&config.max_clients) {
            return Err(invalid("max clients must be between 1 and 64"));
        }
        if config.simulate_dispatch
            && (config.test_registers || config.target_watts != 0 || invoked != Invoked::Serve)
        {
            return Err(invalid(
                "--simulate-dispatch requires serve and a neutral initial target, with --test-registers off",
            ));
        }
        Ok((invoked, config))
    }
}

fn parse_number<T: std::str::FromStr>(value: &str, flag: &str) -> io::Result<T> {
    value
        .parse()
        .map_err(|_| invalid(&format!("invalid number for {flag}")))
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configuration_defaults_are_local_and_invalid_options_are_rejected() {
        let (_, defaults) = Config::parse([]).unwrap();
        assert_eq!(
            (defaults.solis_port, defaults.gx_port, defaults.max_clients),
            (1502, 1503, 8)
        );
        assert!(!defaults.test_registers);
        assert!(!defaults.simulate_dispatch);
        assert!(
            Config::parse(["serve", "--simulate-dispatch"].map(String::from))
                .unwrap()
                .1
                .simulate_dispatch
        );
        assert!(
            Config::parse(["--simulate-dispatch", "--test-registers"].map(String::from)).is_err()
        );
        assert!(
            Config::parse(["--simulate-dispatch", "--target-watts", "600"].map(String::from))
                .is_err()
        );
        assert!(Config::parse(["diagnose", "--simulate-dispatch"].map(String::from)).is_err());
        for args in [
            ["--max-clients", "0"],
            ["--max-clients", "65"],
            ["--gx-port", "1502"],
            ["--profile", "unknown"],
            ["--gx-fault", "unknown"],
        ] {
            assert!(Config::parse(args.map(String::from)).is_err());
        }
    }
}
