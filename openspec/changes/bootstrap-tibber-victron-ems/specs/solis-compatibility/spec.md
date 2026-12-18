# Solis Compatibility

## Purpose

Provide a versioned experimental Solis-compatible interface with traceable register mappings and measured Tibber Bridge interoperability.

## ADDED Requirements

### Requirement: Inverter profile

The live server SHALL expose the Solis S6 profile verified for the target Tibber Bridge, with consistent identity and a verified register set. The production mapping SHALL cover the reads and dispatch writes required by that profile.

#### Scenario: Verified model identity

- **WHEN** the Bridge requests inverter identity in the commissioned profile
- **THEN** the gateway replies with the identity fields and model code validated for that profile

#### Scenario: Energy field needed by the selected Bridge profile

- **WHEN** the verified Bridge profile requires a production energy field
- **THEN** the gateway supplies it with the verified source, units and period or reports it unavailable

#### Scenario: Observed EH1P onboarding reads

- **WHEN** the Linux gateway receives the recorded EH1P identification and holding-register read spans
- **THEN** it returns complete bounded readback blocks with the space-separated, zero-padded ASCII identity `Solis S6-EH1P linux-gateway`
- **AND** synthetic metadata and unavailable settings use only the explicit reference defaults within those spans
- **AND** the observation mode rejects writes and reports no dispatch capability

### Requirement: Telemetry register mapping

The server SHALL encode validated telemetry using a versioned register map with explicit units, signedness, scaling and validity rules.

#### Scenario: Grid import

- **WHEN** Victron reports 800 W of grid import
- **THEN** the verified Solis grid power register represents -800 W

#### Scenario: Battery power

- **WHEN** Victron reports +2500 W charging
- **THEN** the candidate signed battery power mapping encodes +2500 W after its profile is verified

### Requirement: Unverified data handling

Unknown, missing or stale telemetry SHALL NOT be silently represented as valid zero or invented energy readings. Any compatibility placeholder SHALL be explicit, evidence-backed and prohibited from operational use if safety-critical.

#### Scenario: Missing SOC

- **WHEN** the latest SOC sample is invalid
- **THEN** the profile returns its documented unavailable response and active control is blocked

#### Scenario: Unverified register

- **WHEN** an undocumented register is requested
- **THEN** the configured profile returns the documented exception or test-only placeholder and records the request

### Requirement: Capability advertisement

The gateway SHALL advertise dispatch capabilities for live operation only when the corresponding behaviors have been verified and enabled for the selected profile.

#### Scenario: Monitoring only

- **WHEN** the gateway has not completed dispatch verification
- **THEN** it does not advertise an operational dispatch capability

#### Scenario: Laboratory emulation

- **WHEN** the operator selects isolated simulation
- **THEN** candidate signatures may be exposed to a permitted test client with no physical-write path

### Requirement: Compatibility evidence

The project SHALL distinguish vendor definitions, field observations, reference implementation behavior and unverified assumptions in its register database.

#### Scenario: Conflicting register definitions

- **WHEN** the two reference projects disagree about a SOC or energy register
- **THEN** the entry remains unresolved until supported by independent evidence
