# Remote Dispatch

## Purpose

Translate validated Solis Remote Dispatch transactions into bounded, time-limited battery power intents independently of physical actuation.

## ADDED Requirements

### Requirement: Dispatch state

The gateway SHALL maintain explicit dispatch states for disabled, ready, active, expired and faulted, separate from the operator arm state.

#### Scenario: Enable without valid target

- **WHEN** a client enables dispatch without a complete valid command
- **THEN** the gateway remains ready and issues no physical target

#### Scenario: Unsupported control mode

- **WHEN** a requested mode is not verified for the profile
- **THEN** no physical target is produced

### Requirement: Atomic setpoint

The gateway SHALL commit a complete signed 32-bit power target atomically and SHALL NOT actuate a partially updated two-register value.

#### Scenario: Complete FC16 target

- **WHEN** both target words are written in one valid transaction
- **THEN** one coherent signed target is produced

#### Scenario: Partial FC06 target

- **WHEN** only one target word has been updated
- **THEN** the previous complete command is not replaced by a mixed-word value

### Requirement: Power target decoding

The gateway SHALL convert the verified Remote Dispatch target representation to signed watts using checked arithmetic.

#### Scenario: Target scaling

- **WHEN** raw signed target is 300 in the confirmed 10 W profile
- **THEN** the resulting battery target is +3000 W charging

#### Scenario: Out of range

- **WHEN** a decoded target exceeds the configured accepted range
- **THEN** it is refused or safely limited according to the verified profile and the outcome is recorded

### Requirement: Function flags

The gateway SHALL decode verified function flags and reject or safely decline unsupported combinations that would affect safety or energy constraints.

#### Scenario: Grid charging prohibited

- **WHEN** a verified dispatch flag disallows grid charging
- **THEN** the battery command cannot intentionally import energy for charging

#### Scenario: Unknown safety flag

- **WHEN** a flag combination has no verified semantics
- **THEN** active control is refused for the command

### Requirement: Dispatch lease

The gateway SHALL enforce command expiry on a monotonic clock independently of incoming Modbus reads, with renewal limited to verified qualifying writes and a local maximum duration.

#### Scenario: No client traffic

- **WHEN** the active dispatch deadline passes
- **THEN** the command expires, physical keepalive stops and the safety release begins

#### Scenario: Read-only polling

- **WHEN** the bridge continues to read telemetry but sends no qualifying renewal
- **THEN** the deadline is not extended

### Requirement: Truthful dispatch status

The gateway SHALL distinguish stored register values, accepted intent, active physical control and measured response.

#### Scenario: Write accepted in simulation

- **WHEN** the client writes a permitted dispatch register
- **THEN** the virtual state is updated without reporting a real Victron actuation

#### Scenario: Timeout after enable

- **WHEN** a previously enabled dispatch expires
- **THEN** status remains expired or inactive until an eligible new command is accepted

### Requirement: Closed-loop simulation

The opt-in loopback dispatch fixture SHALL apply complete synthetic intents to the simulated plant and expose its measured response on the read-only fake GX endpoint. The fixture SHALL retain an inactive advertised Solis dispatch capability.

#### Scenario: Complete synthetic dispatch

- **WHEN** an enabled fixture receives a valid complete synthetic charge or discharge command
- **THEN** the controller drives the simulated plant within its limits and fake GX telemetry reflects the resulting signed battery power

#### Scenario: Synthetic dispatch expires

- **WHEN** the local lease deadline passes without a qualifying write
- **THEN** the independent watchdog releases the simulated battery target without requiring another request
