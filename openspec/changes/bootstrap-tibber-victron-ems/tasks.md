# Implementation plan

Deliver one Linux Rust gateway between Tibber Bridge and the installed Victron GX/Multi RS, using the Solis battery-inverter Modbus TCP interface on the Bridge side and native Modbus TCP on the GX side. The release requires an authorized Bridge read and dispatch sequence, bounded battery charge and discharge on the target installation, and verified release and native fallback. Keep each active task tied to that interface, safe operation or the Linux installation. Record test evidence before checking off a task.

## 1. Foundation and research

- [x] 1.1 Initialize Cargo workspace, establish dependency boundaries and coding conventions; verify `cargo check --workspace` on Linux.
  - Verified on Linux with `cargo fmt --all -- --check`, `cargo check --workspace --locked --offline`, `cargo clippy --workspace --all-targets --locked --offline -- -D warnings`, and `cargo test --workspace --locked --offline` (5 passed). The portable domain also passed `cargo check -p tibber-victron-ems-domain --target riscv32imac-unknown-none-elf --locked --offline`.
- [x] 1.2 Add machine-readable register registry with provenance, validity and profile fields; validate schema and compare against `docs/research/register-evidence.md`.
- [x] 1.3 Pin reference source revisions and applicable licenses; record unresolved Solis definitions and firmware assumptions; review every initial register entry.
- [x] 1.4 Create site configuration schema, explicit modes and physical-write gate defaulting to disabled; test invalid configs and restart behavior.
- [x] 1.5 Add CI for formatting, clippy, unit tests and portable core compile; verify local reproducibility.
- [x] 1.6 Vendor exact pinned Victron CSVs and MIT notice; record Git revision and SHA-256 hashes, and verify offline input integrity.
- [x] 1.7 Implement host register generator and no_std victron-registers crate; validate eight columns, widths, aliases, overlaps, scaling, reserved/internal exclusion and explicit C++ exceptions; test deterministic output and drift check.
- [x] 1.8 Implement typed register access and checked encoding/decoding; test sign, fractional/negative scale, boundaries, permissions, and no_std compilation. Review generated definitions against upstream fixtures.
  - Chapter 1 verification passed locally with `bash scripts/check-foundation.sh` (snapshot hashes, 40 Solis candidates and 51 reviewed Victron mappings, generated output, formatting, Clippy, 17 tests, workspace check and bare-metal RISC-V compile) and `openspec validate bootstrap-tibber-victron-ems --strict`. Simulated configuration and static source checks only. Physical compatibility and commissioning remain unverified.

## 2. Modbus and simulator on Linux

- [x] 2.1 Implement bounded MBAP/PDU codec and TCP stream parser; test fragmentation, coalescing, invalid lengths and transaction IDs.
- [x] 2.2 Implement FC03/04/06/16 and register access rules; test exceptions, protected fields, transaction atomicity and maximum quantities.
- [x] 2.3 Implement shared signed/unsigned register codecs; test boundary values, sign extension, word order and scaling.
- [x] 2.4 Implement fake GX/plant with SOC, load, PV, battery limits, losses and communication faults; verify deterministic scenarios.
- [x] 2.5 Implement Linux TCP server, configuration and CLI diagnostics; verify concurrent bounded clients on a configurable local port.
- [x] 2.6 Implement Solis simulation profile and candidate mapping with unavailable-value policy; replay observed read sequences and compare register fixtures.
  - Chapter 2 verification passed locally with `bash scripts/check-foundation.sh` (32 tests, fixture coverage for 18 observed read spans and portable protocol compilation) and `openspec validate bootstrap-tibber-victron-ems --strict`. A CLI smoke test opened both loopback listeners and verified an identity read and a fake GX battery-power read. No physical hardware was contacted.

## 3. Multi RS telemetry (read-only)

- [x] 3.1 Implement GX client with deadlines, validated responses and backoff; test wrong transaction IDs, exceptions, lost responses and reconnect.
- [x] 3.2 Implement configured/discovered Unit ID selection and read-only capability probe; validate on fake GX and then actual GX with operator authorization.
- [x] 3.3 Implement system telemetry and quality timestamps; compare battery power, SoC, grid and load with Victron reference displays.
  - Implementation and simulator checks passed. FC03 readings and the operator's Victron display agreed on discharge, per-phase grid directions, near-zero net exchange and approximate SoC and load. The samples were a few minutes apart.
