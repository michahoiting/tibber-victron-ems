# Implementation plan

All tasks are initially unchecked. Implement in order; a blocked physical-control gate does not block simulation work. Do not mark a test as passed without its recorded result. Split into smaller OpenSpec changes if needed, retaining the requirements and traceability.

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
  - Pending applicable provider scope and operator approval. No real Bridge, pairing, capture, or physical writes in this pass. See [Bridge interoperability research](../../../docs/research/bridge-interoperability.md).
- [ ] 4.3 Compare captures to both reference projects; resolve identity, energy, SOC, battery-power and dispatch mappings or explicitly flag unknowns. Produce sanitized replay fixtures.
  - Compared both pinned references and documented unresolved fields. Community-observed request spans and synthetic replay are available. An authorized Bridge capture and its sanitized replay remain pending. See [Bridge interoperability research](../../../docs/research/bridge-interoperability.md).
- [x] 4.4 Determine dispatch enable, atomic commit, lease renewal, mode and function flag semantics; record evidence for each, or disable unsupported live features.
  - Unverified live dispatch features remain disabled. Synthetic checks verify an inactive signature/status, exact-pair test target storage only, rejected timer/mode/flag writes, and no effect on fake GX battery power. See [Bridge interoperability research](../../../docs/research/bridge-interoperability.md).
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

## 5A. Node-RED reference conformance (host-only)

Chapter 5 was completed by PR #7. Reuse its controller, simulated dispatch path and existing regression fixtures; this chapter adds independent reference comparison, not another controller implementation. Complete host-only comparisons before live commissioning; mock-only chapter 6 work may proceed independently. See [reference analysis](../../../docs/research/node-red-reference.md) and the reference-implementation-conformance delta spec.

