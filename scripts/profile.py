"""Run P8 closed-loop component trials sequentially on a Linux host."""

import argparse
import hashlib
import json
import os
import platform
from pathlib import Path
import resource
import subprocess
import tempfile
from time import perf_counter_ns

PROFILE = Path("target/release/profile")
WORLD = Path("target/release/meridian")


def host():
    def read(path):
        p = Path(path)
        return p.read_text().strip() if p.is_file() else "unavailable"

    cpu = next(
        (
            line.split(":", 1)[-1].strip()
            for line in read("/proc/cpuinfo").splitlines()
            if line.startswith("model name")
        ),
        "unavailable",
    )

    def digest(path):
        with path.open("rb") as src:
            return hashlib.file_digest(src, "sha256").hexdigest()

    fields = dict(
        platform=platform.platform(),
        cpu=cpu,
        affinity=sorted(os.sched_getaffinity(0)),
        cgroup_cpu_max=read("/sys/fs/cgroup/cpu.max"),
        cgroup_memory_max=read("/sys/fs/cgroup/memory.max"),
        visible_memory_bytes=os.sysconf("SC_PAGE_SIZE") * os.sysconf("SC_PHYS_PAGES"),
        address_limit_bytes=resource.getrlimit(resource.RLIMIT_AS)[0],
        python=platform.python_version(),
        rustc=subprocess.check_output(["rustc", "-Vv"], text=True).strip(),
        mode="cargo build --release --locked",
        binary_sha256={p.name: digest(p) for p in [PROFILE, WORLD]},
    )
    return fields


def trial(argv):
    # wait4 reports per-process peak RSS in KiB on Linux, including setup.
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
            peak_rss_kib=usage.ru_maxrss,
        )


def percentiles(times):
    values = sorted(times)
    return {
        key: values[(len(times) * permille + 999) // 1000 - 1]
        for key, permille in [
            ("p50", 500),
            ("p95", 950),
            ("p99", 990),
            ("p99.9", 999),
            ("max", 1000),
        ]
    }


def world(storm):
    results = []
    costs = []
    for i in range(22):
        with tempfile.TemporaryDirectory(dir="target") as tmp:
            argv = [
                WORLD,
                "history",
                "run",
                "--start",
                "2024-01-08",
                "--end",
                "2024-01-15",
                "--seed",
                "42",
                "--agents",
                "10000",
                "--demand-bps",
                "6250",
                "--workers",
                "1",
                "--out",
                Path(tmp) / "week",
                "--wall-seconds",
                "15",
                "--memory-mib",
                "256",
                "--storage-mib",
                "32",
            ]
            if not storm:
                argv.append("--no-storm")
            data, cost = trial(argv)
            assert data["days"] == 7 and data["events"] > 0
            results.append(data)
            if i >= 2:
                costs.append(cost)
    assert len({r["canonical_digest"] for r in results}) == 1
    times = [c["wall_ns"] for c in costs]
    elapsed = sum(times) / 1e9
    n = len(times)
    return dict(
        offered=n,
        admitted=n,
        completed=n,
        queue_depth=0,
        overloaded=0,
        errors=0,
        business_rejections=0,
        business_rejection_fraction=0,
        events_per_run=data["events"],
        engine_peak_bytes=max(r["peak_rss_bytes"] for r in results[2:]),
        canonical_digest=data["canonical_digest"],
        wall_s=elapsed,
        completed_per_s=n / elapsed,
        events_per_s=n * data["events"] / elapsed,
        latency_ns=percentiles(times),
        peak_rss_kib=max(c["peak_rss_kib"] for c in costs),
        cpu_s=sum(c["cpu_s"] for c in costs),
        raw_wall_ns=times,
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    if args.out.exists():
        parser.error("choose a fresh path")
    result = {"host": host(), "protocol": 1}
    for component in ["writer", "search"]:
        data, cost = trial([PROFILE, component])
        result[component] = dict(process=cost, runs=data)
    result["simulator"] = {"normal": world(False), "storm": world(True)}
    assert (
        result["simulator"]["normal"]["canonical_digest"]
        != result["simulator"]["storm"]["canonical_digest"]
    )
    args.out.parent.mkdir(parents=True, exist_ok=True)
    with args.out.open("x") as out:
        print(json.dumps(result, indent=2), file=out)
    print("Saved component measurements", args.out)


if __name__ == "__main__":
    main()