- [x] 3.4 Implement Multi RS integrated MPPT totals, tracker metrics and daily energy; test scale, reset behavior and no double count.
- [x] 3.5 Add stale, missing, invalid and inconsistent sample handling; fault-injection tests must prove that missing data cannot enable control, including ambiguous successful zero responses.
- [x] 3.6 Implement Unit ID translation with direct-match precedence and discovered service identity; verify mapping 100→0 and 225→512, wrong service, missing service and collisions.
- [x] 3.7 Implement firmware/topology capability record and read-only detection; compare `multi` and `acsystem` paths against pinned CSV; test D-Bus-only features stay unsupported over Modbus.
  - Chapter 3 verification passed locally with `bash scripts/check-foundation.sh` (43 tests, source checks and portable core compile), `openspec validate bootstrap-tibber-victron-ems --strict` and an observation CLI check against the fake GX. The real GX system and Multi RS responded to the authorized FC03 reads. No write request was sent.
- [x] 3.8 Read and validate actual BMS voltage, charge/discharge current limits and available alarms/permissions from commissioned battery service; test zero and unavailable limits, conservative power conversion and source disagreement.
  - The operator's service inventory and battery monitor identified the active BMS. FC03 confirmed voltage, SoC and directional current limits. Zero-valued permissions and alarms remain ambiguous and cannot authorize actuation. Decoder and ceiling fixtures passed. Physical commissioning remains separate.

## 4. Bridge interoperability research (no physical writes)

- [x] 4.1 Verify applicable Tibber permissions and terms before any real Bridge/account integration; record scope of authorized testing or keep work in local simulation.
  - Reviewed the public Dutch app and VPP terms and the supported Solis setup. Emulator testing scope is unconfirmed. Local simulation is the selected path. See [Bridge interoperability research](../../../docs/research/bridge-interoperability.md).
- [ ] 4.2 If authorized, connect Bridge only to an isolated simulator; capture identification, FC03/04 reads, FC06/16 writes and timing with Wireshark or equivalent. Record firmware and selected profile.
  - The opt-in isolated S6-EH1P simulation endpoint was tested with local clients. The allowed source read model code 2030, the other source was disconnected and writes were rejected by default. Opt-in raw frame logging passed local checks for a fragmented FC04 request, a rejected FC06 write, and FC03 on the simulated GX listener and observer. The operator approved packet logging. The real Bridge test awaits applicable provider scope and approval for that test. See [Bridge interoperability research](../../../docs/research/bridge-interoperability.md).
- [ ] 4.3 Resolve the identity, telemetry and dispatch fields required by the captured Bridge profile, including energy fields only when required. Reuse reference evidence for specific ambiguities and verify sanitized replay fixtures.
  - Compared both pinned references and documented unresolved fields. Community-observed request spans and synthetic replay are available. An authorized Bridge capture and its sanitized replay remain pending. See [Bridge interoperability research](../../../docs/research/bridge-interoperability.md).
- [x] 4.4 Determine dispatch enable, atomic commit, lease renewal, mode and function flag semantics; record evidence for each, or disable unsupported live features.
  - Unverified live dispatch features remain disabled. Synthetic checks verify an inactive signature/status, exact-pair test target storage only, rejected timer/mode/flag writes, and no effect on simulated GX battery power. See [Bridge interoperability research](../../../docs/research/bridge-interoperability.md).
- [ ] 4.5 Test profile compatibility and truthful status using replay; do not treat successful discovery as proof of control or reward eligibility.
  - Local replay checks both profiles, both test-register settings, and truthful status. A measured Bridge replay still awaits authorized capture. See [Bridge interoperability research](../../../docs/research/bridge-interoperability.md).

## 5. Portable dispatch and battery controller

- [x] 5.1 Implement explicit dispatch state machine and atomic command staging; verify partial writes, unsupported flags, invalid targets and mode transitions.
  - Verified the synthetic adapter with configurable word order, scaling, modes and flags. Incomplete or invalid transactions preserve the last accepted intent and deadline.
