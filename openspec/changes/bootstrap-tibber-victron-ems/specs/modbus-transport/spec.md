# Modbus Transport

## Purpose

Exchange correctly framed Modbus TCP requests and responses with the Tibber-facing endpoint and the Victron GX client.

## ADDED Requirements

### Requirement: Server framing

The server SHALL parse MBAP headers and PDUs from a TCP byte stream and preserve transaction ID and unit ID in responses.

#### Scenario: Fragmented request

- **WHEN** a valid request arrives in multiple TCP segments
- **THEN** exactly one response is produced after the complete ADU arrives

#### Scenario: Coalesced requests

- **WHEN** two valid ADUs arrive in one TCP segment
- **THEN** both requests are processed and receive the corresponding transaction IDs

### Requirement: Function code support

The initial endpoint SHALL implement FC03, FC04, FC06 and FC16 for the declared profile and reject unsupported operations with the applicable Modbus exception.

#### Scenario: Read and write

- **WHEN** a valid read or permitted dispatch write is received
- **THEN** the response conforms to the function code

#### Scenario: Unsupported operation

- **WHEN** an unsupported function code is received
- **THEN** exception 01 is returned for a validly framed request

### Requirement: Input validation

The server SHALL validate lengths, quantities, addresses, protocol ID and write permissions before mutating state.

#### Scenario: Malformed multiple write

- **WHEN** FC16 contains an inconsistent byte count
- **THEN** no register changes and no physical command occur

#### Scenario: Read-only register write

- **WHEN** a request targets protected telemetry
- **THEN** the request is rejected without modifying telemetry

### Requirement: GX client integrity

The GX client SHALL validate response identity, function, quantity and exception status, and SHALL bound response deadlines and retries.

#### Scenario: Mismatched response

- **WHEN** a response has a different transaction ID or unexpected length
- **THEN** it is rejected and does not refresh the affected sample

#### Scenario: GX unavailable

- **WHEN** a request times out
- **THEN** the client reports failure and reconnects with bounded backoff

### Requirement: Word encoding

The gateway SHALL use explicit big-endian register encoding and signed or unsigned 32-bit high-word-first conversions according to each verified profile.

#### Scenario: Negative setpoint

- **WHEN** the two registers contain FFFF and FF06 for a signed target in 10 W units
- **THEN** the decoded target is -2500 W

#### Scenario: Negative grid power

- **WHEN** a signed 32-bit value of -800 W is encoded
- **THEN** the words are FFFF and FCE0
