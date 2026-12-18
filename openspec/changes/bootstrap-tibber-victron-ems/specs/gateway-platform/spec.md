# Gateway Platform

## Purpose

Provide a locally deployed gateway with equivalent functional behavior on Linux and ESP32-C6, without coupling energy control to a specific runtime.

## ADDED Requirements

### Requirement: Supported deployment targets

The gateway SHALL support a Linux development workstation as a full temporary operational target and ESP32-C6 as the final standalone embedded target.

#### Scenario: Linux operation

- **WHEN** the configured Linux gateway starts
- **THEN** it exposes the local Solis endpoint and connects to the configured GX endpoint

#### Scenario: Embedded operation

- **WHEN** the ESP32-C6 build is commissioned
- **THEN** it provides the same approved protocol and safety behavior over Wi-Fi without a Linux host

### Requirement: Portable core

The domain and protocol logic SHALL be usable without an operating-system dependency, with clock, network, logging and persistence supplied by platform adapters.

#### Scenario: Native and embedded builds

- **WHEN** the shared core is compiled for both supported targets
- **THEN** it does not require Linux sockets, Tokio or filesystem APIs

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

Both targets SHALL bound connections, request buffers, telemetry history and diagnostic queues.

#### Scenario: Resource pressure

- **WHEN** a client exceeds configured resource limits
- **THEN** the gateway rejects or closes the offending connection without blocking safety processing
