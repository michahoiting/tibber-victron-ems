//! Run the Linux simulator with a modeled battery, PV, load, and grid.
//!
//! Use `diagnose-simulator` for one model report. Use `serve-simulator` to
//! expose the model through Solis-compatible and simulated GX listeners.

#![forbid(unsafe_code)]

mod simulator_config;
mod simulator_server;

use log::{debug, error, info};
use simulator_config::{Invoked, SimulatorConfig};
use simulator_server::{SimulatorSession, handle_connections, run_watchdog};
use std::io;
use std::net::Ipv4Addr;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use tibber_victron_ems_linux_modbus::Endpoint;
use tokio::net::TcpListener;
use tokio::sync::Semaphore;

/// Initialize logging, run the command, and map errors to a failing process exit.
fn main() -> ExitCode {
    let command = SimulatorConfig::parse(std::env::args().skip(1));
    let default_filter = if command.as_ref().is_ok_and(|(_, config)| config.verbose) {
        "debug"
    } else {
        "info"
    };
    let env = env_logger::Env::default().default_filter_or(default_filter);
    if let Err(error) = env_logger::Builder::from_env(env).try_init() {
        eprintln!("log initialization failed: {error}");
        return ExitCode::FAILURE;
    }
    if let Err(error) = command.and_then(|(invoked, config)| run(invoked, config)) {
        error!("{error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

/// Print a model report or start the simulator listeners.
fn run(invoked: Invoked, config: SimulatorConfig) -> io::Result<()> {
    if invoked == Invoked::Help {
        println!("{}", simulator_config::HELP);
        return Ok(());
    }
    let simulation = SimulatorSession::new(&config)?;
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
            config.fault == tibber_victron_ems_plant_simulator::GxFault::None,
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

    runtime()?.block_on(serve_simulator(config, simulation))?;
    Ok(())
}

/// Create the asynchronous runtime used by the Linux commands.
fn runtime() -> io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
}

/// Start the simulator listeners using the configured Solis and simulated GX endpoints.
async fn serve_simulator(config: SimulatorConfig, simulation: SimulatorSession) -> io::Result<()> {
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
