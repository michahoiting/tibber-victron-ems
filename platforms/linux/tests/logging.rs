use std::net::Ipv4Addr;
use std::process::{Command, Output};
use std::time::Duration;
use tibber_victron_ems_protocol_modbus::{Adu, StreamDecoder};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::time::timeout;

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

fn stderr(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).unwrap()
}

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

#[tokio::test]
async fn gx_observation_separates_reports_from_all_enabled_log_levels() {
    let report = observe(Some("trace"), false).await;
    assert!(report.status.success(), "{}", stderr(&report));
    let stdout = String::from_utf8(report.stdout.clone()).unwrap();
    let logs = stderr(&report);
    assert!(stdout.contains("soc_wire=73"));
    assert!(stdout.contains("reported_firmware: Some(\"private-firmware\")"));
    assert!(!stdout.contains("Starting read-only GX observation"));
    assert!(logs.contains("INFO") && logs.contains("Starting read-only GX observation"));
    assert!(
        logs.contains("WARN") && logs.contains("Optional GX observation unavailable address=834")
    );
    assert!(logs.contains("DEBUG") && logs.contains("GX read complete transaction="));
    assert!(logs.contains("TRACE") && logs.contains("GX MBAP header validated"));
    for private in [
        "127.0.0.1",
        "unit=",
        "soc_wire=73",
        "private-firmware",
        "system_battery=",
    ] {
        assert!(!logs.contains(private), "{logs}");
    }

    let module_filter = observe(
        Some("warn,tibber_victron_ems_linux::gx_client=trace"),
        false,
    )
    .await;
    assert!(module_filter.status.success());
    let logs = stderr(&module_filter);
    assert!(logs.contains("TRACE") && logs.contains("GX MBAP header validated"));
    assert!(logs.contains("WARN"));
    assert!(!logs.contains("Starting read-only GX observation"));

    let failure = observe(Some("warn"), true).await;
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

async fn observe(filter: Option<&str>, reject_required_read: bool) -> Output {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let peer = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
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
            let pdu: &[u8] = match (address, reject_required_read) {
                (843, true) => &[0x83, 11],
                (843, false) => &[3, 2, 0, 73],
                (834, _) => &[0x83, 4], // Recoverable optional read failure.
                _ => &[0x83, 2],
            };
            if address == 843 {
                assert_eq!((*count_hi, *count_lo), (0, 1));
            }
            let reply = Adu::new(request.identity(), pdu).unwrap();
            socket.write_all(reply.as_bytes()).await.unwrap();
        }
    });
    let mut command = cli(filter);
    let output = tokio::task::spawn_blocking(move || {
        command
            .args([
                "observe-gx",
                "--gx-address",
                &address,
                "--multi-unit",
                "198",
                "--multi-firmware",
                "private-firmware",
            ])
            .output()
            .unwrap()
    });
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
