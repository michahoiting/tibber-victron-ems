# Modbus read and write execution

The [deployment diagrams](../README.md#deployment-and-test-setups) show four ways to connect the Bridge or its test client. This document follows a request through each setup. The read-only gateway and the standalone simulator share a Solis register bank. The gateway fills its bank from GX readings. The simulator fills its bank from the plant model.

## Request handling shared by all setups

1. The Linux listener accepts a TCP connection if a connection slot is free. When the listener has a peer filter, it accepts requests only from the configured source IP. The filter closes other connections before the server decodes a Modbus request.
2. The stream decoder assembles complete Modbus TCP frames. A TCP read can contain part of one frame or several frames. The decoder validates the header and length before the server processes a frame. A framing error closes the connection.
3. The responder selects the operation by its function code (FC). FC03 reads holding registers. FC04 reads input registers. FC06 writes one holding register. FC16 writes a range of holding registers. The responder checks the request shape, applicable word count, and address range before it calls the register handler.
4. The register handler decides which values are available and which writes it can accept. An unsupported function returns exception `0x01`. An unsupported address returns `0x02`. Invalid request values can return `0x03`. Missing or stale telemetry in a supported Solis register returns `0x0B`.
5. The reply preserves the request's transaction ID and unit ID. A successful read returns a byte count and the register words. An FC06 success echoes the address and value. An FC16 success echoes the start address and word count. An exception sets the high bit of the function code and carries an exception code.

Frame logs can show complete requests and replies when `--log-modbus-frames` and the trace filter are enabled. See the [transport](../platforms/linux-modbus/src/lib.rs) and [Modbus responder](../crates/protocol-modbus/src/server.rs) for the shared code.

## 1. Bridge tester with the gateway and a simulated battery

```mermaid
sequenceDiagram
    participant Tester as Bridge tester
    participant Gateway as Linux gateway port 1504
    participant GX as Simulated GX port 1503
    participant Plant as Battery and site model

    Gateway->>GX: FC03 poll for GX system registers
    GX->>Plant: Advance simulation and obtain current values
    Plant-->>GX: Model telemetry
    GX-->>Gateway: GX register words
    Gateway->>Gateway: Decode readings and replace cached sample

    Tester->>Gateway: FC03 or FC04 read from Solis unit 1
    Gateway->>Gateway: Resolve profile words and check telemetry age
    Gateway-->>Tester: Register words or Modbus exception

    Tester->>Gateway: FC06 or FC16 write to Solis unit 1
    Gateway->>Gateway: Validate request and apply read-only register policy
    Gateway-->>Tester: Exception 0x02 for a valid write request
    Note over Gateway,GX: The GX connection carries FC03 reads
```

1. The tester connects to the gateway's Solis listener on loopback. The gateway independently opens a GX client connection to the simulator. The simulator's separate Solis listener on port 1502 serves direct test clients outside this path.
2. The gateway polls the simulated GX system service on unit 100 by default. It reads the battery block at 840–844. The simulator does not expose the wide AC block starting at 902, so that request returns `0x02`. The gateway then reads the 16-bit phase block at 817–822. It also reads DC PV power at 850. The simulated GX maps these reads to the plant model and returns battery, load, grid, and PV values in GX register format.
3. The gateway converts the GX words to typed telemetry and caches the result. A Bridge read uses this cache. For example, FC04 at Solis address 33139 returns the state of charge as a whole percentage when a fresh sample supplies it. The read can return `0x0B` while the first poll is pending. Model code and configured identity are available independently of telemetry.
4. A scripted client can send a valid unit-1 FC06 write at 44100 or a complete FC16 dispatch request to check rejection. Both receive `0x02`. The plant can advance as the gateway continues polling, but the rejected write does not set the plant target or update a test register. The [loopback smoke test](../scripts/check-gateway-simulator.py) exercises both Linux binaries with a model-backed read and a rejected write.

## 2. Real Tibber Bridge with the gateway and a simulated battery

```mermaid
sequenceDiagram
    participant Bridge as Tibber Bridge
    participant Gateway as Gateway private LAN listener
    participant GX as Simulated GX on loopback
    participant Plant as Battery and site model

    Bridge->>Gateway: TCP connection from configured Bridge IP
    Gateway->>Gateway: Check source IP and connection slots
    loop Gateway polling
        Gateway->>GX: FC03 system reads
        GX->>Plant: Sample model for the GX registers
        GX-->>Gateway: GX words or exception
        Gateway->>Gateway: Update or clear cached telemetry
    end
    Bridge->>Gateway: FC03 or FC04 onboarding and telemetry reads
    Gateway-->>Bridge: S6-EH1P profile words or exception
    opt Bridge sends a write
        Bridge->>Gateway: FC06 or FC16 write to unit 1
        Gateway-->>Bridge: Exception 0x02 for a valid write request
    end
```

1. The Bridge connects to the gateway on the Linux host's private LAN address. The gateway uses `--bridge-peer` to match the Bridge IP. The configured Bridge-facing port applies to this connection. The GX-side connection uses the simulator's loopback address and never leaves the gateway host.
2. The gateway uses the same polling and cache path as the local tester setup. It serves the gateway's S6-EH1P identity and onboarding metadata, including the complete FC04 block at 33000 and FC03 block at 43010. It fills live telemetry fields from the model readings available through the simulated GX.
3. The simulator's GX service exposes a subset of system registers. It supplies battery SoC and power, voltage, grid, load, and DC PV for this setup. Optional sources such as battery state of health or a separate AC PV lifetime counter are unavailable unless the configured GX service supplies them.
4. A valid FC06 or FC16 write to Solis unit 1 stops at the gateway's read-only bank. The gateway does not forward the request to the simulated GX or use the simulator's separate Solis listener.

## 3. Real Tibber Bridge directly connected to the simulator

```mermaid
sequenceDiagram
    participant Client as Tibber Bridge or scripted client
    participant Solis as Simulator Solis listener
    participant Plant as Battery and site model
    participant Store as Test register storage
    participant Control as Simulated dispatch and watchdog

    Client->>Solis: FC03 or FC04 read
    Solis->>Plant: Advance model to the request time and sample
    Plant-->>Solis: Model telemetry
    Solis-->>Client: Profile words or Modbus exception

    Client->>Solis: FC06 or FC16 write
    Solis->>Solis: Advance model and validate request
    alt Default read-only bank
        Solis-->>Client: Exception 0x02 for a valid write request
    else Test register storage enabled
        Solis->>Store: Validate value or complete target pair and store it
        Solis-->>Client: Write acknowledgement or exception
    else Simulated dispatch enabled
        Solis->>Control: Validate test address, mode, flags, and target
        Control-->>Solis: Command accepted or rejected
        Solis-->>Client: Write acknowledgement or exception
        loop Periodic ticks with an active lease
            Control->>Plant: Apply bounded grid target using model feedback
        end
        Control->>Plant: Clear target on release
    end
```

1. The client connects to the simulator's Solis listener. For a Bridge on the LAN, `--bridge-test-bind` selects the local address and `--bridge-test-peer` selects the Bridge source IP. The GX listener stays on loopback. No Linux gateway process is needed for this path.
2. The simulator advances its session clock on a request and projects model values into Solis registers. A read of model code 35000 returns the selected profile code. A read of 33139 returns modeled SoC when telemetry is available. The direct S6-EH1P profile has a smaller register map than the gateway. For example, FC04 at 33000 for 20 words and FC03 at 43010 for 15 words return `0x02` for the whole block.
3. The default simulator rejects writes. The two optional write modes below are independent test modes. The simulator rejects a configuration that selects both.
4. With `--test-registers`, an FC06 write to 44100 stores an enable value of 0 or 1. An FC16 write at 44106 stores both target words together. The target uses high-word-first signed encoding at 10 W per unit. A partial write cannot replace the pair. Later holding-register reads can return the stored words. The stored values do not become plant commands.
5. With `--simulate-dispatch`, a scripted client enables dispatch with FC06 at 44100. A complete FC16 write at 44105 submits the mode, two target words, and flags. The test decoder checks the complete command and the dispatch service checks power limits and the current state before starting or refreshing the 15-second lease. In this mode, the target scale is 1 W per unit. An acknowledgement confirms intent acceptance. The model's power response is visible on later reads as the controller and plant advance.
6. In dispatch mode, the watchdog checks the lease on a separate timer. Reads can advance simulation time, but they do not extend the lease. Expiry, a stop command, or a fault can release simulated control and set the battery target to zero. The simulated GX listener can report the resulting model values and rejects writes of its own.

The optional dispatch addresses and values belong to the simulation fixture. See the [Solis simulation profile](research/solis-simulation.md#closed-loop-dispatch-fixture) for commands, modes, and flags.

## 4. Real Tibber Bridge with the gateway and physical equipment

```mermaid
sequenceDiagram
    participant Bridge as Tibber Bridge
    participant Gateway as Linux gateway
    participant GX as Victron Cerbo GX
    participant Site as Multi RS, battery, meters, and PV

    Site-->>GX: Device measurements
    loop Gateway polling
        Gateway->>GX: FC03 reads for configured GX units
        alt Measurements available
            GX-->>Gateway: GX register words
            Gateway->>Gateway: Decode and cache timestamped sample
        else Required read fails or poll times out
            Gateway->>Gateway: Clear cached telemetry
        end
    end

    Bridge->>Gateway: FC03 or FC04 read
    Gateway-->>Bridge: S6-EH1P words or exception

    opt Bridge sends a write
        Bridge->>Gateway: FC06 or FC16 write to unit 1
        Gateway-->>Bridge: Exception 0x02 for a valid write request
        Note over GX,Site: Physical equipment continues under its current control
    end
```

1. The Bridge connects to the gateway's Solis listener. The gateway opens a separate client connection to the Cerbo GX and polls on a one-second interval. The Bridge unit ID and the GX unit IDs belong to separate connections.
2. The gateway reads the system battery and AC registers and the system DC PV register. If configured, it also reads the AC PV inverter and battery service. The gateway combines AC and DC PV power once. Missing optional readings stay unavailable, while a failed required read clears the cached observation.
3. The GX client validates reply identity, function, and length. It can reconnect and retry a transport failure once within the polling deadline. The poll has a four-second deadline, and the Solis register bank accepts telemetry up to ten seconds old. A Bridge read does not trigger a retry or wait for the next poll.
4. The gateway encodes fresh readings as Solis register words. For example, signed GX grid power uses positive import. The Solis grid register uses positive export, so the bank reverses the sign at that boundary. A request returns an exception if any word in its requested span is unavailable.
5. For a valid FC06 or FC16 request to unit 1, the gateway returns the read-only bank's `0x02` exception. The physical GX client continues sending only FC03 requests. The gateway does not apply or refresh a physical setpoint. The [commissioning checklist](research/commissioning-checklist.md) covers the separate physical dispatch work.
