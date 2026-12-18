//! Run a one-shot, read-only survey of GX devices.
//!
//! The observer selects unit IDs from explicit options or discovered service
//! entries. It reads supported measurements and prints them with their data
//! quality. A required read confirms that the GX responds.
//!
//! # Example
//!
//! Set the GX address and the battery unit ID. The observer reads the system
//! state of charge first. If a later battery temperature read fails, the
//! report marks that individual measurement as missing.

use crate::gx_client::{GxClient, GxError};
use log::{debug, info, warn};
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::{Duration, Instant};
use tibber_victron_ems_adapter_victron::{
    ReadError,
    service::{
        Capability, GxFirmware, InverterEvidence, Kind, Operation, Selection, Service, select_unit,
    },
    telemetry::{
        Block, ac_pv_inverter_watts, battery_measurements, bms, multi_ac_l1, phase_count, pv,
        system_ac, system_ac_wide, system_battery,
    },
};

pub(crate) const HELP: &str = "\
Usage: tibber-victron-ems-linux observe-gx --gx-address HOST:PORT [options]

One read-only FC03 observation. HOST must be an IP address.
  --system-unit UNIT         Default 100
  --multi-unit UNIT          Configured integrated Multi RS service
  --acsystem-unit UNIT       Configured aggregate AC-system service
  --battery-unit UNIT        Configured, identified BMS service
  --pv-inverter-unit UNIT    Configured AC PV inverter service
  --service KIND:INSTANCE    Connected inventory entry from GX Available services
                             KIND is system, multi, acsystem, battery or pvinverter
  --log-modbus-frames        Include full Modbus ADUs at TRACE
  --help                     Show this help
";

pub(crate) struct Config {
    pub endpoint: SocketAddr,
    pub system: u8,
    pub multi: Option<u8>,
    pub acsystem: Option<u8>,
    pub battery: Option<u8>,
    pub pv_inverter: Option<u8>,
    pub inventory: Vec<Service>,
    pub log_modbus_frames: bool,
}

impl Config {
    /// Parse observer options and validate the endpoint and selected unit identifiers.
    pub fn parse(args: impl IntoIterator<Item = String>) -> io::Result<Option<Self>> {
        let mut endpoint: Option<SocketAddr> = None;
        let mut system = None;
        let mut multi = None;
        let mut acsystem = None;
        let mut battery = None;
        let mut pv_inverter = None;
        let mut inventory = Vec::new();
        let mut log_modbus_frames = false;
        let mut args = args.into_iter();
        while let Some(flag) = args.next() {
            if flag == "--help" || flag == "-h" {
                return Ok(None);
            }
            let mut value = || {
                args.next()
                    .ok_or_else(|| invalid(&format!("missing value for {flag}")))
            };
            match flag.as_str() {
                "--gx-address" => {
                    endpoint = Some(
                        value()?
                            .parse()
                            .map_err(|_| invalid("GX address must be an IP address with port"))?,
                    )
                }
                "--system-unit" => system = Some(unit_number(&value()?)?),
                "--multi-unit" => multi = Some(unit_number(&value()?)?),
                "--acsystem-unit" => acsystem = Some(unit_number(&value()?)?),
                "--battery-unit" => battery = Some(unit_number(&value()?)?),
                "--pv-inverter-unit" => pv_inverter = Some(unit_number(&value()?)?),
                "--service" => {
                    let value = value()?;
                    let (kind, instance) = value
                        .split_once(':')
                        .ok_or_else(|| invalid("service must be KIND:INSTANCE"))?;
                    let kind = match kind {
                        "system" => Kind::System,
                        "multi" => Kind::Multi,
                        "acsystem" => Kind::AcSystem,
                        "battery" => Kind::Battery,
                        "pvinverter" => Kind::PvInverter,
                        _ => return Err(invalid("unrecognized service kind")),
                    };
                    let device_instance = instance
                        .parse()
                        .map_err(|_| invalid("invalid device instance"))?;
                    if inventory.len() == 32 {
                        return Err(invalid("at most 32 discovered services can be entered"));
                    }
                    let service = Service {
                        kind,
                        device_instance,
                    };
                    if inventory.contains(&service) {
                        return Err(invalid("duplicate discovered service identity"));
                    }
                    inventory.push(service);
                }
                "--log-modbus-frames" => log_modbus_frames = true,
                _ => return Err(invalid("unknown option; use --help")),
            }
        }
        let endpoint = endpoint.ok_or_else(|| invalid("observe-gx requires --gx-address"))?;
        validate_endpoint(endpoint)?;
        let choose = |kind, configured| {
            let selection = if let Some(unit) = configured {
                Some(Selection::Configured(unit))
            } else {
                let mut candidates = inventory.iter().filter(|s| s.kind == kind);
                match (candidates.next(), candidates.next()) {
                    (Some(service), None) => Some(Selection::Discovered(*service)),
                    (Some(_), Some(_)) => {
                        return Err(invalid(
                            "multiple discovered services of the same kind; configure an explicit Unit ID",
                        ));
                    }
                    _ if kind == Kind::System => Some(Selection::Configured(100)),
                    _ => None,
                }
            };
            selection
                .map(|selection| select_unit(kind, selection, &inventory))
                .transpose()
                .map_err(|error| invalid(&format!("invalid {kind:?} selection: {error:?}")))
        };
        Ok(Some(Self {
            endpoint,
            system: choose(Kind::System, system)?.expect("system always selected"),
            multi: choose(Kind::Multi, multi)?,
            acsystem: choose(Kind::AcSystem, acsystem)?,
            battery: choose(Kind::Battery, battery)?,
            pv_inverter: choose(Kind::PvInverter, pv_inverter)?,
            inventory,
            log_modbus_frames,
        }))
    }
}

