"""Check the frozen expectations. No sleeping, simulation or external services."""
import json
from collections import Counter
from itertools import product
from pathlib import Path

if not __debug__:
    raise SystemExit("Run without -O so assertions are enabled.")

data = json.loads(Path(__file__).with_name("scenario.json").read_text(encoding="utf-8"))
cases = data["cases"]
assert data["scenario_id"] == "seat-12a" and data["schema_version"] == 1
assert len(cases) == 9 and data["default_case"] == "h300-r330"
assert {(c["hold_s"], c["reply_s"]) for c in cases} == set(product((180, 300, 420), (270, 300, 330)))
assert data["inputs"]["flight"]["initial_capacity"] == dict(free=1, held=0, committed=0)

totals = Counter()
for case in cases:
    hold, reply = case["hold_s"], case["reply_s"]
    name = case["id"]
    assert name == f"h{hold}-r{reply}", name
    times, keys = zip(*case["expected_frames"])
    assert list(times) == sorted([0, 120, hold, reply, 310]), name
    assert keys[:2] == ("hold", "pay"), name
    winner = "maya" if reply < hold else "leo"
    assert case["expected_final"] == winner, name
    observations = [data["frames"][key] for key in keys]
    final = data["finals"][winner]
    for key in ("seat", "maya_hold", "maya_order", "leo_order"):
        assert observations[-1][key] == final[key], name
    assert final["capacity"] == dict(free=0, held=0, committed=1), name
    assert final["captures"] == [winner], name
    assert final["voids"] == (["maya"] if winner == "leo" else []), name
    expected = ["capture_" + winner] + ["void_" + who for who in final["voids"]]
    actual = Counter(effect for frame in observations for effect in frame["effects"])
    assert actual == Counter(expected), name
    totals.update(actual)
    if hold == reply:
        assert keys[2:4] == ("expire", "void"), name
    if winner == "leo":
        expired = observations[times.index(hold)]
        assert expired["seat"] == "open" and expired["maya_order"] == "CANCELLED", name
    if 310 < reply < hold:
        assert keys[2] == "leo_blocked_by_hold", name

assert totals == Counter(capture_maya=4, capture_leo=5, void_maya=5)
print("seat-12a fixture OK | 9 cases | 45 frames | 9 captures | 5 voids")
