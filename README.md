# Tibber Battery EMS — OpenSpec v0.2

This repository contains the OpenSpec v0.2 plan and the initial Rust workspace. The gateway is in development. Technical specifications are in English for use by a coding agent. The initial proposed change is `bootstrap-tibber-victron-ems`. The baseline `openspec/specs/` is intentionally empty: no behavior is implemented or archived yet.

## Getting started

Extract the package into a new or appropriate existing repository root. Do not overwrite an existing OpenSpec configuration or changes without review. Initialize OpenSpec integrations for your chosen coding agent (e.g. Codex) if needed and validate before implementation. Use the current official CLI installation instructions: https://github.com/Fission-AI/OpenSpec/blob/main/docs/getting-started.md

```sh
npm install -g @fission-ai/openspec@latest
openspec init
openspec list
openspec validate bootstrap-tibber-victron-ems --strict
```

Review `proposal.md`, `design.md`, the nine delta specs and the tasks. Use `/opsx:apply bootstrap-tibber-victron-ems` where supported by your installed integration (check the generated agent instructions for exact syntax). Begin with foundation, Linux simulation and read-only telemetry. No actual Bridge/account testing or real battery actuation until the applicable approval and commissioning gates are satisfied. Archive only after the actual implementation has been reviewed against its specs.

## Rust workspace

The first workspace member, `crates/domain`, contains portable battery types. The domain uses `no_std` and has no external dependencies. Application code will depend on the domain. Platform adapters will own networking, runtimes, persistence and clocks. Use explicit units in types and method names, with positive battery power for charging and negative power for discharging.

Run the workspace checks from the repository root with a stable Rust toolchain.

```sh
cargo check --workspace
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

With the `riscv32imac-unknown-none-elf` target installed, check domain portability with `cargo check -p tibber-victron-ems-domain --target riscv32imac-unknown-none-elf`.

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
- The source snapshots and generator are planned implementation tasks, not bundled executable code. PowerGuard and additional D-Bus/MQTT control strategies remain research-only until separately specified and verified. No hardware writes or provider integration were performed.
