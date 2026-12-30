#!/usr/bin/env python3
"""Decode bonkverse/bonk.io replay JSON files.

Replay inputs format
--------------------
`inputs` is a standard base64 string containing a big-endian ByteBuffer
(the reference calls `halfSerialize()` / `halfUnserialize()` on the replay
class):

    u16  entry_count
    entry_count times:
        u16  player_slot   (index into startingState.players / inputs)
        u32  frame         (0-based tick index, relative to startingState)
        u8   input_bits

Input bits (matching the engine's SimInput::from_bits):
    0x01 left
    0x02 right
    0x04 up
    0x08 down
    0x10 action   (heavy / mode action)
    0x20 action2  (special / grapple)

The records are sparse/delta events: a record at (player, frame, bits)
changes that player's input at `frame`, and that input is held until the
player's next record. Reconstructing tick N requires walking each player's
records up to N and taking the most recent one (the reference does this in
D0j(frame)). `es` is the number of simulated frames in the replay.
"""

from __future__ import annotations

import argparse
import base64
import json
import struct
import sys
from pathlib import Path

BIT_NAMES = ("left", "right", "up", "down", "action", "action2")


def decode_input_events(b64: str) -> list[tuple[int, int, int]]:
    """Decode the base64 inputs string into (player_slot, frame, bits)."""
    if not b64:
        return []
    data = base64.b64decode(b64)
    if len(data) < 2:
        raise ValueError("inputs payload is too short for the u16 entry count")
    count = struct.unpack_from(">H", data, 0)[0]
    expected = 2 + count * 7
    if len(data) != expected:
        raise ValueError(
            f"inputs length mismatch: header says {count} entries "
            f"({expected} bytes), but decoded payload is {len(data)} bytes"
        )
    events = []
    off = 2
    for _ in range(count):
        player, frame, bits = struct.unpack_from(">HIB", data, off)
        if bits & ~0x3F:
            raise ValueError(f"unexpected high input bits 0x{bits:02x}")
        events.append((player, frame, bits))
        off += 7
    return events


def bits_to_flags(bits: int) -> dict[str, bool]:
    return {name: bool(bits & (1 << i)) for i, name in enumerate(BIT_NAMES)}


def reconstruct_dense(events: list[tuple[int, int, int]], frames: int) -> list[list[int | None]]:
    """Return dense[frame][player_slot] -> bitmask or None (no input set yet)."""
    if frames < 0:
        raise ValueError("frame count must be non-negative")
    slots = max((p for p, _, _ in events), default=-1) + 1
    # Also account for slot count present in startingState.players; callers can
    # pad the returned rows if needed.
    by_frame: dict[int, list[tuple[int, int]]] = {}
    for player, frame, bits in events:
        if frame >= frames:
            raise ValueError(f"event frame {frame} is outside frame count {frames}")
        by_frame.setdefault(frame, []).append((player, bits))
    current: list[int | None] = [None] * slots
    dense: list[list[int | None]] = []
    for frame in range(frames):
        for player, bits in by_frame.get(frame, ()):
            if player >= len(current):
                current.extend([None] * (player + 1 - len(current)))
            current[player] = bits
        dense.append(current.copy())
    return dense


def decode_replay(obj: dict) -> dict:
    events = decode_input_events(obj.get("inputs", ""))
    frames = int(obj.get("es", 0))
    dense_bits = reconstruct_dense(events, frames)
    # Pad rows to the player array length from the starting state.
    starting_players = obj.get("startingState", {}).get("players", [])
    slot_count = max(len(dense_bits[0]) if dense_bits else 0, len(starting_players))
    if dense_bits and slot_count > len(dense_bits[0]):
        for row in dense_bits:
            row.extend([None] * (slot_count - len(row)))

    players = []
    for slot, p in enumerate(starting_players):
        if p is not None:
            players.append({"slot": slot, "id": p.get("id"), "team": p.get("team")})

    return {
        "meta": {
            "mn": obj.get("mn"),
            "ma": obj.get("ma"),
            "mid": obj.get("mid"),
            "es": frames,
            "starting_state_rl": obj.get("startingState", {}).get("rl"),
            "starting_state_ftu": obj.get("startingState", {}).get("ftu"),
            "starting_state_fte": obj.get("startingState", {}).get("fte"),
            "game_settings": obj.get("gameSettings"),
            "event_count": len(events),
            "dense_player_slots": slot_count,
        },
        "players": players,
        "events": [
            {"player": p, "frame": f, "bits": b, "flags": bits_to_flags(b)}
            for p, f, b in events
        ],
        "dense_bits": dense_bits,
    }


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("replay", type=Path, help="replay JSON file")
    ap.add_argument(
        "--json-out",
        type=Path,
        metavar="FILE",
        help="write a decoded JSON (metadata, sparse events, dense per-frame bit arrays)",
    )
    ap.add_argument(
        "--events",
        type=int,
        default=12,
        metavar="N",
        help="number of sparse events to print in the summary (default: 12)",
    )
    args = ap.parse_args(argv)

    obj = json.loads(args.replay.read_text())
    decoded = decode_replay(obj)
    meta = decoded["meta"]
    frames = meta["es"]
    events_count = meta["event_count"]

    print(f"replay: {args.replay}")
    print(f"map: {meta['mn']!r} by {meta['ma']!r} (mid={meta['mid']})")
    print(
        f"startingState: rl={meta['starting_state_rl']} "
        f"ftu={meta['starting_state_ftu']} fte={meta['starting_state_fte']}"
    )
    print(f"frames (es): {frames}; sparse input events: {events_count}")
    print("players:")
    for p in decoded["players"]:
        print(f"  slot {p['slot']}: id={p['id']} team={p['team']}")
    print("input bit layout: left=1 right=2 up=4 down=8 action=16 action2=32")

    # Per-player event stats and reconstructed dense coverage.
    per_player = {}
    for ev in decoded["events"]:
        s = per_player.setdefault(ev["player"], {"count": 0, "min": ev["frame"], "max": ev["frame"]})
        s["count"] += 1
        s["min"] = min(s["min"], ev["frame"])
        s["max"] = max(s["max"], ev["frame"])
    if per_player:
        print("per-player sparse events:")
        for slot in sorted(per_player):
            s = per_player[slot]
            print(f"  slot {slot}: {s['count']} events, frames {s['min']}..{s['max']}")

    if decoded["dense_bits"]:
        active = sum(
            1
            for row in decoded["dense_bits"]
            for bits in row
            if bits is not None and bits != 0
        )
        print(f"dense frames reconstructed: {len(decoded['dense_bits'])}; nonzero input cells: {active}")

    if args.events > 0 and decoded["events"]:
        print(f"first {min(args.events, len(decoded['events']))} events:")
        for ev in decoded["events"][: args.events]:
            flags = " ".join(name for name, on in ev["flags"].items() if on) or "-"
            print(f"  slot {ev['player']} frame {ev['frame']:>4}: 0x{ev['bits']:02x} [{flags}]")

    if args.json_out:
        args.json_out.write_text(json.dumps(decoded, separators=(",", ":")))
        print(f"wrote decoded JSON to {args.json_out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
