# Victron upstream research — v0.2

Static source review; not a certification of the installed GX or inverter. Use these pins as implementation inputs, and record actual deployed versions separately. The source files and offline checksums are in the [vendored snapshot](../../vendor/victron/dbus_modbustcp/SOURCE.md).

## Source manifest

| Repository | Revision | License | Purpose |
|---|---|---|---|
| [dbus_modbustcp](https://github.com/victronenergy/dbus_modbustcp/tree/205bf75ecfc4e6263a3d36db5b5c1ee19f38f74d) | `205bf75ecfc4e6263a3d36db5b5c1ee19f38f74d` | MIT, Victron Energy BV 2014 | Official wire metadata and server behavior |
| [dbus-acsystem](https://github.com/victronenergy/dbus-acsystem/tree/d6db5161eb5734796a49f24df00629dbf66ca30b) | `d6db5161eb5734796a49f24df00629dbf66ca30b` (v0.49) | MIT, Victron Energy BV 2024 | Multi RS/HS19 aggregation and control |
| [libpowerguard](https://github.com/victronenergy/libpowerguard) | Not independently reviewed or pinned | Verify before reuse | Future research only |
| [aiovelib](https://github.com/victronenergy/aiovelib) | Not independently reviewed or pinned | Verify before reuse | D-Bus test infrastructure reference |

Input files at the first pin: [attributes.csv](https://raw.githubusercontent.com/victronenergy/dbus_modbustcp/205bf75ecfc4e6263a3d36db5b5c1ee19f38f74d/attributes.csv) (Git blob `50de642a6e989b22cf30586b352251a92670ecbb`, not SHA-256), [unitid2di.csv](https://github.com/victronenergy/dbus_modbustcp/blob/205bf75ecfc4e6263a3d36db5b5c1ee19f38f74d/unitid2di.csv), [LICENSE.md](https://github.com/victronenergy/dbus_modbustcp/blob/205bf75ecfc4e6263a3d36db5b5c1ee19f38f74d/LICENSE.md). Preserve original copyright and MIT notices when redistributing sources or substantial derived code. The snapshot records SHA-256 for each acquired file. The upstream XLSX is a human-readable cross-check, not the primary generator input.

## Register metadata and codec evidence

The reviewed CSV has 1,016 nonempty records, including 55 reserved rows and 159 marked W; records are not individual words. Eight fields: service, D-Bus path, D-Bus type, unit/description, decimal PDU start address, wire type, scale divisor, access. Public numeric types in this snapshot include int16/uint16/int32/uint32; strings and reserved ranges carry lengths; internal markers must be handled explicitly. Repeated paths may have different addresses/scales. The pinned importer treats a blank scale as zero, and its mapping constructor substitutes 1. Generation records this default for the six reviewed blanks at 71, 72, 2609, 3804, 3810 and 3903. Unexpected blanks and explicit zero or non-finite scales fail validation. In the Unit ID file the first two columns identify the mapping; any commas in the trailing remark are retained without changing those identifiers. Review [mappings.cpp](https://github.com/victronenergy/dbus_modbustcp/blob/205bf75ecfc4e6263a3d36db5b5c1ee19f38f74d/mappings.cpp) for parser, width, access, scaling, and conversions. Decode raw/scale; encode physical×scale; signed two's complement, bytes big endian, high word first. The client should reject unsafe overflows rather than copy every server coercion.

The C++ server inserts these special mappings independently of ordinary CSV imports. Explicitly classify them; none is required for battery control without separate evidence.

| Address | Behavior |
|---|---|
| 777 | Computed solar charger PV current, signed 16-bit, scale 10; power divided by voltage |
| 830–833 | System date/time U64 |
| 834–835 | System firmware U32, special conversion |
| 3214 | Genset error summary |
| 5202 | DC genset error summary |

Unit ID lookup first attempts the service type and direct device instance, then the translation table if absent/disconnected. Examples: 100→0, 225→512, 223→277, 224→278, 227→276. Never truncate Device Instance to a byte. Use actual service identity, not just numerical address. [backend.cpp](https://github.com/victronenergy/dbus_modbustcp/blob/205bf75ecfc4e6263a3d36db5b5c1ee19f38f74d/backend.cpp) handles FC03, FC04, FC06, FC16; illegal function 0x01, invalid address/permission 0x02, invalid quantity 0x03, unavailable service 0x0A. Other firmware may differ. The examined mappings.cpp returns zero for invalid QVariant data and 0xFFFF for reserved words. Do not universally interpret 0xFFFF as invalid signed data (-1 is a legitimate signed value). A fresh poll timestamp is not evidence that the underlying measurement is valid or fresh. Validate on site.

Read-only test vector (hypothetical response): request `00 01 00 00 00 06 64 03 03 4A 00 01` reads system Unit ID 100 register 842; response `00 01 00 00 00 05 64 03 02 FA 24` decodes to -1500 W. No hardware capture implied.

## AC-system behavior

Sources: [AGENTS.md](https://github.com/victronenergy/dbus-acsystem/blob/d6db5161eb5734796a49f24df00629dbf66ca30b/AGENTS.md), [README](https://github.com/victronenergy/dbus-acsystem/blob/d6db5161eb5734796a49f24df00629dbf66ca30b/README.md), [dbus-acsystem.py](https://github.com/victronenergy/dbus-acsystem/blob/d6db5161eb5734796a49f24df00629dbf66ca30b/dbus-acsystem.py), [rsservice.py](https://github.com/victronenergy/dbus-acsystem/blob/d6db5161eb5734796a49f24df00629dbf66ca30b/rsservice.py). Service monitors multi (Multi RS/HS19, not Inverter RS); groups by N2kSystemInstance; aggregates every second, synchronizes settings and publishes one AC-system leader per group. AC setpoint is divided among AC-connected units, not blindly by phase count; no connected unit can mean an accepted call without actuation. Inverter power is divided across all units, discharge setpoint proportionally by discharge capacity. The gateway must not duplicate distribution. `ForcedItem` propagates repeated unchanged setpoints and selected controls; preserve commissioned refresh behavior. Multi RS Dynamic ESS support check in v0.49 uses product IDs 0xA440–0xA47F and firmware >=0x11713 (all units must meet their applicable threshold). This is a Dynamic ESS capability check, not a general external-control minimum firmware. The capability path has no mapping in the reviewed CSV.

| D-Bus path | multi register | acsystem register |
|---|---|---|
| /Settings/Ess/Mode | 4609 | 4921 |
| /Ess/AcPowerSetpoint | 4610–4611 | 4922–4923 |
| /Ess/DisableFeedIn | 4612 | 4924 |
| /Ess/DisableCharge | 4613 | Not mapped |
| /Settings/Ess/MinimumSocLimit | 4614 | Not mapped |
| /Ess/Sustain | 4615 | Not mapped |
| /Ess/ActiveSocLimit | Not mapped | 4925 |
| /Ess/DisableDischarge | Not mapped | Not mapped |
| /Ess/UseInverterPowerSetpoint | Not mapped | Not mapped |
| /Ess/InverterPowerSetpoint | Not mapped | Not mapped |
| /Ess/BatteryDischargeSetpoint | Not mapped | Not mapped |
| /Ess/BatteryDischargeCapacity | Not mapped | Not mapped |
| /Capabilities/HasDynamicEssSupport | Not mapped | Not mapped |
| /Ess/AcPowerConsumeLimit, /Ess/AcPowerFeedInLimit, /PowerGuard/* | Not mapped | Not mapped |

All rows refer to the specific pinned CSV. D-Bus existence is not Modbus accessibility. No proposed MQTT or D-Bus adapter in initial scope. Inverter conversion power differs from actual battery power with integrated MPPT; BatteryDischargeSetpoint units/semantics and firmware support need further research. AC setpoint is the initial candidate; select actual mode, Unit ID, verified feedback, release and fallback in commissioning. DisableCharge is not proven equivalent to grid-charge prohibition while retaining PV charging.

## PowerGuard — research only

In v0.49, directions Consumption and Production are published only when all units expose the corresponding limit path and phase count is known. Limits at the metering point are sent in full to every unit, not split. Current limits convert to power using the most restrictive phase (nominal 230 V fallback in the upstream algorithm); use the most restrictive power/current limit. Upstream refreshes active limits every 20 seconds; units invalidate these limit paths after 60 seconds without renewal. These statements apply to PowerGuard, not arbitrary AC setpoints. Invalidation removes a limit and is not intrinsically a safe fallback. Candidate relationship to Solis 44102–44104 remains unverified. No fabricated Modbus addresses or live PowerGuard operations in v0.2.

## Validation and tests

The upstream `test/mapping_test.h`, CSV overlap/gap/column validation, `test/sim/`, and AC-system `tests/test_acsystem.py` / `tests/test_powerguard.py` offer fixture ideas. The latter cover leader creation, topology, energy-meter support, direction availability, limit propagation and refresh. Source/tests were read, not executed. Build independent Linux fixtures with explicit source validity and fake monotonic time; do not claim installed firmware behavior based solely on source. Live actuation remains blocked pending all commissioning requirements.

## Task 6.1 mock actuator

The portable `actuator-test-support` feature builds the candidate actuator and its request/reply port. Task 6.1 exercised the port with an in-process test fixture. Task 6.1b also exercises it over loopback TCP in the Linux test suite. The Linux CLI uses the read-only GX client.

The contract binds the selected service and Unit ID to unambiguous inventory, supplied firmware and topology evidence, observed readability, and the typed writable mappings for ESS mode and AC setpoint. The gate must be explicitly armed. Every active target is checked against the tighter of the contract and startup site import/export limits before any exchange. Sign translation is an explicit contract input. The AC-system path passes the aggregate setpoint through as one value.

| Transition | Mock transaction sequence |
|---|---|
| Acquire | Read native mode and setpoint in one FC03 request. Preload the bounded signed setpoint in one FC16 request and confirm both settings. Set external mode with FC06 and confirm both settings again. |
| Apply | Compare the current pair with the last confirmed pair. Issue one FC16 request and verify the resulting mode and target. |
| Release | Close active write authorization first. Compare the current pair against the last confirmed pair or either possible result of the one uncertain write. If external mode is still attributable to the session, restore the selected native mode with FC06 and verify the pair. If the matching pair is already native, release needs no write. |

The simulated start mode is also the release mode. The stale staged setpoint remains in the mock register after release. The fixture treats the native mode as the handoff of authority. Failure after a potential write requires a fresh checked release. Unrecognized settings halt writes and preserve the competing settings. Failed release leaves the session unconfirmed, with no blind retry or automatic reacquisition. Dropping an active or uncertain session latches the gate without sending anything.

The register pair is an ownership check under the single-writer assumption. The read and subsequent write are separate transactions, so the pair cannot establish exclusivity or detect a competing writer that leaves identical values. A successful response and matching register values establish mock register state only. Installed firmware write semantics, zero-value validity, the effect of preloading in native mode, sign and scale, native behavior with a staged setpoint, actual power response and independent device fallback remain unverified. The mock sequence establishes no hardware timeout.

### Verification

- `cargo test -p tibber-victron-ems-adapter-victron --features mock-actuator --locked --offline` passed. The 18 tests include ten actuator tests covering the ACT-001–025 scenarios using a deterministic in-memory GX and the real Modbus codec.
- `bash scripts/check-foundation.sh` passed, including 68 default workspace tests, focused mock-feature tests and lint, registry and generator checks, and portable RISC-V compilation with the mock feature enabled.
- `openspec validate bootstrap-tibber-victron-ems --strict` passed.
- Physical GX write testing, observed power response and native fallback verification were outside this test run.

## Task 6.1a mock refresh and response

The feature-gated mock session drives the task 6.1 actuator with explicit monotonic scheduler ticks. Start requires an armed gate, a live intent from the existing dispatch service, a fresh controller plan for that intent, and fresh response samples for the expected AC topology. The fixture supplies the connected unit count, phase mask and membership revision. A substitution with the same unit count changes the revision.

Each tick reevaluates the dispatch lease and control evidence before any active write. A settled setpoint is refreshed with another FC16 transaction even when the value is unchanged. The refresh can run through the configured scheduling grace window. A tick after that window starts checked release without a catch-up write. An earlier or coincident lease expiry takes priority. Refresh advances its own schedule and leaves the dispatch deadline intact. Changed targets honor the configured minimum update interval. A plan that changes earlier requires release, since the current plan no longer authorizes the previous output.

The mock supplies signed grid and battery power independently of register acknowledgements and readback. Command verification requires fresh post-write measurements inside the configured settling window and separate grid and battery tolerances. An unchanged refresh preserves response verification. Changes made while awaiting confirmation keep the earliest outstanding response deadline. Missing or ambiguous feedback, AC loss, a topology change or a failed response check inhibits further active writes. Release reuses the ownership and readback checks from task 6.1 and reports an unconfirmed outcome if those checks fail.

The task 6.1a fixture uses configurable timing and tolerances. The task 6.1b loopback tests connect it to the Linux Modbus TCP framing and GX telemetry. A confirmed release establishes the mock handoff. Installed-firmware refresh timing, power-response tolerances and independent native fallback require commissioning evidence. PowerGuard timing applies to its limit paths.

### Verification

- `cargo test -p tibber-victron-ems-adapter-victron --features mock-actuator --locked --offline` passed. The 33 tests include fourteen new mock refresh tests. They cover repeated identical FC16 packets, expiry with silent clients and clock wraparound, lost AC, topology changes, no-write mode, deadline and response failures, and explicit release.
- `bash scripts/check-foundation.sh` passed, including 71 default workspace tests, focused mock-feature tests and lint, registry and generator checks, and portable RISC-V compilation.
- `openspec validate bootstrap-tibber-victron-ems --strict` passed.
- Real GX connections, hardware writes and native timeout tests were outside this verification.
