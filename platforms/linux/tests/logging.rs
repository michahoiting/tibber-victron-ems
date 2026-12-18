//! Verify the Linux command line and its output streams.
//!
//! Diagnostic results go to standard output. The logger writes to standard
//! error. The tests use a fake GX to check which protocol details appear in
//! each output stream.
//!
//! # Example
//!
//! Set the frame trace filter and pass the frame logging option. Verify that
//! the complete request, response and exception frames appear in the log
//! and that the report contains only observation results.

use std::net::Ipv4Addr;
use std::process::{Command, Output};
use std::time::Duration;
use tibber_victron_ems_protocol_modbus::{Adu, StreamDecoder};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::time::timeout;

/// Create the Linux CLI command used by the integration tests.
fn cli(filter: Option<&str>) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_tibber-victron-ems-linux"));
    command
        .env_remove("RUST_LOG")
        .env("RUST_LOG_STYLE", "never");
    if let Some(filter) = filter {
        command.env("RUST_LOG", filter);
    }
    command
}

/// Decode captured standard error for assertions about diagnostics and logs.
fn stderr(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).unwrap()
}

/// Check that verbosity sets the default filter and that the environment can override it.
#[test]
fn verbose_sets_default_filter_and_environment_overrides_it() {
    let ordinary = cli(None).arg("diagnose").output().unwrap();
    let verbose = cli(None).args(["diagnose", "--verbose"]).output().unwrap();
    let override_filter = cli(Some("warn"))
        .args(["diagnose", "--verbose"])
        .output()
        .unwrap();

    for result in [&ordinary, &verbose, &override_filter] {
        assert!(result.status.success(), "{}", stderr(result));
        assert!(result.stdout.starts_with(b"mode=simulation profile="));
        assert_eq!(ordinary.stdout, result.stdout);
    }
    assert!(ordinary.stderr.is_empty());
    assert!(override_filter.stderr.is_empty());
    assert!(stderr(&verbose).contains("DEBUG"));
    assert!(stderr(&verbose).contains("Collecting simulator diagnostics"));
}

/// Check that help and invocation errors retain their expected output channels and exit
/// codes.
#[test]
fn help_and_failed_invocations_keep_their_output_channels_and_exit_status() {
    let help = cli(None).args(["observe-gx", "--help"]).output().unwrap();
    assert!(help.status.success());
    assert!(help.stdout.starts_with(b"Usage:"));
    assert!(help.stderr.is_empty());

    let invalid = cli(None).arg("test-id-private-sentinel").output().unwrap();
    assert_eq!(invalid.status.code(), Some(1));
    assert!(invalid.stdout.is_empty());
    let logs = stderr(&invalid);
    assert!(logs.contains("ERROR"));
    assert!(logs.contains("unknown option"));
    assert!(!logs.contains("test-id-private-sentinel"));
}

/// Check that the GX observer rejects operator-supplied serial numbers and firmware
/// versions.
#[test]
fn gx_observer_does_not_accept_manual_serials_or_firmware() {
    let help = cli(None).args(["observe-gx", "--help"]).output().unwrap();
    let help = std::str::from_utf8(&help.stdout).unwrap();
    for flag in [
        "--gx-serial",
        "--multi-serial",
        "--battery-serial",
        "--multi-firmware",
        "--battery-firmware",
    ] {
        assert!(!help.contains(flag));
        let output = cli(None)
            .args([
                "observe-gx",
                "--gx-address",
                "127.0.0.1:502",
                flag,
                "unused",
            ])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert!(stderr(&output).contains("unknown option"));
        assert!(output.stdout.is_empty());
    }
}

