# Gateway, simulator, and test terminology

Use the data source and the effect of a write to identify the operating mode.

| Entry point | Data source | Effect of a write |
| --- | --- | --- |
| `tibber-victron-ems-linux gateway` | Telemetry from the configured GX | The Solis-compatible endpoint rejects writes. The GX client sends reads. |
| `tibber-victron-ems-linux observe-gx` | A one-shot report from the configured GX | The command sends reads and opens no Solis listener. |
| `tibber-victron-ems-linux validate-site-limits` | A local JSON file | The command opens no device connection. |
| `tibber-victron-ems-linux-simulator serve-simulator` | A battery and site model | Rejects writes by default. With `--test-registers`, selected writes update local register storage. With `--simulate-dispatch`, the test dispatch path changes the modeled battery. |
| `tibber-victron-ems-linux-simulator diagnose-simulator` | One sample from the battery and site model | The command opens no listener. |

## Terms to use

- **Gateway observation mode** serves measurements from the configured GX with physical control disabled. **GX observation** can also describe the one-shot report. Specify which command runs. A test can point either command at a GX fixture.
- **Simulation** runs a model of the battery and site. A **simulated GX** exposes model values over the GX wire interface. The simulator binary can serve an authorized real Bridge. The data still comes from the model.
- **Solis-compatible endpoint** names the Bridge-facing interface in both binaries. The shared Solis register bank formats telemetry from the selected source. Use *emulation* only when discussing imitation of a device's wire behavior.
- **Synthetic** describes an input created for a test, including commands and replay sequences. **Simulated** describes values the model calculates. **Placeholder** describes a fixed compatibility default.
- **Fixture** supplies repeatable test setup, including data, clocks, and register servers. **Mock** describes a test substitute that records interactions or injects scripted responses and failures. Give each component its specific role in place of a generic *fake* name.
- **Virtual write** describes the proposed gateway compatibility mode. It can store a value in gateway memory or acknowledge a protected write locally. It cannot change GX state. Use **test-register storage** and **simulated dispatch** for the two implemented simulator options.

## Code boundaries

The gateway and simulator ship as separate Linux binaries. The `plant-simulator` crate owns the model and its test dispatch path. The Linux Modbus transport and the Solis register bank are shared. Actuator test support is a feature of the Victron adapter that the gateway depends on only for tests.

For example, the gateway puts GX telemetry into a read-only Solis register bank. The simulator can use the same bank with test-register storage enabled. An accepted write can then change a subsequent register read. It takes the separate simulated dispatch option to change the model's battery power.
