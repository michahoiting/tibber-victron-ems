//! Verify simulator diagnostics and the simulator command boundary.

use std::process::{Command, Output};

/// Create the Linux CLI command used by the integration tests.
fn cli(filter: Option<&str>) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_tibber-victron-ems-linux-simulator"));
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
    let ordinary = cli(None).arg("diagnose-simulator").output().unwrap();
    let verbose = cli(None)
        .args(["diagnose-simulator", "--verbose"])
        .output()
        .unwrap();
    let override_filter = cli(Some("warn"))
        .args(["diagnose-simulator", "--verbose"])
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

/// Confirm that unsupported invocations fail before a listener can start.
#[test]
fn simulator_requires_an_explicit_simulator_command() {
    for args in [&[][..], &["serve"], &["diagnose"], &["gateway"]] {
        let result = cli(None).args(args).output().unwrap();
        assert_eq!(result.status.code(), Some(1), "{args:?}");
        assert!(result.stdout.is_empty(), "{args:?}");
    }
}
