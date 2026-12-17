# Linux Solis simulation profile v1

The endpoint is a loopback-only experiment for testing the gateway without a real Bridge or GX. Its wire behavior is based on the pinned sources in [register evidence](register-evidence.md). Observed requests and the simulator's synthetic responses are recorded separately. The [replay fixture](../../crates/protocol-solis/tests/observed-reads.csv) contains all 18 observed read spans with locally authored expected replies.

See [Bridge interoperability research](bridge-interoperability.md) for the provider scope, comparison of the two pinned references, and the synthetic session replay.

## Input register policy

| Address | Simulation value |
|---|---|
| 33004–33018 | Model name, NUL, local test identifier and zero padding, in ASCII |
| 33057–33058 | Synthetic PV output in watts, U32 high word first. The exact observed AC/PV semantics are still unresolved. |
| 33139 | Valid state of charge in whole percent |
| 33146–33147 | Synthetic load in watts, U32 high word first |
| 33149–33150 | Synthetic battery power in watts, S32 high word first, positive charging |
| 33263–33264 | Synthetic grid power in watts, S32 high word first, positive export |
| 34502–34504 | Zero signature, version and status to indicate no dispatch capability |
| 35000 | 2030 for S6-EH1P or 2050 for S6-EH3P |

Positive Victron grid import converts to negative Solis grid power at the profile boundary. Neither candidate word order nor semantics are confirmed against a real Bridge. Reads that span a field the profile does not model return exception 02 for the whole request. An explicitly modeled telemetry field without a value, with a future timestamp or older than 10 simulated seconds returns exception 0B. Neither exception fabricates a substitute value. Identity and capability status are independent of telemetry freshness.

## Holding register policy

The default simulation exposes no writable registers. The explicit test mode enables storage at 44100 for an enable bit and 44106–44107 for an atomic signed target in units of 10 W. A successful write acknowledges storage only. Single-word writes cannot replace a target pair, and invalid or mixed spans do not change the stored value. The simulated plant is driven by the operator's separate test target. The in-process synthetic harness can separately validate a complete dispatch intent and drive its lease and watchdog with a test clock. It uses configurable test profiles. The TCP server still exposes virtual storage only, and the plant does not consume dispatch intents until task 5.6.

The fake GX serves a read-only subset of the pinned system registers on Unit ID 100. Its timeout, disconnect and unavailable-telemetry modes let tests exercise transport failure separately from the plant. The plant models its own power and energy, counts PV once, and holds battery power within its charge, discharge and state-of-charge limits.
