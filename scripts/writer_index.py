"""Compare the scanning and indexed writers on the same growing workload."""

import argparse
import hashlib
import json
import os
import platform
from pathlib import Path
import subprocess
import sys
import tempfile
from time import perf_counter_ns

PROFILE = Path("target/release/profile")


def host():
    if sys.platform == "darwin":
        cpu = subprocess.check_output(
            ["sysctl", "-n", "machdep.cpu.brand_string"], text=True
        ).strip()
    else:
        cpu = next(
            (
                line.split(":", 1)[-1].strip()
                for line in Path("/proc/cpuinfo").read_text().splitlines()
                if line.startswith("model name")
            ),
            "unavailable",
        )
    with PROFILE.open("rb") as src:
        digest = hashlib.file_digest(src, "sha256").hexdigest()
    return dict(
        platform=platform.platform(),
        cpu=cpu,
        logical_cpus=os.cpu_count(),
        visible_memory_bytes=os.sysconf("SC_PAGE_SIZE") * os.sysconf("SC_PHYS_PAGES"),
        python=platform.python_version(),
        rustc=subprocess.check_output(["rustc", "-Vv"], text=True).strip(),
        mode="cargo build --release --locked",
        profile_sha256=digest,
    )


def trial(argv):
    # ru_maxrss is KiB on Linux and bytes on macOS.
    scale = 1024 if sys.platform == "darwin" else 1
    with tempfile.TemporaryFile() as out:
        started = perf_counter_ns()
        with subprocess.Popen(argv, stdout=out) as proc:
            _, raw, usage = os.wait4(proc.pid, 0)
            proc.returncode = os.waitstatus_to_exitcode(raw)
            elapsed = perf_counter_ns() - started
            if proc.returncode:
                raise subprocess.CalledProcessError(proc.returncode, argv)
        out.seek(0)
        return json.load(out), dict(
            wall_ns=elapsed,
            cpu_s=usage.ru_utime + usage.ru_stime,
            peak_rss_kib=usage.ru_maxrss // scale,
        )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--rounds", type=int, default=3)
    args = parser.parse_args()
    if args.out.exists():
        parser.error("choose a fresh path")
    data, cost = trial([PROFILE, "shadow"])
    result = {
        "host": host(),
        "protocol": 1,
        "shadow": dict(process=cost, workloads=data),
        "growth": {"baseline": [], "indexed": []},
    }
    for _ in range(args.rounds):
        for writer in ["baseline", "indexed"]:
            data, cost = trial([PROFILE, "growth", writer])
            assert data["writer"] == writer
            result["growth"][writer].append(dict(process=cost, run=data))
    args.out.parent.mkdir(parents=True, exist_ok=True)
    with args.out.open("x") as out:
        print(json.dumps(result, indent=2), file=out)
    print("Saved writer comparison", args.out)


if __name__ == "__main__":
    main()
