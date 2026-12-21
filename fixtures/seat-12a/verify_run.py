"""Compare the observable output of a Meridian run with the independent Seat 12A fixture."""
import argparse
import json
from pathlib import Path


def read_json(path):
    def unique(pairs):
        result = {}
        for key, value in pairs:
            if key in result:
                raise ValueError(f"{path}: duplicate field {key}")
            result[key] = value
        return result

    return json.loads(path.read_text(encoding="utf-8"), object_pairs_hook=unique)


def compare(expected, actual, field):
    if type(expected) is not type(actual):
        raise ValueError(f"{field}: expected {type(expected).__name__}, got {type(actual).__name__}")
    if isinstance(expected, dict):
        for key, value in expected.items():
            if key not in actual:
                raise ValueError(f"{field}.{key}: missing field")
            compare(value, actual[key], f"{field}.{key}")
    elif isinstance(expected, list):
        if len(expected) != len(actual):
            raise ValueError(f"{field}: expected {len(expected)} entries, got {len(actual)}")
        for i, (left, right) in enumerate(zip(expected, actual), start=1):
            compare(left, right, f"{field}[{i}]")
    elif expected != actual:
        raise ValueError(f"{field}: expected {expected!r}, got {actual!r}")


def verify(fixture, case_id, root):
    case = next(item for item in fixture["cases"] if item["id"] == case_id)
    frames = [
        dict(elapsed_s=seconds, outcome=key, **fixture["frames"][key])
        for seconds, key in case["expected_frames"]
    ]
    compare(frames, read_json(root / "frames.json"), "frames")
    compare(fixture["finals"][case["expected_final"]], read_json(root / "summary.json"), "summary")


def main():
    fixture = read_json(Path(__file__).with_name("scenario.json"))
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("case_id", choices=[item["id"] for item in fixture["cases"]])
    parser.add_argument("run_dir", type=Path)
    args = parser.parse_args()
    try:
        verify(fixture, args.case_id, args.run_dir)
    except (OSError, ValueError) as exc:
        parser.exit(1, f"{args.case_id} failed at {exc}\n")
    print(f"{args.case_id} passed | 5 frames and final state")


if __name__ == "__main__":
    main()
