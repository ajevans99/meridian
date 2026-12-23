"""Loopback-only P8 mixed traffic. Requires aiohttp and a built meridian-runtime."""

import argparse
import asyncio
import json
import math
import os
import hashlib
import platform
import resource
import subprocess
import sys
import tempfile
from collections import Counter
from pathlib import Path
from time import perf_counter as clock

import aiohttp
from aiohttp import web

HOT, OTHER = "DTW-SEA", "DTW-MSP"
ORIGINS = ("DTW", "SEA", "LHR")
RTT = dict(DTW=4, SEA=70, LHR=95)
RATES = dict(search=250, hold=10, checkout=2)
BUDGET = 23000
POLICIES = ("suppress", "divert")
# Under the divert policy, a search whose local snapshot of a key is older
# than this goes to a replica holding a current one. Untuned.
DIVERT_AFTER = 1.0


def quantiles(samples):
    seq = sorted(samples)
    return {
        name: round(seq[math.ceil(len(seq) * p) - 1], 3) if seq else None
        for name, p in [("p50", 0.5), ("p95", 0.95), ("p99", 0.99), ("p99.9", 0.999), ("max", 1)]
    }


def summary(rows, seconds, limit):
    status = Counter(row["status"] for row in rows)
    completed = status[200] + status[422]
    errors = len(rows) - completed
    latency = quantiles(row["elapsed"] for row in rows)
    return dict(
        offered=len(rows),
        admitted=sum(r["admitted"] for r in rows),
        completed=completed,
        completed_per_second=round(completed / seconds, 3),
        business_rejections=status[422],
        status=dict(status),
        errors=errors,
        error_pct=round(100 * errors / len(rows), 4),
        error_gate=errors / len(rows) <= 0.001,
        latency_ms=latency,
        p99_gate=latency["p99"] <= limit,
    )


class Region:
    """Each listener owns an independent pair of disposable projections."""

    def __init__(self, name):
        self.name = name
        self.views = {}
        self.url = None

    def age(self, key):
        return clock() - self.views[key][0]

    def fresh(self, key):
        return self.age(key) <= 30

    async def serve(self, req):
        key = req.match_info["key"]
        stamp, value = self.views[key]
        if clock() - stamp > 30:
            return web.json_response({"error": "expired"}, status=503)
        return web.json_response(dict(value, checked=stamp))

    async def start(self):
        app = web.Application()
        app.router.add_get("/{key}", self.serve)
        self.runner = web.AppRunner(app, access_log=None)
        await self.runner.setup()
        await web.TCPSite(self.runner, "127.0.0.1", 0).start()
        self.url = "http://127.0.0.1:" + str(self.runner.addresses[0][1])

    async def stop(self):
        self.url = None
        await self.runner.cleanup()


