# Node-RED behavioral reference (2026-12-17)

## Scope and evidence

The full comparison harness is deferred. This note preserves candidate behavior and vectors that can help resolve a specific required Bridge interaction.

Reference B is [pieterjanvz/victron-solis-modbus, V2.1](https://github.com/pieterjanvz/victron-solis-modbus/tree/e135991f908adb29a9f6b628e3c271d4c05f1790), MIT, pinned commit `e135991f908adb29a9f6b628e3c271d4c05f1790`, flow blob `d8a4824284d737adf1f62a1fe18bd294bd684e0d`. The [flow](https://github.com/pieterjanvz/victron-solis-modbus/blob/e135991f908adb29a9f6b628e3c271d4c05f1790/victron-solis-modbus.json) is more reliable for implemented behavior than its README or register map. This is a static review, not an executed comparison.

The operator reports that this homebrew approach is permitted and appears to work with a Victron battery plant. The permission scope, actual Bridge firmware, dispatch traces, specific Multi RS support and Grid Rewards eligibility are not independently established. This report does not change the provider and operator gates in [Bridge interoperability](bridge-interoperability.md). Use local isolated simulation by default.

Use [register evidence](register-evidence.md) as the register catalog and [Victron upstream](victron-upstream.md) as the authority for Victron metadata. Do not copy the catalog into a second normative database.

## Functional decomposition

| Reference component | Rust responsibility | Transferability |
|---|---|---|
| TCP input, framing, Modbus function | protocol-modbus | Compare FC03/04/06/16; other FCs only if needed |
| Identity and virtual register bank | protocol-solis | Candidate profile, not verified Bridge semantics |
| Cache and derived values | telemetry adapter and application | Preserve quality, timestamps and signs |
| Remote Dispatch decoder | protocol-solis and application | Candidate semantics, checked atomic commit |
| Battery PI and feed-forward | portable application/domain | Compare equations, not unsafe defaults |
| Victron output nodes | adapter-victron | Replace legacy settings interface with commissioned Multi RS profile |
| Dashboard and persisted control | diagnostics and configuration | Never persist arming or active command |

The reference listens on TCP 1502. Run reference and Rust with distinct loopback ports; mock every Victron input/output node and replace persistence, shell execution and unrelated dashboard/network nodes before deploying a test flow. No production GX route or credentials. Node-RED is a host-only test tool, not a Linux production or ESP32-C6 runtime dependency. Preserve license and upstream notices if fetching/copying source; do not redistribute source in this documentation PR.

## Protocol observations and candidates

The reference exposes FC03/04 and accepts virtual writes, notwithstanding the read-only register-map documentation. It also implements additional function codes; no need to expand the Rust scope without evidence. Identity 35000 = 2030/2050; 33004 onward synthetic ASCII. Reference uses high word first, but the provider guide mentions CDAB; capture must resolve field-specific ordering.

| Candidate | Reference behavior | Local policy |
|---|---|---|
| 34502–34504 | AA55, 1, status 2 when enabled | Current simulator advertises zero; never claim active actuation from enable alone |
| 44100/44101 | enable and minutes countdown | Verify qualifying renewal; independent monotonic lease |
| 44102–44104 | virtual limit fields | No assumed physical effect |
| 44105 | 1 standby, 2 active | Experimental candidate only |
| 44106–44107 | signed high-word-first target ×10 W | Checked arithmetic and atomic pair |
| 44108 | two bits each PV, DO, grid, backup; grid field 1 allows, 2 restricts, 0/3 unresolved | Decline unknown safety semantics |
| 44109–44199 | partially documented or placeholders | No assumed min-SOC or TOU control |

Golden candidate vectors (not captured traffic): +3000 W = 0000 012C; -3000 W = FFFF FED4; zero = 0000 0000. Grid positive import in domain, positive export in candidate Solis field. Battery positive charging in both. Include discriminating nonzero words and both signs. The existing synthetic session is not an observed write trace.

### V2.2 comparison case for register 33067

V2.1 is the pinned reference baseline. The additional case uses the [V2.2 flow](https://github.com/pieterjanvz/victron-solis-modbus/blob/3733c33c2470c109a3a7f688f9da5880c90a8be9/victron-solis-modbus.json) at commit `3733c33c2470c109a3a7f688f9da5880c90a8be9`, flow blob `12f3570057aa30a0e4a2e83f06b86919adc525f8`. V2.2 exposes a configured virtual inverter rating as a big-endian unsigned 16-bit value in units of 10 VA. The V2.1 flow returns zero for the same address.

If this register is required, use an isolated reference harness, with a matching client unit and fresh mock telemetry. Start V2.2 with empty flow context for the unset case. For the configured case, feed the cache function a synthetic `RatedPower` input with numeric payload `15000`. This yields `1500` (`05 DC`) on the wire. The fixture rating is independent of the site's battery power and grid current limits.

| Request PDU | V2.1 expected reply | V2.2 expected reply, unset | V2.2 expected reply, 15,000 VA | Current Rust expected reply |
|---|---|---|---|---|
| `03 81 2B 00 01` | `03 02 00 00` | `03 02 00 00` | `03 02 05 DC` | `83 02` |
| `04 81 2B 00 01` | `04 02 00 00` | `04 02 00 00` | `04 02 05 DC` | `84 02` |

These are expected PDUs derived from static inspection. The reference harness comparison is pending. The [observed-read fixture](../../crates/protocol-solis/tests/observed-reads.csv) already covers the FC04 request with the Rust exception response as its local expectation. Record the different Rust reply as an unsupported register and leave its impact on Bridge discovery or dispatch unresolved until independently verified.

## Controller behavior

Reference feed-forward: grid target = house load - PV + corrected battery target. PI error = desired battery power - actual battery power. Positive battery means charge; positive grid means import. Example load 800 W, PV 2200 W, battery target +1200 W yields -200 W grid target before feedback and losses.

Pinned flow: KP 0.60, KI 0.015, deadband 25 W, integral limit 7000, correction limit 12000 W, setpoint limit 25000 W, step limit 3000 W; computation each second plus events and output throttled to one per five seconds. These are comparison inputs only, not site defaults. Compare deterministic traces with explicit elapsed time, reset, saturation, anti-windup and actual-output slew. PV-only charging uses max(0, PV-load) as a candidate approximation; verify measured import, losses and topology before physical use.

## Multi RS adaptation

Reference writes legacy settings paths /Settings/DynamicEss/Mode and /Settings/CGwacs/AcPowerSetPoint. These do not establish Multi RS control. Use official pinned metadata: acsystem 4921/4922–4923/4924/4925, multi 4609/4610–4611/4612/4613/4614. Choose one verified command path, not simultaneous writes to both. Readback and actual physical response are separate. Integrated MPPT candidates 4540, 4574, 4598/4599, 4603–4604; system 850 may already include MPPT. Count PV once; user-reset energy is not lifetime energy. D-Bus-only inverter-power, battery-discharge and PowerGuard features remain research. The reference's fixed service instances cannot be assumed on this installation.

## Intentional deviations

| Reference behavior | Required deviation |
|---|---|
| Timer expires only during read and does not revoke enable | Independent scheduled expiry and release; polling cannot renew |
| OFF path sends settings writes/manual 200 W; persisted control can restore | Boot unarmed, no writes in observation/simulation, explicit release only with authority |
| Missing PV/load preserves old output; missing feedback uses open-loop target | Critical invalid/stale data inhibits and releases |
| Generic ±25 kW and unwired minimum SOC | Commissioned BMS, inverter, site and SOC envelope |
| Zero fallback, synthetic SOH, incomplete energy values | Do not invent critical values; explicit quality and documented exceptions |
| Partial virtual target writes | No mixed-word command application |
| Capability/status from enable bit | Distinguish storage, accepted intent, actuation and measured response |

## Differential test approach

Run a pinned, isolated reference harness with fake inputs, outputs and deterministic clock alongside the Rust loopback endpoint. Normalize transaction identifiers only when necessary; compare decoded payload, exception, state, intended output and timing separately. Keep exact raw vectors for codec checks. Record reference revision, fixture provenance, input timeline and expected/actual results. Classify each result as match, intentional deviation, unresolved or not run. Never make a match a safety criterion when the reference is defective. Existing synthetic fixtures and community-observed reads retain their provenance; only independently authorized sanitized captures can establish observed Bridge writes.

No Node-RED run, differential test, real Bridge pairing or hardware write was performed for this document.
