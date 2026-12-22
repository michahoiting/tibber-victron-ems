# Technical design

## Context

Two community projects provide complementary evidence: observed polling without a battery (`ha-fake-solis-probe`) and a Node-RED Victron/Solis implementation with Remote Dispatch (`victron-solis-modbus`, V2.1, commit e135991f908a). The latter is not a validated safety implementation. The gateway must support Multi RS rather than assume MultiPlus-II control registers. See `../../../docs/research/register-evidence.md` for the working evidence table (relative to this file's directory: `../../../docs/research/register-evidence.md`).

## Goals / Non-Goals

- One portable control core, independently testable without a GX or a Bridge.
- Deliver and commission the gateway on Linux. Keep the protocol and control core portable for potential future work.
- Commission one installed Multi RS Solar topology and one Bridge-verified Solis profile. Limit telemetry to what the selected profile, controller and diagnostics need.
- No cloud API emulation, reward claiming, spoofed physical certifications, BMS bypass, grid-code changes, or public Modbus service.
- Use native GX Modbus TCP for gateway I/O. Use pinned Node-RED evidence selectively for a concrete protocol ambiguity.

## Decisions

### D1 — Ports & Adapters

Use a Cargo workspace with dependency direction toward the domain. One inbound port per use case, meaningful methods rather than generic `execute()`, related traits implemented by one application service per domain area. Domain and protocol crates should be `#![no_std]` compatible; avoid allocation or bound it. Keep platform-specific async traits and transport types outside the domain. A shared application core uses explicit time and configuration; platform orchestration owns asynchronous scheduling.

```text
crates/
  domain/             # Power, SoC, validity, dispatch lease, controller, safety
  application/        # Inbound/outbound ports, state orchestration, DTOs
  protocol-modbus/    # MBAP/PDU codec, bounded stream framing
  protocol-solis/     # Profiles, register encode/decode, virtual register store
  victron-registers/  # no_std typed metadata, generated definitions and codecs
  adapter-victron/    # GX client, discovery, Multi RS telemetry/control profiles
  simulator/          # In-memory plant + fault injection (host tooling)
platforms/
  linux/              # Tokio runtime, sockets, config, logging, service/CLI
tools/
  victron-register-generator/ # host-only deterministic generator
vendor/victron/dbus_modbustcp/ # pinned input files, SOURCE.md and MIT license
```

Inbound use cases: `ReadTelemetry`, `ReadRegisters`, `WriteDispatchRegisters`, `UpdateTelemetry`, `TickControl`, `ArmControl`, `DisarmControl`, `ReadDiagnostics`. Outbound ports: `TelemetrySource`, `EssActuator`, `MonotonicClock`, `ConfigurationStore`, `DiagnosticSink`. The Modbus adapter cannot directly call a physical ESS write. A single control task owns dispatch state, actuator and safety gates. Avoid unbounded channels; prefer bounded requests with explicit error/backpressure.

Keep Rust simulation and replay as the verification path. The pinned Node-RED flow provides candidate behavior when a specific Bridge request needs investigation. See the [reference analysis](../../../docs/research/node-red-reference.md).

### D2 — Linux deployment

```text
Tibber Bridge (authorized local client)
          | Modbus TCP, gateway IP:502
 Linux gateway
  Solis server -> application/safety -> GX client
          | Modbus TCP, GX IP:502
 Cerbo GX / Venus OS -> VE.Can -> Multi RS Solar / BMS
```

Use a dedicated LAN endpoint and DHCP reservation or static IP. On Linux, use a narrowly scoped bind capability or controlled local port forwarding if port 502 is needed. Use port 1502 for local tests and preserve the native GX endpoint. Use Tokio, the Rust `log` facade and `env_logger` on stderr. Keep deadlines monotonic and use wall time for diagnostic timestamps. Keep configuration persistence separate from volatile arming and dispatch. Run the operational gateway on an available Linux host with supervised service startup and unarmed restart.

### D3 — Evidence-first protocol profiles

Maintain a machine-readable register registry with address, access, service/unit selector, width, byte/word order, scale, sign, valid range, unavailable encoding, model/firmware, source and verification state. The Tibber-facing profile is experimental. A candidate may be tested in simulation; unresolved safety semantics prevent physical use. FC03/04/06/16 are the initial scope; implement other function codes only if supported by capture or needed by a separately scoped interoperability requirement. Use PDU addresses explicitly; verify no one-based offset. Multiword writes committed transactionally, including timer/enable updates; for separate FC06 writes, stage words and require an independently verified commit rule, otherwise reject the operation for live control. No partial register state can issue an actuator command.

### D3a — Official register metadata and generator

Pin `attributes.csv`, `unitid2di.csv`, and `LICENSE.md` to the official Victron commit listed in the upstream research document. Vendor exact inputs with revision, hashes and license during implementation. Never download during ordinary builds. A host-only tool parses and validates all records, generates deterministic typed `no_std` constants for supported public mappings, and reports excluded reserved/internal rows and any unrecognized formats. The catalog retains original D-Bus paths, service, scale divisor, permissions, width and source revision; repeated paths at different addresses are legal aliases, not duplicates to collapse. Check address-span overlaps, malformed rows, nonzero finite scales (including legitimate fractional or negative factors), and explicit exclusions. Treat five C++-defined special mappings separately with evidence; do not silently decode them as regular CSV rows. Do not generate unrestricted actuator permissions from `W` metadata: writes still require the local allowlist and arming. Compile-time type distinctions plus runtime checks protect access. Regenerate in CI and fail on unreviewed output drift; update pins only by reviewed change with compatibility diff and regression tests. Use raw / CSV scale to decode, physical * scale to encode, checked rounding/ranges, signed two's complement, big-endian bytes and high-word-first multiword values. Do not silently clamp invalid commands.

### D4 — Normalize telemetry and select a Multi RS adapter

Internal signs: battery positive charging, grid positive import, PV and load nonnegative where appropriate. Use checked integer watts (i32/i64 intermediates), explicit SOC and voltage types, freshness and quality. In the reviewed Modbus implementation invalid D-Bus values can encode as zero; reserved registers can return 0xFFFF. Successful transport and a current poll timestamp do not prove source validity. Corroborate critical measurements using commissioned independent indicators or an approved validity strategy, otherwise refuse actuation. A zero BMS current limit must never authorize nonzero current. Use the GX as the authoritative source for the required grid, load and battery readings. Keep AC PV and DC PV distinct when used for dispatch or feedback. Use one authoritative measurement for each PV contribution. Add a time-bounded energy field only where the verified Bridge profile requires it, with its source, units and period documented.

Use GX system Unit ID 100 by default and discover or configure the other service-specific Unit IDs. Primary control candidate: `com.victronenergy.acsystem` registers 4921/4922–4923; alternative candidate: `com.victronenergy.multi` 4609/4610–4611. Choose one verified topology-specific control path, never write both indiscriminately. Verify whether the site requires manual mode configuration in VictronConnect; do not assume writing mode is supported just because it is listed in the register map. No automatic changes to unrelated settings. Verify setpoint meaning/sign, write atomicity, readback, grid charge restriction and release. Inverter-power D-Bus/MQTT control remains deferred because the required properties were not found in the examined Modbus CSV. `dbus-acsystem` v0.49 distributes the total AC setpoint equally across AC-connected units, with no division by the gateway. Its inverter setpoint is divided across all units; battery discharge setpoint distribution uses discharge capacity. AC-system mode and several settings are synchronized. A successful write may not reach a connected unit; verify readback and actual measured behavior. Revalidate topology and firmware before arming and fault on changes affecting the selected profile. First live scope is one commissioned Multi RS; multi-unit live operation requires separate commissioning and verified phase coverage. A capability record distinguishes metadata-present, runtime-readable, authorized/commissioned-write and unsupported/unverified states. A read probe alone never establishes writable support. D-Bus-only features (including PowerGuard and Dynamic ESS capability flag) cannot be inferred from Modbus. See `docs/research/victron-upstream.md` for exact sources and boundaries.

### D5 — Dispatch and safety state machines

Separate operator mode (`Observation`, `Simulation`, `Armed`, `FaultLatched`) from dispatch state (`Disabled`, `Ready`, `Active`, `Expired`, `Faulted`). Validated commands must carry a local monotonic deadline. Candidate Solis fields: 44100 enable, 44101 lease, 44105 mode, 44106–44107 target, 44108 flags, 44109 candidate min SOC. Only verified writes renew a lease; an enable without valid target does not activate. Bound lease by local maximum, never extend via reads. Unknown required fields cause fail-closed behavior. Watchdog runs independently from Modbus polling. On expiry, fault, operator stop or conflict, inhibit new physical dispatch, stop active refresh, invoke bounded release and report success or unconfirmed release. No automatic re-arm. For complete gateway crash, a verified GX/inverter-native timeout/fallback is a mandatory commissioning gate; software alone cannot guarantee recovery.

The portable dispatch service exposes separate write, status and watchdog tick operations. The simulator tests drive the watchdog from the simulation clock, including intervals with no client requests. Ticks are wrapping 32-bit monotonic milliseconds. The caller must supply successive samples less than half a counter period apart. Requested leases are capped locally below that interval, the deadline is exclusive, and a clock regression faults the active session. An expiry or fault removes the intent and emits a one-shot release requirement for a future controller.

The in-process synthetic adapter uses a configurable word order, scale, mode codes, flag patterns and renewal policy. Both target words and the other command fields must validate before the service commits an intent. It never joins partial words from separate requests. Those test values establish no Bridge protocol mapping. The storage-only loopback register bank and the closed-loop fixture are separate modes. The opt-in closed-loop fixture accepts an atomic synthetic write, checks its lease independently of traffic, and applies the controller’s grid setpoint to the simulated plant.

Control owner is local and exclusive: disable competing battery control from evcc, Victron DESS and other EMS before arming, while permitting read-only monitoring. Baseline mode, approved fallback and relevant native limits are recorded before actuation. Unarmed startup never writes. Treat unexpected settings changes as conflicts when observable; absence of observed conflict is not proof of exclusivity.

### D6 — Closed-loop control

Use a grid-setpoint controller for the verified Multi RS path. Initial feed-forward equation (loss-free): `grid_target = load - pv + battery_target`. Use measured battery power as feedback; add bounded PI correction with anti-windup, reset on state/target change, rate-limit actual issued setpoints including first transition. Clamp command to site and dynamic BMS/inverter limits, SOC bounds, export permission and grid import/export limits. Never treat 6000 VA as a safe 6000 W battery limit. Obtain installer-approved limits and validate BMS charge/discharge permissions and available dynamic limits. PV-only charging uses conservative surplus and actual grid-flow feedback; if it cannot be enforced, refuse the command. No feedback means no active fallback target.

The controller intersects the permitted operating range with the slew range around the previous issued setpoint or first verified grid measurement. An empty intersection suspends control and releases the actuator. In simulation this clears the battery target immediately. The active physical-write gate is volatile and requires explicit arming with commissioning evidence. An unexpected competing writer can latch a fault. Acknowledgment requires resolution and confirmed release, followed by separate arming.

Candidate timing (engineering defaults to verify, not vendor guarantees): telemetry poll 1 s, controller tick 1 s, normal setpoint write no faster than 5 s, critical telemetry max age 10 s, keepalive candidate 15 s, local dispatch lease cap candidate 300 s. Investigate actual native timeout and firmware write/persistence behavior before enabling keepalive. `ForcedItem` in upstream AC-system deliberately propagates unchanged setpoints; do not suppress required verified refreshes by equality-based deduplication. Use a monotonic refresh deadline, only while authorized, leased and healthy. PowerGuard's documented 20 s refresh / 60 s expiry applies to its limit paths only, not proof of ESS setpoint timeout. A limit expiring can remove a restriction; do not treat that as a safe battery-control fallback. The reference PI constants are not accepted as commissioned values; tune in simulation, then at supervised bounded power. All limits and timing are configurable with safe validation; unset site-specific power limits prohibit arming.

The task 6.1 mock actuator selects a typed Multi or AC-system path, verifies the native settings, stages the bounded setpoint atomically and confirms external mode. It checks the last settings before active updates or release. A lost acknowledgement blocks further active writes. Release closes the gate, checks ownership and confirms restoration of the mock's declared native mode. The `actuator-test-support` feature is used by tests. The deployed gateway uses the read-only GX client. The [transaction sequence](../../../docs/research/victron-upstream.md#task-61-mock-actuator) records the assumptions requiring hardware evidence.

Task 6.1a uses an explicit mock scheduler clock and the existing dispatch lease. It checks topology and measured grid and battery power independently of register readback. Expiry takes priority over a due refresh. A missed refresh or unconfirmed power response stops active writes and invokes checked release. The [mock refresh policy](../../../docs/research/victron-upstream.md#task-61a-mock-refresh-and-response) lists the evidence still required for live operation.

The Linux `gateway` command serves the EH1P candidate using FC03 telemetry from a configured native GX endpoint. The listener reuses the bounded Modbus TCP server and allows a private LAN bind only with a configured Bridge peer. Polling is independent of Bridge requests. A bounded poll replaces one cached snapshot, discards it on a mandatory poll failure and enforces the Solis freshness cutoff when a register is read. The DC PV total counts the Multi RS contribution once. An explicitly configured AC PV inverter contributes separate phase measurements to the Solis PV total. Missing required readings remain unavailable. Raw GX phase and PV zeros can contribute to the read-only totals. Ambiguous battery power and SoC values remain unavailable.

The same socket server and native ADU exchange are exercised in loopback with the synthetic Solis dispatch service and the feature-gated mock actuator. The fixture supplies independent topology, power response and control evidence. Its simulated clock advances without Bridge traffic and verifies release at the original lease deadline. The deployed gateway ships the read-only GX client with no operator path to arm the mock actuator.

### D7 — Diagnostics and tests

Local CLI/status output: mode, lease, requested/limited/applied/observed power, source validity, last error, release result, firmware/profile. Runtime logs use bounded Modbus metadata such as transaction, function, register address, exception and message length. Ordinary logs omit raw frames, register values and installation identifiers. For operator-authorized capture, the Linux CLI can log complete Modbus TCP ADUs on a dedicated TRACE target. Captures distinguish the Solis listener, simulated GX listener and read-only GX client and preserve wire bytes and connection metadata. No public admin endpoint. Modbus TCP lacks native authentication: restrict inbound clients by local network/firewall and configured peer allowlist, and require separate operator arming. Separate debug fixtures from production data. Test fake clock, replay captures, property tests for framing and codecs, simulator fault injection, hardware-in-the-loop, reconnect and restart. Verify the portable core in CI and record the results of supervised hardware tests.

## Risks / Trade-offs

- Community protocol map is incomplete or contradictory → provenance, per-firmware fixtures, no assumption of full vendor compatibility.
- Reference flow timer expires without stopping control and OFF writes a setpoint → independent watchdog and true unarmed mode; never copy those paths.
- Native GX timeout may vary → measured device-side fallback is a hard gate, not a claimed 60-second guarantee.
- PV aggregation and AC/DC losses may distort control → explicit coverage, no double count, feedback validation and conservative margins.
- Multiple writers or control loops can conflict → single control owner, manual preflight and conflict monitoring.
- Linux host suspend or restart → boot unarmed, verified native fallback, operational availability checks.
- Unsupported provider integration or market participation → obtain applicable permissions; no Grid Rewards claims or automatic enrollment.

## Migration Plan

1. Reuse the Linux simulator, fake Bridge client and read-only GX observation for development.
2. With applicable authorization, capture only the intended Bridge profile against an isolated endpoint. Replay the required reads and dispatch writes before advertising live capability.
3. Integrate the Linux GX control path. Verify the approved per-phase current and battery envelope, response, exclusive ownership and guarded release against mock endpoints.
4. With separate authorization and completed safety prerequisites, run supervised bounded charge and discharge on the target installation. Confirm operator stop, lost communication, process failure and device-side fallback. Document returning control to the approved native ESS policy.

## Open Questions

Verify the Bridge profile and required wire behavior, the commissioned GX setpoint and release path, and the validity of the battery permission and per-phase current data. Provider scope and supervised write approval remain required for the corresponding tests. See the [commissioning checklist](../../../docs/research/commissioning-checklist.md) and [register evidence](../../../docs/research/register-evidence.md).

## Deferred work

Consider an ESP32-C6 port in a separate reviewed change. Historical PV yield reconciliation and the full Node-RED comparison harness are deferred. The delivery can use a focused reference vector if an observed Bridge request or a safety regression needs it.
