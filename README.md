# Tibber Battery EMS

This repository contains the OpenSpec v0.3 plan and the Rust workspace. The gateway is in development. Technical specifications are in English for use by a coding agent. The initial proposed change is `bootstrap-tibber-victron-ems`. The baseline `openspec/specs/` is intentionally empty: the active bootstrap change is not archived yet.

## Getting started

Extract the package into a new or appropriate existing repository root. Do not overwrite an existing OpenSpec configuration or changes without review. Initialize OpenSpec integrations for your chosen coding agent (e.g. Codex) if needed and validate before implementation. Use the current official CLI installation instructions: https://github.com/Fission-AI/OpenSpec/blob/main/docs/getting-started.md

```sh
npm install -g @fission-ai/openspec@latest
openspec init
openspec list
openspec validate bootstrap-tibber-victron-ems --strict
```

Review `proposal.md`, `design.md`, the ten delta specs and the tasks. Use `/opsx:apply bootstrap-tibber-victron-ems` where supported by your installed integration (check the generated agent instructions for exact syntax). Begin with foundation, Linux simulation and read-only telemetry. No actual Bridge/account testing or real battery actuation until the applicable approval and commissioning gates are satisfied. Archive only after the actual implementation has been reviewed against its specs.

## Rust workspace

The `no_std` domain, application and Victron register crates are shared across platforms. The application owns the typed [site configuration and startup gate](crates/application/src/lib.rs). Persisted configuration can select observation or simulation. Physical control defaults to disabled, and even a valid configuration that enables it starts unarmed. Platform adapters own networking, runtimes, file loading and clocks.

Install the stable Rust toolchain with rustfmt, Clippy and the `riscv32imac-unknown-none-elf` target. From the repository root, `bash scripts/check-foundation.sh` runs the same checks as GitHub Actions, including the portable-core compile. It uses Python 3 for the register evidence validator and fetches the locked Rust dependencies before running Cargo offline.

The [register registry](config/register-registry.json) records the project's reviewed Victron selections, Solis candidates and evidence. To regenerate the Victron definitions from the [vendored snapshot](vendor/victron/dbus_modbustcp/SOURCE.md), run `cargo run --locked --offline -p victron-register-generator` after the dependencies are available. Review generated changes and the corresponding source evidence together.

## Linux simulation

Start a synthetic Solis endpoint on `127.0.0.1:1502` and a read-only fake GX on `127.0.0.1:1503`.

```sh
cargo run --locked -p tibber-victron-ems-linux -- serve
cargo run --locked -p tibber-victron-ems-linux -- diagnose --target-watts 1200
```

Use `--help` for alternative ports, the connection limit, profiles, diagnostics and GX fault injection. When running multiple simulations, assign each instance its own `--test-id`. Both listeners bind to IPv4 loopback. The platform runs the synthetic plant and opens no GX client connection.

The experimental Solis profile exposes identity and the modeled telemetry subset. Unknown addresses or spans containing unknown fields return Modbus exception 02. An otherwise modeled value that is missing or stale returns exception 0B. The dispatch capability signature is zero. `--test-registers` enables isolated storage for the candidate enable word and complete target pair, with no automatic application to the plant. Use `--target-watts` to exercise the plant directly. The observed read replay is checked against the pinned evidence registry. Use `serve --simulate-dispatch` to exercise the separate closed-loop fixture from a synthetic Modbus client. See the [simulation profile notes](docs/research/solis-simulation.md) for exact write payloads and fake GX readback.

## Read-only GX observation

Run the observer with an explicitly configured address. The example uses a documentation-only address.

```sh
cargo run --locked -p tibber-victron-ems-linux -- observe-gx --gx-address 192.0.2.10:502
```

Use `observe-gx --help` for service selection and discovered inventory inputs. Add `--pv-inverter-unit UNIT` to report an AC PV inverter’s phase power separately from DC PV. The observer sends FC03 reads only. Review [GX observation](docs/research/gx-observation.md) for what the report measures and what still requires commissioning.

## Mock Multi RS control

