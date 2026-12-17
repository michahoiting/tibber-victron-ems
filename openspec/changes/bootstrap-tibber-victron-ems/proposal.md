# Bootstrap Tibber Battery EMS

## Why

Tibber Bridge does not have confirmed official support for the target Victron Multi RS Solar installation. A local, testable gateway can investigate Solis protocol interoperability and translate authorized dispatch requests to Victron without surrendering site safety or relying on a prototype's undocumented behavior.

## What Changes

- Introduce an experimental Rust gateway exposing a Solis-compatible Modbus TCP endpoint and reading Victron GX via native Modbus TCP.
- Prioritize Multi RS Solar 48 V / 6000 VA with integrated MPPT; use a Linux development workstation as the complete temporary operational platform, then migrate to ESP32-C6.
- Add telemetry translation, a leased Remote Dispatch state machine, bounded battery feedback control and explicit physical-write gating.
- Add a simulator, protocol research database, diagnostics, repeatable tests and hardware commissioning evidence.
- Generate type-safe Victron register metadata from pinned official sources; validate generator output, exceptional mappings and installed capabilities independently.
- Use official AC-system aggregation/control behavior as the basis for Multi RS capability checks and keepalive; retain PowerGuard, inverter power and battery discharge strategies as research-only extensions.
- Preserve native GX access for monitoring; do not allow simultaneous battery control by evcc, Dynamic ESS or other controllers.
- Keep official Tibber support, Grid Rewards, MultiPlus-II/Quattro and direct inverter power control out of the initial implementation scope until separately verified or proposed.

## Capabilities

### New Capabilities

- `gateway-platform`: Provide a locally deployed gateway with equivalent functional behavior on Linux and ESP32-C6, without coupling energy control to a specific runtime.
- `modbus-transport`: Exchange correctly framed Modbus TCP requests and responses with the Tibber-facing endpoint and the Victron GX client.
- `solis-compatibility`: Provide a versioned experimental Solis-compatible interface with traceable register mappings and measured Tibber Bridge interoperability.
- `victron-register-database`: Generate reproducible portable register definitions from pinned upstream sources with explicit exceptions, access rules and regression tests.
- `victron-multi-rs`: Read Victron GX telemetry and provide an explicitly commissioned Multi RS Solar 48/6000 control adapter, including integrated solar charging.
- `remote-dispatch`: Translate validated Solis Remote Dispatch transactions into bounded, time-limited battery power intents independently of physical actuation.
- `battery-control`: Convert requested battery power to an achievable Victron command while respecting site constraints and measured energy flows.
- `control-safety`: Keep the local gateway subordinate to equipment protections, enforce a single controller and fail safely on communication or telemetry faults.
- `observability-validation`: Provide inspectable evidence, reproducible simulation and gated real-hardware commissioning without overstating third-party compatibility.

- `reference-implementation-conformance`: Use the pinned Node-RED flow as an isolated host-side behavioral oracle, with differential tests, golden vectors, explicit safety deviations and Multi RS adaptation. See the supplemental work package in its spec directory.

### Modified Capabilities

None. Greenfield project; no deployed baseline is asserted.

## Impact

Rust workspace and host-only reference test harness, local TCP endpoint, GX Modbus client, Linux service and ESP32-C6 firmware. Live control changes energy flows, so physical writes require an explicit site-specific commissioning gate. External references are research inputs, not evidence of certified support. No hardware configuration, repository, or actual implementation is changed by this proposal.
