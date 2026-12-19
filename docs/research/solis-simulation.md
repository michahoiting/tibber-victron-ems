# Linux Solis simulation profile v1

The separate Linux simulator serves model data on loopback by default. The opt-in isolated Bridge test can expose its Solis-compatible endpoint to one approved LAN peer. Its wire behavior is based on the pinned sources in [register evidence](register-evidence.md). Observed requests and the simulator's synthetic responses are recorded separately. The [replay fixture](../../crates/protocol-solis/tests/observed-reads.csv) contains all 18 observed read spans with locally authored expected replies.

See [Bridge interoperability research](bridge-interoperability.md) for the provider scope, comparison of the two pinned references, and the synthetic session replay.

## Simulator structure

```mermaid
flowchart TB
    Client["Solis test client"]
    Observer["GX test client"]

    subgraph Serve["Linux serve command"]
        Solis["Solis Modbus TCP listener · port 1502"]
        FakeGX["Read-only simulated GX listener · port 1503"]
        Registers["Solis register bank · identity and telemetry"]
        Plant["Simulated plant · battery, PV, load, and grid"]
        Storage["Test register storage"]
        Controller["Dispatch lease and power controller"]
        Watchdog["Independent watchdog"]

        Solis <-->|Requests and replies| Registers
        Plant -->|Simulated measurements| Registers
        Plant -->|Same simulated measurements| FakeGX
        Solis -->|test-registers writes| Storage
        Solis -->|simulate-dispatch writes| Controller
        Plant -->|Power and state-of-charge feedback| Controller
        Controller -->|Grid target or release| Plant
        Watchdog -->|Checks lease expiry| Controller
    end

    Client <-->|Modbus TCP| Solis
    Observer <-->|Modbus TCP reads| FakeGX
```

By default, both listeners bind to loopback and serve measurements from the same simulated plant. The Solis register bank translates those measurements to the selected profile. Choose either `--test-registers` to store test writes or `--simulate-dispatch` to let valid fixture writes drive the plant. In dispatch mode, the watchdog checks the lease even when clients are idle.

## Input register policy

| Address | Simulation value |
|---|---|
| 33004–33018 | Model name, NUL, local test identifier and zero padding, in ASCII |
| 33057–33058 | Simulated PV output in watts, U32 high word first. The exact observed AC/PV semantics are still unresolved. |
| 33139 | Valid state of charge in whole percent |
| 33146–33147 | Simulated load in watts, U32 high word first |
| 33149–33150 | Simulated battery power in watts, S32 high word first, positive charging |
| 33263–33264 | Simulated grid power in watts, S32 high word first, positive export |
| 34502–34504 | Zero signature, version and status to indicate no dispatch capability |
| 35000 | 2030 for S6-EH1P or 2050 for S6-EH3P |

Positive Victron grid import converts to negative Solis grid power at the profile boundary. Neither candidate word order nor semantics are confirmed against a real Bridge. Reads that span a field the profile does not model return exception 02 for the whole request. An explicitly modeled telemetry field without a value, with a future timestamp or older than 10 simulated seconds returns exception 0B. Neither exception fabricates a substitute value. Identity and capability status are independent of telemetry freshness.

## Holding register policy

The default simulation exposes no writable registers. `--test-registers` enables isolated storage at 44100 for an enable bit and 44106–44107 for an atomic signed target in units of 10 W. Single-word writes cannot replace a target pair. Use `--target-watts` to drive the synthetic plant directly in this mode.

## Closed-loop dispatch fixture

Run `cargo run -p tibber-victron-ems-linux-simulator -- serve-simulator --simulate-dispatch` to start the closed-loop fixture. The command uses only the loopback Solis and simulated GX listeners. It starts with dispatch disabled and a neutral battery. The fixture has its own locally defined register contract for a synthetic client. The Solis capability signature remains zero. Holding reads for dispatch fields are unavailable in this mode.

| Unit 1 write | Payload |
|---|---|
| 44100, one holding register | `1` enables dispatch; `0` disables and releases it. |
| 44105, FC16, exactly four registers | `[9, target high word, target low word, flags]` commits a signed 32-bit target at 1 W per unit. Positive charges and negative discharges. `0x11` allows grid charging and `0x22` allows PV-only charging. |
| 44105, FC16, exactly four registers | `[7, 0, 0, 0]` enters standby and releases the active target. |

For example, `[9, 0, 1200, 0x11]` requests +1200 W. A valid complete active write starts or refreshes a 15-second lease. Reads and rejected writes leave its deadline unchanged. The scheduler checks expiry with a monotonic clock every 100 ms independently of TCP traffic and advances the plant in one-second steps. When the scheduler falls behind, it skips missed steps. A gap over 10 seconds or a GX fault latches a failure for the rest of the simulator session.

The simulated GX serves a read-only subset of the pinned system registers on Unit ID 100. Read 842 for battery power, 820 for grid power and 843 for state of charge. The power controller uses feed-forward, bounded PI feedback and a 750 W/s limit on issued synthetic grid setpoints. A safety release can drop the battery target immediately. The plant models conversion loss, counts PV once, and clips battery power to dynamic charge, discharge and state-of-charge limits. PV-only dispatch reserves 50 W of measured surplus and suspends charging when feedback shows grid import during charging. These timings, codes and tuning values are specific to the fixture. Bridge interoperability and native GX control require their own verification.

See the [virtual write and logging plan](virtual-modbus-writes.md) for the proposed compatibility test mode.
