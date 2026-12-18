# Virtual Solis Modbus writes and logging plan

[Issue #27](https://github.com/michahoiting/tibber-victron-ems/issues/27) tracks implementation. The recorded Bridge onboarding session contained FC03 and FC04 reads. The existing Linux gateway uses a read-only GX client. The Modbus responder handles FC06 and FC16, which the default gateway rejects. The simulator has separate test-register and closed-loop dispatch modes.

## Real Bridge test approval

The operator approved testing with the installed Tibber Bridge, including pairing it through the operator's Tibber account. The test records Bridge Modbus traffic against the isolated virtual-write mode. The GX connection operates read-only. See the [provider scope](bridge-interoperability.md#provider-scope) for the applicable Tibber setup information.

## Write contract

The proposed virtual-write mode is opt-in. It uses the existing bounded Solis TCP listener and peer filter. The gateway may continue to read live GX telemetry through the existing FC03 client.

| Write destination | Server behavior in virtual-write mode | Log outcome |
|---|---|---|
| Entire range is explicitly writable and virtual | Validate the complete request and store the change in the in-memory bank | Stored virtually |
| Entire range is known protected identity or telemetry | Validate the complete request and return the normal Modbus reply. Reads continue to return the original identity or telemetry | Acknowledged, protected |
| Unknown or mixed writable/protected range, invalid payload or write mode disabled | Return the applicable Modbus exception and apply no changes | Rejected |

Coils and holding registers have separate address spaces. The virtual allowlist defines each field's size, initial value and accepted range. Establish candidate addresses from the pinned V2.1 flow and verified observations. Use fixture-only coil ranges until a real mapping is available. The tested mixed-range policy rejects the whole transaction. A successful response represents a local outcome, either stored or acknowledged. The virtual bank is volatile and incapable of arming the gateway, renewing a physical dispatch lease, or issuing a GX request. Observation mode rejects writes and reports disabled dispatch capability.

## Function codes

| Decimal function code | Operation | Acceptance test |
|---|---|---|
| FC05 | Write one coil | Verify the legal wire values and success echo. Reject invalid encodings. |
| FC06 | Write one holding register | Verify the echo and virtual readback. Reject partial replacement of an atomic multiword field. |
| FC15 | Write multiple coils | Validate bit packing, count and byte count. Apply the span together and return address and quantity. |
| FC16 | Write multiple holding registers | Validate count, byte count and the entire write span before applying it together. |
| FC22 | Mask one holding register | Apply the protocol's AND/OR rule to the existing virtual value and echo the request. |
| FC23 | Read and write holding registers | Validate both spans and execute the write and subsequent read under one transaction. Overlapping reads see staged virtual values. If the read cannot be answered, discard the staged write and return an exception. |

Confirm wire formats, quantity bounds and responses against the [Modbus Application Protocol Specification V1.1b3](https://www.modbus.org/file/secure/modbusprotocolspecification.pdf), sections 6.5, 6.6, 6.11, 6.12, 6.16 and 6.17. Capture semantics and register coverage from the installed Bridge separately. Reuse the current frame decoder, Modbus responder, logging backend and connection limits.

## Write log

Emit a structured result for each recognizable write ADU, including a rejected write in observation mode or a recognizable function with a malformed PDU. Use UTC timestamp, peer socket and connection, transaction ID, unit ID, decimal function code and operation, start address, quantity, and protocol outcome. Include values or packed coil bits, and log the AND and OR masks for FC22. FC23 needs separate read/write ranges. Where validation fails early, log only fields available from the frame. Include the exception code for rejected requests. Track reply delivery separately from state changes when a socket write fails.

Use the existing application log with bounded per-request output and opt-in detailed values for capture. Keep captures local. A connection rejected by the IP filter has no decoded PDU and can be logged separately without inventing a function code. Publish sanitized fixtures with relative timing and synthetic identities.

## Implementation order and verification

1. Add attempt/result logging around the existing responder, then test recognition of the six function codes and disabled-mode rejections.
2. Add the volatile, allowlisted bank and protected acknowledgement policy. Keep it independent of the existing simulation controller and the GX client. Test FC05, FC06, FC15 and FC16, including atomicity, unknown ranges and restart behavior.
3. Add FC22 and FC23. Validate mask updates, overlapping readback, mixed writes and read failures before commit. Test fragmented and coalesced requests and malformed counts through the existing TCP framing.
4. Run Linux loopback with a fake Bridge and fake GX. Assert the exact responses, journal outcomes, unchanged protected readbacks, and zero GX writes. Rerun the recorded onboarding reads and foundation checks.
5. Capture the operator-approved isolated Bridge session and replay any FC05, FC06, FC15, FC16, FC22 or FC23 requests it actually sends. Record firmware and evidence before deciding whether a virtual address or field needs wider support. Leave physical dispatch and commissioning to their existing tasks.
