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
cargo check --locked --offline --target riscv32imac-unknown-none-elf \
  --features tibber-victron-ems-adapter-victron/actuator-test-support \
  -p tibber-victron-ems-domain \
  -p tibber-victron-ems-adapter-victron \
  -p tibber-victron-ems-application \
  -p tibber-victron-ems-protocol-modbus \
  -p tibber-victron-ems-protocol-solis \
  -p tibber-victron-ems-simulator \
  -p tibber-victron-ems-victron-registers