- [x] 5.2 Implement monotonic command lease and independent watchdog; verify expiry with no traffic and read-only traffic, renewals, restart and wraparound.
  - Verified scheduled fake-clock ticks with no traffic and read-only traffic, allowed renewals, restart, exact deadlines, wraparound and clock faults. The portable service emits a release notification and has no actuator. `bash scripts/check-foundation.sh` (57 tests and portable build) and strict OpenSpec validation passed.
- [x] 5.3 Implement power-balance feed-forward and bounded PI feedback; verify charge/discharge examples and simulated disturbances, anti-windup and actual-output slew limits.
  - Verified the three signed power-balance examples, bounded PI and anti-windup, first-command and changed-target slew, and tracking after a simulated load/PV change.
- [x] 5.4 Implement dynamic BMS/inverter/site constraints, SoC limits, export restrictions and PV-only charging; test saturation, wrong signs, invalid limits and changing surplus.
  - Verified site grid limits, BMS denial and derating, inverter ceilings, SOC stops, stale and wrong-sign feedback, and loss of PV surplus during charging.
- [x] 5.5 Implement operator arm/disarm, exclusive control and fault latch; test zero physical writes while unarmed, no automatic re-arm and conflict handling.
  - A mock active writer verified zero calls in unarmed, simulation and faulted states. Conflicting ownership blocks arming, and a writer conflict latches until resolved and acknowledged with confirmed release. A separate explicit arm is required. Native conflict detection and device release are covered by Chapter 6.
- [x] 5.6 Integrate simulator end-to-end from Modbus dispatch to plant response; run regression and long-running fault tests.
  - Verified atomic Modbus dispatch and read-only fake GX response, then idle expiry in a loopback TCP smoke test (712 W to 0 W). Deterministic 24-hour runs covered timeout, disconnect and unavailable telemetry with no restart after recovery. Foundation checks (68 tests and portable build) and strict OpenSpec validation passed. Physical GX writes were not run.

## 6. Multi RS physical-control adapter and gated commissioning

