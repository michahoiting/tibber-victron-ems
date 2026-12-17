# Reference Implementation Conformance

## Purpose

Use the pinned Node-RED implementation as a host-only behavioral reference without treating it as a normative safety or provider specification.

## ADDED Requirements

### Requirement: Pinned reference provenance (RIC-001)

The project SHALL record the reference revision, flow identity, license and evidence classification, and SHALL distinguish static implementation findings from observed Bridge communication.

#### Scenario: Upstream changes
- **WHEN** a new reference revision is considered
- **THEN** its behavioral differences and license are reviewed before updating the pin

### Requirement: Behavioral decomposition (RIC-002)

The project SHALL maintain a traceable mapping from reference components to the portable core, protocol adapters and Multi RS adapter, including unresolved semantics and known deviations.

#### Scenario: Documentation conflicts with code
- **WHEN** the pinned flow and its README describe different behavior
- **THEN** the implemented behavior is recorded separately from documentary claims

### Requirement: Isolated reference harness (RIC-003)

The project SHALL provide a Linux-only reference test harness with mocked Victron inputs and outputs, isolated loopback endpoints, deterministic time and no physical-write route or real account dependency.

#### Scenario: Reference attempts a Victron write
- **WHEN** the reference emits an actuator command during testing
- **THEN** only the fake output records it and no physical GX is contacted

### Requirement: Differential protocol tests (RIC-004)

The test harness SHALL compare supported Modbus request and response behavior for identical inputs, including identity, telemetry, framing, exceptions and virtual dispatch storage, and SHALL classify mismatches.

#### Scenario: Equivalent supported response
- **WHEN** both implementations receive an equivalent supported request with identical telemetry
- **THEN** decoded responses are compared and any differences are recorded

### Requirement: Golden protocol vectors (RIC-005)

The project SHALL retain reproducible vectors for signed values, word order, scaling, complete and partial writes and unsupported fields with their provenance and profile.

#### Scenario: Negative target
- **WHEN** the candidate high-word-first 10 W profile decodes FFFF FED4
- **THEN** the synthetic expected target is -3000 W without authorizing live use

### Requirement: Dispatch comparison (RIC-006)

The harness SHALL compare virtual enable, mode, flags, target, status and timeout behavior with the reference without changing existing live command validation gates.

#### Scenario: Reference accepts an incomplete target
- **WHEN** a partial target write is tested
- **THEN** the Rust implementation does not apply mixed words and the difference is classified

### Requirement: Controller comparison (RIC-007)

The project SHALL compare deterministic feed-forward and PI traces using identical simulated inputs, time and explicit parameters, including saturation, reset, PV-only charging and disturbances.

#### Scenario: Reference tuning exceeds site envelope
- **WHEN** a reference parameter or output exceeds the configured test envelope
- **THEN** the difference is recorded and Rust safety constraints take precedence

### Requirement: Safety deviation regression (RIC-008)

The project SHALL maintain regression tests for known unsafe reference behavior and SHALL prioritize the control-safety requirements over reference parity.

#### Scenario: Reference timer expiry defect
- **WHEN** the simulated lease expires without incoming traffic
- **THEN** Rust stops active refresh and initiates its release contract independently of reference behavior

#### Scenario: Reference OFF output
- **WHEN** the gateway starts or runs in observation mode
- **THEN** no physical actuator write occurs regardless of the reference output

### Requirement: Multi RS specific adaptation (RIC-009)

The project SHALL compare reference hardware assumptions against the pinned official Victron sources and keep native Multi RS control, integrated MPPT and verified BMS limitations separate from Solis emulation.

#### Scenario: Legacy settings path
- **WHEN** a reference output uses a legacy ESS settings path
- **THEN** it is not forwarded directly to physical Multi RS hardware

### Requirement: Portable regression fixtures (RIC-010)

The project SHALL reuse platform-independent vectors on Linux and the ESP32-C6 target as supported, while keeping Node-RED and reference orchestration host-only.

#### Scenario: Embedded regression
- **WHEN** the target test runner executes shared vectors
- **THEN** candidate encoding and portable control behavior are checked without a Node-RED runtime on target

### Requirement: Evidence and authorization boundary (RIC-011)

The project SHALL preserve existing provider and operator gates and SHALL NOT infer certified compatibility, actual dispatch acceptance or Grid Rewards eligibility from reference parity.

#### Scenario: Reported homebrew success
- **WHEN** a successful third-party installation is reported without independently verified scope and topology
- **THEN** it is recorded as reported evidence and does not unlock live testing

### Requirement: Repeatable reference verification (RIC-012)

The project SHALL document reproducible harness commands, fixture revisions, expected outcomes and pass/fail/blocked/not-run results for each comparison.

#### Scenario: Reference runtime unavailable
- **WHEN** Node-RED or required mock dependencies cannot be executed
- **THEN** comparison is marked blocked or not run rather than passed