/// Check that observation data stays separate from logs even with verbose logging enabled.
#[tokio::test]
async fn gx_observation_separates_reports_from_all_enabled_log_levels() {
    let report = observe(Some("trace"), false, &[]).await;
    assert!(report.status.success(), "{}", stderr(&report));
    let stdout = String::from_utf8(report.stdout.clone()).unwrap();
    let logs = stderr(&report);
    assert!(stdout.contains("soc_wire=73"));
    assert!(stdout.contains("inverter=InverterEvidence { kind: Multi"));
    assert!(!stdout.contains("ac_pv_inverter_unit="));
    assert!(!stdout.contains("Starting read-only GX observation"));
    assert!(logs.contains("INFO") && logs.contains("Starting read-only GX observation"));
    assert!(
        logs.contains("WARN") && logs.contains("Optional GX observation unavailable address=834")
    );
    assert!(logs.contains("DEBUG") && logs.contains("GX read complete transaction="));
    assert!(logs.contains("TRACE") && logs.contains("GX MBAP header validated"));
    for private in ["127.0.0.1", "unit=", "soc_wire=73", "system_battery="] {
        assert!(!logs.contains(private), "{logs}");
    }

    let module_filter = observe(
        Some("warn,tibber_victron_ems_linux::gx_client=trace"),
        false,
        &[],
    )
    .await;
    assert!(module_filter.status.success());
    let logs = stderr(&module_filter);
    assert!(logs.contains("TRACE") && logs.contains("GX MBAP header validated"));
    assert!(logs.contains("WARN"));
    assert!(!logs.contains("Starting read-only GX observation"));

    let failure = observe(Some("warn"), true, &[]).await;
    assert_eq!(failure.status.code(), Some(1));
    assert!(failure.stdout.is_empty());
    let logs = stderr(&failure);
    assert!(logs.contains("ERROR"));
    assert!(logs.contains("GX response: Exception(11)"));
    assert!(!logs.contains("WARN"));
    assert!(!logs.contains("INFO"));
    assert!(!logs.contains("DEBUG"));
    assert!(!logs.contains("TRACE"));
}

/// Check that the device report sends only reads and keeps optional data independent.
#[tokio::test]
async fn gx_device_report_reads_only_and_keeps_optional_data_separate() {
    let report = observe(
        Some("trace"),
        false,
        &["--battery-unit", "225", "--pv-inverter-unit", "20"],
    )
    .await;
    assert!(report.status.success(), "{}", stderr(&report));
    let stdout = std::str::from_utf8(&report.stdout).unwrap();
    let line = |key: &str| stdout.lines().find(|line| line.starts_with(key)).unwrap();
    assert_eq!(line("gx_version"), "gx_version_base=v3.86 gx_beta_code=0");
    let ac = line("multi_ac_l1=");
    assert!(ac.contains("input_watts: Sample { value: Some(-1720)"));
    assert!(ac.contains("output_watts: Sample { value: Some(0)"));
    assert!(ac.contains("quality: AmbiguousZero"));
    let dc_pv = line("pv=");
    assert!(dc_pv.contains("system_dc_watts: Sample { value: Some(23)"));
    let ac_pv = line("ac_pv_inverter_unit=20 phase_watts=");
    assert!(ac_pv.contains("phase_watts=[Sample { value: Some(147)"));
    assert_eq!(ac_pv.matches("value: Some(0)").count(), 2);

    let battery = line("battery_measurements=");
    for expected in [
        "voltage_v: Sample { value: Some(51.9)",
        "current_a: Sample { value: Some(-33.8)",
        "temperature_c: Sample { value: None",
        "quality: Missing",
        "soc_percent: Sample { value: Some(51.3)",
    ] {
        assert!(battery.contains(expected), "{battery}");
    }
    assert!(!stdout.contains("operator_identity="));
    assert!(!stdout.contains("reported_firmware:"));
}