- [ ] RIC-T01 Verify pinned flow/license retrieval and document isolation procedure (RIC-001, RIC-002).
- [ ] RIC-T02 Create headless Node-RED harness on Linux; mock physical I/O, persistence and clock; prove loopback isolation (RIC-003).
- [ ] RIC-T03 Extract golden vectors from reference behavior, separately labeled from captured and existing synthetic fixtures (RIC-005).
- [ ] RIC-T04 Compare FC03/04/06/16 identity, telemetry, exceptions and framing against Rust; report mismatches (RIC-004).
  - Compare [register 33067](../../../docs/research/node-red-reference.md#v22-comparison-case-for-register-33067) with FC03 and FC04 using V2.1 as the baseline and V2.2 as a supplementary case. Exercise the unset and configured ratings and record the Rust exception separately.
- [ ] RIC-T05 Compare dispatch storage, atomicity, enable, flags, lease and truthful status; add intentional-deviation regression tests using the existing chapter 5 state machine (RIC-006, RIC-008).
- [ ] RIC-T06 Compare existing chapter 5 feed-forward and PI trajectories with deterministic inputs and safe constraints; document differences, do not transplant tuning (RIC-007).
- [ ] RIC-T07 Verify Multi RS adapter assumptions and integrated MPPT counting in mock GX tests; coordinate with chapter 6.1/6.1a (RIC-009).
- [ ] RIC-T08 Run shared portable vectors on Linux and later ESP32-C6 as part of 7.3; document results and discrepancies. Target execution is not a prerequisite for Linux commissioning (RIC-010).
- [ ] RIC-T09 Review source attribution, evidence classifications, authorization and isolation; record reproducible commands/results and validate OpenSpec before archive (RIC-011, RIC-012).

## 6. Multi RS physical-control adapter and gated commissioning

- [x] 6.1 Implement candidate actuator against mock GX, including capability checks, readback, verified release contract and bounded writes; test failure at every transition.
  - Verified bounded acquisition, signed atomic FC16 writes, active updates, readback and native-mode release against the in-process GX. Fault injection covered uncertain writes, failed release and ownership conflicts. Foundation checks, the 18 focused-feature tests and strict OpenSpec validation passed. See the [mock actuator evidence](../../../docs/research/victron-upstream.md#task-61-mock-actuator).
- [x] 6.1a Implement periodic unchanged setpoint refresh and actual-response verification on mock GX; test lease expiry, lost AC connection, topology changes, no-write mode and missed refresh. Do not assume PowerGuard expiry equals ESS fallback.
  - Verified unchanged refresh against the mock GX with an independent dispatch deadline and separate measured-power feedback. Tests covered expiry, lost AC, topology changes, no-write mode, missed refresh and unconfirmed response or release. Foundation checks, the 33 mock-feature tests and strict OpenSpec validation passed. See the [mock refresh evidence](../../../docs/research/victron-upstream.md#task-61a-mock-refresh-and-response).
- [ ] 6.2 Record actual Multi RS variant, firmware, GX version, BMS, Unit IDs, wiring/measurement topology and approved site limits; complete the commissioning preflight checklist.
  - The [read-only preflight record](../../../docs/research/commissioning-preflight.md) captures the available inventory and hardware observations. The Multi RS variant and firmware are confirmed by the operator’s product screen. VRM planning values are recorded separately from the corroborated 25.0 A AC limit. CAN-bus BMS limits and module status were corroborated. The GX screens record AC input-only load configuration, DVCC with JK-BMS selected, a configured 56.8 V charging ceiling and alarm status at the time of observation. Repeated FC03 samples retained ambiguous permission zeros alongside BMS-reported discharge. The direct-source check was unavailable. The operator confirmed three-phase metering immediately downstream of the utility meter, the Multi RS and SolarEdge on L1, SolarEdge downstream of the meter, and unused Multi RS AC-out and PV trackers. The site limits are operator-approved. The operator confirmed each meter current transformer matches its physical phase and input and is mounted in the correct direction. The operator also confirmed correct installation of the battery pack. The operator’s VictronConnect screenshot records the Europe grid profile, LOM (compliant) on AC In 1 and locked settings. Validity of the direct BMS permission flags remains pending. Dynamic ESS is in Automatic mode, so exclusive control is unresolved.
  - The [direct JK-BMS app check](../../../docs/research/commissioning-preflight.md#direct-jk-bms-app-and-gx-follow-up) showed Charge ON and Discharge ON during light discharge. Subsequent read-only GX samples still returned ambiguous zeros on the dedicated Modbus permission registers.
  - The read-only AC PV power check is complete. The [daylight power balance](../../../docs/research/commissioning-preflight.md#daylight-power-balance) confirmed 143–147 W of SolarEdge AC PV on L1. The calculated household load was within 30 W of the GX report across six FC03 snapshots. The [yield cross-check](../../../docs/research/commissioning-preflight.md#solaredge-daily-yield-cross-check) recorded 30 Wh on the cumulative SolarEdge counter over about 15 minutes. The SolarEdge app confirms 3.77 kWh on 17 December, matching the electricity dashboard. A matching GX-derived daily yield remains pending.
- [ ] 6.3 Obtain explicit operator approval and applicable provider authorization for the intended test. Verify native control path, timeout, grid charging and release behavior in supervised restricted-power commissioning with competing controllers disabled. Stop if any prerequisite fails.
- [ ] 6.4 Verify BMS/SOC limits, import/export permissions, sign/scale, actual battery tracking and integrated MPPT behavior at bounded approved power; record results.
- [ ] 6.5 Test Bridge silence, GX disconnect, process crash, reboot, invalid telemetry and release failure; verify independent native fallback and no unapproved automatic re-arm.
- [ ] 6.6 Approve Linux live operation only after all hard gates pass; document runbook, rollback, monitoring and remaining unsupported features.

## 7. ESP32-C6 target

- [ ] 7.1 Run an ESP32-C6 build spike; pin compatible esp-hal/Embassy/network tooling and document target toolchain and flash layout.
- [ ] 7.2 Implement Wi-Fi and bounded async TCP adapters, monotonic clock, configuration storage and logging; verify on hardware without physical writes.
- [ ] 7.3 Run common protocol/control vectors on Linux and target; measure memory, stack, timing, reconnection and watchdog behavior.
- [ ] 7.4 Test brownout/reset, Wi-Fi loss, configuration corruption and power restoration; verify boot unarmed and safe device fallback.
- [ ] 7.5 Repeat live commissioning gates on ESP32-C6, with Linux disarmed; document cutover and tested rollback.

## 8. Acceptance and documentation

- [ ] 8.1 Maintain requirement-to-test traceability; record passed, failed, blocked and not-run cases, including all scenarios in the delta specs.
- [ ] 8.2 Publish verified register profiles, limitations, installation/runbook and source attribution. Do not claim official compatibility or Grid Rewards eligibility without independent confirmation.
- [ ] 8.3 Review Rust architecture, safety and dependency licenses; validate OpenSpec and archive only after implemented behavior matches the approved specs.

- [ ] 8.4 Review upstream provenance, generated output drift, capability coverage and AGENTS.md compliance; record unsupported functions and verify that no D-Bus-only feature is silently exposed over Modbus.
- [ ] 8.5 Research future PowerGuard and alternative D-Bus/MQTT strategies using official source and simulator only; record findings and open a separate change if warranted. No implementation or hardware enablement in this change.
