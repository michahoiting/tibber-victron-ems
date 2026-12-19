# Gateway Platform

## Purpose

Provide a local Linux gateway with separate Tibber Bridge and Victron GX Modbus TCP connections and a portable protocol and control core.

## ADDED Requirements

### Requirement: Linux deployment

The gateway SHALL run on a Linux host and provide the local Solis Modbus TCP endpoint and the native GX Modbus TCP client.

#### Scenario: Linux operation

- **WHEN** the configured Linux gateway starts
- **THEN** it exposes the local Solis endpoint and connects to the configured GX endpoint

#### Scenario: Linux simulator runs separately

- **WHEN** an operator builds the Linux gateway package
- **THEN** the gateway binary excludes the simulator and actuator test support
- **AND** the simulator runs from its own Linux package with an explicit simulator command

#### Scenario: S6-EH1P gateway starts in observation mode

- **WHEN** the operator starts the Linux gateway with an explicit native GX endpoint
- **THEN** it polls GX with FC03 and serves fresh telemetry through the Solis candidate, or reports it unavailable
- **AND** the Solis listener rejects dispatch writes and the write gate stays closed

#### Scenario: Isolated dispatch over TCP

- **WHEN** a test Bridge submits an atomic candidate command and the loopback GX fixture is explicitly armed
- **THEN** the test verifies the native settings readback, measured battery response, unchanged refresh and confirmed release on lease expiry while the Bridge is silent

### Requirement: Portable core

The domain and protocol logic SHALL be usable without an operating-system dependency, with clock, network, logging and persistence supplied by platform adapters.

#### Scenario: Standalone core build

- **WHEN** the shared core is compiled for the portable build check
- **THEN** it builds without operating-system APIs

### Requirement: Safe configuration

The gateway SHALL validate configuration before enabling any physical control and SHALL default to an unarmed state after startup or restart.

#### Scenario: Invalid configuration

- **WHEN** a required endpoint, site limit or profile is invalid
- **THEN** the gateway reports the error and cannot arm

#### Scenario: Per-phase grid limits

- **WHEN** the operator supplies valid site limits with per-phase grid current caps and a battery export policy
- **THEN** the gateway preserves the per-phase caps and validates them independently of aggregate power limits
- **AND** it rejects physical control if it cannot enforce those limits

#### Scenario: Restart

- **WHEN** a previously armed gateway restarts
- **THEN** it starts unarmed and does not restore active dispatch commands

### Requirement: Local network service

The gateway SHALL support an independent IP endpoint with configurable TCP port and shall not require changes to the native GX Modbus server.

#### Scenario: Separate addresses

- **WHEN** the bridge and gateway are configured on the local network
- **THEN** the gateway can listen on port 502 while GX retains its own port 502

### Requirement: Bounded operation

The gateway SHALL bound connections, request buffers, telemetry history and diagnostic queues.

#### Scenario: Resource pressure

- **WHEN** a client exceeds configured resource limits
- **THEN** the gateway rejects or closes the offending connection without blocking safety processing
