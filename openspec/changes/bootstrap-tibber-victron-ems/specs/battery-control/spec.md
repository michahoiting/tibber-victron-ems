# Battery Control

## Purpose

Convert requested battery power to an achievable Victron command while respecting site constraints and measured energy flows.

## ADDED Requirements

### Requirement: Power balance

The controller SHALL account for household consumption and PV generation when deriving a grid setpoint from the requested battery power.

#### Scenario: Charge from grid

- **WHEN** home load is 800 W, PV is 0 W and battery target is +3000 W
- **THEN** the ideal pre-loss grid target is +3800 W

#### Scenario: Charge with PV

- **WHEN** home load is 800 W, PV is 2000 W and battery target is +3000 W
- **THEN** the ideal pre-loss grid target is +1800 W

#### Scenario: Discharge

- **WHEN** home load is 800 W, PV is 0 W and battery target is -3000 W
- **THEN** the ideal pre-loss grid target is -2200 W

### Requirement: Feedback control

The controller SHALL use fresh measured battery power to correct tracking error within configured PI, anti-windup and slew-rate bounds.

#### Scenario: Persistent tracking error

- **WHEN** the target is valid and actual battery power differs within the permitted operating range
- **THEN** the controller corrects the error without exceeding the site envelope

#### Scenario: Invalid feedback

- **WHEN** battery feedback is missing or stale
- **THEN** closed-loop dispatch is suspended rather than falling back to uncontrolled target output

### Requirement: PV-only charging

When grid charging is prohibited, the controller SHALL limit charging to verified available PV surplus and account for measurement uncertainty and actual grid flow.

#### Scenario: Insufficient solar

- **WHEN** PV is 2000 W, load is 800 W and grid charging is prohibited
- **THEN** the charging request is limited to at most 1200 W before conservative margins

#### Scenario: Unexpected grid charging

- **WHEN** measured import indicates battery charging from the grid contrary to the constraint
- **THEN** the controller reduces or suspends charging and reports the violation

### Requirement: Dynamic limits

The controller SHALL constrain every command using verified BMS, inverter, SOC, grid import/export and site limits, including a conservative response to unavailable required limits.

#### Scenario: BMS denies charge

- **WHEN** the BMS disallows charging
- **THEN** no positive charging target is issued

#### Scenario: SOC floor

- **WHEN** the measured SOC reaches the approved discharge floor
- **THEN** discharge is stopped or prevented according to the safe site policy

### Requirement: Controller reset

The controller SHALL reset feedback state on loss of control, invalid data, mode changes and materially changed targets without permitting an unsafe first-command step.

#### Scenario: New dispatch target

- **WHEN** the target changes abruptly
- **THEN** integral state is reset and the physical slew limit still applies
