use crate::{
    gx_client::{GxClient, GxError},
    gx_observe::{unit_number, validate_endpoint},
    server::{Endpoint, serve_endpoint},
};
use log::{info, warn};
use std::{
    io,
    net::{Ipv4Addr, SocketAddr},
    sync::{Arc, Mutex},
    time::Duration,
};
use tibber_victron_ems_adapter_victron::{
    ReadError,
    telemetry::{
        Block, Quality, Sample, ac_pv_inverter_watts, system_ac, system_ac_wide, system_battery,
        system_dc_pv_watts,
    },
};
use tibber_victron_ems_application::SiteConfig;
use tibber_victron_ems_protocol_modbus::{Adu, respond};
use tibber_victron_ems_protocol_solis::{
    DispatchRegisters, Profile, SimulationRegisters, Telemetry,
};
use tibber_victron_ems_simulator::GxFault;
use tokio::{
    net::TcpListener,
    sync::Semaphore,
    time::{Instant, MissedTickBehavior, interval, timeout},
};

pub(crate) const HELP: &str = "\
Usage: tibber-victron-ems-linux gateway --gx-address HOST:PORT [options]

S6-EH1P telemetry backed by read-only GX Modbus TCP
  --solis-bind IP            Local IPv4 address (default 127.0.0.1)
  --bridge-peer IP           Sole allowed Bridge IPv4 address (required for LAN)
  --solis-port PORT          Solis port (default 1502)
  --system-unit UNIT         GX system service (default 100)
  --pv-inverter-unit UNIT    AC PV inverter service (omit for a DC-only site)
  --log-modbus-frames        Include full Modbus ADUs at TRACE
  --help                     Show this help
";

const POLL_PERIOD: Duration = Duration::from_secs(1);
const POLL_TIMEOUT: Duration = Duration::from_secs(4);
const MAX_AGE_SECONDS: u64 = 10;

pub(crate) struct Config {
    pub gx: SocketAddr,
    pub bind: Ipv4Addr,
    pub port: u16,
    pub peer: Option<Ipv4Addr>,
    pub system: u8,
    pub pv_inverter: Option<u8>,
    pub log_modbus_frames: bool,
}

impl Config {
    pub fn parse(args: impl IntoIterator<Item = String>) -> io::Result<Option<Self>> {
        let mut args = args.into_iter();
        let mut gx = None;
        let mut bind: Ipv4Addr = Ipv4Addr::LOCALHOST;
        let mut port = 1502;
        let mut peer: Option<Ipv4Addr> = None;
        let mut system = 100;
        let mut pv_inverter = None;
        let mut log_modbus_frames = false;
        while let Some(flag) = args.next() {
            let mut value = || {
                args.next()
                    .ok_or_else(|| invalid(&format!("missing value for {flag}")))
            };
            match flag.as_str() {
                "--help" | "-h" => return Ok(None),
                "--gx-address" => {
                    gx = Some(
                        value()?
                            .parse()
                            .map_err(|_| invalid("invalid GX socket address"))?,
                    )
                }
                "--solis-bind" => {
                    bind = value()?
                        .parse()
                        .map_err(|_| invalid("invalid Solis IPv4 address"))?
                }
                "--bridge-peer" => {
                    peer = Some(
                        value()?
                            .parse()
                            .map_err(|_| invalid("invalid Bridge IPv4 address"))?,
                    )
                }
                "--solis-port" => {
                    port = value()?
                        .parse()
                        .map_err(|_| invalid("invalid Solis port"))?
                }
                "--system-unit" => system = unit_number(&value()?)?,
                "--pv-inverter-unit" => pv_inverter = Some(unit_number(&value()?)?),
                "--log-modbus-frames" => log_modbus_frames = true,
                _ => return Err(invalid("unknown gateway option; use gateway --help")),
            }
        }
        let gx = gx.ok_or_else(|| invalid("gateway requires --gx-address"))?;
        validate_endpoint(gx)?;
        let local = bind.is_loopback() && peer.is_none_or(|ip| ip.is_loopback());
        let lan = bind.is_private() && peer.is_some_and(|ip| ip.is_private());
        if !(local || lan) {
            return Err(invalid(
                "Solis requires loopback addresses or an explicit private IPv4 bind and Bridge peer",
            ));
        }
        if pv_inverter == Some(system) {
            return Err(invalid(
                "system and AC PV inverter require distinct Unit IDs",
            ));
        }
        Ok(Some(Self {
            gx,
            bind,
            port,
            peer,
            system,
            pv_inverter,
            log_modbus_frames,
        }))
    }
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

struct GatewayRegisters {
    solis: SimulationRegisters,
    latest: Option<Telemetry>,
}

impl GatewayRegisters {
    fn new() -> Self {
        Self {
            solis: SimulationRegisters::new(
                Profile::SinglePhase,
                1,
                "linux-gateway",
                MAX_AGE_SECONDS,
                DispatchRegisters::Hidden,
            )
            .expect("fixed S6-EH1P identity and register configuration"),
            latest: None,
        }
    }

