//! Run the Linux gateway in read-only observation mode.
//!
//! The gateway polls the Cerbo GX and serves selected values to the Bridge
//! through a Solis-compatible listener. It keeps one current sample.
//! For a LAN listener it checks the Bridge's source address.
//!
//! # Example
//!
//! Start the gateway while the GX is offline. The Solis listener can still
//! answer model reads. It returns an unavailable-data exception for telemetry
//! until a new GX poll succeeds.

use crate::{
    gx_client::{GxClient, GxError},
    gx_observe::{unit_number, validate_endpoint},
    site_limits,
};
use log::{info, warn};
use std::{
    io,
    net::{Ipv4Addr, SocketAddr},
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};
use tibber_victron_ems_adapter_victron::{
    ReadError,
    telemetry::{
        Block, Quality, Sample, ac_pv_inverter_watts, ac_pv_lifetime_centi_kwh, battery_soh,
        system_ac, system_ac_wide, system_battery, system_dc_pv_watts,
    },
};
use tibber_victron_ems_application::SiteConfig;
use tibber_victron_ems_linux_modbus::{ConnectionFault, Endpoint, serve_endpoint};
use tibber_victron_ems_protocol_modbus::{Adu, respond};
use tibber_victron_ems_protocol_solis::{
    DispatchRegisters, Eh1pReadback, Profile, SolisRegisterBank, Telemetry,
};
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
  --battery-unit UNIT        BMS service for reported battery SoH
  --ac-pv-only               Enable lifetime energy from the sole AC PV inverter
  --site-limits FILE         Read the configured SoC limits for EH1P readback
  --battery-capacity-ah AH   Configured nominal battery capacity for readback
  --rated-apparent-power-va VA  Emulated inverter rating in multiples of 10 VA
  --log-modbus-frames        Include full Modbus ADUs at TRACE
  --help                     Show this help
";

const POLL_PERIOD: Duration = Duration::from_secs(1);
const POLL_TIMEOUT: Duration = Duration::from_secs(4);
const MAX_AGE_SECONDS: u64 = 10;

pub(crate) struct GatewayConfig {
    pub gx: SocketAddr,
    pub bind: Ipv4Addr,
    pub port: u16,
    pub peer: Option<Ipv4Addr>,
    pub system: u8,
    pub pv_inverter: Option<u8>,
    pub battery: Option<u8>,
    pub ac_pv_only: bool,
    pub readback: Eh1pReadback,
    pub log_modbus_frames: bool,
}

impl GatewayConfig {
    /// Parse gateway options and validate the combination of listening, peer, and GX
    /// settings.
    pub fn parse(args: impl IntoIterator<Item = String>) -> io::Result<Option<Self>> {
        let mut args = args.into_iter();
        let mut gx = None;
        let mut bind: Ipv4Addr = Ipv4Addr::LOCALHOST;
        let mut port = 1502;
        let mut peer: Option<Ipv4Addr> = None;
        let mut system = 100;
        let mut pv_inverter = None;
        let mut battery = None;
        let mut ac_pv_only = false;
        let mut readback = Eh1pReadback::default();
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
                "--battery-unit" => battery = Some(unit_number(&value()?)?),
                "--ac-pv-only" => ac_pv_only = true,
                "--site-limits" => {
                    let file = value()?;
                    let limits = site_limits::load(Path::new(&file))?;
                    readback.max_soc_percent = Some(limits.max_charge_percent);
                    readback.min_soc_percent = Some(limits.min_charge_percent);
                }
                "--battery-capacity-ah" => {
                    let capacity: u16 = value()?
                        .parse()
                        .map_err(|_| invalid("invalid battery capacity"))?;
                    if capacity == 0 {
                        return Err(invalid("battery capacity must be positive"));
                    }
                    readback.battery_capacity_ah = Some(capacity);
                }
                "--rated-apparent-power-va" => {
                    let va: u32 = value()?
                        .parse()
                        .map_err(|_| invalid("invalid inverter rating"))?;
                    if va == 0 || !va.is_multiple_of(10) {
                        return Err(invalid(
                            "inverter rating must be a positive multiple of 10 VA",
                        ));
                    }
                    readback.rated_apparent_power_10va = Some(
                        u16::try_from(va / 10)
                            .map_err(|_| invalid("inverter rating is out of range"))?,
                    );
                }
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
        if ac_pv_only && pv_inverter.is_none() {
            return Err(invalid("--ac-pv-only requires --pv-inverter-unit"));
        }
        if battery == Some(system) || battery.is_some() && battery == pv_inverter {
            return Err(invalid("battery service requires a distinct Unit ID"));
        }
        Ok(Some(Self {
            gx,
            bind,
            port,
            peer,
            system,
            pv_inverter,
            battery,
            ac_pv_only,
            readback,
            log_modbus_frames,
        }))
    }
}