class Trial:
    def __init__(self, client, port, seconds, policy):
        self.client = client
        self.policy = policy
        self.base = f"http://127.0.0.1:{port}"
        self.duration = seconds
        self.down, self.up = seconds / 4, seconds * 7 / 12
        self.freeze = 34 if seconds == 60 else 3.4
        self.regions = {o: Region(o) for o in ORIGINS}
        self.http = Counter()
        self.rows = []
        self.captures = []
        self.releases = 0
        self.queue = []
        self.truth = {}
        self.open_seat = {HOT: True, OTHER: True}
        self.changed = {}
        self.inflight = 0
        self.maximum = 0
        self.timeline = {}
        self.t0 = clock()

    async def call(self, url, body=None, ops=False):
        part = "writer" if url.startswith(self.base) else "replica"
        self.http[part] += 1
        assert self.http.total() <= BUDGET, "traffic ceiling"
        headers = (
            {"Authorization": "Bearer demo-ops" if ops else "Bearer demo-a"} if part == "writer" else {}
        )
        async with self.client.request(
            "POST" if body else "GET", url, json=body, headers=headers
        ) as response:
            return response.status, await (response.text() if ops else response.json())

    async def command(self, kind, ident, **args):
        return await self.call(self.base + "/v2/commands", dict(version=2, id=ident, kind=kind, **args))

    async def reserve(self, key, seat, ident):
        return await self.command("reserve", ident, key=key, seat=seat, price_version=1, cents=18000)

    async def sync(self, region, key):
        stamp = clock()
        await asyncio.sleep(RTT[region.name] / 2000)
        status, view = await self.call(self.base + "/v2/feed/" + key)
        assert status == 200 and view["key"] == key
        assert (view["price_version"], view["unit_cents"]) == (1, 18000)
        await asyncio.sleep(RTT[region.name] / 2000)
        region.views[key] = (stamp, view)

    async def refresh(self, region, key):
        # No cross-key backlog. Stalling one projection leaves the other runnable.
        while clock() - self.start < self.duration:
            if region.url and not (
                region.name == "LHR" and key == HOT and clock() - self.start < self.freeze
            ):
                await self.sync(region, key)
            await asyncio.sleep(0.20)

    async def failover(self):
        region = self.regions["SEA"]
        await asyncio.sleep(max(0, self.start + self.down - clock()))
        await region.stop()
        self.timeline["sea_offline_s"] = round(clock() - self.start, 4)
        region.views.clear()
        await asyncio.sleep(max(0, self.start + self.up - clock()))
        self.timeline["sea_restart_s"] = round(clock() - self.start, 4)
        await asyncio.gather(*(self.sync(region, k) for k in (HOT, OTHER)))
        await region.start()
        self.timeline["sea_ready_s"] = round(clock() - self.start, 4)

    async def monitor(self):
        while clock() - self.start < self.duration:
            status, report = await self.call(self.base + "/metrics", ops=True)
            assert status == 200
            self.queue.append(
                int(
                    next(
                        v for v in report.splitlines() if v.startswith("meridian_queue_depth ")
                    ).split()[1]
                )
            )
            await asyncio.sleep(0.25)

    async def warm(self):
        self.payable = []
        for key in (HOT, OTHER):
            for seat in ("12B", "12C"):
                status, b = await self.reserve(key, seat, "warm-" + key + seat)
                assert status == 200
                self.payable.append(b["booking"])
        for region in self.regions.values():
            await region.start()
        await asyncio.gather(*(self.sync(r, k) for r in self.regions.values() for k in (HOT, OTHER)))
        for key in (HOT, OTHER):
            self.truth[key] = self.regions["DTW"].views[key][1]["revision"]
        for region in self.regions.values():
            for key in (HOT, OTHER):
                assert (await self.call(region.url + "/" + key))[1]["available"] == ["12A"]
        await self.sync(self.regions["LHR"], HOT)

    def mark(self, key, revision, available):
        # Clock starts when the load generator observes a committed response.
        if revision > self.truth[key]:
            self.truth[key] = revision
            self.open_seat[key] = available
        self.changed[key, revision] = clock()

    async def release(self, b, key):
        await asyncio.sleep(0.6)
        status, r = await self.command("release", "release-" + str(b), booking=b)
        assert status == 200
        self.mark(key, r["revision"], True)
        self.releases += 1

    async def observe_capture(self, b, due):
        for _ in range(40):
            status, data = await self.call(self.base + "/v2/bookings/" + str(b))
            assert status == 200
            if data["status"]["order"] == "CONFIRMED":
                self.captures.append((clock() - due) * 1000)
                return
            await asyncio.sleep(0.02)
        raise AssertionError("unreconciled order")

    def route(self, origin, key):
        """The replica a shopper reads, and whether staleness diverted it."""
        local = self.regions[origin] if self.regions[origin].url else self.regions["DTW"]
        if self.policy == "divert" and local.age(key) > DIVERT_AFTER:
            current = self.regions["DTW"]
            if current.url and current.age(key) <= DIVERT_AFTER:
                return current, True
        return local, False

    async def probe(self, endpoint, index, due):
        origin = ORIGINS[index % 3]
        key = OTHER if index % 10 == 9 else HOT
        target, diverted = self.route(origin, key)
        row = dict(
            origin=origin,
            endpoint=endpoint,
            scheduled=due - self.start,
            launch=(clock() - due) * 1000,
            status=0,
            admitted=False,
            key=key,
        )
        self.inflight += 1
        self.maximum = max(self.maximum, self.inflight)
        if endpoint == "search":
            url = target.url
            row["served_by"] = target.name
            row["diverted"] = diverted
            delay = 4 if target.name == origin else RTT[origin]
        else:
            delay = RTT[origin]
        row["injected_rtt"] = delay
        if endpoint == "hold":
            row["offered_seat"] = target.fresh(key) and "12A" in target.views[key][1]["available"]
            row["stale_offer"] = (
                row["offered_seat"] and target.views[key][1]["revision"] < self.truth[key]
            )
        try:
            await asyncio.sleep(delay / 2000)
            before = clock()
            if endpoint == "search":
                code, reply = await self.call(url + "/" + key)
            elif endpoint == "hold":
                code, reply = await self.reserve(key, "12A", f"h{index}")
            else:
                code, reply = await self.command(
                    "checkout", f"c{index}", booking=self.payable[index % 4]
                )
            row["loopback"] = (clock() - before) * 1000
            row["status"] = code
            row["admitted"] = code in (200, 422) or reply.get("error") == "expired"
            if endpoint == "hold" and code == 200:
                self.mark(key, reply["revision"], False)
                self.group.create_task(self.release(reply["booking"], key))
            if endpoint == "checkout" and code == 200:
                self.group.create_task(self.observe_capture(reply["booking"], due))
            if code == 422:
                row["reason"] = reply["reason"]
            if reply.get("error") == "expired":
                assert "available" not in reply
                row["suppressed"] = True
            await asyncio.sleep(delay / 2000)
            if endpoint == "search" and code == 200:
                # Client guard for snapshots that age out in transit.
                if clock() - reply["checked"] > 30:
                    row.update(status=503, suppressed=True)
                    return
                assert reply["key"] == key and reply["unit_cents"] == 18000
                revision = reply["revision"]
                changes = [
                    (rev, t) for (k, rev), t in self.changed.items() if k == key and rev > revision
                ]
                row["lag"] = 1000 * (clock() - min(t for _, t in changes)) if changes else 0
                row["stale"] = bool(changes)
                if changes:
                    visible = "12A" in reply["available"]
                    row["false_offer"] = visible and not self.open_seat[key]
                    row["false_sellout"] = not visible and self.open_seat[key]
        except (aiohttp.ClientError, TimeoutError):
            row["status"] = 0
        finally:
            self.inflight -= 1
            row["elapsed"] = (clock() - due) * 1000
            self.rows.append(row)

    async def issue(self, endpoint, rate):
        for index in range(rate * self.duration):
            due = self.start + index / rate
            await asyncio.sleep(max(0, due - clock()))
            self.group.create_task(self.probe(endpoint, index, due))

    async def run(self):
        try:
            await self.warm()
            self.start = clock()
            async with asyncio.TaskGroup() as self.group:
                for region in self.regions.values():
                    for key in (HOT, OTHER):
                        self.group.create_task(self.refresh(region, key))
                self.group.create_task(self.monitor())
                self.group.create_task(self.failover())
                for endpoint, rate in RATES.items():
                    self.group.create_task(self.issue(endpoint, rate))
            self.drain = clock() - self.start
            for key in (HOT, OTHER):
                status, final = await self.call(self.base + "/v2/feed/" + key)
                assert (
                    status == 200
                    and final["available"] == ["12A"]
                    and final["revision"] == self.truth[key]
                )
        finally:
            for region in self.regions.values():
                if region.url:
                    await region.stop()

    def report(self):
        assert len(self.rows) == sum(RATES.values()) * self.duration
        report = {}
        for origin in ORIGINS:
            report[origin] = {}
            for endpoint, rate in RATES.items():
                batch = [r for r in self.rows if r["origin"] == origin and r["endpoint"] == endpoint]
                assert len(batch) == rate * self.duration // 3
                item = summary(batch, self.duration, 120 if endpoint == "search" else 500)
                item["trip_ms"] = quantiles(r["loopback"] for r in batch if "loopback" in r)
                item["injected_rtt_ms"] = dict(Counter(r["injected_rtt"] for r in batch))
                if endpoint == "search":
                    item["lag_ms"] = quantiles(r["lag"] for r in batch if "lag" in r)
                    item["suppressed"] = sum(r.get("suppressed", False) for r in batch)
                    item["diverted"] = sum(r["diverted"] for r in batch)
                item["reasons"] = dict(Counter(r["reason"] for r in batch if "reason" in r))
                report[origin][endpoint] = item
        views = [r for r in self.rows if r["endpoint"] == "search"]
        holds = [r for r in self.rows if r["endpoint"] == "hold"]
        orders = [r for r in self.rows if r["endpoint"] == "checkout"]
        assert len(self.captures) == 4 and all(r["status"] in (200, 422) for r in orders)
        assert sum(r["status"] == 200 for r in holds) == self.releases
        def impact(reads, attempts):
            lag = quantiles(r["lag"] for r in reads if "lag" in r)
            return dict(
                searches=len(reads),
                lag_ms=lag,
                lag_gate=lag["p99"] < 2000,
                p99_ms=quantiles(r["elapsed"] for r in reads)["p99"],
                false_offer=sum(r.get("false_offer", False) for r in reads),
                false_sellout=sum(r.get("false_sellout", False) for r in reads),
                stale_revision=sum(r.get("stale", False) for r in reads),
                suppressed=sum(r.get("suppressed", False) for r in reads),
                diverted=sum(r["diverted"] for r in reads),
                hold_attempts=len(attempts),
                granted=sum(r["status"] == 200 for r in attempts),
                stale_offer_attempts=sum(r["stale_offer"] for r in attempts),
                stale_offer_conflicts=sum(
                    r["stale_offer"] and r.get("reason") == "SeatTaken" for r in attempts
                ),
                fresh_offer_conflicts=sum(
                    r["offered_seat"] and not r["stale_offer"] and r.get("reason") == "SeatTaken"
                    for r in attempts
                ),
                blind_attempts=sum(not r["offered_seat"] for r in attempts),
                timeouts=sum(r["status"] == 0 for r in reads),
            )

        effects = {}
        for key in (HOT, OTHER):
            reads = [r for r in views if r["key"] == key]
            attempts = [r for r in holds if r["key"] == key]
            effects[key] = impact(reads, attempts)
            effects[key]["by_origin"] = {
                o: impact(
                    [r for r in reads if r["origin"] == o],
                    [r for r in attempts if r["origin"] == o],
                )
                for o in ORIGINS
            }
        assert effects[OTHER]["suppressed"] == 0 and effects[OTHER]["granted"] > 0
        if self.policy == "suppress":
            # The frozen London feed must surface as stale offers and,
            # past 30 seconds, suppression.
            assert effects[HOT]["stale_offer_conflicts"] > 0
            if self.duration == 60:
                assert effects[HOT]["suppressed"] > 0
            assert effects[HOT]["diverted"] == effects[OTHER]["diverted"] == 0
        else:
            assert effects[HOT]["by_origin"]["LHR"]["diverted"] > 0
        windows = {}
        for name, left, right in [
            ("baseline", 0, self.down),
            ("outage", self.down, self.up),
            ("recovery", self.up, self.duration),
        ]:
            sea = [r for r in views if r["origin"] == "SEA" and left <= r["scheduled"] < right]
            windows[name] = summary(sea, right - left, 120)
            windows[name]["delivered_per_s"] = round(
                sum(
                    left <= r["scheduled"] + r["elapsed"] / 1000 < right
                    for r in views
                    if r["origin"] == "SEA" and r["status"] == 200
                )
                / (right - left),
                3,
            )
            windows[name]["fallback_requests"] = sum(r["served_by"] == "DTW" for r in sea)
        assert windows["outage"]["fallback_requests"] > 0
        assert any(
            r["served_by"] == "SEA" and r["scheduled"] > self.up and r["status"] == 200
            for r in views
            if r["origin"] == "SEA"
        )
        self.timeline["first_recovered_sea_response_s"] = round(
            min(
                r["scheduled"] + r["elapsed"] / 1000
                for r in views
                if r["origin"] == "SEA"
                and r["served_by"] == "SEA"
                and r["scheduled"] > self.up
                and r["status"] == 200
            ),
            4,
        )
        return dict(
            policy=self.policy,
            divert_after_s=DIVERT_AFTER if self.policy == "divert" else None,
            duration_seconds=self.duration,
            count_admitted=sum(r["admitted"] for r in self.rows),
            count_completed=sum(r["status"] in (200, 422) for r in self.rows),
            count_offered=len(self.rows),
            elapsed_with_drain_s=round(self.drain, 4),
            warmup_s=round(self.start - self.t0, 4),
            rates=RATES,
            scale="1:1000",
            writer_queue_capacity=64,
            sampled_queue_depth=quantiles(self.queue),
            peak_inflight=self.maximum,
            launch_lag_ms=quantiles(r["launch"] for r in self.rows),
            http_requests=dict(self.http),
            request_limit=BUDGET,
            origins=report,
            timeline=self.timeline,
            sea_windows=windows,
            route_impact=effects,
            lhr_frozen_seconds=self.freeze,
            releases=self.releases,
            four_confirmations_local_observation_ms=quantiles(self.captures),
        )


