# Bootstrap Tibber Battery EMS

## Why

Tibber Bridge does not have confirmed official support for the target Victron Multi RS Solar installation. A local, testable gateway can investigate Solis protocol interoperability and translate authorized dispatch requests to Victron without surrendering site safety or relying on a prototype's undocumented behavior.

## What Changes

- Deliver one local Rust gateway on Linux. It exposes the Solis battery-inverter Modbus TCP interface to Tibber Bridge and connects to the installed Cerbo GX and Multi RS Solar 48/6000 through native GX Modbus TCP.
- Implement the identity, telemetry and Remote Dispatch behavior required by the verified Bridge profile. Keep the existing simulator, replay fixtures, pinned register metadata and CLI diagnostics to support verification.
- Enforce the approved site and BMS limits, verify the actual battery response and confirm safe release and native fallback. Keep physical control gated on local arming, exclusive ownership and commissioning evidence.
- Defer the ESP32-C6 port, the full Node-RED comparison harness, daily-yield reconciliation and alternative control interfaces. A specific energy field enters this delivery only if verified Bridge requests require it. Broader compatibility, Grid Rewards and dashboard or reporting features are outside this delivery.

## Capabilities

### New Capabilities

- `gateway-platform`: Provide the local Linux gateway with portable protocol and control logic.
- `modbus-transport`: Exchange correctly framed Modbus TCP requests and responses with the Tibber-facing endpoint and the Victron GX client.
- `solis-compatibility`: Provide a versioned experimental Solis-compatible interface with traceable register mappings and measured Tibber Bridge interoperability.
- `victron-register-database`: Generate reproducible portable register definitions from pinned upstream sources with explicit exceptions, access rules and regression tests.
- `victron-multi-rs`: Read Victron GX telemetry and provide an explicitly commissioned Multi RS Solar 48/6000 control adapter, with the telemetry needed by the selected Bridge profile and controller.
- `remote-dispatch`: Translate validated Solis Remote Dispatch transactions into bounded, time-limited battery power intents independently of physical actuation.
- `battery-control`: Convert requested battery power to an achievable Victron command while respecting site constraints and measured energy flows.
- `control-safety`: Keep the local gateway subordinate to equipment protections, enforce a single controller and fail safely on communication or telemetry faults.
- `observability-validation`: Provide inspectable evidence, reproducible simulation and gated real-hardware commissioning without overstating third-party compatibility.

### Modified Capabilities

None. Greenfield project; no deployed baseline is asserted.

## Impact

The delivery uses the existing Rust workspace, local Solis TCP endpoint, native GX Modbus client and Linux service. Release evidence covers the selected Bridge profile, one installed GX/Multi RS topology, the approved operating envelope and supervised fault/release tests. Reference projects supply protocol clues, while acceptance uses observed traffic and measured device behavior.
