//! Chapter 2 Linux simulation entry point.
#![forbid(unsafe_code)]

mod config;
mod gx_client;
mod gx_observe;
mod server;

use config::{Config, Invoked};
use server::{Endpoint, Simulation, handle_connections};
use std::io;
use std::net::Ipv4Addr;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use tokio::net::TcpListener;
use tokio::sync::Semaphore;

fn main() -> ExitCode {
    if let Err(error) = run() {
        eprintln!("{error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1).peekable();
    if args.peek().is_some_and(|argument| argument == "observe-gx") {
        args.next();
        if let Some(config) = gx_observe::Config::parse(args)? {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            runtime.block_on(gx_observe::observe(config))?;
        }
        return Ok(());
    }
    let (invoked, config) = Config::parse(args)?;
    if invoked == Invoked::Help {
        println!("{}", config::HELP);
        return Ok(());
    }

    let simulation = Simulation::new(&config)?;
    if invoked == Invoked::Diagnostics {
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

    tracing_subscriber::fmt()
        .with_writer(io::stderr)
        .with_max_level(if config.verbose {
            tracing::Level::DEBUG
        } else {
            tracing::Level::INFO
        })
        .init();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(serve(config, simulation))?;
    Ok(())
}

async fn serve(config: Config, simulation: Simulation) -> io::Result<()> {
    let solis = TcpListener::bind((Ipv4Addr::LOCALHOST, config.solis_port)).await?;
    let gx = TcpListener::bind((Ipv4Addr::LOCALHOST, config.gx_port)).await?;
    tracing::info!(
        solis = %solis.local_addr()?,
        fake_gx = %gx.local_addr()?,
        profile = config.profile.model(),
        clients = config.max_clients,
        gx_fault = ?config.fault,
        test_registers = config.test_registers,
        "Linux simulation listening",
    );
    let shared = Arc::new(Mutex::new(simulation));
    let slots = Arc::new(Semaphore::new(config.max_clients));
    tokio::try_join!(
        handle_connections(
            solis,
            Endpoint::Solis,
            Arc::clone(&shared),
            Arc::clone(&slots)
        ),
        handle_connections(gx, Endpoint::Gx, shared, slots),
    )?;
    Ok(())
}