/// Check that frame logs need explicit opt-in and keep raw wire values on standard error.
#[tokio::test]
async fn gx_frame_logging_requires_opt_in_and_keeps_wire_values_on_stderr() {
    let capture = "--log-modbus-frames";
    let filter = Some("info,modbus_frames=trace");
    let plain = observe(filter, false, &[]).await;
    let filtered = observe(Some("info"), false, &[capture]).await;
    let captured = observe(filter, false, &[capture]).await;

    for report in [&plain, &filtered, &captured] {
        assert!(report.status.success(), "{}", stderr(report));
        assert!(!String::from_utf8_lossy(&report.stdout).contains("Modbus ADU"));
    }
    for report in [&plain, &filtered] {
        assert!(!stderr(report).contains("Modbus ADU"));
    }

    let logs = stderr(&captured);
    for expected in [
        (
            "Tx",
            "transaction=0 unit=100 function=0x03 adu=[00, 00, 00, 00, 00, 06, 64, 03, 03, 4b, 00, 01]",
        ),
        (
            "Rx",
            "transaction=0 unit=100 function=0x03 adu=[00, 00, 00, 00, 00, 05, 64, 03, 02, 00, 49]",
        ),
        (
            "Rx",
            "transaction=1 unit=100 function=0x83 adu=[00, 01, 00, 00, 00, 03, 64, 83, 04]",
        ),
    ] {
        assert!(
            logs.lines().any(|line| {
                line.contains("modbus_frames")
                    && line.contains("unix_us=")
                    && line.contains(&format!("endpoint=gx-client direction={}", expected.0))
                    && line.ends_with(expected.1)
            }),
            "{logs}"
        );
    }
}

/// Run an observer session against the fixture and capture its output for assertions.
async fn observe(filter: Option<&str>, reject_required_read: bool, options: &[&str]) -> Output {
    let device_data = options.contains(&"--battery-unit");
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let peer = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut device_reads = Vec::new();
        loop {
            let mut input = [0; 12];
            if socket.read_exact(&mut input).await.is_err() {
                break;
            }
            let request = StreamDecoder::default()
                .push(&mut &input[..])
                .unwrap()
                .unwrap();
            let [3, high, low, count_hi, count_lo] = request.pdu() else {
                panic!("unexpected GX request");
            };
            let address = u16::from_be_bytes([*high, *low]);
            let unit = request.identity().unit;
            if device_data && matches!(address, 4506 | 4516 | 259 | 261 | 262 | 266) {
                assert_eq!((*count_hi, *count_lo), (0, 1));
                device_reads.push((unit, address));
            }
            if address == 1058 || unit == 20 {
                assert!(device_data);
                assert_eq!((*count_hi, *count_lo), (0, 6));
                device_reads.push((unit, address));
            }
            let pdu: &[u8] = match (unit, address, reject_required_read, device_data) {
                (20, 1058, false, true) => &[3, 12, 0, 0, 0, 147, 0, 0, 0, 0, 0, 0, 0, 0],
                (100, 850, false, true) => &[3, 2, 0, 23],
                (100, 834, false, true) => &[3, 4, 3, 0x86, 0, 0],
                (198, 4506, false, true) => &[3, 2, 0xff, 0x54],
                (198, 4516, false, true) => &[3, 2, 0, 0],
                (225, 259, false, true) => &[3, 2, 0x14, 0x46],
                (225, 261, false, true) => &[3, 2, 0xfe, 0xae],
                (225, 266, false, true) => &[3, 2, 0x02, 0x01],
                (_, 4506 | 4516 | 259 | 261 | 262 | 266, false, true) => {
                    assert_eq!((unit, address), (225, 262));
                    &[0x83, 2]
                }

                (100, 843, true, _) => &[0x83, 11],
                (100, 843, false, _) => &[3, 2, 0, 73],
                (100, 834, _, _) => &[0x83, 4], // Recoverable optional read failure.
                _ => &[0x83, 2],
            };
            if address == 843 {
                assert_eq!((*count_hi, *count_lo), (0, 1));
            }
            let reply = Adu::new(request.identity(), pdu).unwrap();
            socket.write_all(reply.as_bytes()).await.unwrap();
        }
        if device_data {
            assert_eq!(
                device_reads,
                [
                    (20, 1058),
                    (198, 4506),
                    (198, 4516),
                    (225, 259),
                    (225, 261),
                    (225, 262),
                    (225, 266)
                ]
            );
        }
    });
    let mut command = cli(filter);
    command.args([
        "observe-gx",
        "--gx-address",
        &address,
        "--multi-unit",
        "198",
    ]);
    command.args(options);
    let output = tokio::task::spawn_blocking(move || command.output().unwrap());
    let result = timeout(Duration::from_secs(8), output)
        .await
        .unwrap()
        .unwrap();
    timeout(Duration::from_secs(2), peer)
        .await
        .unwrap()
        .unwrap();
    result
}
