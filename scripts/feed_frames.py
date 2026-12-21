"""Independent wire assertions for the v2 test fixture, without protoc."""

import json


def decode(frame: bytes) -> dict:
    """Read just the known varint and length-delimited fields in availability.proto."""
    data = iter(frame)

    def varint():
        n = 0
        for shift in range(0, 64, 7):
            byte = next(data)
            n |= (byte & 127) << shift
            if byte < 128:
                return n
        raise AssertionError("Invalid varint")

    fields = {}
    for tag in data:
        assert tag in (8, 18, 24, 32, 40, 50) and tag not in fields
        n = varint()
        assert n <= 2**64 - 1
        if tag in (18, 50):
            assert n <= len(frame)
            fields[tag] = bytes(next(data) for _ in range(n))
        else:
            fields[tag] = n

    body = json.loads(fields[50])
    assert fields[8] == 2
    assert fields[18].decode() == body["key"]
    assert fields.get(24, 0) == body["epoch"]
    assert fields.get(40, 0) == body["revision"]
    cursor = fields.get(32, 0)
    if body["kind"] == "snapshot":
        assert cursor == 0
    else:
        assert body["kind"] == "delta"
        for change in body["changes"]:
            assert change["base"] == cursor < change["revision"]
            cursor = change["revision"]
        assert cursor == body["revision"]
    return body
