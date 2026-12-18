# Victron Multi Rs

## Purpose

Read Victron GX telemetry and provide an explicitly commissioned Multi RS Solar 48/6000 control adapter, including integrated solar charging.

## ADDED Requirements

### Requirement: GX service discovery

The gateway SHALL resolve or explicitly configure the GX Unit IDs for system, Multi RS, AC system and relevant battery services and validate their availability.

#### Scenario: Different installation

- **WHEN** the Multi RS device instance differs from the reference project
- **THEN** the configured or discovered Unit ID is used instead of a hard-coded instance number

### Requirement: System energy telemetry

The adapter SHALL provide timestamped battery power, SOC, voltage, grid power, household load and available PV power with explicit quality and normalized signs.

#### Scenario: Battery direction

- **WHEN** valid Victron battery power is positive and the state indicates charging
- **THEN** the normalized power is positive

#### Scenario: Grid sign

- **WHEN** the GX reports positive grid import
- **THEN** internal grid power remains positive import

### Requirement: Read-only device report

The observer SHALL report GX firmware, signed Multi RS L1 AC input and output power, and battery voltage, signed current, SoC and temperature from their selected services. The observer SHALL omit device metadata for which the selected Modbus service has no verified mapping.

#### Scenario: Battery temperature unavailable

- **WHEN** the temperature register cannot be read and the BMS returns the other measurements
- **THEN** the report marks temperature missing and preserves the readings for voltage, current and SoC

#### Scenario: AC-coupled PV inverter selected

- **WHEN** a configured or discovered AC PV inverter service is selected for observation
- **THEN** the observer reports its L1–L3 power and observation quality separately from GX system DC PV and Multi RS tracker measurements
- **AND** an unavailable AC PV read reports missing values without discarding the other observations

### Requirement: Integrated MPPT telemetry

The adapter SHALL support the integrated Multi RS PV total, available tracker-level power and daily energy readings without double counting system PV.

#### Scenario: Integrated PV included

- **WHEN** system DC PV already contains the Multi RS production
- **THEN** the adapter uses one authoritative total and does not add the same tracker powers again

#### Scenario: Daily yield

- **WHEN** the verified Multi RS daily yield register reports 12.3 kWh
- **THEN** the gateway publishes 12.3 kWh with the correct daily period

### Requirement: Profile-specific control

The adapter SHALL use only a verified Multi RS ESS control path and SHALL NOT apply VE.Bus or MultiPlus-specific writes to Multi RS devices.

#### Scenario: AC system available

- **WHEN** commissioning confirms the AC-system setpoint path
- **THEN** the selected adapter uses the verified 32-bit AC-system setpoint register

#### Scenario: Unsupported firmware

- **WHEN** the required mode or control register is unavailable
- **THEN** physical control remains disabled

### Requirement: Control capability discovery

The adapter SHALL record which mode, feed-in, charge, SOC and readback operations are supported by the actual firmware and topology.

#### Scenario: Missing disable-charge capability

- **WHEN** the firmware cannot safely implement a required grid-charge constraint
- **THEN** dispatch requiring that constraint is refused

### Requirement: Control release

The adapter SHALL implement a verified release operation that returns control to the approved native ESS state or a site-specific safe fallback.

#### Scenario: Operator disarms

- **WHEN** the gateway currently owns the ESS control session
- **THEN** it stops accepting physical dispatch, executes the verified release and reports the result

### Requirement: Capability-driven control strategy

The adapter SHALL record actual firmware, topology, service identity and capability evidence for each required operation. The initial strategy SHALL use only a commissioned AC power setpoint path over Modbus; D-Bus-only inverter power, discharge setpoint and PowerGuard controls SHALL remain unavailable in this change.

#### Scenario: D-Bus property without register

- **WHEN** a property is present in upstream dbus-acsystem but has no verified Modbus mapping
- **THEN** the Modbus adapter reports it unsupported and does not invent an address or silently fall back to another transport

### Requirement: AC-system aggregation and response verification

When using the AC-system service, the gateway SHALL submit the total approved system setpoint without splitting it again. It SHALL validate the commissioned topology and actual measured response before declaring control effective. Multi-unit live control requires separate topology commissioning.

#### Scenario: Successful write without physical response

- **WHEN** a setpoint write succeeds but AC connectivity or observed response is inconsistent with the commissioned behavior
- **THEN** the controller reports unconfirmed actuation and initiates the fault/release path

#### Scenario: Mock response verification

- **WHEN** the mock GX acknowledges a command and the register readback agrees
- **THEN** control remains unconfirmed until a fresh post-write grid and battery measurement meets the configured response tolerances within the allowed settling window

#### Scenario: Topology changes

- **WHEN** the set of connected units or required phase coverage changes during control
- **THEN** the controller faults until the new topology is verified and explicitly re-armed

### Requirement: Dynamic BMS constraints

The adapter SHALL obtain commissioned BMS charge and discharge current limits, voltage and relevant alarm/permission evidence and supply conservative directional constraints to the control core. Missing or ambiguous critical inputs SHALL NOT permit active control.

#### Scenario: Charge limit is zero

- **WHEN** the BMS charge current limit is zero or cannot be verified
- **THEN** no positive battery charge command is authorized

### Requirement: Mock actuator transaction verification

The candidate actuator SHALL check the contract and write gate before applying any target, and SHALL verify the complete mode and setpoint readback after each write. The mock actuator SHALL have no platform write transport.

#### Scenario: Write acknowledgement is lost

- **WHEN** an acquire or update write might have reached the mock GX
- **THEN** the actuator inhibits new targets and requires a fresh ownership check before attempting release

#### Scenario: Competing settings are observed

- **WHEN** the current mode or setpoint differs from the settings attributable to the session
- **THEN** the actuator stops writes and reports the ownership conflict without overwriting the observed settings
