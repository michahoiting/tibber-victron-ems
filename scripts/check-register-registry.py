"""Validate the evidence registry and compare every selected GX row to the pinned CSV."""
import csv
import json
import math
from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parents[1]


def require(condition, message):
    if not condition:
        raise ValueError(message)


def validate_span(address, words):
    require(type(address) is int and 0 <= address <= 65535, f"invalid address: {address}")
    require(
        words is None or (type(words) is int and 0 < words <= 65536 - address),
        f"invalid width at {address}",
    )


def validate_rows(rows, profiles, sources, *, solis):
    occupied = set()
    formats = {"i16": 1, "u16": 1, "i32": 2, "u32": 2} if solis else {
        "int16": 1, "uint16": 1, "int32": 2, "uint32": 2
    }
    for row in rows:
        address, words = row["address"], row["words"]
        validate_span(address, words)
        require(address not in occupied, f"overlap at {address}")
        span = set(range(address, address + (words or 1)))
        require(occupied.isdisjoint(span), f"overlap at {address}")
        occupied.update(span)
        require(row["profiles"] and set(row["profiles"]) <= profiles, f"unknown profile at {address}")
        require(row["wire"] in formats or (solis and row["wire"] in (None, "ascii", "block")),
                f"unknown wire type at {address}")
        if row["wire"] in formats:
            require(words == formats[row["wire"]], f"wire width mismatch at {address}")
        scale = row["scale_multiplier" if solis else "scale_divisor"]
        require(
            (solis and scale is None) or (type(scale) in (int, float) and math.isfinite(scale) and scale != 0),
            f"invalid scale at {address}",
        )
        require(row["byte_order"] in (None, "big_endian"), f"invalid byte order at {address}")
        require(row["word_order"] in (None, "high_first"), f"invalid word order at {address}")
        require(row["sign"] in (None, "positive_charge", "positive_import", "positive_export"),
                f"invalid sign at {address}")
        bounds = row["valid_range"]
        require(bounds is None or (len(bounds) == 2 and bounds[0] <= bounds[1]),
                f"invalid range at {address}")
        require(row["unavailable"] is None, f"unreviewed unavailable encoding at {address}")
        if solis:
            require(row["validity"] == "unverified_candidate" and row["access"] is None,
                    f"unverified Solis semantics at {address}")
            expected_kinds = {"solis_probe": "observed_poll", "solis_reference": "reference_behavior"}
            require(row["sources"] and row["note"], f"missing evidence at {address}")
            for item in row["sources"]:
                require(item["source"] in sources and expected_kinds.get(item["source"]) == item["kind"],
                        f"unrecognized Solis evidence at {address}")
        else:
            require(row["validity"] == "requires_site_corroboration" and row["source"] == "victron_modbus",
                    f"missing Victron provenance at {address}")


def main():
    registry = json.loads((ROOT / "config/register-registry.json").read_text())
    require(registry["schema_version"] == 1, "unsupported registry schema")
    sources = registry["sources"]
    for source in sources.values():
        require(re.fullmatch(r"[a-f0-9]{40}", source["revision"]), "source revision is not pinned")
        require(source["license"] == "MIT" and source["repository"].startswith("https://github.com/"),
                "unreviewed source")
    for profile in registry["profiles"].values():
        require(profile["firmware"] is None, "profile firmware has yet to be verified")
    for block in registry["solis_observed_poll_blocks"]:
        validate_span(block["address"], block["words"])
        require(block["source"] == "solis_probe" and block["function"] in (3, 4), "invalid observation")
    require(len(registry["solis_observed_poll_blocks"]) == 18, "observed blocks differ from evidence review")
    expected_reads = {
        (block["function"], block["address"], block["words"])
        for block in registry["solis_observed_poll_blocks"]
    }
    fixture_path = ROOT / "crates/protocol-solis/tests/observed-reads.csv"
    with fixture_path.open(newline="") as file:
        replay_reads = [
            (int(row["function"]), int(row["address"]), int(row["words"]))
            for row in csv.DictReader(file)
        ]
    require(
        len(replay_reads) == len(expected_reads) and set(replay_reads) == expected_reads,
        "Solis replay fixtures must cover each observed register span exactly once",
    )
    validate_rows(registry["solis_candidates"], {"s6_eh1p_candidate", "s6_eh3p_candidate"}, sources, solis=True)
    victron = registry["victron_reviewed_profile"]
    validate_rows(victron, {"multi_rs_solar_48_6000"}, sources, solis=False)
    with (ROOT / "vendor/victron/dbus_modbustcp/attributes.csv").open(newline="") as file:
        upstream = {int(row[4]): row for row in csv.reader(file) if row}
    for entry in victron:
        addr = entry["address"]
        service, path, _, _, _, wire, scale, access = upstream[addr]
        require(
            (entry["service"], entry["path"], entry["wire"], entry["scale_divisor"], entry["access"])
            == (service, path, wire, float(scale), access),
            f"pinned Victron mapping mismatch at {addr}",
        )
        require(entry["unit_id"] == (100 if service == "com.victronenergy.system" else None),
                f"unverified unit ID at {addr}")
    print(f"Register registry valid: {len(registry['solis_candidates'])} Solis candidates, {len(victron)} Victron mappings")


if __name__ == "__main__":
    try:
        main()
    except (ValueError, KeyError, TypeError) as error:
        sys.exit(f"Invalid register registry: {error}")
