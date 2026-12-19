//! Verify that the simulator starts only with an explicit serve command.

use std::process::Command;

/// Confirm that unsupported invocations fail before a listener can start.
#[test]
fn simulator_requires_an_explicit_simulator_command() {
    for args in [&[][..], &["serve"], &["diagnose"], &["gateway"]] {
        let result = Command::new(env!("CARGO_BIN_EXE_tibber-victron-ems-linux-simulator"))
            .args(args)
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(1), "{args:?}");
        assert!(result.stdout.is_empty(), "{args:?}");
    }
}