Task 6.1 implements the candidate actuator behind the adapter's opt-in `mock-actuator` feature. Run its in-process GX tests with `cargo test -p tibber-victron-ems-adapter-victron --features mock-actuator`. See the [mock transaction sequence and verification limits](docs/research/victron-upstream.md#task-61-mock-actuator).

## Gateway site limits

Edit [config/site-limits.json](config/site-limits.json) to set the maximum charge and discharge power in watts, the operating SoC range in percent, the net grid import and export caps in milliamps per phase, and whether battery export is allowed. The checked-in values are the operator-approved limits for the installation documented in the [commissioning preflight](docs/research/commissioning-preflight.md#observed-settings-and-approved-site-limits).

```bash
cargo run --locked -p tibber-victron-ems-linux -- validate-site-limits config/site-limits.json
```

Validation runs offline and reports the loaded values. A three-phase connection at 25 A per phase and nominal 230 V corresponds to 17.25 kVA, or about 17 kW at unity power factor. The current caps apply to each phase at the meter. The battery export flag concerns battery dispatch, while the net export current cap applies at the meter and includes solar export.

The simulator and mock actuator use aggregate power limits. Physical control with the configured per-phase limits requires phase-aware enforcement and commissioning. The gateway rejects a request to enable physical control with these limits until that support exists.

## Logging

The Linux commands and register generator use the Rust `log` facade with `env_logger`. Logs go to stderr. Help and diagnostic reports stay on stdout.

The default level is `INFO`. On `serve` and `diagnose`, `--verbose` changes the default to `DEBUG`. An explicit `RUST_LOG` takes precedence. Examples include `RUST_LOG=warn` for warnings and errors, `RUST_LOG=trace` for framing and retry details, and `RUST_LOG=off` to silence logs. Use a module filter such as `RUST_LOG=info,tibber_victron_ems_linux::gx_client=trace` to follow one component.

Logs can include transaction IDs, register addresses, exception codes and message lengths. They omit raw frames, register values and installation identifiers. The diagnostic report itself can contain site data, so review it before sharing.

## Project decisions

- Linux development workstation first, including temporary operation; ESP32-C6 is the eventual standalone target.
- Victron Multi RS Solar 48/6000 with integrated MPPT first. Cerbo GX native Modbus TCP remains available.
- Rust Ports & Adapters, portable core, explicit control and safety boundaries.
- Experimental Solis compatibility. No official Tibber compatibility or Grid Rewards guarantee.
- Proposed runtime and timing values require validation. See the active change for task progress and verification. Live commissioning has yet to begin.

## Supporting evidence

`docs/research/register-evidence.md` consolidates both community repositories and Victron candidates with evidence classification and known flaws. `docs/research/commissioning-checklist.md` is a fill-in record for the actual site. Neither is a verified hardware configuration.

## Changes in v0.2

- Official Victron register metadata and deterministic host-side Rust generation are foundation deliverables, pinned to `dbus_modbustcp` commit `205bf75ecfc4e6263a3d36db5b5c1ee19f38f74d`.
- Multi RS control behavior is grounded in `dbus-acsystem` v0.49, commit `d6db5161eb5734796a49f24df00629dbf66ca30b`. Capability discovery, readback, forced refresh, topology and firmware checks are explicit.
- See `docs/research/victron-upstream.md` for source manifest, codec behavior, special registers, Modbus versus D-Bus coverage and PowerGuard limitations. `AGENTS.md` provides project-specific agent guidance.
- The project vendors the pinned Modbus inputs and generates the portable register catalog locally. PowerGuard and additional D-Bus/MQTT control strategies remain research-only until separately specified and verified. No hardware writes or provider integration were performed.

## Changes in v0.3

- Chapter 5 closed-loop simulation is implemented (PR #7); reference conformance is a separate pending work package in chapter 5A.
- The pinned Node-RED flow is a host-only behavioral oracle for differential testing, not a production dependency. See [reference analysis](docs/research/node-red-reference.md) and the new reference-implementation-conformance spec.
- Existing provider authorization, physical arming and commissioning gates remain unchanged.