async def trial(binary, seconds, policy):
    with tempfile.TemporaryDirectory() as tmp:
        data = Path(tmp) / "owner"
        with subprocess.Popen(
            [binary, "--data", data, "--port", "0", "--capacity", "64"],
            stdout=subprocess.PIPE,
            text=True,
        ) as proc:
            try:
                ready = proc.stdout.readline()
                assert ready.startswith("ready "), ready
                port = int(ready.strip().split(":")[-1])
                async with aiohttp.ClientSession(
                    timeout=aiohttp.ClientTimeout(total=2), connector=aiohttp.TCPConnector(limit=64)
                ) as client:
                    run = Trial(client, port, seconds, policy)
                    await asyncio.wait_for(run.run(), timeout=seconds + 15)
                    result = run.report()
                result["disk_bytes"] = sum(f.stat().st_size for f in data.rglob("*") if f.is_file())
                status = Path(f"/proc/{proc.pid}/status")
                if status.exists():
                    result["runtime_peak_kib"] = int(
                        next(
                            v for v in status.read_text().splitlines() if v.startswith("VmHWM:")
                        ).split()[1]
                    )
                assert len(list(data.glob("*-Capture.fake"))) == 4
                assert result["disk_bytes"] < 16 * 1024 * 1024
            finally:
                proc.kill()
                proc.wait()
    if "runtime_peak_kib" not in result:
        # Without /proc, the peak of every runtime reaped so far.
        result["runtime_peak_kib"] = kib(resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss)
    return result