/// Check that the observer has a valid GX socket address.
pub(crate) fn validate_endpoint(endpoint: SocketAddr) -> io::Result<()> {
    let ip = match endpoint.ip() {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(IpAddr::V6(v6), IpAddr::V4),
        ip => ip,
    };
    if endpoint.port() == 0
        || ip.is_unspecified()
        || ip.is_multicast()
        || ip == IpAddr::V4(Ipv4Addr::BROADCAST)
    {
        return Err(invalid(
            "GX endpoint must have a unicast address and nonzero port",
        ));
    }
    Ok(())
}

/// Parse a unit identifier from its command-line representation.
pub(crate) fn unit_number(value: &str) -> io::Result<u8> {
    value
        .parse()
        .map_err(|_| invalid("Unit ID must be between 0 and 255"))
}

/// Build a command-line input error for the observer.
fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

/// Read and report GX measurements through the observation client using only read requests.
pub async fn observe(config: Config) -> Result<(), Box<dyn std::error::Error>> {
    info!("Starting read-only GX observation");
    let start = Instant::now();
    let mut client = GxClient::new(
        config.endpoint,
        Duration::from_secs(2),
        config.log_modbus_frames,
    );
    // Probe a known system field first. Abort before optional probes when no GX responds.
    let soc = client.read::<1>(config.system, 843).await?;
    println!(
        "system_unit={} response=readable soc_wire={} inventory_entries={} physical_writes=disabled",
        config.system,
        soc[0],
        config.inventory.len(),
    );
    let clock = || u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
    let firmware = block::<2>(&mut client, Some(config.system), 834, clock)
        .await
        .1;
    let battery = block::<5>(&mut client, Some(config.system), 840, clock)
        .await
        .0;
    let ac = match client.read::<12>(config.system, 902).await {
        Ok(words) => system_ac_wide(&Block::new(902, Some(words), clock())),
        Err(GxError::Protocol(ReadError::Exception(2))) => {
            debug!("GX does not expose wide AC registers; trying the legacy AC block");
            system_ac(
                &block::<6>(&mut client, Some(config.system), 817, clock)
                    .await
                    .0,
            )
        }
        Err(error) => {
            warn!("System AC observation unavailable: {error}");
            system_ac_wide(&Block::new(902, None, clock()))
        }
    };
    let dc = block::<1>(&mut client, Some(config.system), 850, clock)
        .await
        .0;
    let ac_pv = match config.pv_inverter {
        Some(unit) => {
            let (power, _) = block::<6>(&mut client, Some(unit), 1058, clock).await;
            Some((unit, ac_pv_inverter_watts(&power)))
        }
        None => None,
    };
    let multi = block::<1>(&mut client, config.multi, 4540, clock).await.0;
    let trackers = block::<4>(&mut client, config.multi, 4598, clock).await.0;
    let modes = block::<4>(&mut client, config.multi, 4605, clock).await.0;
    let daily = block::<1>(&mut client, config.multi, 4574, clock).await.0;
    let phase = block::<1>(&mut client, config.multi, 4524, clock).await.0;
    let multi_input = block::<1>(&mut client, config.multi, 4506, clock).await.0;
    let multi_output = block::<1>(&mut client, config.multi, 4516, clock).await.0;
    let voltage = block::<1>(&mut client, config.battery, 259, clock).await.0;
    let battery_current = block::<1>(&mut client, config.battery, 261, clock).await.0;
    let battery_temperature = block::<1>(&mut client, config.battery, 262, clock).await.0;
    let battery_soc = block::<1>(&mut client, config.battery, 266, clock).await.0;
    let currents = block::<2>(&mut client, config.battery, 307, clock).await.0;
    let permissions = block::<2>(&mut client, config.battery, 1297, clock).await.0;
    let alarms = block::<6>(&mut client, config.battery, 320, clock).await.0;

    let firmware = firmware.and_then(GxFirmware::decode);
    println!("gx_firmware={firmware:?}");
    if let Some(version) = firmware {
        println!(
            "gx_version_base=v{:x}.{:02x} gx_beta_code={}",
            version.major, version.minor_encoded, version.beta,
        );
    }
    println!("system_battery={:?}", system_battery(&battery));
    println!("multi_ac_l1={:?}", multi_ac_l1(&multi_input, &multi_output));
    println!(
        "battery_measurements={:?}",
        battery_measurements(
            &voltage,
            &battery_current,
            &battery_temperature,
            &battery_soc
        ),
    );
    println!("system_ac={ac:?}");
    println!("load_total_watts={:?}", ac.total_load_watts());
    println!("grid_total_watts={:?}", ac.total_grid_import_watts());
    println!("pv={:?}", pv(&dc, &multi, &trackers, &modes, &daily));
    if let Some((unit, phase_watts)) = ac_pv {
        println!("ac_pv_inverter_unit={unit} phase_watts={phase_watts:?}");
    }
    println!("bms={:?}", bms(&voltage, &currents, &permissions, &alarms));

    for (kind, unit) in [
        (Kind::Multi, config.multi),
        (Kind::AcSystem, config.acsystem),
    ] {
        let phases = phase_count(kind, &phase);
        let mut record =
            InverterEvidence::from_snapshot(kind, unit, &config.inventory, None, phases);
        for operation in &mut record.operations {
            operation.status = probe(&mut client, unit, kind, operation.operation).await;
        }
        println!(
            "inverter=InverterEvidence {{ kind: {:?}, unit: {:?}, service: {:?}, phases: {:?}, operations: {:?} }}",
            record.kind, record.unit, record.service, record.phases, record.operations,
        );
    }
    info!("Read-only GX observation finished");
    Ok(())
}

