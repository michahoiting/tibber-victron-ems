//! Generate Rust tables from pinned Victron CSV files.
//!
//! The tool checks source rows before it emits their Rust representation.
//! A check run compares fresh output with the tracked file. This makes
//! changes to the input or generator visible in review.
//!
//! # Example
//!
//! Run the generator in check mode after changing its documentation or
//! formatting. The check fails if the tracked Rust table is different from
//! the newly generated output.

use csv::{ReaderBuilder, StringRecord};
use log::{debug, error, info};
use std::collections::BTreeMap;
use std::env;
use std::error::Error;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::Path;
use std::process::ExitCode;

const INPUT: &str = "vendor/victron/dbus_modbustcp/";
const OUTPUT: &str = "crates/victron-registers/src/generated.rs";
const REVISION: &str = "205bf75ecfc4e6263a3d36db5b5c1ee19f38f74d";
const SPECIAL: [(u16, u16, &str, &str); 5] = [
    (
        777,
        1,
        "com.victronenergy.solarcharger",
        "SolarCurrentFromPowerAndVoltage",
    ),
    (830, 4, "com.victronenergy.system", "SystemDateTime"),
    (834, 2, "com.victronenergy.system", "SystemFirmwareVersion"),
    (3214, 1, "com.victronenergy.genset", "GensetErrorSummary"),
    (5202, 1, "com.victronenergy.dcgenset", "GensetErrorSummary"),
];

