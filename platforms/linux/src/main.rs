//! Start the Linux command selected by the operator.
//!
//! The binary parses the command line and configures logging before it
//! opens network connections. Simulation serves a model. Gateway and
//! observation commands read native GX data.
//!
//! # Example
//!
//! Run the diagnostics command to get one simulated plant measurement on
//! standard output. Use the serve command to open the two simulator
//! listeners for continued testing.

#![forbid(unsafe_code)]

mod config;
mod gateway;
mod gx_client;
mod gx_observe;
mod modbus_log;
mod server;
mod site_limits;

use config::{Config, Invoked};
use log::{debug, error, info};
use server::{Endpoint, Simulation, handle_connections, run_watchdog};
use std::io;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use tokio::net::TcpListener;
use tokio::sync::Semaphore;

enum Command {
    Simulation(Invoked, Config),
    Observe(gx_observe::Config),
    Gateway(gateway::Config),
    Help(&'static str),
    ValidateSiteLimits(PathBuf),
}

impl Command {
    /// Parse the command line and identify the requested Linux subcommand.
    fn parse() -> io::Result<Self> {
        let mut args = std::env::args().skip(1).peekable();
        if args.peek().is_some_and(|argument| argument == "gateway") {
            args.next();
            return Ok(match gateway::Config::parse(args)? {
                Some(config) => Self::Gateway(config),
                None => Self::Help(gateway::HELP),
            });
        }
        if args.peek().is_some_and(|argument| argument == "observe-gx") {
            args.next();
            return Ok(match gx_observe::Config::parse(args)? {
                Some(config) => Self::Observe(config),
                None => Self::Help(gx_observe::HELP),
            });
        }
        if args
            .peek()
            .is_some_and(|argument| argument == "validate-site-limits")
        {
            args.next();
            return match (args.next(), args.next()) {
                (Some(flag), None) if flag == "--help" || flag == "-h" => {
                    Ok(Self::Help(site_limits::HELP))
                }
                (Some(path), None) => Ok(Self::ValidateSiteLimits(path.into())),
                _ => Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    site_limits::HELP,
                )),
            };
        }
        let (invoked, config) = Config::parse(args)?;
        if invoked == Invoked::Help {
            Ok(Self::Help(config::HELP))
        } else {
            Ok(Self::Simulation(invoked, config))
        }
    }

    /// Extract the requested verbosity for the default log level.
    fn verbose(&self) -> bool {
        matches!(self, Self::Simulation(_, config) if config.verbose)
    }
}

/// Initialize logging, run the command, and map errors to a failing process exit.
fn main() -> ExitCode {
    let command = Command::parse();
    let default_filter = if command.as_ref().is_ok_and(Command::verbose) {
        "debug"
    } else {
        "info"
    };
    let env = env_logger::Env::default().default_filter_or(default_filter);
    if let Err(error) = env_logger::Builder::from_env(env).try_init() {
        eprintln!("log initialization failed: {error}");
        return ExitCode::FAILURE;
    }
    if let Err(error) = command.map_err(Into::into).and_then(run) {
        error!("{error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

/// Run the selected command and direct its result to the appropriate output.
fn run(command: Command) -> Result<(), Box<dyn std::error::Error>> {
    let (invoked, config) = match command {
        Command::Help(help) => {
            println!("{help}");
            return Ok(());
        }
        Command::Observe(config) => {
            runtime()?.block_on(gx_observe::observe(config))?;
            return Ok(());
        }
        Command::Gateway(config) => {
            runtime()?.block_on(gateway::run(config))?;
            return Ok(());
        }
        Command::ValidateSiteLimits(path) => {
            site_limits::validate(&path)?;
            return Ok(());
        }
        Command::Simulation(invoked, config) => (invoked, config),
    };

    let simulation = Simulation::new(&config)?;
    if invoked == Invoked::Diagnostics {
        debug!(
            "Collecting simulator diagnostics profile={}",
            config.profile.model()
        );
        let sample = simulation.telemetry();
        println!(
            "mode=simulation profile={} profile_version={} gx_fault={:?} gx_telemetry_available={} test_registers={} requested_watts={} battery_watts={} grid_watts={} pv_watts={} load_watts={} loss_watts={} soc_percent={} sample_second={}",
            config.profile.model(),
            tibber_victron_ems_protocol_solis::PROFILE_VERSION,
            config.fault,
            config.fault == tibber_victron_ems_simulator::GxFault::None,
            config.test_registers,
            config.target_watts,
            sample.battery_power.watts(),
            sample.grid_watts,
            sample.pv_watts,
            sample.load_watts,
            sample.loss_watts,
            sample.soc.percent(),
            sample.sample_second,
        );
        return Ok(());
    }

    runtime()?.block_on(serve(config, simulation))?;
    Ok(())
}

/// Create the asynchronous runtime used by the Linux commands.
fn runtime() -> io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
}

/// Start the simulator listeners using the configured Solis and fake GX endpoints.
async fn serve(config: Config, simulation: Simulation) -> io::Result<()> {
    let solis_ip = config
        .bridge_test
        .map_or(Ipv4Addr::LOCALHOST, |test| test.bind_ip);
    let allowed_peer = config.bridge_test.map(|test| test.peer_ip);
    let solis = TcpListener::bind((solis_ip, config.solis_port)).await?;
    let gx = TcpListener::bind((Ipv4Addr::LOCALHOST, config.gx_port)).await?;
    info!(
        "Linux simulation listening solis={} fake_gx={} profile={} clients={} bridge_test={} gx_fault={:?} test_registers={} simulate_dispatch={}",
        solis.local_addr()?,
        gx.local_addr()?,
        config.profile.model(),
        config.max_clients,
        config.bridge_test.is_some(),
        config.fault,
        config.test_registers,
        config.simulate_dispatch,
    );
    let shared = Arc::new(Mutex::new(simulation));
    let slots = Arc::new(Semaphore::new(config.max_clients));
    tokio::try_join!(
        handle_connections(
            solis,
            Endpoint::Solis,
            Arc::clone(&shared),
            Arc::clone(&slots),
            allowed_peer,
            config.log_modbus_frames,
        ),
        handle_connections(
            gx,
            Endpoint::Gx,
            Arc::clone(&shared),
            slots,
            None,
            config.log_modbus_frames,
        ),
        async {
            if config.simulate_dispatch {
                run_watchdog(shared).await
            } else {
                Ok(())
            }
        },
    )?;
    Ok(())
}