/// Read a register block and retain its availability for the report.
async fn block<const N: usize>(
    client: &mut GxClient,
    unit: Option<u8>,
    start: u16,
    clock: impl Fn() -> u64,
) -> (Block<N>, Option<[u16; N]>) {
    let words = if let Some(unit) = unit {
        match client.read(unit, start).await {
            Ok(words) => Some(words),
            Err(GxError::Protocol(ReadError::Exception(code @ (2 | 10 | 11)))) => {
                debug!(
                    "Optional GX observation unsupported address={start} words={N} exception={code}"
                );
                None
            }
            Err(error) => {
                warn!("Optional GX observation unavailable address={start} words={N}: {error}");
                None
            }
        }
    } else {
        None
    };
    (Block::new(start, words, clock()), words)
}

/// Probe the selected Modbus units and report the measurements they expose.
async fn probe(
    client: &mut GxClient,
    unit: Option<u8>,
    kind: Kind,
    operation: Operation,
) -> Capability {
    let Some(mapping) = operation.mapping(kind) else {
        return Capability::Unmapped;
    };
    let Some(unit) = unit else {
        return Capability::MappedOnly;
    };
    let result = match mapping.words {
        1 => client.read::<1>(unit, mapping.address).await.map(|_| ()),
        2 => client.read::<2>(unit, mapping.address).await.map(|_| ()),
        _ => return Capability::MappedOnly,
    };
    match result {
        Ok(()) => Capability::Readable,
        Err(GxError::Protocol(ReadError::Exception(code @ (2 | 10 | 11)))) => {
            debug!(
                "GX capability unavailable service={kind:?} operation={operation:?} exception={code}"
            );
            Capability::Unavailable
        }
        Err(error) => {
            warn!(
                "GX capability probe inconclusive service={kind:?} operation={operation:?}: {error}"
            );
            Capability::MappedOnly
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Check endpoint parsing and the conditions for reporting discovered device data.
    #[test]
    fn explicit_endpoint_and_discovered_identity_are_validated() {
        let parse = |tokens: &[&str]| Config::parse(tokens.iter().map(|s| String::from(*s)));
        assert!(parse(&[]).is_err());
        assert!(parse(&["--gx-address", "0.0.0.0:502"]).is_err());
        let config = parse(&["--gx-address", "127.0.0.1:502", "--service", "battery:512"])
            .unwrap()
            .unwrap();
        assert_eq!(config.system, 100);
        assert_eq!(config.battery, Some(225));
        assert_eq!(config.pv_inverter, None);
        let config = parse(&[
            "--gx-address",
            "127.0.0.1:502",
            "--service",
            "pvinverter:20",
        ])
        .unwrap()
        .unwrap();
        assert_eq!(config.pv_inverter, Some(20));
        assert!(
            parse(&[
                "--gx-address",
                "127.0.0.1:502",
                "--service",
                "battery:512",
                "--battery-unit",
                "42"
            ])
            .is_err()
        );
    }
}
