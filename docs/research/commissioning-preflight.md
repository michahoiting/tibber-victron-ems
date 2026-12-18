# Task 6.2 commissioning preflight

**Status: incomplete. Physical control remains blocked.** This record combines the operator's installation information and screenshots with read-only checks on 18 December 2026 (Europe/Amsterdam). The live readings and screenshots describe individual operating points. The device settings below are transcribed from the supplied screenshots. Endpoint addresses, serial numbers and VRM identifiers are omitted.

## Installed equipment and logical topology

The table summarizes the hardware and topology checks. The SolarEdge [AC power check](#daylight-power-balance) and [daily-yield comparison](#solaredge-daily-yield-cross-check) have separate results.

| Item | Evidence | Still to confirm |
|---|---|---|
| Cerbo GX | Operator identified the hardware as Cerbo GX. Unit 100 returned Venus OS v3.86 from the system firmware registers. | — |
| Multi RS | VictronConnect identifies Multi RS Smart 48/6000/100, product ID `0xA443`. Victron lists this as the dual-tracker Multi RS Solar 48/6000/100-450/100 (`PMR482602020`). The screen reports firmware v1.34 and bootloader v1.03. Remote Console also identifies the Multi RS over VE.Can and reports VRM Device Instance 40. The `multi` service answered on Modbus Unit 40. The operator confirmed the Multi RS is on L1, AC-out is unused and neither built-in PV tracker has panels connected. Both the console and FC03 showed AC Input 1 active and L1 AC-in and AC-out voltage. | — |
| AC system | Unit 100 answered for `acsystem`. Local and aggregate ESS mode reads both returned mode 1. The supplied ESS screen confirms Optimized without BatteryLife, an ESS minimum SoC setting of 10% except during grid failure, and Dynamic ESS enabled. The follow-up screenshots show Dynamic ESS mode and status both Automatic with a 40% target SoC. The AC-system status reports External control while its ESS mode still shows Optimized without BatteryLife. These are separate fields. | Verify which control path is effective, its sign and scale, and its behavior during acquisition and release during commissioning. |
| Grid meter | The supplied GX service screen identifies a VM-3P75CT, Unit 30. VictronConnect shows product ID `0xA1B1`, firmware v1.11 and bootloader v1.06. Remote Console also reports VE.Can, VRM Device Instance 30 and phase order L1–L2–L3. FC03 returned signed L1–L3 power on that service. Per-phase readings were consistent with the system grid readings at the observed operating point. The operator confirmed that the VM-3P75CT sits immediately downstream of the utility meter and measures all three phases. The operator also confirmed that each current transformer is on the corresponding physical phase, connected to the matching meter input and mounted in the correct direction. | — |
| Battery | Remote Console identifies the CAN-bus JK-BMS as product ID `0xB007` with firmware v19.26 and VRM Device Instance 512. The battery service answered on Modbus Unit 225. The battery settings show 48 V, 314 Ah, lithium (LiFePO4), and BMS control enabled. The live BMS reported voltage, current, temperature and SoC. The operator confirmed that the battery pack is correctly installed. | Validity of direct permission signals. |
| AC PV | The GX service list identifies the SolarEdge inverter on Unit 20. The operator confirmed its connection on L1 downstream of the VM-3P75CT. The daylight check verified live AC power separately from DC PV. | Matched daily-yield comparison. |
| Tibber Bridge | The supplied Tibber app screenshots identify model TJH01, firmware 2611.1.15 and status Online. The operator selected Solis S6-EH1P for the first isolated test. | Applicable provider scope and observed Modbus behavior for the intended test. See the [Bridge inventory](bridge-interoperability.md#installed-bridge). |

VictronConnect exposes the installed Multi RS model and firmware in [Product info](https://www.victronenergy.com/media/pg/Multi_RS_Solar/en/victronconnect-setup%2C-configuration-and-operation.html#product-info). The product code distinguishes the tracker generations in the [Victron RS firmware changelog](https://communityarchive.victronenergy.com/storage/attachments/multi-rs-inverter-rs-and-mppt-rs-firmware-changelo.pdf#page=1).

The operator confirmed a three-phase measurement boundary immediately downstream of the utility meter, a Multi RS on L1, and an unused AC-out. The supplied GX **AC system** configuration identifies AC Input 1 as Grid, AC Input 2 as unavailable and the configured AC load location as AC input only. Grid failure monitoring is enabled. The SolarEdge is AC-coupled downstream of the VM-3P75CT on L1. Its generation contributes to the meter’s net L1 reading together with the other L1 flows. A separate PV reading supplies gross SolarEdge production for power-balance checks. The Multi RS has no connected DC PV.

## Daylight power balance

On 18 December 2026 at 10:11 CET, six read-only FC03 snapshots compared the SolarEdge, the VM-3P75CT, the Multi RS and the GX system report. Each snapshot took 4–103 ms, with about 0.65 s between snapshots. Device updates are asynchronous. Direct SolarEdge power and the GX grid-side AC PV report both showed 143–147 W on L1, with zero readings on L2 and L3. GX system DC PV returned zero throughout. The SolarEdge position and legacy 16-bit L1 power reads still returned exception 0x0A. The wide power mapping succeeded.

The VM-3P75CT measures net grid exchange. For the configured AC input-only load topology, estimate household AC load by adding signed meter power and direct SolarEdge power, then subtracting signed Multi RS AC input power. Meter import is positive. Multi RS AC input power goes negative when it supplies the AC bus. Battery DC power does not enter this AC balance.

| 10:11:30 CET snapshot | L1 | L2 | L3 | Total |
|---|---:|---:|---:|---:|
| Net grid exchange at the VM-3P75CT | −415 W | +6 W | +410 W | +1 W |
| SolarEdge AC production | 147 W | 0 W | 0 W | 147 W |
| Multi RS AC contribution | 510 W | — | — | 510 W |
| Estimated household AC load | 242 W | 6 W | 410 W | 658 W |
| Household AC load reported by GX | 249 W | 6 W | 409 W | 664 W |

The total difference was 6 W in this snapshot and at most 30 W across all six. This corroborates the SolarEdge power reading and the balance at this operating point. GX household load is derived from system measurements, so the comparison checks consistency between reported signals. The matched daily-yield comparison remains open.

The direct reads used Unit 20 registers 1058–1063 for SolarEdge power, Unit 30 registers 2638–2643 for signed meter power, Unit 40 register 4506 for Multi RS AC input and Unit 100 registers 890–895, 902–907 and 850 for GX grid-side AC PV, household load and DC PV. A follow-up run with the updated `observe-gx --pv-inverter-unit 20` showed 150 W on L1 separately from the zero DC and tracker readings. All checks used Modbus FC03.

## SolarEdge daily-yield cross-check

**Interval energy corroborated. SolarEdge daily total recorded.** On 18 December 2026, the SolarEdge L1 forward-energy register exposed through the Cerbo GX increased by **0.03 kWh (30 Wh)** between about 10:11 and 10:26 CET. The pinned Modbus mapping uses an unsigned 32-bit cumulative counter at Unit 20 registers 1046–1047, with 0.01 kWh per count. At the second read, the inverter service reported 152 W and the GX grid-side AC PV report showed 151 W. Both showed power on L1 only. The GX DC PV power and Multi RS daily yield returned zero at that check.

The pinned PV inverter map provides forward-energy counters without a SolarEdge calendar-day yield register. The Multi RS daily-yield register covers its own PV trackers. The interval difference establishes that the GX-exposed SolarEdge counter advances while producing.

The SolarEdge app shows **3.77 kWh** under `Dag → Gisteren → Productie`. The operator confirmed that this is the daily production for **17 December 2026**. The electricity dashboard also shows 3.77 kWh for the SolarEdge inverter on that date.

A matching GX-derived daily yield is still needed for a calendar-day comparison. Use the same date, local time zone and generation scope for both sources. VRM derives its historical energy from data collected by the GX. SolarEdge's Periodic AC Energy report supports a selected date range for each inverter. All live device checks used FC03. [Pinned GX register map](../../vendor/victron/dbus_modbustcp/attributes.csv) · [Victron VRM dashboard](https://www.victronenergy.com/media/pg/VRM_Portal_manual/en/dashboard.html) · [SolarEdge Monitoring Platform reports](https://knowledge-center.solaredge.com/sites/kc/files/monitoring_portal_reports.pdf#page=2)

## Observed settings and approved site limits

| Field | Observed setting | Operator-approved gateway limit |
|---|---|---|
| Maximum battery charging power | Dynamic ESS planning shows 5 kW. The battery settings show a configured 100 A charge limit. | 5,000 W |
| Maximum battery discharging power | Dynamic ESS planning shows 5 kW. The battery settings show a configured 100 A discharge limit. | 5,000 W |
| Maximum net grid import | Dynamic ESS planning shows 17 kW import. FC03 and Remote Console show a 25.0 A configured current limit. | 25 A per phase at the VM-3P75CT |
| Battery export and maximum net grid export | Dynamic ESS planning shows export enabled and 17 kW export. | Battery export allowed. Net export capped at 25 A per phase at the VM-3P75CT. |
| Minimum and maximum operational SoC | The ESS screen shows a 10% minimum except during grid failure. The separate low-SoC shutdown option in the battery settings is off. The observed 40% Dynamic ESS target is a schedule value. | 10–100% |
| Configured grid code and displayed protection settings | The supplied VictronConnect **Net** screenshot shows **Europe**, **LOM (compliant)** on AC In 1, and locked settings. | Recorded from the operator screenshot |
| Basis for approval | — | Explicit approval from the site operator in the project conversation |

The operator confirmed a three-phase connection at 25 A per phase. At nominal 230 V phase-to-neutral, the three phases correspond to a combined 17.25 kVA, or approximately 17 kW at unity power factor. The gateway retains individual current limits in both directions. The configured battery power and SoC bounds are recorded separately from the GX, BMS and inverter limits.

[config/site-limits.json](../../config/site-limits.json) records the approved settings. Validation is offline. Phase-aware enforcement and physical commissioning remain pending. VRM shows Green mode and 16 kWh planning capacity, and it scopes its import and export settings to Dynamic ESS schedules.

The screenshot records the selected inverter profile. Verification of behavior on grid loss and restoration remains part of supervised commissioning. [Multi RS Solar installation manual](https://www.victronenergy.com/media/pg/Multi_RS_Solar/en/installation.html)

## GX charge-control settings

The supplied GX **Charge Control** screens show DVCC enabled and JK-BMS explicitly selected as the controlling BMS. The optional GX-wide charge-current limiter is off. The managed-battery charge-voltage limiter is enabled at 56.8 V. This is the configured GX override to record alongside the BMS-reported 57.0 V CVL. The effective charging voltage was outside this screenshot check.

Shared Voltage Sense and Shared Temperature Sense are enabled. The temperature sensor is selected automatically and the GX identifies the CAN-bus JK-BMS as the sensor in use. Shared Current Sense is enabled in the settings, with the displayed runtime status **Disabled (external control)**.

## BMS operating evidence

| Check | Remote Console | Follow-up FC03 on Unit 225 |
|---|---|---|
| Charge voltage limit (CVL) | 57.00 V | 57.0 V at 305 |
| Charge current limit (CCL) | 126 A | 125.6 A at 307 |
| Discharge current limit (DCL) | 133 A | 133.4 A at 308 |
| Charge request | No | Outside this register check |
| Modules | 1 online, 0 offline | 1 online, 0 offline at 1302–1303 |
| Modules blocking charge or discharge | 0 and 0 | 0 and 0 at 1304–1305 |
| Direct charge and discharge permission flags | Separate flags were absent from the supplied screens | 0 and 0 at 1297–1298, ambiguous |

The nonzero CAN-bus limits and zero module blocking counts corroborate the observed operating state. A charge request is a separate BMS signal from the permission to charge. The dedicated permission flags and alarm zeros remain unverified. The [direct JK-BMS app snapshot](#direct-jk-bms-app-and-gx-follow-up) corroborates local switch status. The gateway still needs a verifiable source for permissions and alarms before relying on them. The read-only battery current limits, ESS minimum and VRM planning values are operating evidence. The gateway configuration records the operator-approved caps.

In the additional Remote Console screenshots, each displayed JK-BMS alarm is marked OK, including the charge and discharge overcurrent, temperature, internal fault and cell imbalance entries. This corroborates the displayed alarm state at that observation. The history page shows cumulative energy in both directions. The screens leave the individual charge and discharge permission bits and source freshness unverified.

### Read-only permission cross-check

Three samples at two-second intervals returned 57.0 V CVL, 125.6 A CCL and 133.4 A DCL. Each showed one online module, zero offline modules, zero module blocks in either direction and nonzero BMS-reported discharge current. Unit 225 returned two zero permission bits in every sample. The GX system's `ChargeDisabled` and `DischargeDisabled` candidate registers (Unit 100, 933 and 934) each returned exception 02, including individual reads. The observed discharge corroborates that current was flowing during the samples. Charge permission and the semantics of the direct Modbus flags remain unverified.

Victron's pinned Modbus implementation returns zero for invalid D-Bus values. The Venus OS path reference lists the separate `/Io/AllowToCharge` and `/Io/AllowToDischarge` fields under the Lynx-specific paths. That provides a plausible explanation for the JK-BMS zeros. It does not show whether the installed JK-BMS service publishes those fields. [Modbus conversion](https://github.com/victronenergy/dbus_modbustcp/blob/205bf75ecfc4e6263a3d36db5b5c1ee19f38f74d/mappings.cpp#L243-L247) · [Venus OS battery paths](https://github.com/victronenergy/venus/wiki/dbus#battery) · [Victron CAN-bus limits](https://www.victronenergy.com/media/pg/Cerbo_GX/en/dvcc---distributed-voltage-and-current-control.html)

- If an authorized local GX shell is available, identify the connected battery service by `/DeviceInstance` 512 and read `/Io/AllowToCharge` and `/Io/AllowToDischarge` with D-Bus `GetValue`. Compare with `/Info/MaxChargeCurrent` and `/Info/MaxDischargeCurrent` at the same time. Record present values, absent paths and invalid values separately. The existing SSH connection was refused from the workstation. The D-Bus check was not run and no service was enabled. [Read-only D-Bus examples](https://github.com/victronenergy/venus/wiki/commandline---development#working-with-d-bus)
- A direct JK-BMS **Status** capture of charge and discharge switches and active alarms, alongside GX **Parameters** and **Details**, can corroborate the BMS state at that moment. Use monitoring screens during normal operation. A screenshot does not establish a continuous permission signal for the gateway. [JK inverter BMS manual](https://onvolt.pl/wp-content/uploads/2025/06/BMS-JK-Inverter-EN-manual-05-25.pdf)

The gateway retains the ambiguous quality for the two zero bits. A different automated permission strategy would require separate evidence for the installed CAN-bus profile, including how each direction reports denial and how a missing or stale limit inhibits actuation.

### Direct JK-BMS app and GX follow-up

The operator's 18 December 2026 screenshots identify the battery controller as a **JK-PB2A16S20P**, hardware V19A, firmware V19.26 and app V5.12.0. The pack was configured for 16 LFP cells and 314 Ah. The CAN protocol selection was 004, labelled Victron in the app.

At 13:52 CET, the app's live **Status** showed **Charge ON** and **Discharge ON**, 52.17 V, −0.60 A and 23% SoC. The signed current shows light discharge at the time of the capture. The two ON labels describe the BMS switches.

At 13:54:55 CET, a separate read-only FC03 check on Unit 225 showed 52.19 V, −0.3 A and 23% SoC. CVL, CCL and DCL were 57.0 V, 125.6 A and 133.4 A. The service reported one module online, zero offline and zero modules blocking either direction. Registers 1297–1298 still returned 0/0, and the six alarm registers returned zero. At that snapshot the system service reported zero current and power and an Idle state. A subsequent `observe-gx` run showed −31 W and Discharging on the system service while the dedicated Unit 225 permission registers remained ambiguous zeros.

A repeat observation on 18 December at 13:57 CET reproduced the low-power state difference. Five FC03 snapshots about two seconds apart showed GX system power at −20 W with state Idle in the first two snapshots, then −31 W with state Discharging in the next three. The JK-BMS measured −20 to −31 W and −0.4 to −0.6 A. The repeated `observe-gx` run flagged the −20 W/Idle combination as inconsistent. The two Modbus permissions stayed at 0/0, the six alarm words stayed zero, and no battery module reported blocking either direction. The reported CVL, CCL and DCL stayed at 57.0 V, 125.6 A and 133.4 A. This series confirms the observed behavior near idle. The state transition threshold and reason are unverified.

The app screenshot and the FC03 checks were taken a few minutes apart. The screenshots in this set are from the JK app. A same-time comparison with GX alarm and battery status screens and verification of machine-readable permission, denial and stale-data behavior remain open. No settings were changed or Modbus writes performed.

## Preflight disposition

| Checklist item | Status | Evidence or open requirement |
|---|---|---|
| Device topology | Operator-confirmed | The operator confirmed meter placement, three-phase coverage, current transformer phase and input matching, current transformer mounting direction, and correct installation of the battery pack. The AC wiring of the Multi RS and SolarEdge is documented above. |
| Firmware | Recorded | Live GX version and screenshot-reported Multi RS, meter, BMS and Bridge versions recorded. Recheck the Bridge version when recording an authorized trace. |
| Services | Partial | System, Multi RS, AC-system, meter and BMS replied. SolarEdge wide power and forward-energy reads succeeded. Its position and legacy power reads returned exception 0x0A. |
| AC PV power observation | Confirmed | SolarEdge and GX reported 143–147 W on L1 during the daylight check. The calculated household load was within 30 W of the GX report across six snapshots. The Linux observer reports the selected AC inverter separately from Multi RS DC PV. |
| AC PV daily yield | Pending | The SolarEdge app confirms 3.77 kWh on 17 December. A matched GX-derived daily total remains pending. |
| BMS envelope | Blocked | CAN limits and module counts corroborated. DVCC selects JK-BMS and the GX alarm screen showed OK. Operator-approved power and SoC limits are recorded. The app showed both switches ON during the observed light discharge. Validity of the Modbus permission and alarm signals remains pending. |
| Site envelope | Recorded | Operator-approved battery power, SoC, battery export and 25 A per-phase net import and export limits at the VM-3P75CT are recorded. The VictronConnect screenshot records the configured Europe profile and the displayed loss-of-mains setting on AC In 1. |
| Provider scope | Pending | See the [Bridge interoperability evidence](bridge-interoperability.md). |
| Exclusive control | Blocked | The follow-up screen shows Dynamic ESS in Automatic mode. Verify exclusive ownership and the status of any other controller for the proposed commissioning window. |
| Native control | Not run | Candidate registers returned data. Physical control effects and release remain tests for 6.3. |
| Native fallback | Not run | Device-side timeout and recovery remain tests for supervised commissioning. |
| Register provenance | Recorded | Pinned inputs and hashes recorded below. |
| Capability record | Partial | Read access was observed for Multi RS and AC-system mode and candidate setpoint. Power response and release are commissioning evidence. |
| Measurement validity | Blocked | Direct BMS permission bits and the validity of automated alarm reads remain unresolved. The GX alarm screen provides point-in-time corroboration. Repeated low-power samples showed −20 W with Idle, followed by −31 W with Discharging. The observer flagged the −20 W/Idle pairing as inconsistent. |
| Refresh contract | Mock only | Task 6.1a verifies refresh and response against mock GX. Native timing remains pending. |
| Operator approval | Limits approved | Read-only checks were authorized. Supervised, bounded writes require separate explicit approval under task 6.3. |

## Read-only verification record

- Build base `e861f1b1e20e14ac4633399a1a63cf482f21ea0f`. The [pinned metadata manifest](victron-upstream.md#source-manifest) records upstream revisions. Registry SHA-256 `5069ebc7a7e4214195684732e7034e786f5639f8d29d051155fe4f04e8a6fa6c`. Generated register catalog SHA-256 `013743a18b3e2806cd416739bf146ce134e0ceea16b7b7ff7014fcadba8a5b27`.
- Ran the existing Linux observer with `observe-gx --gx-address <LAN-IP>:502 --system-unit 100 --multi-unit 40 --acsystem-unit 100 --service battery:512 --battery-unit 225`. A separate FC03 client checked the source selection, meter and phase data, Multi RS AC input and tracker signals, ESS mode, and SolarEdge position. No register writes or configuration changes occurred.
- Additional FC03 spans (unit, decimal address, word count): system `(100, 826, 1)` and `(100, 908, 6)`; AC system `(100, 4921, 1)`; Multi RS `(40, 4500, 1)`, `(40, 4510, 1)`, `(40, 4524, 2)`, `(40, 4594, 4)`, `(40, 4605, 4)`, `(40, 4609, 1)` and `(40, 4630, 4)`; meter `(30, 2600, 3)`; SolarEdge `(20, 1026, 2)`. The observer already reads the BMS permission flags separately.
- Follow-up FC03 spans: AC system `(100, 4940, 1)` and `(100, 4942, 1)`, Multi RS `(40, 4522, 1)`, AC-system ESS mode `(100, 4921, 1)`, and JK-BMS `(225, 305, 1)`, `(225, 307, 2)`, `(225, 1297, 2)` and `(225, 1302, 4)`. Both AC Input 1 current-limit readings and the energy-meter setting returned 25.0 A. The check did not establish the metering boundary or the approved limit across all phases. No register writes or configuration changes occurred.
- Permission cross-check FC03 spans: JK-BMS `(225, 256, 2)`, `(225, 261, 1)`, `(225, 305, 1)`, `(225, 307, 2)`, `(225, 1297, 2)`, `(225, 1302, 4)`, `(225, 320, 6)` and GX system `(100, 933, 2)` plus individual reads for 933 and 934. No writes or forced load changes occurred.
- `bash scripts/check-foundation.sh` and `openspec validate bootstrap-tibber-victron-ems --strict` passed.
- For MRS-01, the GX inventory and successful FC03 power reads corroborate SolarEdge Unit 20. The optional position mapping was unavailable. The operator confirmed the inverter position. MRS-02 has cross-checks from the [17 December hardware observation](gx-observation.md#device-report-hardware-check) and the additional meter comparison. For MRS-03, the Multi RS has no DC PV wired on this site. The daylight check corroborates AC-coupled SolarEdge power. The interval energy check corroborates an advancing SolarEdge counter. The SolarEdge app daily total is recorded. A matched GX-derived daily total remains pending. MRS-17 reproduced ambiguous or inconsistent data and keeps the write gate closed. Active-control acceptance tests were outside this run.
