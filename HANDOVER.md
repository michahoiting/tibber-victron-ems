# Project handover

Tibber Victron EMS is an experimental Rust gateway between a Tibber Bridge and a Victron installation. The deployment sequence is Linux first, followed by ESP32-C6. The first hardware profile is the Victron Multi RS Solar 48/6000 with integrated MPPT through Cerbo GX native Modbus TCP.

The [OpenSpec bootstrap change](openspec/changes/bootstrap-tibber-victron-ems/proposal.md) is authoritative. Read [AGENTS.md](AGENTS.md), the change's design, requirements and task list, and the [research notes](docs/research/) before implementing. Work in small, independently verifiable increments and record evidence before marking tasks complete.

Use Ports & Adapters with a portable domain and protocol core. Keep Victron metadata tied to pinned upstream sources and track the evidence for each Solis compatibility assumption. Start with local simulation and read-only telemetry. Real Bridge or account testing and physical actuation require the applicable permissions and commissioning evidence described in OpenSpec.

The discovery review identified two integration questions. The first is whether a real Bridge accepts the experimental Solis profile and what it expects during pairing, telemetry and dispatch. The second is which Multi RS control operations and native fallback are available on the installed system. The commissioning checklist records the evidence needed before physical control.

An optional GDB Remote Serial Protocol diagnostic adapter may be explored in a separate change, starting with read-only simulator or cached telemetry.
