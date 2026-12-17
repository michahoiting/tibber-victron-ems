# Register evidence — working research, not a normative wire specification

Snapshot: 2026-12-16. Classification: **V** = listed in Victron source/manual; **O** = read request observed in community capture; **I** = reference implementation behavior (not proof of actual client expectation); **U** = unresolved. V does not establish support on the installed firmware. O does not establish semantic meaning. Live use requires verification of all safety-relevant mappings.

## Sources

- [A: ha-fake-solis-probe register map](https://github.com/chillout222/ha-fake-solis-probe/blob/e1f47205a76353524cdeb9ee96be3b172eebba5b/docs/register-map.md), MIT, file blob `a6aa70b3f635aadb012c21b557ec9af7200e605e`; observations made without a battery, firmware unknown.
- [B: Victron/Solis Node-RED flow](https://github.com/pieterjanvz/victron-solis-modbus/blob/e135991f908adb29a9f6b628e3c271d4c05f1790/victron-solis-modbus.json), V2.1, MIT; static review, not run. [README](https://github.com/pieterjanvz/victron-solis-modbus/blob/e135991f908adb29a9f6b628e3c271d4c05f1790/README.md) and [register map](https://github.com/pieterjanvz/victron-solis-modbus/blob/e135991f908adb29a9f6b628e3c271d4c05f1790/register-map.md) differ from actual flow.
- [C: Victron Modbus TCP attributes](https://github.com/victronenergy/dbus_modbustcp/blob/205bf75ecfc4e6263a3d36db5b5c1ee19f38f74d/attributes.csv) (pinned official source), [GX Modbus manual](https://www.victronenergy.com/live/ccgx:modbustcp_faq).
- [D: Multi RS Solar manual, ESS setup](https://www.victronenergy.com/media/pg/Multi_RS_Solar/en/victronconnect-setup%2C-configuration-and-operation.html), [installation](https://www.victronenergy.com/media/pg/Multi_RS_Solar/en/installation.html).
- [E: Tibber Bridge product page](https://tibber.com/nl/store/product/bridge) — provider terms/support must be verified before use.

- [F: Victron AC-system v0.49](https://github.com/victronenergy/dbus-acsystem/tree/d6db5161eb5734796a49f24df00629dbf66ca30b), including AGENTS.md, README, source and tests; static review.
- See [Victron upstream research](victron-upstream.md) for codec details, special mappings, firmware and D-Bus-only capabilities.

## Registry review

The [machine-readable registry](../../config/register-registry.json) records 40 experimental Solis candidates and 18 observed read blocks from the evidence below. The profile entries leave firmware and unconfirmed semantics unset. Preserve the differences between the 15- and 16-word identity variants, zero placeholders without a battery, and the unknown Remote Dispatch flags and renewal behavior. Tibber's [Solis setup guide](https://support.tibber.com/hc/nl/articles/51172391418897-Solis-omvormer-verbinden-met-Tibber-extra-stappen) describes CDAB Standard Modbus, while the community references describe high-word-first fields. Actual byte and word ordering for each candidate remains a capture question.

The 51 reviewed Victron entries cover the system, Multi RS, AC-system and BMS rows below. The validator compares every selected entry's service, path, width, scale and access against the pinned official CSV. Non-system Unit IDs require discovery, and the installed GX and inverter firmware remain to be verified. No community implementation code is redistributed.

## Tibber-facing Solis candidates

Addresses are decimal logical/PDU candidates; confirm offsets from captures. U16/S16 = unsigned/signed 16 bit; U32/S32 = two words, high word first. All rows remain experimental until validated on the selected profile.

| Address | Candidate meaning | Format / unit | Evidence and caveat |
|---|---|---|---|
| 33000–33003, 33021, 33069 | model/firmware/protocol | U16 | I B; synthetic, versions differ from older docs |
| 33004–33018/19 | identity | ASCII | O A (15 words); I B (16 words); exact contents differ |
| 33029–33030 | PV energy | U32, scale U | I B; not the A polled energy address |
| 33035 | daily energy | U | I B returns zero; documentation conflicts on width |
| 33057–33058 | AC/PV power | U32 W | O A, I B; verify precise semantics |
| 33067 | rating/status | U16 request | O A, I B zero; meaning U |
| 33121 | battery status/direction | U16 | O A, I B status 0/1; meaning U |
| 33135 | battery direction | U16 | O A (block), I B 0 charge / 1 discharge; idle U |
| 33139 | SOC | U16 % | I B; also inside observed block |
| 33140 | SOH | U16 % | I B defaults to 100 if unavailable; do not fabricate |
| 33141 | battery voltage | U16 ×0.01 V | I B |
| 33146–33147 | load | U32 W | I B |
| 33149–33150 | battery power | S32 W | I B positive charge; verify independently |
| 33245 | alternate SOC | U16 % candidate | O A, I B returns zero; U |
| 33263–33264 | grid power | S32 W | O A, I B positive export, negative import |
| 34351 | alternate battery power | U16 candidate | O A, I B zero; units/sign U |
| 34391–34393 | generation energy | U32 + U16, 0.1 kWh candidate | O A, I B zero; semantics U |
| 34502–34503 | dispatch signature/version | U16 | O A zero in no-battery case; I B AA55/1; U for actual client validation |
| 34504 | dispatch status | U16 | I B 0/2; not proof of actual actuation |
| 34621–34622 | daily generation energy | U32 ×0.1 kWh candidate | O A, I B zero; verify period/units |
| 35000 | inverter type | U16 | O A, I B: 2030 single-phase, 2050 three-phase |
| 43010/43011 | max/min SOC | U16 % | O A, I B |
| 43019 | rated capacity | U16 Ah | I B |
| 43052, 43073–43074, 43110, 43140, 43483–43488 | unknown | U | O A, unknown semantics |

A reports eight FC04 polling blocks roughly every 10 seconds: 33057/2, 33121/1, 33135/17, 33245/1, 33263/2, 34351/1, 34391/3, 34621/2. Identity reads roughly hourly. These timings are observational, not guaranteed. FC17/43 were implemented in A but not observed in its capture.

## Remote Dispatch candidate registers (I B, not verified Tibber write capture)

| Address | Candidate | Format / behavior |
|---|---|---|
| 44100 | enable | U16 0/1 |
| 44101 | failsafe timer | U16 minutes; renewal semantics unresolved |
| 44102–44104 | system/import/export limits | virtual values only, unresolved |
| 44105 | mode | U16 1 standby, 2 active control candidate |
| 44106–44107 | power target | S32 ×10 W, positive charge, high word first |
| 44108 | flags | bits 0–1 PV, 2–3 DO, 4–5 grid, 6–7 backup; grid field 1 allows, 2 restricts in B; 0/3 unresolved |
| 44109 | candidate minimum SOC | documented, not wired to actuator in B current flow |
| 44110–44115 | additional settings | unresolved |
| 44116–44199 | TOU placeholders | no implemented scheduling |

Do not infer that a register is supported by Tibber merely because B implements it. Confirm request function codes, multi-register atomicity, enable/disable sequence, renewal and status using authorized simulator captures.

## Victron GX candidates (V C)

Victron scale divisor is the CSV scale (e.g. 10 means raw / 10). Unit ID 100 for system by default; other service Unit IDs must be obtained from the GX and verified. Do not write registers from this table solely because they are listed.

| Service suffix | Address | Type | Unit / access | Meaning |
|---|---|---|---|---|
| system | 808–810, 811–813 | U16 each | W R | AC PV output/grid phases |
| system | 817–819 | U16 each | W R | Consumption phases |
| system | 820–822 | S16 each | W R | Grid phases; positive import |
| system | 840 | U16 | 0.1 V R | Battery voltage |
| system | 841 | S16 | 0.1 A R | Battery current |
| system | 842 | S16 | W R | Battery power; positive charge |
| system | 843 | U16 | % R | SOC |
| system | 844 | U16 | enum R | 0 idle, 1 charging, 2 discharging |
| system | 850 | U16 | W R | Total DC PV |
| multi | 4540 | U16 | W R | PV yield power |
| multi | 4574 | U16 | 0.1 kWh R | Daily yield today |
| multi | 4598/4599 | U16 each | W R | PV tracker 0/1 power, if supported |
| multi | 4603–4604 | U32 | kWh R | User-reset yield; not necessarily lifetime |
| multi | 4609 | U16 | enum W | ESS mode; 3 external control candidate |
| multi | 4610–4611 | S32 | W W | ESS AC power setpoint |
| multi | 4612 | U16 | enum W | Disable feed-in |
| multi | 4613 | U16 | enum W | Disable charge; verify actual effect on PV vs grid |
| multi | 4614 | U16 | % W | Minimum SOC |
| acsystem | 4900 | U16 | enum R | AC system state |
| acsystem | 4921 | U16 | enum W | ESS mode; 3 external control candidate |
| acsystem | 4922–4923 | S32 | W W | AC system setpoint |
| acsystem | 4924 | U16 | enum W | Disable feed-in |
| acsystem | 4925 | U16 | % R | Active SOC limit |
| acsystem | 4929 | U16 | enum W | Disable PV (not grid-charge disable; do not conflate) |

W in access column reflects CSV listing, not a verified runtime permission or readback. The manual describes VictronConnect ESS setup; commissioning must confirm the actual mode and how it can be safely restored. Obtain BMS limits and permissions from verified services for the installed battery; no guessed register IDs. Native timeout behavior, invalid value sentinels, signedness and power limits need on-device verification.

## Known reference-flow flaws (B static review)

- Dispatch countdown expiration does not revoke enable or stop controller output; a later timer read may return the stored value again.
- OFF path still writes mode and a manual grid target (default 200 W); control state can be restored at startup.
- Stale battery feedback can lead to open-loop target; missing PV/load can leave old command applied.
- Generic ±25 kW limits, no wired min-SOC output, and no verified BMS envelope. Current code has KP 0.60, KI 0.015, deadband 25 W, unlike README values.
- Several empirically polled registers return zero, including alternate SOC and energy; no distinction for missing data in returned numeric values.

These are reasons to implement independent safety semantics and tests rather than transplant the flow verbatim.

## Additional upstream-confirmed BMS register metadata (V C)

| Service | Address | Type | CSV divisor | Access | Meaning |
|---|---:|---|---:|---|---|
| battery | 256–257 | S32 | 1 | R | Battery power W |
| battery | 259 | U16 | 100 | R | Battery voltage V |
| battery | 266 | U16 | 10 | R | SOC % |
| battery | 304 | U16 | 10 | R | SOH % |
| battery | 305 | U16 | 10 | R | Maximum charge voltage V |
| battery | 306 | U16 | 10 | R | Battery low voltage V |
| battery | 307 | U16 | 10 | R | Maximum charge current A |
| battery | 308 | U16 | 10 | R | Maximum discharge current A |
| battery | 309 | U16 | 10 | R | Capacity Ah |
| battery | 318–319 | S16 each | 10 | R | Minimum/maximum cell temperature °C |
| battery | 320–325 | U16 each | 1 | R | Charge/discharge current, cell imbalance, internal failure, high/low charge temperature alarms |

Use the verified BMS service Unit ID and actual validity/permission evidence. Voltage × current is only a conservative starting point for the directional DC power envelope; equipment, SOC, site, losses and other protections also constrain it. A zero current limit is restrictive, not permission to assume unlimited power. A successful numeric response may mask missing D-Bus data.
