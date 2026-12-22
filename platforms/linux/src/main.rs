//! Run the GX-backed gateway and its read-only diagnostics.
//!
//! Use `gateway` to serve GX telemetry to the Bridge. Use `observe-gx`
//! to print a one-shot report, or `validate-site-limits` to check a local file.

#![forbid(unsafe_code)]

mod gateway;
mod gx_client;
mod gx_observe;
mod site_limits;

use log::error;
use std::io;
use std::path::PathBuf;
use std::process::ExitCode;

const HELP: &str =
    "Usage: tibber-victron-ems-linux <gateway|observe-gx|validate-site-limits> [options]";

enum Command {
    Observe(gx_observe::Config),
    Gateway(gateway::GatewayConfig),
    Help(&'static str),
    ValidateSiteLimits(PathBuf),
}

impl Command {
    /// Parse the command line and identify the requested Linux subcommand.
    fn parse() -> io::Result<Self> {
        let mut args = std::env::args().skip(1).peekable();
        if args.peek().is_some_and(|argument| argument == "gateway") {
            args.next();
            return Ok(match gateway::GatewayConfig::parse(args)? {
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
        match (args.next().as_deref(), args.next()) {
            (Some("--help" | "-h"), None) => Ok(Self::Help(HELP)),
            (None, _) => Err(io::Error::new(io::ErrorKind::InvalidInput, HELP)),
            _ => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("unknown option or command. {HELP}"),
            )),
        }
    }
}

/// Initialize logging, run the command, and map errors to a failing process exit.
fn main() -> ExitCode {
    let command = Command::parse();
    let env = env_logger::Env::default().default_filter_or("info");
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

/// Run the selected gateway command.
fn run(command: Command) -> Result<(), Box<dyn std::error::Error>> {
    match command {
        Command::Help(help) => println!("{help}"),
        Command::Observe(config) => runtime()?.block_on(gx_observe::observe(config))?,
        Command::Gateway(config) => runtime()?.block_on(gateway::run(config))?,
        Command::ValidateSiteLimits(path) => site_limits::validate(&path)?,
    }
    Ok(())
}

/// Create the asynchronous runtime used by the Linux commands.
fn runtime() -> io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
}
