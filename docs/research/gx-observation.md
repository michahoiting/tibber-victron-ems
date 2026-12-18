# Linux GX read-only observation

`observe-gx` performs a diagnostic snapshot. It uses Modbus holding-register reads (FC03) only. The client validates protocol and frame length, transaction and Unit ID, function, quantity and exception response. A timeout or transport failure can retry once on a new socket and with a new transaction ID. An invalid reply closes the socket and fails the read. Deadlines are monotonic, and reconnect backoff is bounded.

## Unit ID selection

The GX system defaults to Unit ID 100. Multi RS, AC-system, BMS and AC PV inverter service IDs can be provided explicitly. The command can also resolve IDs from connected service identities supplied with `--service KIND:INSTANCE`. Populate that inventory from the GX **Available services** screen. Use the actual Device Instance for this form. If the screen gives only a Unit ID, use the relevant `--*-unit` flag. There is no Modbus scan.

The adapter checks a direct service and Device Instance match before consulting the pinned fallback translation table. Multiple connected instances of the same kind require explicit selection. A confirmed Modbus response establishes read availability, while installed device identity and capability still depend on the inventory and commissioning evidence.

For a SolarEdge or other AC PV inverter exposed as a GX PV inverter service, pass `--pv-inverter-unit UNIT` or enter its Device Instance with `--service pvinverter:INSTANCE`. The latter selects the service automatically when there is exactly one such inventory entry.

## Telemetry and validity

- **System:** Battery voltage, power, direction and SoC from the GX system block, and per-phase load and grid readings plus a three-phase total. The observer prefers 32-bit AC mappings. It uses the legacy 16-bit block when the GX reports the wide block as an illegal address. Positive grid power means import. Positive battery power means charging.
- **PV:** GX system DC PV is the default authoritative DC total. Multi RS yield power, individual trackers and today's device-local energy are reported separately. An explicit coverage decision is required to substitute the integrated Multi RS value for the system total. Daily rollover or reset is flagged without inventing a cumulative increment.
- **AC PV inverter** reports L1–L3 power from the selected inverter under `ac_pv_inverter_unit`, using the wide mappings at 1058, 1060 and 1062. Each phase has its own sample quality. An unavailable read leaves the three phase samples missing. See the [daylight power balance](commissioning-preflight.md#daylight-power-balance) for the SolarEdge cross-check.
- **Quality:** Each successful observation carries the monotonic time of receipt. A missing read preserves no value. A successful zero that the driver cannot distinguish from unavailable D-Bus data is marked ambiguous. Invalid SoC, stale samples, missing values and observed contradictions do not become valid control inputs. A large enough voltage disagreement makes the BMS ceiling unavailable.
- **BMS:** Battery service voltage, charge/discharge current limits, permission flags and selected alarms are separate samples. Zero or unverifiable current/permission yields a zero ceiling for that direction. Missing or conflicting voltage and uncorroborated alarms leave the ceiling unavailable. The CLI reports evidence and does not authorize control.
- **Capabilities:** The record keeps the GX firmware code, configured service/observed inventory identity, Multi RS phase count and read evidence separate. The adapter reports the known `multi` and `acsystem` differences, and marks D-Bus-only features unmapped. A readable setting grants no write authority.

## Device report

- **Cerbo GX:** The system service provides the firmware words at 834–835. The report shows the firmware version base and the raw beta code separately.
- **Multi RS:** The observer reads L1 AC input and output power independently from 4506 and 4516. The signed readings use the pinned 10 W resolution. They describe the inverter's own AC ports.
- **Battery:** The observer reads BMS voltage (259), signed current (261), temperature (262) and SoC (266) separately from the selected battery service. The SoC retains the source's 0.1 percentage-point resolution. Independent reads preserve other measurements if a sensor register is unsupported.

The report omits hardware serial numbers and Multi RS and BMS firmware versions because the selected Modbus services lack verified mappings for those fields.

## Verification status

The read-only client and observation CLI were tested against the fake GX. Operator-authorized FC03 checks confirmed replies from the installed GX system, Multi RS, AC-system and identified CAN-bus battery services. The GX service screen and battery monitor metadata agreed with the pinned Unit ID translation.

The operator's Victron display showed battery discharge, near-zero net grid exchange, and the same per-phase grid directions as the Modbus observation. Battery power, SoC, and AC load were close across the two observations. They were taken a few minutes apart, so this checks direction, scale and approximate agreement at the observed operating point.

The live BMS voltage and SoC agreed with the GX system readings at their respective resolutions. The directional current limits returned nonzero readings. The permission and alarm fields returned zeros that could represent missing source data, and remain ambiguous. This completes the read-only validation. It leaves operational permission and alarm clearance for commissioning and authorizes no actuation. Installation addresses, identifiers and raw site measurements are kept outside the repository.

References: [Victron GX Modbus manual](https://www.victronenergy.com/live/ccgx:modbustcp_faq), [pinned metadata](../../vendor/victron/dbus_modbustcp/SOURCE.md), and [pinned direct and fallback service resolution](https://github.com/victronenergy/dbus_modbustcp/blob/205bf75ecfc4e6263a3d36db5b5c1ee19f38f74d/mappings.cpp#L712-L731).


### Device report hardware check

On 17 December 2026, the extended observer received the GX firmware and all requested battery and inverter measurements from the installed plant using FC03. A separate FC03 client confirmed the battery current's discharge sign. Voltage times current agreed with both the BMS and GX system battery power within rounding, and BMS SoC matched system SoC. The reported battery temperature was within the range of the BMS's reported cell temperatures. The Multi RS and AC-system readings had the same direction and matched within one 10 W register step at this operating point. The reads were sequential and do not verify other operating states or provide independent sensor calibration.

The site's live serial numbers and inverter/BMS firmware were outside the Modbus check. The test did not change operating state. Unit and loopback CLI tests verify signed scaling, unavailable temperature with the other readings present, ambiguous zero, firmware formatting, and an FC03-only request stream. Foundation checks and strict OpenSpec validation passed.
