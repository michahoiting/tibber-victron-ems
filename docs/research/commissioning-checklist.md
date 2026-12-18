# Commissioning record template — physical writes blocked by default

Complete with the actual installation owner and qualified installer as applicable. This is a gate, not a declaration that the hardware is safe or officially supported. Never bypass Victron, BMS or grid protections.

| Item | Required evidence | Status |
|---|---|---|
| Device topology | Multi RS model, tracker generation, quantity, phases, meter and battery configuration | Not verified |
| Firmware | GX/Venus OS, Multi RS, BMS and Bridge versions | Not verified |
| Services | Unit IDs and tested registers, scale, sign and unavailable values | Not verified |
| BMS envelope | Approved charge/discharge permissions, dynamic limits and safe SOC bounds | Not verified |
| Site envelope | Approved charge/discharge power, grid import/export limits, grid code and export permission | Not verified |
| Provider scope | Applicable permission for intended Tibber integration/testing; reward eligibility independently confirmed if relevant | Not verified |
| Exclusive control | evcc/DESS/other controllers no longer write competing settings | Not verified |
| Native control | Verified control mode, setpoint meaning, readback and safe release | Not verified |
| Native fallback | Measured behavior on GX/bridge loss and complete gateway power loss | Not verified |
| Register provenance | Pinned metadata and generated profile version/hash; tested register availability and exact service identity | Not verified |
| Capability record | Supported operations, active topology, actual readback and observed response; no assumed D-Bus-to-Modbus mapping | Not verified |
| Measurement validity | Evidence for genuine zero vs unavailable critical samples, BMS limits and permissions | Not verified |
| Refresh contract | Measured unchanged-setpoint refresh and independent native fallback; PowerGuard timeout not substituted | Not verified |
| Operator approval | Explicit approval for supervised, bounded test | Not verified |

See the [task 6.2 preflight record](commissioning-preflight.md) for the installation evidence and outstanding approvals.

## Linux test record

Record date, firmware, config hash, tester, platform, expected behavior, observed values, logs and pass/fail for each case. Start from simulator and read-only observation. Live tests require all applicable preflight approvals and verified limits, with immediate stop/release available.

| ID | Case | Expected result |
|---|---|---|
| MRS-01 | Device discovery | Correct service Unit IDs, no writes |
| MRS-02 | Battery, grid, load signs | Agree with reference display under known conditions |
| MRS-03 | PV power used by dispatch or the verified Bridge profile | Correct source and scale, with each PV contribution counted once |
| MRS-04 | Controlled charge/discharge | Tracks bounded approved request |
| MRS-05 | PV-only charge | No intentional net charging; unexpected import handled |
| MRS-06 | SOC/BMS/site constraints | Limits honored without changing protections |
| MRS-07 | Explicit stop | Releases authority to approved native policy |
| MRS-08 | No Bridge renewal | Lease expires without further active refresh |
| MRS-09 | GX unreachable | Fault latched; unconfirmed release reported; verified native fallback |
| MRS-10 | Process crash / power loss | Verified native timeout/fallback independently of gateway |
| MRS-11 | Stale or invalid data | No new unsafe target; release starts |
| MRS-12 | Restart and reconnect | Boot unarmed; no old command restored |
| MRS-13 | Conflicting controller | Refuses arming or disarms when detected |
| MRS-14 | Firmware/unsupported profile | Blocks live actuation |

| MRS-16 | Unchanged authorized target | Verified periodic refresh occurs only while lease and safety gates are valid |
| MRS-17 | Successful zero / ambiguous sample | No active control without corroboration |
| MRS-18 | AC connectivity / topology changes | No false claim of effective actuation; fault/release and re-commission |
| MRS-19 | BMS limit changes to zero | No authorization for nonzero power in the limited direction |

Historical SolarEdge/VRM yield reconciliation is outside the Linux commissioning gate. Verify an energy counter only when the observed Bridge profile requires it.

## Sign-off

- Approved site limits and native fallback: **TBD**.
- Authorized test scope and operator sign-off: **TBD**.
- Recorded tests: **none performed in this specification**.
- Live operational readiness: **blocked** until evidence is complete.
