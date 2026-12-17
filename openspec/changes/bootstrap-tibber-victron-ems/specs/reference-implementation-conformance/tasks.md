# Reference conformance work package

This supplemental work package belongs to bootstrap-tibber-victron-ems. The existing chapter 5 implementation PR may proceed independently. Integrate these tasks into the central tasks.md after that PR is merged; do not overwrite existing completion records. All tasks below are pending.

- [ ] RIC-T01 Pin and verify upstream flow/license; document retrieval and isolation procedure.
- [ ] RIC-T02 Create headless Node-RED harness on Linux; mock all physical I/O, persistence and clock; prove loopback isolation.
- [ ] RIC-T03 Extract golden vectors from reference behavior and label separately from captured and synthetic fixtures.
- [ ] RIC-T04 Compare FC03/04/06/16 identity, telemetry, exceptions and framing against Rust; report mismatches.
- [ ] RIC-T05 Compare dispatch storage, atomicity, enable, flags, lease and truthful status; add intentional-deviation tests.
- [ ] RIC-T06 Compare feed-forward and PI trajectories with deterministic inputs and safe constraints; coordinate with chapter 5 rather than duplicating controller implementation.
- [ ] RIC-T07 Verify Multi RS adapter assumptions and integrated MPPT counting in mock GX tests; coordinate with chapter 6.
- [ ] RIC-T08 Run shared portable vectors on Linux and later ESP32-C6; document commands, results and unresolved discrepancies.
- [ ] RIC-T09 Review source attribution, evidence classifications and isolation; validate OpenSpec and incorporate verification evidence before archive.