/// Build an input error for an invalid gateway option.
fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

struct GatewayRegisters {
    solis: SolisRegisterBank,
    latest: Option<Telemetry>,
}

impl GatewayRegisters {
    /// Create an S6-EH1P register bank with the configured readback and no initial telemetry.
    fn new(readback: Eh1pReadback) -> Self {
        Self {
            solis: SolisRegisterBank::new(
                Profile::SinglePhase,
                1,
                "linux-gateway",
                MAX_AGE_SECONDS,
                DispatchRegisters::ReadOnly,
            )
            .expect("fixed S6-EH1P identity and register configuration")
            .with_eh1p_readback(readback),
            latest: None,
        }
    }

    /// Give the register bank the latest observation and the current time in seconds.
    /// The bank uses the time to check the observation age for each request.
    fn refresh(&mut self, now_seconds: u64) {
        self.solis.update_telemetry(now_seconds, self.latest);
    }

    /// Process one Bridge frame using the current gateway state.
    fn respond(&mut self, request: &Adu, now_seconds: u64) -> Adu {
        self.refresh(now_seconds);
        respond(request, &mut self.solis)
    }
}

/// Start the configured gateway listener and the GX polling loop.
pub(crate) async fn run(config: GatewayConfig) -> io::Result<()> {
    let listener = TcpListener::bind((config.bind, config.port)).await?;
    run_bound(config, listener).await
}

/// Serve Bridge clients on the bound listener while a separate task polls the GX.
async fn run_bound(config: GatewayConfig, listener: TcpListener) -> io::Result<()> {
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
    let bank = Arc::new(Mutex::new(GatewayRegisters::new(config.readback)));
    tokio::try_join!(
        serve_endpoint(
            listener,
            Endpoint::Solis,
            Arc::new(Semaphore::new(8)),
            config.peer,
            config.log_modbus_frames,
            || {
                let bank = Arc::clone(&bank);
                (ConnectionFault::None, move |request: &Adu| {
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

/// Poll the GX for updated telemetry until the gateway stops.
async fn poll_gx(
    config: &GatewayConfig,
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

/// Read one timestamped GX observation. Require system battery, AC, and DC PV data.
/// Keep values from optional battery and PV units unavailable if their reads fail.
async fn read_telemetry(
    client: &mut GxClient,
    config: &GatewayConfig,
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
    let battery_soh_percent = if let Some(unit) = config.battery {
        let words = client.read::<1>(unit, 304).await.ok();
        observed(battery_soh(&Block::new(304, words, sampled_ms)))
    } else {
        None
    };
    let lifetime_pv_kwh = if let Some(unit) = config.pv_inverter.filter(|_| config.ac_pv_only) {
        client
            .read::<6>(unit, 1046)
            .await
            .ok()
            .and_then(ac_pv_lifetime_centi_kwh)
            .and_then(|energy| u32::try_from(energy / 100).ok())
    } else {
        None
    };
    Ok(Telemetry {
        observed_second: sampled.as_secs(),
        soc: observed(battery.soc),
        battery_power: observed(battery.power),
        grid_watts: raw_power(ac.total_grid_import_watts())
            .and_then(|watts| i32::try_from(watts).ok()),
        pv_watts,
        load_watts: raw_power(ac.total_load_watts()).and_then(|watts| u32::try_from(watts).ok()),
        battery_voltage_centivolts: observed(battery.voltage_mv)
            .and_then(|mv| u16::try_from(mv / 10).ok()),
        battery_soh_percent,
        lifetime_pv_kwh,
    })
}

/// Return a value only when the sample has observed quality.
fn observed<T: Copy>(sample: Sample<T>) -> Option<T> {
    sample.value.filter(|_| sample.quality == Quality::Observed)
}

// Phase and PV totals can contain raw zero contributions during normal operation.
// These values are for read-only telemetry and never become control evidence here.
/// Return observed power or an ambiguous zero for read-only telemetry.
fn raw_power<T: Copy>(sample: Sample<T>) -> Option<T> {
    sample
        .value
        .filter(|_| matches!(sample.quality, Quality::Observed | Quality::AmbiguousZero))
}

#[cfg(test)]
mod tests;