def kib(maxrss):
    return maxrss // 1024 if sys.platform == "darwin" else maxrss


def sysctl(name):
    return subprocess.check_output(["sysctl", "-n", name], text=True).strip()


def host(args, digest):
    linux = Path("/proc/cpuinfo").exists()
    return dict(
        os=platform.system(),
        arch=platform.machine(),
        profile=args.profile,
        binary_sha256=digest,
        cpu=(
            next(
                line.split(":")[1].strip()
                for line in Path("/proc/cpuinfo").read_text().splitlines()
                if line.startswith("model name")
            )
            if linux
            else sysctl("machdep.cpu.brand_string")
        ),
        affinity=len(os.sched_getaffinity(0)) if linux else os.cpu_count(),
        cpu_quota=(
            Path("/sys/fs/cgroup/cpu.max").read_text().strip()
            if Path("/sys/fs/cgroup/cpu.max").exists()
            else "unavailable"
        ),
        physical_kib=(
            int(Path("/proc/meminfo").read_text().splitlines()[0].split()[1])
            if linux
            else int(sysctl("hw.memsize")) // 1024
        ),
        load_driver_peak_kib=kib(resource.getrusage(resource.RUSAGE_SELF).ru_maxrss),
        python=platform.python_version(),
        aiohttp=aiohttp.__version__,
        rust=subprocess.check_output(["rustc", "--version"], text=True).strip(),
    )


async def main(args):
    seconds = 6 if args.smoke else 60
    binary = Path("target") / args.profile / "meridian-runtime"
    with binary.open("rb") as executable:
        digest = hashlib.file_digest(executable, "sha256").hexdigest()
    if not args.compare:
        result = await trial(binary, seconds, args.policy)
        result["host"] = host(args, digest)
        print(json.dumps(result, indent=2))
        return
    # The same schedule under each policy, alternating which runs first.
    trials = []
    for n in range(args.compare):
        for policy in POLICIES[n % 2 :] + POLICIES[: n % 2]:
            result = await trial(binary, seconds, policy)
            result["round"] = n
            trials.append(result)
    print(json.dumps(dict(trials=trials, host=host(args, digest)), indent=2))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--smoke", action="store_true", help="six seconds, no 30-second freshness cutoff"
    )
    parser.add_argument("--profile", choices=["release", "debug"], default="release")
    parser.add_argument(
        "--policy",
        choices=POLICIES,
        default="suppress",
        help="divert routes a stale key to a current replica before the 30-second suppression",
    )
    parser.add_argument(
        "--compare", type=int, metavar="ROUNDS", help="alternate both policies for ROUNDS rounds"
    )
    asyncio.run(main(parser.parse_args()))
