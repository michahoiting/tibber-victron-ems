# Control Safety

## Purpose

Keep the local gateway subordinate to equipment protections, enforce a single controller and fail safely on communication or telemetry faults.

## ADDED Requirements

### Requirement: Explicit physical arming

Physical writes SHALL be impossible in observation or simulation mode. Live actuation SHALL require explicit local arming after all commissioning gates pass.

#### Scenario: Default startup

- **WHEN** the gateway starts with valid network connectivity
- **THEN** no ESS write or mode change is sent

#### Scenario: Unverified capability

- **WHEN** the operator attempts to arm with unverified fallback or site limits
- **THEN** arming is rejected

### Requirement: Single control owner

The gateway SHALL require exclusive authorization for the physical battery control role and SHALL refuse or release control on detected conflicts.

#### Scenario: evcc remains active

- **WHEN** evcc or another EMS is still configured to control the same battery
- **THEN** physical arming is refused until exclusive control is established

#### Scenario: Conflicting setpoint

- **WHEN** unexpected native setting changes indicate another writer
- **THEN** the gateway disarms and reports the conflict

### Requirement: Telemetry freshness

The gateway SHALL inhibit active commands whenever required telemetry or BMS limits are missing, invalid, inconsistent or older than the configured maximum age.

#### Scenario: PV data lost

- **WHEN** a required PV or load sample becomes stale while charging
- **THEN** the controller transitions to a fault and begins the verified release procedure

### Requirement: Independent watchdog

The gateway SHALL stop refreshing active setpoints and initiate the verified release on command expiry, GX failure or internal control failure.

#### Scenario: Bridge disconnect

- **WHEN** the bridge no longer renews an active command
- **THEN** the local deadline expires and no further active setpoint refresh occurs

#### Scenario: GX inaccessible

- **WHEN** the gateway cannot write a release command
- **THEN** it stops active refresh, reports unconfirmed release and relies only on a previously verified device-side fallback

### Requirement: No bypass of protections

The gateway SHALL NOT alter grid-code protections, bypass battery management, widen installer limits or enable export without explicit site authorization.

#### Scenario: Requested export exceeds permission

- **WHEN** a dispatch command requires export prohibited by the site configuration
- **THEN** the gateway rejects or limits that command without modifying protective settings

### Requirement: Verified recovery

The gateway SHALL remain disarmed after faults, restarts or unconfirmed release until the operator explicitly re-arms under valid conditions.

#### Scenario: Connectivity restored

- **WHEN** GX becomes reachable after a fault
- **THEN** telemetry resumes but the gateway does not resume the old command

### Requirement: Network boundary

The gateway SHALL restrict write-capable access to explicitly configured trusted local peers and SHALL NOT expose unauthenticated Modbus TCP to the public internet.

#### Scenario: Unknown peer

- **WHEN** an unauthorized LAN client connects
- **THEN** it cannot alter dispatch state or issue physical commands

### Requirement: Verified refresh of unchanged setpoints

The controller SHALL support periodic refresh of an unchanged setpoint when required by the commissioned device contract, only during a valid lease, healthy feedback and active authorization. It SHALL use monotonic deadlines and SHALL NOT infer ESS fallback timing from PowerGuard limit expiry.

#### Scenario: Constant authorized command

- **WHEN** an unchanged setpoint reaches its verified refresh deadline while all gates remain valid
- **THEN** the controller sends the required refresh even if the numeric target has not changed

#### Scenario: Lease expires before refresh

- **WHEN** the dispatch lease expires before the next refresh deadline
- **THEN** no active refresh is sent and the independent release path runs

#### Scenario: Missed refresh deadline

- **WHEN** a scheduler tick arrives after the allowed refresh window
- **THEN** the gateway stops active writes and starts checked release without a catch-up write

### Requirement: Ambiguous Modbus measurement validity

The gateway SHALL distinguish transport success from source validity. Critical values that may represent unavailable D-Bus data SHALL require an approved validity strategy; absent corroboration SHALL block actuation.

#### Scenario: Successful zero response

- **WHEN** a critical reading is zero and the gateway cannot distinguish genuine zero from an unavailable source
- **THEN** it marks the reading unverified and inhibits active control
