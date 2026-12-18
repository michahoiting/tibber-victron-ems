//! Read and validate a JSON file that holds local operating limits.
//!
//! The file lists power bounds, a state-of-charge (SoC) range, and
//! per-phase grid current limits. Validation uses the same application
//! policy as startup.
//!
//! # Example
//!
//! A file can set the minimum SoC to 10 percent and the maximum to 100
//! percent. If the minimum exceeds the maximum, validation reports the
//! configuration error before any device traffic.

use std::{fs, io, path::Path};
use tibber_victron_ems_application::{GridLimits, SiteConfig, SiteLimits};
use tibber_victron_ems_domain::StateOfCharge;

pub const HELP: &str = "Usage: tibber-victron-ems-linux validate-site-limits FILE\n\nValidate and report local gateway limits from a JSON file.";

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SiteLimitsFile {
    max_battery_charge_watts: u32,
    max_battery_discharge_watts: u32,
    min_soc_percent: u8,
    max_soc_percent: u8,
    max_grid_import_milliamps_per_phase: u32,
    max_grid_export_milliamps_per_phase: u32,
    battery_export_allowed: bool,
}

impl SiteLimitsFile {
    /// Parse the site's operating limits and check the values before returning them.
    fn parse(bytes: &[u8]) -> io::Result<SiteLimits> {
        let file: Self = serde_json::from_slice(bytes).map_err(invalid)?;
        let soc = |percent| {
            StateOfCharge::from_percent(percent)
                .ok_or_else(|| invalid("SoC limits must be between 0 and 100 percent"))
        };
        let limits = SiteLimits {
            max_charge_watts: file.max_battery_charge_watts,
            max_discharge_watts: file.max_battery_discharge_watts,
            min_charge_percent: soc(file.min_soc_percent)?,
            max_charge_percent: soc(file.max_soc_percent)?,
            grid: GridLimits::CurrentPerPhase {
                max_import_milliamps: file.max_grid_import_milliamps_per_phase,
                max_export_milliamps: file.max_grid_export_milliamps_per_phase,
                battery_export_allowed: file.battery_export_allowed,
            },
        };
        SiteConfig {
            site_limits: Some(limits),
            ..SiteConfig::default()
        }
        .start()
        .map_err(|error| invalid(format!("invalid site limits: {error:?}")))?;
        Ok(limits)
    }
}

/// Build an input error for an invalid or ambiguous limits value.
fn invalid(message: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

/// Read a site limits file and return its validated values.
pub(crate) fn load(path: &Path) -> io::Result<SiteLimits> {
    SiteLimitsFile::parse(&fs::read(path)?)
}

/// Validate the site limits file and print a summary to standard output.
/// The command does not open a device connection.
pub fn validate(path: &Path) -> io::Result<()> {
    let limits = load(path)?;
    println!(
        "site_limits=valid battery_charge_watts={} battery_discharge_watts={} min_soc_percent={} max_soc_percent={}",
        limits.max_charge_watts,
        limits.max_discharge_watts,
        limits.min_charge_percent.percent(),
        limits.max_charge_percent.percent(),
    );
    let GridLimits::CurrentPerPhase {
        max_import_milliamps,
        max_export_milliamps,
        battery_export_allowed,
    } = limits.grid
    else {
        unreachable!("the Linux site file defines per-phase current limits");
    };
    println!(
        "grid_import_milliamps_per_phase={max_import_milliamps} grid_export_milliamps_per_phase={max_export_milliamps} battery_export_allowed={battery_export_allowed} physical_writes=disabled"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
        "max_battery_charge_watts": 5000,
        "max_battery_discharge_watts": 4000,
        "min_soc_percent": 10,
        "max_soc_percent": 100,
        "max_grid_import_milliamps_per_phase": 25000,
        "max_grid_export_milliamps_per_phase": 20000,
        "battery_export_allowed": true
    }"#;

    /// Check that operator-supplied values can override the example site limits.
    #[test]
    fn accepts_site_specific_overrides() {
        let changed = SAMPLE
            .replace(": 5000,", ": 3750,")
            .replace("25000", "16750")
            .replace("20000", "15000")
            .replace("true", "false");
        let limits = SiteLimitsFile::parse(changed.as_bytes()).unwrap();
        assert_eq!(limits.max_charge_watts, 3750);
        assert_eq!(limits.max_discharge_watts, 4000);
        assert_eq!(
            limits.grid,
            GridLimits::CurrentPerPhase {
                max_import_milliamps: 16_750,
                max_export_milliamps: 15_000,
                battery_export_allowed: false,
            },
        );
    }

    /// Check that unknown, ambiguous, or invalid limits are rejected.
    #[test]
    fn rejects_invalid_and_ambiguous_operator_input() {
        for changed in [
            SAMPLE.replace("min_soc_percent", "minimum_soc"),
            SAMPLE.replace(r#""min_soc_percent": 10,"#, ""),
            SAMPLE.replace(
                "max_grid_import_milliamps_per_phase",
                "max_grid_import_watts",
            ),
            SAMPLE.replace("25000", "-25000"),
            SAMPLE.replace("100", "101"),
            SAMPLE.replace("10,", "100,"),
            SAMPLE.replace("20000", "0"),
        ] {
            assert!(
                SiteLimitsFile::parse(changed.as_bytes()).is_err(),
                "{changed}"
            );
        }
    }
}
