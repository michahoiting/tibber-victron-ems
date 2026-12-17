# Victron Register Database

## Purpose

Provide reproducible, source-traceable and portable register definitions for the Victron client without treating upstream metadata as a live-control authorization.

## ADDED Requirements

### Requirement: Official upstream register database

The project SHALL use the official Victron `attributes.csv` as the primary source for regular Modbus register metadata and `unitid2di.csv` for Unit ID translation, rather than independently maintained duplicate definitions.

#### Scenario: Register lookup

- **WHEN** the generator processes the pinned definition for system battery power
- **THEN** the generated metadata identifies service system, address 842, signed 16-bit value, scale 1 and read-only access

### Requirement: Version-pinned source files

The project SHALL vendor immutable upstream inputs, their license, commit and content hashes and SHALL NOT fetch moving upstream branches during ordinary builds.

#### Scenario: Offline build

- **WHEN** a checkout is built without internet access after dependencies are available
- **THEN** register generation uses only the verified local source snapshot

### Requirement: Deterministic Rust code generation

A host-side generator SHALL validate the input schema, detect unexpected address-span overlaps and unsupported types, and produce byte-identical Rust output from identical inputs and generator version.

#### Scenario: Invalid metadata

- **WHEN** a row has an invalid address, width, scale, access field or unexpected overlap
- **THEN** generation fails with a source-record diagnostic rather than silently dropping the conflict

#### Scenario: Aliased path

- **WHEN** the same service and path occur at distinct non-overlapping register addresses
- **THEN** both definitions remain distinguishable with their own types and scales

### Requirement: Type-safe register definitions

Generated metadata SHALL represent service identity, PDU start address, word count, wire type, scale divisor, access and source traceability. Register access SHALL enforce the declared wire type and width.

#### Scenario: Signed 32-bit target

- **WHEN** AC-system address 4922 is selected
- **THEN** the API identifies a two-word signed value and rejects an incompatible single-word target operation

### Requirement: Register scaling and encoding

The codec SHALL decode physical values as signed or unsigned raw value divided by the CSV scale, and encode using physical value multiplied by that scale with checked rounding and range validation. It SHALL preserve big-endian bytes and high-word-first order and reject unrepresentable writes.

#### Scenario: Negative power and voltage

- **WHEN** raw battery power is 0xFA24 at scale 1 and voltage is 528 at scale 10
- **THEN** decoded values are -1500 W and 52.8 V respectively

#### Scenario: Fractional or negative scale

- **WHEN** an upstream record contains a valid fractional or negative scale
- **THEN** its scale is preserved and verified with encode/decode regression vectors

### Requirement: Register access permissions

Read-only metadata SHALL prevent writes; write-marked metadata SHALL remain subordinate to an explicit actuator allowlist and the physical arming gate.

#### Scenario: Read-only or unarmed write

- **WHEN** a caller attempts a read-only write or an otherwise supported write while unarmed
- **THEN** no physical Modbus write is transmitted

### Requirement: Unit ID mapping

The adapter SHALL use configured or discovered service identity and resolve Unit IDs according to the reviewed upstream direct-match and fallback translation rules. It SHALL reject ambiguous or unverified control targets.

#### Scenario: CAN-bus battery instance

- **WHEN** the GX exposes the intended battery at Device Instance 512 using the upstream translation
- **THEN** the adapter uses verified Unit ID 225, not truncated instance 512

### Requirement: Reserved and internal register handling

The generator SHALL classify reserved ranges and internal placeholders explicitly without exposing them as ordinary public measurements or actuators.

#### Scenario: Reserved word

- **WHEN** a reserved range is encountered
- **THEN** its span remains accounted for and no public typed control operation is generated for it

### Requirement: Programmatically defined register exceptions

The generator SHALL distinguish C++-defined special mappings from ordinary CSV rows. Their behavior SHALL be separately documented and tested before any use; unused special mappings SHALL remain excluded from the runtime API.

#### Scenario: Computed PV current

- **WHEN** register 777 is considered for support
- **THEN** the registry recognizes the upstream computed power/voltage mapping rather than inventing a direct D-Bus path

### Requirement: Portable generated API

The register metadata and codec crate SHALL compile without std for the shared Linux/ESP32-C6 core. Parsing and generation SHALL run on the host, not on the target.

#### Scenario: Embedded build

- **WHEN** the shared registry is built for ESP32-C6
- **THEN** it requires neither filesystem CSV parsing nor a network fetch

### Requirement: Upstream compatibility regression tests

CI SHALL verify source integrity, deterministic generation and reviewed generated output. Upstream updates SHALL produce a reviewable diff of affected addresses, paths, types, permissions and scales with regression tests.

#### Scenario: Upstream change

- **WHEN** a new pinned source changes an actuator register definition
- **THEN** the change is flagged for review and existing live approval is not automatically transferred

### Requirement: Firmware capability validation

The adapter SHALL distinguish a generated register definition from a register verified on the installed GX and Multi RS firmware; read success SHALL NOT imply write permission or physical response.

#### Scenario: Upstream register missing on device

- **WHEN** a generated control register is unavailable on the target GX
- **THEN** the required capability is marked unavailable and physical control remains blocked

### Requirement: Source and license traceability

Every generated definition SHALL be traceable to its upstream revision and original record or documented exception. Redistributed upstream files or substantial derived code SHALL retain applicable license and copyright notices.

#### Scenario: Source audit

- **WHEN** a reviewer inspects a generated register definition
- **THEN** the source manifest and generator allow reproduction of its metadata and identification of any local override
