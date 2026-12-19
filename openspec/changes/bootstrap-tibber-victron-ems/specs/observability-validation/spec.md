# Observability Validation

## Purpose

Provide inspectable evidence, reproducible simulation and gated real-hardware commissioning without overstating third-party compatibility.

## ADDED Requirements

### Requirement: Diagnostics

The gateway SHALL expose bounded diagnostics for register requests, decoded commands, measurement age, state, limits, control ownership and command results.

#### Scenario: Dispatch refused

- **WHEN** a command fails a safety check
- **THEN** the diagnostic record identifies the reason, state and relevant limit

### Requirement: Protocol evidence capture

The project SHALL support an operator-authorized capture of local Modbus traffic with timestamps, firmware versions and sanitized reproducible fixtures.

#### Scenario: New register observed

- **WHEN** an authorized capture contains an undocumented read or write
- **THEN** the evidence can be linked to a register database entry without treating its semantics as proven

#### Scenario: Opt-in Modbus frame logging

- **WHEN** the operator enables full frame logging and its TRACE target on the Linux simulator or read-only GX observer
- **THEN** each complete framed request and response includes its original bytes, endpoint, direction, timestamp and transaction metadata
- **AND** ordinary diagnostics omit the frame bytes when full frame logging is disabled

### Requirement: Simulation isolation

The Linux simulator SHALL model energy flows, telemetry faults and limits and SHALL have no physical-write route.

#### Scenario: Simulated battery dispatch

- **WHEN** a test client sends a valid charging request
- **THEN** the simulated battery changes state without any GX control writes

#### Scenario: Opt-in network test endpoint

- **WHEN** an operator explicitly configures an isolated S6-EH1P simulation address and a single Bridge peer address
- **THEN** the Solis endpoint serves simulated telemetry only to that peer and the simulated GX listener remains on loopback
- **AND** other peers are disconnected before their Modbus requests are processed

### Requirement: Verification suite

The project SHALL maintain automated tests for encoding, framing, mapping, state transitions, limits, watchdog, and simulated feedback behavior.

#### Scenario: Regression in watchdog

- **WHEN** a test advances the fake clock beyond the lease
- **THEN** the test fails if active command refresh continues

### Requirement: Commissioning evidence

Live actuation SHALL require recorded model and firmware versions, verified register and sign behavior, approved site limits, independent fallback testing and operator approval.

#### Scenario: Incomplete commissioning

- **WHEN** any required acceptance record is missing
- **THEN** the live-write gate remains closed

### Requirement: Third-party authorization

Use with a real Tibber account or Bridge SHALL remain gated on applicable provider permissions and terms, and the project SHALL NOT claim certified support or grid-service eligibility without confirmation.

#### Scenario: Provider support unconfirmed

- **WHEN** the operator has no confirmation for live integration or reward participation
- **THEN** the project remains in local simulation or otherwise authorized testing and makes no Grid Rewards claim