- [x] 6.1 Implement candidate actuator against mock GX, including capability checks, readback, verified release contract and bounded writes; test failure at every transition.
  - Verified bounded acquisition, signed atomic FC16 writes, active updates, readback and native-mode release against the in-process GX. Fault injection covered uncertain writes, failed release and ownership conflicts. Foundation checks, the 18 focused-feature tests and strict OpenSpec validation passed. See the [mock actuator evidence](../../../docs/research/victron-upstream.md#task-61-mock-actuator).
- [x] 6.1a Implement periodic unchanged setpoint refresh and actual-response verification on mock GX; test lease expiry, lost AC connection, topology changes, no-write mode and missed refresh. Do not assume PowerGuard expiry equals ESS fallback.
  - Verified unchanged refresh against the mock GX with an independent dispatch deadline and separate measured-power feedback. Tests covered expiry, lost AC, topology changes, no-write mode, missed refresh and unconfirmed response or release. Foundation checks, the 33 mock-feature tests and strict OpenSpec validation passed. See the [mock refresh evidence](../../../docs/research/victron-upstream.md#task-61a-mock-refresh-and-response).
- [x] 6.1b Wire the Linux Solis endpoint, dispatch service and native GX Modbus client for the selected profile. Verify the full path with fake Bridge and GX endpoints from readback through lease expiry and release, including startup with the write gate closed.
  - The Linux gateway served measured fixture telemetry and rejected FC06 and FC16 at startup. The loopback dispatch test reused the synthetic Bridge decoder, controller and mock actuator over TCP. It verified settings readback, independently injected battery response, unchanged refresh and confirmed native-mode release at the original deadline while the fake Bridge was silent. The normal binary sent only FC03 to the fake GX. Foundation checks, strict OpenSpec validation and a CLI smoke test with both frame log directions passed. Real-device control requires commissioning.
- [ ] 6.1c Apply the approved 25 A per-phase import and export ceilings to battery dispatch using verified current telemetry. Test asymmetric L1/L2/L3 loads, an exceeded ceiling and unavailable or stale phase current. Verify the controller limits dispatch or releases safely when a command cannot stay within the envelope.
- [ ] 6.2 Record actual Multi RS variant, firmware, GX version, BMS, Unit IDs, wiring/measurement topology and approved site limits; complete the commissioning preflight checklist.
  - The [read-only preflight record](../../../docs/research/commissioning-preflight.md) captures the available inventory and hardware observations. The Multi RS variant and firmware are confirmed by the operator’s product screen. VRM planning values are recorded separately from the corroborated 25.0 A AC limit. CAN-bus BMS limits and module status were corroborated. The GX screens record AC input-only load configuration, DVCC with JK-BMS selected, a configured 56.8 V charging ceiling and alarm status at the time of observation. Repeated FC03 samples retained ambiguous permission zeros alongside BMS-reported discharge. The direct-source check was unavailable. The operator confirmed three-phase metering immediately downstream of the utility meter, the Multi RS and SolarEdge on L1, SolarEdge downstream of the meter, and unused Multi RS AC-out and PV trackers. The site limits are operator-approved. The operator confirmed each meter current transformer matches its physical phase and input and is mounted in the correct direction. The operator also confirmed correct installation of the battery pack. The operator’s VictronConnect screenshot records the Europe grid profile, LOM (compliant) on AC In 1 and locked settings. Validity of the direct BMS permission flags remains pending. Dynamic ESS is in Automatic mode, so exclusive control is unresolved.
  - The [direct JK-BMS app check](../../../docs/research/commissioning-preflight.md#direct-jk-bms-app-and-gx-follow-up) showed Charge ON and Discharge ON during light discharge. Subsequent read-only GX samples still returned ambiguous zeros on the dedicated Modbus permission registers.
  - The read-only AC PV power check is complete. The [daylight power balance](../../../docs/research/commissioning-preflight.md#daylight-power-balance) confirmed 143–147 W of SolarEdge AC PV on L1. The calculated household load was within 30 W of the GX report across six FC03 snapshots. The [yield cross-check](../../../docs/research/commissioning-preflight.md#solaredge-daily-yield-cross-check) recorded 30 Wh on the cumulative SolarEdge counter over about 15 minutes. The SolarEdge app confirms 3.77 kWh on 17 December, matching the electricity dashboard. A matching GX-derived daily yield remains pending.
- [ ] 6.3 Obtain explicit operator approval and applicable provider authorization for the intended test. Verify native control path, timeout, grid charging and release behavior in supervised restricted-power commissioning with competing controllers disabled. Stop if any prerequisite fails.
- [ ] 6.4 Verify BMS/SOC limits, import/export permissions, sign/scale, actual battery tracking and required PV power feedback at bounded approved power. Record measured results and compare them against the approved limits.
- [ ] 6.5 Test Bridge silence, GX disconnect, process crash, reboot, invalid telemetry and release failure; verify independent native fallback and no unapproved automatic re-arm.
- [ ] 6.6 Approve Linux live operation only after all hard gates pass; document runbook, rollback, monitoring and remaining unsupported features.

## 8. Acceptance and documentation

- [ ] 8.1 Maintain requirement-to-test traceability; record the results and blockers for the active Linux gateway requirements.
- [ ] 8.2 Publish the verified Bridge profile, limitations, Linux installation and rollback instructions, and source attribution. Do not claim official compatibility or Grid Rewards eligibility without independent confirmation.
- [ ] 8.3 Review Rust architecture, safety and dependency licenses; validate OpenSpec and archive only after implemented behavior matches the approved specs.

- [ ] 8.4 Review upstream provenance, generated output drift, capability coverage and AGENTS.md compliance; record unsupported functions and verify that no D-Bus-only feature is silently exposed over Modbus.

## Deferred work

- ESP32-C6 can be proposed as a separate port after the Linux gateway is delivered.
- The full Node-RED comparison harness is outside the active plan. Keep the pinned source and v2.2 register 33067 case as research evidence for a specific observed protocol problem.
- Historical SolarEdge/VRM yield reconciliation, extra telemetry and dashboards are outside the delivery. Include an energy field only if the verified Bridge profile requires it.
- PowerGuard, alternate inverter or battery actuation, and alternative D-Bus/MQTT transports require a separate reviewed change.
