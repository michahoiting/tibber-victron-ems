# Tibber Battery EMS

A Linux Rust gateway between a Tibber Bridge and a Victron Cerbo GX with a Multi RS Solar 48/6000. The gateway reads GX telemetry and serves it to the Bridge through an S6-EH1P Solis-compatible Modbus TCP endpoint. It runs in read-only observation mode. The separate Linux simulator models the battery, solar generation, site load, and grid exchange.

## Getting started

Install the stable Rust toolchain. From the repository root, start the [Linux simulator](#linux-simulation), run a [one-shot GX report](#read-only-gx-observation), or start the [S6-EH1P gateway](#read-only-s6-eh1p-gateway). The [deployment diagrams](#deployment-and-test-setups) show how to connect the components.

## Rust workspace

The domain, application, and Victron register crates support `no_std`. The application owns the [site configuration and control policy](crates/application/src/lib.rs). Linux adapters provide networking, clocks, and file access.

Run `bash scripts/check-foundation.sh` from the repository root to run the same checks as GitHub Actions. The script uses Python 3 and the stable Rust toolchain with rustfmt, Clippy, and the `riscv32imac-unknown-none-elf` target. It fetches locked dependencies, then runs the Rust checks offline. The checks include a loopback smoke test with both Linux binaries.

The [register registry](config/register-registry.json) records the source and status of each selected Victron or Solis register. Regenerate the portable Victron register catalog from the [vendored inputs](vendor/victron/dbus_modbustcp/SOURCE.md) with `cargo run --locked --offline -p victron-register-generator` after the dependencies are available.

## Deployment and test setups

The diagrams show which client connects to each listener and where the measurements come from. A **Bridge tester** is a scripted Modbus client that sends the same kinds of requests as the Tibber Bridge.

### Bridge tester with the gateway and a simulated battery

```mermaid
flowchart LR
    Tester["Bridge tester"] -->|Solis Modbus TCP| Gateway["Linux gateway<br/>127.0.0.1:1504"]
    Gateway -->|GX Modbus TCP reads| GX["Simulated GX<br/>127.0.0.1:1503"]
    GX --- Model["Battery and site model"]
```

**Purpose.** Check the gateway's Solis replies using repeatable inputs from the battery model. Test onboarding reads, telemetry, and write rejection without hardware. The [automated gateway tests](platforms/linux/src/gateway/tests.rs) use a scripted Bridge client and a GX register fixture.

For the model-backed setup, run the two commands below in separate terminals. Point the tester at port 1504. The simulator also opens its own Solis listener on port 1502 for direct tests.

```sh
cargo run --locked -p tibber-victron-ems-linux-simulator -- serve-simulator
cargo run --locked -p tibber-victron-ems-linux -- \
  gateway --gx-address 127.0.0.1:1503 --solis-port 1504
```

### Real Tibber Bridge with the gateway and a simulated battery

```mermaid
flowchart LR
    Bridge["Real Tibber Bridge"] -->|Solis Modbus TCP on the LAN| Gateway["Linux gateway<br/>Private LAN listener"]
    Gateway -->|GX Modbus TCP reads on loopback| GX["Simulated GX<br/>127.0.0.1:1503"]
    GX --- Model["Battery and site model"]
```

**Purpose.** Check onboarding and telemetry with the installed Bridge while keeping the battery behavior repeatable. Run the simulator on the gateway host. Give the gateway a LAN listener with `--solis-bind` and limit access to the Bridge IP with `--bridge-peer`. Use the [Bridge-facing port](#bridge-facing-modbus-port) expected by the installed Bridge. The gateway reads the simulated GX on loopback and rejects writes from the Bridge.

### Real Tibber Bridge directly connected to the simulator

```mermaid
flowchart LR
    Bridge["Real Tibber Bridge"] -->|Solis Modbus TCP on the isolated LAN| Solis["Simulator Solis listener"]
    Solis --- Model["Battery and site model"]
```

**Purpose.** Check which Modbus requests the Bridge sends and how it handles the simulator's replies. Use the [isolated Bridge test](#isolated-s6-eh1p-bridge-test) to expose the simulator's Solis listener to the configured Bridge IP. The simulator's GX listener stays on loopback. The direct Solis profile returns exception `0x02` for some captured onboarding reads, including FC04 at 33000 (20 words) and FC03 at 43010 (15 words). Use the [gateway-backed setup](#real-tibber-bridge-with-the-gateway-and-a-simulated-battery) to replay the reviewed onboarding sequence with complete replies.

### Real Tibber Bridge with the gateway and physical equipment

```mermaid
flowchart LR
    Bridge["Real Tibber Bridge"] -->|Solis Modbus TCP| Gateway["Linux gateway"]
    Gateway -->|GX Modbus TCP reads| GX["Victron Cerbo GX"]
    GX --- Plant["Multi RS, battery, and site meters"]
```

**Purpose.** Check that the [read-only gateway](#read-only-s6-eh1p-gateway) serves measurements from the installed equipment. Set the [Bridge-facing port](#bridge-facing-modbus-port) for the installed Bridge. Use the [commissioning checklist](docs/research/commissioning-checklist.md) for the separate physical dispatch checks.

### Standalone model diagnostics

```mermaid
flowchart LR
    Command["diagnose-simulator"] -->|Samples once| Model["Battery and site model"]
    Command -->|Prints then exits| Output["Terminal report"]
```

**Purpose.** Check the model's battery power, state of charge, grid power, solar production, and load in one snapshot. This command opens no Modbus listener.

## Linux simulation

The simulator has its own Linux binary. See the [operating modes and terminology](docs/terminology.md) for the data sources and write policies.

Start a Solis-compatible simulator endpoint on `127.0.0.1:1502` and a read-only simulated GX on `127.0.0.1:1503`.

```sh
cargo run --locked -p tibber-victron-ems-linux-simulator -- serve-simulator
cargo run --locked -p tibber-victron-ems-linux-simulator -- diagnose-simulator --target-watts 1200
```

Use `--help` for alternative ports, the connection limit, profiles, diagnostics and GX fault injection. When running multiple simulations, assign each instance its own `--test-id`. Both listeners bind to IPv4 loopback by default. The platform runs the plant model and opens no GX client connection.

The experimental Solis profile exposes identity and the modeled telemetry subset. Unknown addresses or spans containing unknown fields return Modbus exception 02. An otherwise modeled value that is missing or stale returns exception 0B. The dispatch capability signature is zero. `--test-registers` enables isolated storage for the candidate enable word and complete target pair, with no automatic application to the plant. Use `--target-watts` to exercise the plant directly. The observed read replay is checked against the pinned evidence registry. Use `serve-simulator --simulate-dispatch` to exercise the separate closed-loop fixture from a synthetic Modbus client. See the [simulation profile notes](docs/research/solis-simulation.md) for exact write payloads and simulated GX readback.

## Isolated S6-EH1P Bridge test

### Bridge-facing Modbus port

Set `--solis-port 502` on the simulator or gateway for a Tibber Bridge that connects on TCP 502. The default local test port is 1502.

For a direct simulator test, set the Linux bind address and the Bridge IP on the test network.

```bash
umask 077
RUST_LOG=info,modbus_frames=trace RUST_LOG_STYLE=never \
  cargo run --locked -p tibber-victron-ems-linux-simulator -- \
  serve-simulator --profile eh1p --bridge-test-bind 192.168.10.20 \
  --bridge-test-peer 192.168.10.30 --solis-port 502 \
  --log-modbus-frames 2>bridge-test.log
```

This exposes the simulated Solis endpoint and leaves the simulated GX on loopback. The server closes connections from other source addresses. The simulator serves model telemetry and rejects dispatch writes by default. Use `--test-registers` for local register storage or `--simulate-dispatch` to apply test commands to the model battery.

The frame log labels the Solis and simulated GX listeners separately. See [Modbus frame logging](#modbus-frame-logging) and the [Bridge interoperability research](docs/research/bridge-interoperability.md#replay-and-future-evidence).

## Read-only GX observation

Run the observer with an explicitly configured address. The example uses a documentation-only address.

```sh
cargo run --locked -p tibber-victron-ems-linux -- observe-gx --gx-address 192.0.2.10:502
```

Use `observe-gx --help` for service selection and discovered inventory inputs. Add `--pv-inverter-unit UNIT` to report an AC PV inverter’s phase power separately from DC PV. The observer sends FC03 reads only. See [GX observation](docs/research/gx-observation.md) for the measurements and their sources.

## Read-only S6-EH1P gateway

Run `gateway` to serve GX telemetry through the S6-EH1P candidate profile. This command polls the GX system for battery state of charge, battery power, grid power, load and DC PV. Supply the AC PV inverter's Unit ID on sites with AC-coupled solar so the profile reports the combined PV power. Missing or stale register data returns a Modbus exception. The Solis listener rejects dispatch writes and the GX client sends FC03 reads only.

This example keeps the Solis listener on loopback and uses a documentation-only GX address. Replace the GX address and Unit IDs with the values for the installation.

```bash
cargo run --locked -p tibber-victron-ems-linux -- \
  gateway --gx-address 192.0.2.10:502 --system-unit 100 --pv-inverter-unit 20
```

For a LAN connection, set `--solis-bind` to the Linux host's private IPv4 address and `--bridge-peer` to the one permitted Bridge IPv4 address. Set `--solis-port` to the [port used by the Bridge](#bridge-facing-modbus-port). The loopback default is 1502.

### EH1P onboarding register values

The gateway serves FC03 and FC04 blocks for S6-EH1P onboarding, including identity, profile metadata, and telemetry. The model code is 2030. The narrow and full identity reads return the ASCII text `Solis S6-EH1P linux-gateway` padded with zero bytes through the requested final identity register. Missing metadata and reserved words in those blocks use bounded reference-compatible defaults. The synthetic DSP and HMI firmware words match the initialized values in the [pinned Node-RED flow](https://github.com/pieterjanvz/victron-solis-modbus/blob/e135991f908adb29a9f6b628e3c271d4c05f1790/victron-solis-modbus.json). The regulatory word uses a zero placeholder. Unrecognized addresses outside the supported ranges still return an exception.

Use `--site-limits FILE` to report the configured SoC limits, `--battery-capacity-ah AH` to report the nominal battery capacity, and `--rated-apparent-power-va VA` to report the Solis-compatible inverter rating in multiples of 10 VA. These fields default to zero when unset. Their values are readbacks. Dispatch capability stays disabled and writes to the holding bank are rejected.

Battery voltage uses the GX system reading. Configure `--battery-unit UNIT` to expose measured BMS SoH. Use `--ac-pv-only` with `--pv-inverter-unit UNIT` when the selected inverter is the only PV source and its lifetime production counter represents the entire installation. Unknown or stale measurements return `0x0B`. The daily yield and operating status fields use explicit zero placeholders matching the reference's unavailable defaults.

## Multi RS actuator test support

The Victron adapter's `actuator-test-support` feature exercises candidate GX control, including command readback and native-mode release. Run its tests with `cargo test -p tibber-victron-ems-adapter-victron --features actuator-test-support`. See the [mock transaction sequence and verification limits](docs/research/victron-upstream.md#task-61-mock-actuator).

## Gateway site limits

Edit [config/site-limits.json](config/site-limits.json) to set the maximum charge and discharge power in watts, the operating SoC range in percent, the net grid import and export caps in milliamps per phase, and whether battery export is allowed. The file holds the operating limits for the documented installation. See the [commissioning preflight](docs/research/commissioning-preflight.md) for site details.

```bash
cargo run --locked -p tibber-victron-ems-linux -- validate-site-limits config/site-limits.json
```

Validation runs offline and reports the loaded values. A three-phase connection at 25 A per phase and nominal 230 V corresponds to 17.25 kVA, or about 17 kW at unity power factor. The current caps apply to each phase at the meter. The battery export flag concerns battery dispatch, while the net export current cap applies at the meter and includes solar export.

The simulator and actuator test support use aggregate power limits. The gateway reports per-phase site limits in its validation command and serves read-only GX telemetry.

## Logging

The Linux commands and register generator use the Rust `log` facade with `env_logger`. Logs go to stderr. Help and diagnostic reports stay on stdout.

The default level is `INFO`. On `serve-simulator` and `diagnose-simulator`, `--verbose` changes the default to `DEBUG`. An explicit `RUST_LOG` takes precedence. Examples include `RUST_LOG=warn` for warnings and errors, `RUST_LOG=trace` for framing and retry details, and `RUST_LOG=off` to silence logs. Use a module filter such as `RUST_LOG=info,tibber_victron_ems_linux::gx_client=trace` to follow one component.

Ordinary logs can include transaction IDs, register addresses, exception codes and message lengths. They omit raw frames, register values and installation identifiers.

### Modbus frame logging

Pass `--log-modbus-frames` to `serve-simulator`, `gateway` or `observe-gx` and set `RUST_LOG=info,modbus_frames=trace` to record complete Modbus TCP ADUs on stderr. The flag is required even with `RUST_LOG=trace`. Each frame includes an endpoint label, the local and peer socket addresses, receive or transmit direction, a Unix timestamp in microseconds, the transaction and unit IDs, the function code, and the original bytes in hexadecimal. The bytes contain the register values as transmitted, including read replies and write requests.

For the read-only GX client, add the same options to the observation command. This example uses a documentation-only address.

```bash
umask 077
RUST_LOG=info,modbus_frames=trace RUST_LOG_STYLE=never \
  cargo run --locked -p tibber-victron-ems-linux -- \
  observe-gx --gx-address 192.0.2.10:502 --log-modbus-frames 2>gx-observation.log
```

A receive record represents a complete ADU recognized by the Modbus TCP stream decoder. A transmit record follows a successful socket write. Use a network capture when TCP packet boundaries, retransmissions or incomplete frames matter.

## Project references

- [Operating modes and terminology](docs/terminology.md) defines simulation, observation, fixtures, and register storage.
- [OpenSpec tasks and status](openspec/changes/bootstrap-tibber-victron-ems/tasks.md) covers the gateway, simulator, and control work.
- [Victron sources and register behavior](docs/research/victron-upstream.md) covers the vendored inputs, the numeric codec, and Multi RS control.
- [Solis register evidence](docs/research/register-evidence.md) and [Bridge interoperability](docs/research/bridge-interoperability.md) describe the Solis profile and Bridge traffic.
- [Commissioning checklist](docs/research/commissioning-checklist.md) describes the installation checks.
