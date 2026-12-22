# Tibber Bridge interoperability research

## Installed Bridge

The supplied Tibber app firmware screen identifies model **TJH01** and firmware **2611.1.15**. The status screen shows **Online** and a good Wi-Fi connection. The app groups EH3P, EH1P and EA1P under **Solis S6** on the model-selection screen. The operator selected **Solis S6-EH1P** for the first isolated Bridge test. The existing Rust single-phase simulation candidate uses model code 2030 at register 35000. Verify the identity, telemetry and any required dispatch transactions against an authorized trace from this Bridge. Record the firmware again at the time of capture to account for automatic updates.

## Provider scope

Provider material was reviewed on 2026-12-17 for the Netherlands. The first operator-initiated Bridge capture is recorded below.

- Tibber's Dutch Solis setup guide describes a Bridge paired with a Solis S5 or S6 hybrid inverter, an S2-WL-ST datalogger, and Standard Modbus TCP in CDAB byte order. That guide covers the supported hardware combination. Emulator pairing, local capture for this experiment, and supported test-account arrangements remain unconfirmed. [Dutch Solis setup guide](https://support.tibber.com/hc/nl/articles/51172391418897-Solis-omvormer-verbinden-met-Tibber-extra-stappen)
- The Dutch app terms link to additional terms for smart-control Power-ups. The linked VPP terms cover device activation, availability for control, and exclusivity for activated devices. Review the applicable in-app terms again for the intended test scope before any real account or Bridge use. [App terms, sections 2 and 4](https://tibber.com/nl/voorwaarden/gebruiksvoorwaarden) · [Linked VPP terms](https://assets.ctfassets.net/zq85bj8o2ot3/45cHMvLGNDlOfiu3P27TFX/fee4d344598c9428e84c9df4a4a9707e/Dutch_Terms_Tibber_VPP_-_version_1.0.pdf)
- Tibber's public support material ties battery Grid Rewards to Smart Control and describes eligibility in terms of supported, linked equipment. A successful discovery reply offers no eligibility evidence. This research scope excludes enrollment, market participation and rewards. Confirm with Tibber whether an authorized isolated test can remain outside those programs, especially if observing dispatch commands requires activating a Power-up. [Battery Grid Rewards support](https://support.tibber.com/hc/nl/articles/48376506129937-Grid-Rewards-voor-thuisbatterijen)

The operator authorized Modbus packet logging and previously authorized read-only access to the Victron GX. Establish the applicable provider scope and obtain approval for the specific isolated Bridge test before involving the real Bridge or account. The simulator defaults to loopback. The [isolated EH1P mode](../../README.md#isolated-s6-eh1p-bridge-test) binds only the simulated Solis endpoint to the selected test address and filters connections by the configured Bridge source IP. The operator initiated the local connection attempt described below. Further Bridge or account tests require the applicable provider scope and operator approval.

## First installed Bridge capture

On 2026-12-18, the operator tried to connect the installed TJH01 Bridge to the S6-EH1P candidate served by Linux gateway revision `45a12ac`. The Bridge firmware `2611.1.15` comes from the earlier app screenshot and was unverified during the capture. The Bridge connected to TCP port 502. The GX-facing client sent FC03 only. The gateway's Modbus frame log captured two Bridge TCP connections and 12 paired reads over approximately 2.54 seconds. Four reads returned data and eight returned `0x02` (illegal data address).

The connection index and transaction ID are shown as `connection.transaction`. Timing is relative to the first logged request. All requests used Unit ID 1 and decimal PDU addresses. The raw journal remains local.

| Exchange | Offset (ms) | Function | Start | Words | Gateway response |
|---|---:|---|---:|---:|---|
| 1.1 | 0 | FC04 | 35000 | 1 | Model code `2030` |
| 1.2 | 4 | FC04 | 33004 | 15 | Synthetic S6-EH1P identity |
| 2.1 | 1929 | FC04 | 33000 | 20 | `0x02` |
| 2.2 | 1970 | FC04 | 33067 | 3 | `0x02` |
| 2.3 | 2277 | FC04 | 34502 | 2 | Two zero capability words |
| 2.4 | 2281 | FC04 | 35000 | 1 | Model code `2030` |
| 2.5 | 2284 | FC03 | 43010 | 15 | `0x02` |
| 2.6 | 2320 | FC03 | 43052 | 23 | `0x02` |
| 2.7 | 2382 | FC03 | 43110 | 9 | `0x02` |
| 2.8 | 2417 | FC03 | 43140 | 1 | `0x02` |
| 2.9 | 2458 | FC03 | 43384 | 1 | `0x02` |
| 2.10 | 2535 | FC03 | 43483 | 6 | `0x02` |

The operator reported discovery failures before this recorded retry. The gateway answered the short model and identity reads. The app outcome for the recorded retry and the required responses remain unverified. The Bridge continued reading other blocks after the first exceptions. The session ended before recurring telemetry polls and contained only FC03 and FC04.

### Gaps in the Rust gateway

The Linux gateway uses the [Solis register bank](../../crates/protocol-solis/src/lib.rs) with dispatch registers hidden. The [Modbus responder](../../crates/protocol-modbus/src/server.rs) returns an exception for the whole read if a requested word is unavailable as an address. Consequently the 15-word identity succeeds on its own, while a wider request containing it can fail. The FC03 exceptions reflect the hidden holding bank. The read-only compatibility fix can add a dedicated readable projection without raising write authorization.

The [Solis ESINV-33000ID protocol, version 3.5](https://oss.soliscloud.com/file/RS485_MODBUS%28ESINV-33000ID%29%20Hybrid%20Inverter.pdf) gives field definitions across several inverter variants. It describes 34502 and 34503 as the Remote Dispatch support marker and version. The effect of the zero replies on onboarding remains unverified. Applicability, values and compatibility with the actual EH1P and Bridge firmware still require verification.

| Missing span | Evidence and implementation question |
|---|---|
| FC04 `33000–33019` | `33000–33003` and `33019` are absent in Rust. Solis describes model and version words followed by the serial field. Preserve the successful 15-word read while resolving the wider identity envelope and the final word. |
| FC04 `33067–33069` | Solis documents a 16-bit apparent-power rating in 10 VA units, a regulatory revision, and an HMI subversion. The rating is separate from configured battery watts. The V2.1 comparison remains pinned. The V2.2 case provides a rating comparison for one word and the Bridge requested all three. |
| FC03 `43010–43024` | Solis defines battery settings within the range, including charge and over-discharge SOC, forced-charge SOC and rated capacity. Identify the words that apply before mapping site limits or capacity. |
| FC03 `43052–43074` | The earlier community capture used narrower reads near the endpoints. Solis documents meter/CT configuration near the end. The meaning and availability of the entire range remain open. |
| FC03 `43110–43118` | Solis describes storage operating flags and battery settings in this range. Confirm the valid read-only representation for this profile, including gaps and model-specific fields. |
| FC03 `43140` and `43384` | Solis describes meter type/location and inverter phase configuration. Verify the emulated meter representation and the single-phase inverter identity against the installation and the Bridge expectation. |
| FC03 `43483–43488` | Solis describes AC-coupling and smart-load settings alongside SOC and aggregate import fields. The gateway's approved per-phase current limit has different semantics from an aggregate watt field. |

### Coverage against the V2.3 reference

The [V2.3 register map](https://github.com/pieterjanvz/victron-solis-modbus/blob/2fe4dd8ffe84c8be67eac30d33d61b5416082297/register-map.md) describes the FC03/FC04 shared map and the zero fallback. The [flow at the same revision](https://github.com/pieterjanvz/victron-solis-modbus/blob/2fe4dd8ffe84c8be67eac30d33d61b5416082297/victron-solis-modbus.json) confirms both behaviors through its read handler. For 33067, the map lists a fixed 32-bit zero, while the flow returns one configured 16-bit word in 10 VA units. This matches the manufacturer field width and the existing V2.2 comparison. The flow has no dedicated value for 33068. V2.1 remains the comparison baseline.

The eight failed reads contain 63 word occurrences missing from the deployed Rust register bank. With empty virtual storage, the V2.3 flow explicitly supplies 10 of those words and returns zero for the other 53.

| Bridge request | Missing in Rust | Fields explicitly supplied by V2.3 | V2.3 fallback words |
|---|---|---|---:|
| FC04 `33000–33019` | `33000–33003`, `33019` | All five | 0 |
| FC04 `33067–33069` | All three | `33067`, `33069` | 1 |
| FC03 `43010–43024` | Whole span | `43010`, `43011`, `43019` | 12 |
| FC03 `43052–43074` | Whole span | — | 23 |
| FC03 `43110–43118` | Whole span | — | 9 |
| FC03 `43140` | One word | — | 1 |
| FC03 `43384` | One word | — | 1 |
| FC03 `43483–43488` | Whole span | — | 6 |

Outside those startup reads, the reference explicitly serves additional fields at `33021`, `33029–33030`, `33035` (fixed zero), `33121`, `33135`, and `33140–33141`. None appeared in the captured retry. The reference also exposes its virtual Remote Dispatch bank and reports its capability/version at `34502–34503`. The current Rust gateway returns two zero capability words in observation mode. The captured retry provides no evidence to enable that feature.

### Implementation and verification plan

Track implementation in [issue #24](https://github.com/michahoiting/tibber-victron-ems/issues/24). The sequence advances OpenSpec tasks 4.2, 4.3 and 4.5.

1. **Reproduce the observed baseline.** Add a sanitized two-connection replay that preserves order, lengths, unit, transaction pairing and current responses. Reproduce the four replies and eight exceptions against the current profile. Keep the existing community and synthetic fixtures for their original inputs.
2. **Resolve identification first.** Review the two failing FC04 spans against the vendor definition, the V2.1 baseline and the focused V2.2 rating case. Define each word's source and encoding, with explicit synthetic identity fields where supported. Add the smallest full spans with evidence, preserve the successful narrow replies, and test exact reply byte counts and discriminating values. Confirm the handling of regulatory revision before supplying a value.
3. **Implement only verified FC03 readbacks.** Classify each requested word as applicable, reserved with a specified value, or unresolved. Keep the holding read projection independent from write access. Populate a field from site configuration only after confirming equivalent meaning and units. Treat unsupported spans as exceptions pending evidence. For an unresolved span needed by the Bridge, use manufacturer clarification or an authorized read-only reference capture before choosing a representation. Avoid padding the whole bank with zeroes.
4. **Verify the patched profile on loopback.** Run the replay with fake endpoints. Cover the exact requested widths, unsupported addresses, invalid or stale values, and rejection of FC06 and FC16 without physical writes. Preserve zero dispatch capability during read-only onboarding. Run foundation checks and strict OpenSpec validation.
5. **Repeat the Bridge test on the isolated simulator.** With applicable authorization, change one supported register group at a time and record the firmware, app result and first regular telemetry polls. Success means the setup advances into read-only telemetry with truthful values. If it stalls, record the remaining request or status condition and its evidence. Add later telemetry only when the Bridge requests it, including independent checks for signed power, byte or word order and stale/unavailable data. Dispatch and physical commissioning retain their existing gates.

## Comparison of pinned references

The [register evidence](register-evidence.md) records the source revisions. Reference A describes client reads observed with a no-battery profile and unknown Bridge firmware. Reference B provides emulator behavior from static inspection of the pinned flow. Its register-map document describes a read-only proxy, while the pinned flow has handlers for FC06 and FC16. Neither reference provides a provenance-complete dispatch trace for this project.

| Field | Reference A | Reference B | Current finding |
|---|---|---|---|
| Identity and model | A 15-word identity read and a model-code read were observed on FC04. | The identity spans 16 words and uses a synthetic string. | Replay the observed width and treat any alternate width or required content as unverified. |
| PV energy | Reports total and daily energy polls at 34391 and 34621. | Supplies a lifetime candidate at 33029 and uses placeholders for several other energy fields. | Period, scaling and consumption of the candidate values remain unresolved. The simulator returns an exception for unmodeled energy registers. |
| SoC and battery power | The battery block and alternate SoC were polled. The no-battery test supplied zeros. | Uses SoC at 33139 and signed two-word battery power at 33149–33150. | This supports local candidate fixtures for the individual fields. It leaves availability, sign and scale unverified with a real battery-aware Bridge. |
| Word order | Describes high-word-first for its 32-bit test values. | Encodes the candidate high word first. | The public Solis guide specifies CDAB mode for the supported device. Confirm ordering per field with a discriminating nonzero payload before changing the profile. |
| Discovery and status | 34502–34503 were read as zero in the no-battery experiment. | Publishes a candidate signature and derives status from the virtual enable flag. | The simulator advertises zero capability and inactive status even when a test command is stored. |

### Dispatch decisions

| Behavior | Evidence | Local behavior |
|---|---|---|
| Enable | B stores a virtual switch. A provides no write evidence. | Default rejects writes. Explicit test mode stores the enable bit without granting dispatch authority. |
| Atomic commit | B accepts individual writes and processes multiple registers as individual updates. This establishes no Bridge commit rule. | Test storage accepts the exact two-word target in a single FC16 transaction and rejects a partial write or mixed span. Live commit remains unavailable. |
| Lease renewal | B starts a timer on an eligible enable or timer write. Its timer readback has edge cases around expiry. | The lease field is unavailable. The test target is storage only, and polling never makes it active. |
| Mode and function flags | B has candidates for standby, active mode and packed flags. Actual Bridge requests and treatment of unknown bits remain unverified. | Mode and function flag operations are unavailable. |
| Physical dispatch | B's control flow is independent reference behavior. | This simulator has no live write path. Tests confirm virtual target changes do not affect simulated GX battery power. |

## Replay and future evidence

The [observed-read fixture](../../crates/protocol-solis/tests/observed-reads.csv) replays the 18 reported read spans with locally authored expected replies. The [synthetic session](../../crates/protocol-solis/tests/synthetic-bridge-session.csv) runs against both model profiles with the write bank hidden and in isolated test-storage mode. It checks discovery, identity width, stale samples, FC06 and FC16 handling, and status before and after stored commands. The elapsed times and all wire values in the synthetic session are test inputs, with no measured Bridge timing or firmware attribution.

After provider scope and operator approval are established, capture only the isolated test conversation. Use the gateway’s [opt-in frame log](../../README.md#modbus-frame-logging) to record complete Modbus ADUs with their register bytes. Use a network capture if transport events such as retransmissions matter. Keep the Bridge and simulator separated from the production GX, inverter and control routes. Record the Bridge firmware, selected profile, fixture version, connection sequence and relative request timing. Capture identification, read requests and any naturally observed writes separately. Preserve transaction pairing and function codes. A missing write stays unobserved, and discovery does not confirm command acceptance.

Keep the raw capture outside the repository. Review any derived fixture for replacement of endpoint and device identifiers, absolute timestamps, serials and site measurements before publishing it. Preserve the field widths and byte positions needed to test decoding. Compare the resulting fixture against both pinned references and rerun it against the isolated simulator before claiming an observed compatibility result.