// The pinned importer converts blank text to zero, then DBusModbusData
// replaces zero with one. Require review if a future snapshot adds blanks.
const DEFAULT_SCALE_ADDRESSES: [u16; 6] = [71, 72, 2609, 3804, 3810, 3903];

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// Run the register generator and report any failure as an error exit.
fn main() -> ExitCode {
    let env = env_logger::Env::default().default_filter_or("info");
    if let Err(error) = env_logger::Builder::from_env(env).try_init() {
        eprintln!("log initialization failed: {error}");
        return ExitCode::FAILURE;
    }
    if let Err(error) = run() {
        error!("{error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

/// Read the pinned register inputs and produce the generated Rust tables.
fn run() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let check = match args.as_slice() {
        [] => false,
        [flag] if flag == "--check" => true,
        _ => return Err("usage: cargo run -p victron-register-generator -- [--check]".into()),
    };
    let attributes = fs::read(Path::new(INPUT).join("attributes.csv"))?;
    let unit_ids = fs::read(Path::new(INPUT).join("unitid2di.csv"))?;
    debug!("Generating Victron register snapshot revision={REVISION}");
    let generated = generate(&attributes, &unit_ids)?;
    if check {
        if fs::read(OUTPUT)? != generated.as_bytes() {
            return Err(format!("{OUTPUT} drifted; regenerate and review the diff").into());
        }
        debug!("Victron register snapshot matches source");
    } else {
        fs::write(OUTPUT, generated)?;
        info!("Generated Victron register snapshot at {OUTPUT}");
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Kind {
    Numeric(&'static str),
    String,
    Reserved,
    Internal,
}

/// Translate the source's data format into the matching register representation.
fn wire_format(format: &str) -> Option<(Kind, u16)> {
    match format {
        "int16" => return Some((Kind::Numeric("I16"), 1)),
        "uint16" => return Some((Kind::Numeric("U16"), 1)),
        "int32" => return Some((Kind::Numeric("I32"), 2)),
        "uint32" => return Some((Kind::Numeric("U32"), 2)),
        _ => {}
    }
    let (name, width) = format.strip_suffix(']')?.split_once('[')?;
    let width: u16 = width.parse().ok()?;
    let kind = match name {
        "string" => Kind::String,
        "reserved" => Kind::Reserved,
        "INTERNAL" => Kind::Internal,
        _ => return None,
    };
    (width != 0).then_some((kind, width))
}

/// Return the original line number for a source row to support useful diagnostics.
fn source_line(record: &StringRecord) -> u64 {
    record
        .position()
        .expect("CSV reader supplies a position")
        .line()
}

/// Parse register attributes and validate the rows that supply them.
fn parse_attributes(input: &[u8]) -> Result<(BTreeMap<u16, String>, BTreeMap<u16, String>)> {
    let mut reader = ReaderBuilder::new().has_headers(false).from_reader(input);
    let mut occupied = BTreeMap::new();
    let mut mappings = BTreeMap::new();
    let mut excluded = BTreeMap::new();

    for result in reader.records() {
        let row = result.map_err(|error| format!("attributes.csv: {error}"))?;
        let line = source_line(&row);
        let invalid = |message: &str| format!("attributes.csv:{line}: {message}");
        let fields: Vec<_> = row.iter().collect();
        let [
            service,
            path,
            dbus_type,
            description,
            address,
            wire,
            scale,
            access,
        ] = fields.as_slice()
        else {
            return Err(invalid("expected exactly eight fields").into());
        };
        let address: u16 = address
            .parse()
            .map_err(|_| invalid("invalid PDU address"))?;
        let (kind, words) = wire_format(wire)
            .ok_or_else(|| invalid(&format!("unsupported wire format or width {wire:?}")))?;
        if !service.starts_with("com.victronenergy.")
            || service.ends_with('.')
            || !matches!(*dbus_type, "d" | "u" | "i" | "s" | "y" | "q")
            || (kind == Kind::Reserved && *path != "RESERVED")
            || (kind != Kind::Reserved && !path.starts_with('/'))
        {
            return Err(invalid("invalid service, D-Bus type, or path").into());
        }
        let scale_from_upstream_default =
            scale.is_empty() && DEFAULT_SCALE_ADDRESSES.contains(&address);
        let scale: f64 = if scale_from_upstream_default {
            1.0
        } else {
            scale
                .parse()
                .map_err(|_| invalid("invalid scale divisor"))?
        };
        if !scale.is_finite() || scale == 0.0 {
            return Err(invalid("scale divisor must be finite and nonzero").into());
        }
        let access = match *access {
            "R" => "ReadOnly",
            "W" => "ReadWrite",
            _ => return Err(invalid("invalid access field").into()),
        };
        let end = address
            .checked_add(words - 1)
            .ok_or_else(|| invalid("span exceeds PDU address space"))?;
        for word in address..=end {
            if let Some(previous_line) = occupied.insert(word, line) {
                return Err(
                    invalid(&format!("address {word} overlaps line {previous_line}")).into(),
                );
            }
        }

        let special = SPECIAL.iter().find(|entry| entry.0 == address);
        if special.is_some() && kind != Kind::Internal {
            return Err(invalid("special mapping must retain its internal placeholder").into());
        }
        let wire_type = match kind {
            Kind::Reserved => {
                excluded.insert(address, format!("    ExcludedSpan {{ address: {address}, words: {words}, reason: Exclusion::Reserved, source_line: {line} }},\n"));
                continue;
            }
            Kind::Internal => {
                let Some(&(_, expected_words, expected_service, behavior)) = special else {
                    return Err(invalid("unclassified internal mapping").into());
                };
                if words != expected_words || *service != expected_service || access != "ReadOnly" {
                    return Err(invalid(
                        "internal mapping differs from the reviewed C++ exception",
                    )
                    .into());
                }
                excluded.insert(address, format!("    ExcludedSpan {{ address: {address}, words: {words}, reason: Exclusion::Special(SpecialBehavior::{behavior}), source_line: {line} }},\n"));
                continue;
            }
            Kind::Numeric(wire_type) => wire_type,
            Kind::String => "String",
        };
        mappings.insert(address, format!("    Mapping {{ address: {address}, service: {service:?}, path: {path:?}, dbus_type: {dbus_type:?}, description: {description:?}, words: {words}, wire_type: WireType::{wire_type}, scale: {scale:?}, scale_from_upstream_default: {scale_from_upstream_default}, access: Access::{access}, source_line: {line} }},\n"));
    }
    Ok((mappings, excluded))
}

/// Parse the service and unit identifiers used for instance resolution.
fn parse_unit_ids(input: &[u8]) -> Result<BTreeMap<u8, String>> {
    let mut reader = ReaderBuilder::new().flexible(true).from_reader(input);
    if !reader
        .headers()?
        .iter()
        .map(str::trim)
        .eq(["Unit ID", "/DeviceInstance", "Remark"])
    {
        return Err("unitid2di.csv: unexpected header".into());
    }
    let mut entries = BTreeMap::new();
    for result in reader.records() {
        let row = result.map_err(|error| format!("unitid2di.csv: {error}"))?;
        let line = source_line(&row);
        if row.len() < 3 {
            return Err(format!(
                "unitid2di.csv:{line}: expected Unit ID, Device Instance and remark"
            )
            .into());
        }
        let unit_id: u8 = row[0]
            .parse()
            .map_err(|_| format!("unitid2di.csv:{line}: invalid Unit ID"))?;
        let device_instance: u32 = row[1]
            .parse()
            .map_err(|_| format!("unitid2di.csv:{line}: invalid Device Instance"))?;
        // Upstream includes unquoted commas in remarks. The first two columns
        // determine the mapping; preserve the entire remainder as provenance.
        let remark = row.iter().skip(2).collect::<Vec<_>>().join(",");
        let entry = format!(
            "    UnitIdMapping {{ unit_id: {unit_id}, device_instance: {device_instance}, remark: {remark:?}, source_line: {line} }},\n"
        );
        if entries.insert(unit_id, entry).is_some() {
            return Err(format!("unitid2di.csv:{line}: duplicate Unit ID {unit_id}").into());
        }
    }
    if entries.is_empty() {
        return Err("unitid2di.csv: no translation rows".into());
    }
    Ok(entries)
}

/// Render the reviewed entries and aliases as deterministic Rust source.
fn generate(attributes: &[u8], unit_ids: &[u8]) -> Result<String> {
    let (mappings, excluded) = parse_attributes(attributes)?;
    for (address, _, _, _) in SPECIAL {
        if !excluded.contains_key(&address) {
            return Err(format!("attributes.csv: missing special mapping at {address}").into());
        }
    }
    if mappings.is_empty() {
        return Err(io::Error::other("attributes.csv: no public mappings").into());
    }
    let unit_ids = parse_unit_ids(unit_ids)?;
    let mut output = format!(
        "// Generated by victron-register-generator.\n// Victron Energy BV, MIT license. See vendor/victron/dbus_modbustcp/LICENSE.md.\n\n/// Identify the pinned Victron source revision used to build these tables.\n///\n/// Compare this revision with the vendored inputs when checking a register definition.\npub const SOURCE_REVISION: &str = {REVISION:?};\n"
    );
    for (name, kind, description, entries) in [
        (
            "MAPPINGS",
            "Mapping",
            "List reviewed register mappings with their wire representation and access rules.",
            mappings.into_values().collect::<String>(),
        ),
        (
            "EXCLUDED_SPANS",
            "ExcludedSpan",
            "List special and reserved spans omitted from ordinary register lookup.",
            excluded.into_values().collect(),
        ),
        (
            "UNIT_IDS",
            "UnitIdMapping",
            "List published links between Modbus unit IDs and Victron device instances.",
            unit_ids.into_values().collect(),
        ),
    ] {
        writeln!(
            output,
            "\n/// {description}\n#[rustfmt::skip]\npub static {name}: &[{kind}] = &[\n{entries}];"
        )?;
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SNAPSHOT: &[u8] = include_bytes!("../../../vendor/victron/dbus_modbustcp/attributes.csv");
    const UNIT_IDS: &[u8] = include_bytes!("../../../vendor/victron/dbus_modbustcp/unitid2di.csv");
    const GENERATED: &str = include_str!("../../../crates/victron-registers/src/generated.rs");

    /// Check that a new generation matches the reviewed checked-in snapshot.
    #[test]
    fn snapshot_is_reproducible_and_matches_reviewed_output() {
        let first = generate(SNAPSHOT, UNIT_IDS).unwrap();
        assert_eq!(first, generate(SNAPSHOT, UNIT_IDS).unwrap());
        assert_eq!(first, GENERATED);
        let (mappings, excluded) = parse_attributes(SNAPSHOT).unwrap();
        assert_eq!(mappings.len(), 956);
        assert_eq!(excluded.len(), 60);
        assert_eq!(parse_unit_ids(UNIT_IDS).unwrap().len(), 43);
        assert_eq!(
            mappings
                .values()
                .filter(|row| row.contains("scale_from_upstream_default: true"))
                .count(),
            DEFAULT_SCALE_ADDRESSES.len()
        );
    }

    /// Check that invalid records identify the original source line.
    #[test]
    fn invalid_rows_report_the_source_line() {
        for (fields, message) in [
            ("841,int16,,R", "scale divisor"),
            ("841,int16,0,R", "scale divisor"),
            ("841,int16,NaN,R", "scale divisor"),
            ("841,string[0],1,R", "width"),
            ("841,int64,1,R", "wire format"),
            ("841,int16,1,RW", "access"),
            ("invalid,int16,1,R", "PDU address"),
            ("65535,uint32,1,R", "span"),
            ("841,INTERNAL[1],1,R", "unclassified internal"),
            ("841,int16,1", "eight fields"),
        ] {
            let input = format!("com.victronenergy.system,/Value,d,W,{fields}\n");
            let error = parse_attributes(input.as_bytes()).unwrap_err().to_string();
            assert!(error.contains("attributes.csv:1:"), "{error}");
            assert!(error.contains(message), "{error}");
        }
    }

    /// Check that alias mappings survive parsing and that reserved ranges cannot collide.
    #[test]
    fn aliases_are_preserved_but_reserved_span_collisions_fail() {
        let aliases = b"com.victronenergy.system,/Power,d,W,1,int16,0.1,R\ncom.victronenergy.system,/Power,d,W,2,int16,-10,R\n";
        let (mappings, _) = parse_attributes(aliases).unwrap();
        assert_eq!(mappings.len(), 2);
        let input = b"com.victronenergy.system,RESERVED,d,,1,reserved[2],1,R\ncom.victronenergy.system,/Power,d,W,2,int16,1,R\n";
        let error = parse_attributes(input).unwrap_err().to_string();
        assert!(error.contains("attributes.csv:2: address 2 overlaps line 1"));
    }
}