    fn refresh(&mut self, now_seconds: u64) {
        self.solis.update_telemetry(now_seconds, self.latest);
    }

    fn respond(&mut self, request: &Adu, now_seconds: u64) -> Adu {
        self.refresh(now_seconds);
        respond(request, &mut self.solis)
    }
}

pub(crate) async fn run(config: Config) -> io::Result<()> {
    let listener = TcpListener::bind((config.bind, config.port)).await?;
    run_bound(config, listener).await
}

async fn run_bound(config: Config, listener: TcpListener) -> io::Result<()> {
    let solis = listener.local_addr()?;
    let gate = SiteConfig {
        bridge_listen: Some(solis),
        gx_endpoint: Some(config.gx),
        ..SiteConfig::default()
    }
    .start()
    .map_err(|error| invalid(&format!("invalid gateway startup: {error:?}")))?;
    info!(
        "S6-EH1P gateway listening solis={solis} gx={} mode={:?} physical_writes={}",
        config.gx,
        gate.mode(),
        gate.permits_physical_write()
    );
    let start = Instant::now();
    let bank = Arc::new(Mutex::new(GatewayRegisters::new()));
    tokio::try_join!(
        serve_endpoint(
            listener,
            Endpoint::Solis,
            Arc::new(Semaphore::new(8)),
            config.peer,
            config.log_modbus_frames,
            || {
                let bank = Arc::clone(&bank);
                (GxFault::None, move |request: &Adu| {
                    bank.lock()
                        .expect("gateway registers mutex")
                        .respond(request, start.elapsed().as_secs())
                })
            }
        ),
        poll_gx(&config, start, &bank),
    )?;
    Ok(())
}

async fn poll_gx(
    config: &Config,
    start: Instant,
    bank: &Mutex<GatewayRegisters>,
) -> io::Result<()> {
    let mut client = GxClient::new(
        config.gx,
        Duration::from_millis(750),
        config.log_modbus_frames,
    );
    let mut clock = interval(POLL_PERIOD);
    clock.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut available = None;
    loop {
        clock.tick().await;
        let sampled = start.elapsed();
        let reading = timeout(POLL_TIMEOUT, read_telemetry(&mut client, config, sampled)).await;
        let sample = match reading {
            Ok(Ok(sample)) => Some(sample),
            Ok(Err(error)) => {
                if available != Some(false) {
                    warn!("GX gateway telemetry unavailable: {error}");
                }
                None
            }
            Err(_) => {
                if available != Some(false) {
                    warn!("GX gateway telemetry poll timed out");
                }
                None
            }
        };
        if sample.is_some() && available != Some(true) {
            info!("GX gateway telemetry poll succeeded");
        }
        available = Some(sample.is_some());
        bank.lock().expect("gateway registers mutex").latest = sample;
    }
}

async fn read_telemetry(
    client: &mut GxClient,
    config: &Config,
    sampled: Duration,
) -> Result<Telemetry, GxError> {
    let sampled_ms = sampled.as_millis() as u64;
    let battery = client.read::<5>(config.system, 840).await?;
    let battery = system_battery(&Block::new(840, Some(battery), sampled_ms));
    let ac = match client.read::<12>(config.system, 902).await {
        Ok(words) => system_ac_wide(&Block::new(902, Some(words), sampled_ms)),
        Err(GxError::Protocol(ReadError::Exception(2))) => {
            let words = client.read::<6>(config.system, 817).await?;
            system_ac(&Block::new(817, Some(words), sampled_ms))
        }
        Err(error) => return Err(error),
    };
    let dc = client.read::<1>(config.system, 850).await?;
    let dc = system_dc_pv_watts(&Block::new(850, Some(dc), sampled_ms));
    let dc = raw_power(dc).map(u32::from);
    let pv_watts = if let Some(unit) = config.pv_inverter {
        let words = client.read::<6>(unit, 1058).await.ok();
        let phases = ac_pv_inverter_watts(&Block::new(1058, words, sampled_ms));
        dc.and_then(|dc| {
            phases
                .into_iter()
                .try_fold(dc, |sum, phase| sum.checked_add(raw_power(phase)?))
        })
    } else {
        dc
    };
    Ok(Telemetry {
        observed_second: sampled.as_secs(),
        soc: observed(battery.soc),
        battery_power: observed(battery.power),
        grid_watts: raw_power(ac.total_grid_import_watts())
            .and_then(|watts| i32::try_from(watts).ok()),
        pv_watts,
        load_watts: raw_power(ac.total_load_watts()).and_then(|watts| u32::try_from(watts).ok()),
    })
}

fn observed<T: Copy>(sample: Sample<T>) -> Option<T> {
    sample.value.filter(|_| sample.quality == Quality::Observed)
}

// Phase and PV totals can contain raw zero contributions during normal operation.
// These values are for read-only telemetry and never become control evidence here.
fn raw_power<T: Copy>(sample: Sample<T>) -> Option<T> {
    sample
        .value
        .filter(|_| matches!(sample.quality, Quality::Observed | Quality::AmbiguousZero))
}

#[cfg(test)]
mod tests;
