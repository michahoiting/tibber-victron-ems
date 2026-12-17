# Linux GX read-only observation

`observe-gx` performs a diagnostic snapshot. It uses Modbus holding-register reads (FC03) only. The client validates protocol and frame length, transaction and Unit ID, function, quantity and exception response. A timeout or transport failure can retry once on a new socket and with a new transaction ID. An invalid reply closes the socket and fails the read. Deadlines are monotonic, and reconnect backoff is bounded.

## Unit ID selection

The GX system defaults to Unit ID 100. Multi RS, AC-system and BMS service IDs can be provided explicitly. The command can also resolve IDs from connected service identities supplied with `--service KIND:INSTANCE`. Populate that inventory from the GX **Available services** screen. Use the actual Device Instance for this form. If the screen gives only a Unit ID, use the relevant `--*-unit` flag. There is no Modbus scan.

The adapter checks a direct service and Device Instance match before consulting the pinned fallback translation table. Multiple connected instances of the same kind require explicit selection. A confirmed Modbus response establishes read availability, while installed device identity and capability still depend on the inventory and commissioning evidence.

## Telemetry and validity

- **System:** Battery voltage, power, direction and SoC from the GX system block, and per-phase load and grid readings plus a three-phase total. The observer prefers 32-bit AC mappings. It uses the legacy 16-bit block when the GX reports the wide block as an illegal address. Positive grid power means import. Positive battery power means charging.
- **PV:** GX system DC PV is the default authoritative DC total. Multi RS yield power, individual trackers and today's device-local energy are reported separately. An explicit coverage decision is required to substitute the integrated Multi RS value for the system total. Daily rollover or reset is flagged without inventing a cumulative increment.
- **Quality:** Each successful observation carries the monotonic time of receipt. A missing read preserves no value. A successful zero that the driver cannot distinguish from unavailable D-Bus data is marked ambiguous. Invalid SoC, stale samples, missing values and observed contradictions do not become valid control inputs. A large enough voltage disagreement makes the BMS ceiling unavailable.
- **BMS:** Battery service voltage, charge/discharge current limits, permission flags and selected alarms are separate samples. Zero or unverifiable current/permission yields a zero ceiling for that direction. Missing or conflicting voltage and uncorroborated alarms leave the ceiling unavailable. The CLI reports evidence and does not authorize control.
- **Capabilities:** The record keeps the GX firmware code, configured service/observed inventory identity, Multi RS phase count and read evidence separate. A Multi RS firmware string can be supplied from its device display. The adapter reports the known `multi` and `acsystem` differences, and marks D-Bus-only features unmapped. A readable setting grants no write authority.

## Verification status

The read-only client and observation CLI were tested against the fake GX. An operator-authorized FC03 check also confirmed replies from the installed GX system and Multi RS services. System battery direction was consistent with signed power, and the system and grid-meter registers had matching phase signs with small sample-to-sample magnitude differences. This is a Modbus cross-check. The Victron display comparison and live BMS verification are still pending. Installation addresses, identifiers and site measurements are kept outside the repository.

References: [Victron GX Modbus manual](https://www.victronenergy.com/live/ccgx:modbustcp_faq), [pinned metadata](../../vendor/victron/dbus_modbustcp/SOURCE.md), and [pinned direct and fallback service resolution](https://github.com/victronenergy/dbus_modbustcp/blob/205bf75ecfc4e6263a3d36db5b5c1ee19f38f74d/mappings.cpp#L712-L731).
