#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."

(cd vendor/victron/dbus_modbustcp && sha256sum --check SHA256SUMS)
python3 scripts/check-register-registry.py
cargo fetch --locked
cargo fmt --all -- --check
cargo check --workspace --locked --offline
cargo clippy --workspace --all-targets --locked --offline -- -D warnings
cargo test --workspace --locked --offline
cargo build --locked --offline -p tibber-victron-ems-linux -p tibber-victron-ems-linux-simulator \
  --message-format=json | python3 scripts/check-gateway-simulator.py
cargo clippy -p tibber-victron-ems-adapter-victron --features actuator-test-support \
  --all-targets --locked --offline -- -D warnings
cargo test -p tibber-victron-ems-adapter-victron --features actuator-test-support --locked --offline
cargo run --locked --offline -p victron-register-generator -- --check
