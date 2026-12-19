//! Check the validate-site-limits command with the repository configuration.
//!
//! This integration test invokes the Linux binary and inspects its report.
//!
//! # Example
//!
//! Validate the checked-in JSON file and check that its per-phase current
//! limits appear in the output. The command completes without a GX
//! connection.

use std::{path::Path, process::Command};

/// Check that the CLI can load the checked-in site limits without contacting hardware.
#[test]
fn cli_loads_the_checked_in_configuration_offline() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config/site-limits.json");
    let output = Command::new(env!("CARGO_BIN_EXE_tibber-victron-ems-linux"))
        .arg("validate-site-limits")
        .arg(path)
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output);
    let report = String::from_utf8(output.stdout).unwrap();
    assert!(report.starts_with("site_limits=valid "));
    assert!(report.trim_end().ends_with("physical_writes=disabled"));
    for field in [
        "battery_charge_watts=",
        "battery_discharge_watts=",
        "min_soc_percent=",
        "max_soc_percent=",
        "grid_import_milliamps_per_phase=",
        "grid_export_milliamps_per_phase=",
        "battery_export_allowed=",
    ] {
        assert!(
            report
                .split_whitespace()
                .any(|value| value.starts_with(field) && value.len() > field.len()),
            "{report}"
        );
    }
}
