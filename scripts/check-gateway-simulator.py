"""Run a scripted Bridge client against both Linux binaries on loopback."""

from contextlib import ExitStack
import json
import os
from pathlib import Path
import re
import socket
import struct
import subprocess
import sys
import tempfile
import time

GATEWAY = "tibber-victron-ems-linux"
SIMULATOR = "tibber-victron-ems-linux-simulator"


def stop(process):
    """Stop the child and bound the wait even if it ignores termination."""
    if process.poll() is None:
        process.terminate()
        try:
            process.wait(timeout=2)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait(timeout=2)


def start(stack, executable, args, listener_pattern):
    """Start a server and wait for its log to report the OS-assigned port."""
    directory = stack.enter_context(tempfile.TemporaryDirectory())
    log = Path(directory) / "server.log"
    with log.open("wb") as stream:
        process = subprocess.Popen(
            [executable, *args],
            stdin=subprocess.DEVNULL,
            stdout=stream,
            stderr=stream,
            env={**os.environ, "RUST_LOG": "info", "RUST_LOG_STYLE": "never"},
        )
    stack.callback(stop, process)
    deadline = time.monotonic() + 10
    while True:
        output = log.read_text(errors="replace")
        match = re.search(listener_pattern, output)
        if match:
            return match.group(1)
        if process.poll() is not None or time.monotonic() >= deadline:
            raise RuntimeError(f"{executable} did not start:\n{output}")
        time.sleep(0.05)


def exchange(client, reply, transaction, function, address, argument):
    """Send one unit-1 request and read the complete Modbus TCP response."""
    client.sendall(struct.pack(">HHHBBHH", transaction, 0, 6, 1, function, address, argument))
    header = reply.read(7)
    if len(header) != 7:
        raise RuntimeError(f"Incomplete Modbus header: {header.hex()}")
    rx_transaction, protocol, length, unit = struct.unpack(">HHHB", header)
    if (rx_transaction, protocol, unit) != (transaction, 0, 1) or not 2 <= length <= 254:
        raise RuntimeError(f"Unexpected Modbus header: {header.hex()}")
    pdu = reply.read(length - 1)
    if len(pdu) != length - 1:
        raise RuntimeError(f"Incomplete Modbus payload: {pdu.hex()}")
    return pdu


def check(executables):
    """Verify that the gateway reads model telemetry and rejects a Bridge write."""
    with ExitStack() as stack:
        gx_port = start(
            stack,
            executables[SIMULATOR],
            ["serve-simulator", "--solis-port", "0", "--gx-port", "0"],
            r"Linux simulation listening solis=127\.0\.0\.1:\d+ fake_gx=127\.0\.0\.1:(\d+)",
        )
        gateway_port = start(
            stack,
            executables[GATEWAY],
            ["gateway", "--solis-port", "0", "--gx-address", f"127.0.0.1:{gx_port}"],
            r"S6-EH1P gateway listening solis=127\.0\.0\.1:(\d+)",
        )
        client = stack.enter_context(socket.create_connection(("127.0.0.1", int(gateway_port)), timeout=2))
        reply = stack.enter_context(client.makefile("rb"))

        # The gateway may accept the Bridge connection before its first GX poll.
        for transaction in range(1, 51):
            soc = exchange(client, reply, transaction, 4, 33139, 1)
            if soc == bytes([4, 2, 0, 50]):
                break
            if soc != bytes([0x84, 0x0B]):
                raise RuntimeError(f"Unexpected state-of-charge reply: {soc.hex()}")
            time.sleep(0.1)
        else:
            raise RuntimeError("The gateway did not report the simulator's 50% initial state of charge")

        for function, address, count in [(4, 33000, 20), (3, 43010, 15)]:
            transaction += 1
            block = exchange(client, reply, transaction, function, address, count)
            if block[:2] != bytes([function, count * 2]) or len(block) != 2 + count * 2:
                raise RuntimeError(f"Incomplete onboarding block at {address}: {block.hex()}")

        write = exchange(client, reply, transaction + 1, 6, 44100, 1)
        if write != bytes([0x86, 2]):
            raise RuntimeError(f"The gateway did not reject the dispatch enable write: {write.hex()}")

    print("Gateway and simulator smoke test passed on loopback")


def main():
    """Find both binary paths in Cargo's build messages and run the smoke test."""
    executables = {}
    for line in sys.stdin:
        message = json.loads(line)
        if message["reason"] == "compiler-artifact" and message.get("executable"):
            executables[message["target"]["name"]] = message["executable"]
    if not {GATEWAY, SIMULATOR} <= executables.keys():
        raise RuntimeError("Cargo did not report both Linux executables")
    check(executables)


if __name__ == "__main__":
    main()
