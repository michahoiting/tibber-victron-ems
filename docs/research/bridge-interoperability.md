# Tibber Bridge interoperability research

## Installed Bridge

The supplied Tibber app firmware screen identifies model **TJH01** and firmware **2611.1.15**. The status screen shows **Online** and a good Wi-Fi connection. The app groups EH3P, EH1P and EA1P under **Solis S6** on the model-selection screen. The operator selected **Solis S6-EH1P** for the first isolated Bridge test. The existing Rust single-phase simulation candidate uses model code 2030 at register 35000. Verify the identity, telemetry and any required dispatch transactions against an authorized trace from this Bridge. Record the firmware again at the time of capture to account for automatic updates.

## Provider scope

Reviewed 2026-12-17 for the Netherlands. Chapter 4 currently runs in local simulation only.

- Tibber's Dutch Solis setup guide describes a Bridge paired with a Solis S5 or S6 hybrid inverter, an S2-WL-ST datalogger, and Standard Modbus TCP in CDAB byte order. That guide covers the supported hardware combination. Emulator pairing, local capture for this experiment, and supported test-account arrangements remain unconfirmed. [Dutch Solis setup guide](https://support.tibber.com/hc/nl/articles/51172391418897-Solis-omvormer-verbinden-met-Tibber-extra-stappen)
- The Dutch app terms link to additional terms for smart-control Power-ups. The linked VPP terms cover device activation, availability for control, and exclusivity for activated devices. Review the applicable in-app terms again for the intended test scope before any real account or Bridge use. [App terms, sections 2 and 4](https://tibber.com/nl/voorwaarden/gebruiksvoorwaarden) · [Linked VPP terms](https://assets.ctfassets.net/zq85bj8o2ot3/45cHMvLGNDlOfiu3P27TFX/fee4d344598c9428e84c9df4a4a9707e/Dutch_Terms_Tibber_VPP_-_version_1.0.pdf)
- Tibber's public support material ties battery Grid Rewards to Smart Control and describes eligibility in terms of supported, linked equipment. A successful discovery reply offers no eligibility evidence. This research scope excludes enrollment, market participation and rewards. Confirm with Tibber whether an authorized isolated test can remain outside those programs, especially if observing dispatch commands requires activating a Power-up. [Battery Grid Rewards support](https://support.tibber.com/hc/nl/articles/48376506129937-Grid-Rewards-voor-thuisbatterijen)

The operator authorized Modbus packet logging and previously authorized read-only access to the Victron GX. Establish the applicable provider scope and obtain approval for the specific isolated Bridge test before involving the real Bridge or account. The simulator defaults to loopback. The [isolated EH1P mode](../../README.md#isolated-s6-eh1p-bridge-test) binds only the simulated Solis endpoint to the selected test address and filters connections by the configured Bridge source IP. Account, pairing and network changes were outside this pass.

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
| Physical dispatch | B's control flow is independent reference behavior. | This simulator has no live write path. Tests confirm virtual target changes do not affect fake GX battery power. |

## Replay and future evidence

The [observed-read fixture](../../crates/protocol-solis/tests/observed-reads.csv) replays the 18 reported read spans with locally authored expected replies. The [synthetic session](../../crates/protocol-solis/tests/synthetic-bridge-session.csv) runs against both model profiles with the write bank hidden and in isolated test-storage mode. It checks discovery, identity width, stale samples, FC06 and FC16 handling, and status before and after stored commands. The elapsed times and all wire values in the synthetic session are test inputs, with no measured Bridge timing or firmware attribution.

After provider scope and operator approval are established, capture only the isolated test conversation. Use the gateway’s [opt-in frame log](../../README.md#modbus-frame-logging) to record complete Modbus ADUs with their register bytes. Use a network capture if transport events such as retransmissions matter. Keep the Bridge and simulator separated from the production GX, inverter and control routes. Record the Bridge firmware, selected profile, fixture version, connection sequence and relative request timing. Capture identification, read requests and any naturally observed writes separately. Preserve transaction pairing and function codes. A missing write stays unobserved, and discovery does not confirm command acceptance.

Keep the raw capture outside the repository. Review any derived fixture for replacement of endpoint and device identifiers, absolute timestamps, serials and site measurements before publishing it. Preserve the field widths and byte positions needed to test decoding. Compare the resulting fixture against both pinned references and rerun it against the isolated simulator before claiming an observed compatibility result.
