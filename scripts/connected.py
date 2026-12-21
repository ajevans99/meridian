"""Process-level acceptance. All state and fault injection stay on loopback."""

from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
import http.client
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import time

from websockets.sync.client import connect
from websockets.exceptions import InvalidStatus
from connected_contract import Validator, doc, examples
from feed_frames import decode

binary = "target/debug/meridian-runtime"
swift = "clients/apple/Connected/.build/debug/connected-smoke"
schemas = doc["components"]["schemas"]
a, buy, release = examples
feed = "/v2/feed/DTW-SEA"


@contextmanager
def server(root, *args, port=0):
    with subprocess.Popen(
        [binary, "--data", root, "--port", str(port), *args],
        stdout=subprocess.PIPE,
        text=True,
    ) as proc:
        try:
            ready = proc.stdout.readline()
            assert ready.startswith("ready "), ready
            yield int(ready.strip().split(":")[-1]), proc
        finally:
            if proc.poll() is None:
                proc.kill()
            proc.wait(timeout=5)


def request(port, cmd=None, who="a", path="/v2/commands", expect=200, headers=None):
    started = time.monotonic_ns()
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=5)
    try:
        conn.request(
            "POST" if cmd else "GET",
            path,
            json.dumps(cmd) if cmd else None,
            {
                "Authorization": "Bearer demo-" + who,
                "Content-Type": "application/json",
                "X-Meridian-Prepare-Us": str((time.monotonic_ns() - started) // 1000),
                **(headers or {}),
            },
        )
        r = conn.getresponse()
        raw = r.read()
        if expect is None:
            return r.status
        assert r.status == expect, (path, cmd, r.status, raw)
        if expect not in (200, 422):
            return None
        if path == "/metrics":
            return raw.decode()
        body = json.loads(raw)
        schema = (
            "Rejected"
            if expect == 422
            else (
                "Feed"
                if path.startswith("/v2/feed")
                else "Booking" if path.startswith("/v2/bookings") else "Accepted"
            )
        )
        Validator(schemas[schema]).validate(body)
        return body
    finally:
        conn.close()


def confirmed(port, booking=1):
    for _ in range(100):
        current = request(port, path=f"/v2/bookings/{booking}")
        if current["status"]["order"] == "CONFIRMED":
            return current
        time.sleep(0.02)
    raise AssertionError(current)


def disconnect(port, proc):
    try:
        request(port, buy)
        raise AssertionError("response delivered")
    except (http.client.RemoteDisconnected, ConnectionResetError):
        assert proc.wait(timeout=3) == 86


def recovery(root):
    with server(root, "--crash-after", "checkout") as (port, proc):
        opening = request(port, path=feed)
        assert request(port, a)["booking"] == 1
        disconnect(port, proc)
    (root / "lost.pending").write_bytes(b"partial")
    crash = subprocess.run(
        [binary, "--port", "0", "--data", root, "--crash-after", "provider"],
        capture_output=True,
        timeout=5,
    )
    assert crash.returncode == 87
    with server(root, "--duplicate-callbacks", "--traces", root) as (port, _):
        original = request(port, path="/v2/commands/buy-1")
        assert original == request(port, buy)
        assert original["status"]["order"] == "PENDING_AUTH"
        assert confirmed(port)["status"]["hold"] == "CONSUMED"
        request(port, buy | {"id": "other"}, expect=422)
        request(port, buy | {"booking": 99}, expect=409)
        assert (
            request(port, path=feed + f"?epoch={opening['epoch']}&after=0")["reason"]
            == "epoch"
        )
        assert len(list(root.glob("*-Capture.fake"))) == 1
        for _ in range(100):
            metrics = request(port, who="ops", path="/metrics")
            if (
                "meridian_trace_dropped_total 0\n" not in metrics
                and len(list(root.glob("*.record"))) >= 7
            ):
                break
            time.sleep(0.01)
        else:
            raise AssertionError(metrics)
    with server(root, "--test-advance-ms", "90000000") as (port, _):
        assert request(port, buy) == original
        metrics = request(port, who="ops", path="/metrics")
        assert 'meridian_stage_total{stage="lookup"} 1\n' in metrics
        assert 'meridian_stage_total{stage="replay"} 0\n' in metrics
        assert confirmed(port)["booking"] == 1
        assert len(list(root.glob("*.fake"))) == 2
        assert "12A" not in request(port, path=feed)["available"]
        second = subprocess.run(
            [binary, "--port", "0", "--data", root], capture_output=True, timeout=4
        )
        assert second.returncode != 0
    file = sorted(root.glob("*.record"))[0]
    file.write_bytes(file.read_bytes()[:-1])
    assert (
        subprocess.run(
            [binary, "--port", "0", "--data", root], capture_output=True, timeout=4
        ).returncode
        != 0
    )
    print(
        "Durable checkout, provider interruption, duplicated callbacks, sink failure, 25h retry, lock and corruption checks passed"
    )


def devices(root):
    traces = root.parent / "spans.jsonl"
    with server(root, "--traces", traces, "--world", "docs/evidence/history.json") as (
        p,
        _,
    ):
        request(p, a, "x", expect=401)
        request(p, a | {"version": 1}, expect=400)
        request(p, a | {"at": 0}, expect=400)
        request(p, a, headers={"Idempotency-Key": "different"}, expect=400)
        request(p, path="/metrics", expect=403)
        request(p, path="/v2/feed/DTW-MSP", who="b", expect=403)
        url = f"ws://127.0.0.1:{p}/v2/stream/"
        try:
            with connect(
                url + "DTW-MSP",
                additional_headers={"Authorization": "Bearer demo-b"},
                proxy=None,
            ):
                raise AssertionError("unauthorized subscription")
        except InvalidStatus as err:
            assert err.response.status_code == 403
        with connect(
            url + "DTW-SEA",
            additional_headers={"Authorization": "Bearer demo-a"},
            proxy=None,
        ) as ws:
            opening = decode(ws.recv(timeout=3))
            assert opening == request(p, path=feed, who="b")
            cursor = f"?epoch={opening['epoch']}&after=0"
            assert (
                request(p, a | {"id": "stale", "price_version": 0}, expect=422)[
                    "reason"
                ]
                == "PriceChanged"
            )
            first = request(p, a)
            booking = first["booking"]
            assert request(p, a) == first
            request(p, path=f"/v2/bookings/{booking}", who="b", expect=404)
            request(p, path="/v2/commands/hold-1", who="b", expect=404)
            request(p, buy | {"booking": booking}, "b", expect=404)
            lost = request(p, a, "b", expect=422)
            assert lost["reason"] == "SeatTaken"
            assert request(p, a, "b", expect=422) == lost
            assert (
                decode(ws.recv(timeout=3))["changes"][-1]["available"]
                == request(p, path=feed, who="b")["available"]
            )
            request(p, release | {"booking": booking})
            assert "12A" in decode(ws.recv(timeout=3))["changes"][-1]["available"]
        with connect(
            url + "DTW-SEA" + cursor,
            additional_headers={"Authorization": "Bearer demo-b"},
            proxy=None,
        ) as ws:
            resumed = decode(ws.recv(timeout=3))
            assert len(resumed["changes"]) == 2
            assert resumed == request(p, path=feed + cursor)
        for i in range(4):
            b = request(p, a | {"id": f"new{i}"})["booking"]
            request(p, release | {"id": f"release{i}", "booking": b})
        assert request(p, path=feed + cursor)["reason"] == "gap"
        b = request(p, a | {"id": "last"})["booking"]
        request(p, buy | {"booking": b})
        confirmed(p, b)
        metrics = request(p, path="/metrics", who="ops")
        assert "meridian_world_events 264516" in metrics
        if "--ops" in sys.argv:
            subprocess.run(
                [sys.executable, "ops/check.py", "--scrape"],
                input=metrics,
                text=True,
                check=True,
            )
        for _ in range(100):
            stages = {}
            raw = traces.read_text()
            for line in raw.splitlines():
                s = json.loads(line)
                stages.setdefault(s["trace"], set()).add(s["stage"])
            if any(
                set(
                    "client transport admission queue commit apply outbox provider reconciliation".split()
                )
                <= v
                for v in stages.values()
            ):
                break
            time.sleep(0.02)
        else:
            raise AssertionError(stages)
        assert all(x not in raw for x in ["demo-a", "buy-1", "12A", "DTW-SEA"])
    print(
        "Validated HTTP and Protobuf, two devices, stale quote, scoped retries, two-change resume, gap fallback and linked spans"
    )


def stress(root):
    with server(root, "--capacity", "1", "--test-delay-ms", "120") as (p, _):
        with ThreadPoolExecutor(max_workers=12) as pool:
            codes = list(pool.map(lambda _: request(p, a, expect=None), range(12)))
        assert set(codes) == {200, 503}, codes
        assert request(p, a)["booking"] == 1
    with server(root, "--test-advance-ms", "301000") as (p, _):
        assert request(p, path="/v2/bookings/1")["status"]["hold"] == "EXPIRED"
        assert "12A" in request(p, path=feed)["available"]
    print("Bounded admission and authority expiry passed")


def timeout_and_race(root):
    # Timeout is an unknown result even if the writer eventually commits.
    with server(root, "--test-delay-ms", "2200") as (p, _):
        request(p, a, expect=503)
        for _ in range(200):
            if list(root.glob("*.record")):
                break
            time.sleep(0.01)
        else:
            raise AssertionError("missing durable reservation")
    with server(root) as (p, _):
        assert request(p, path="/v2/commands/hold-1") == request(p, a)
        with ThreadPoolExecutor(max_workers=2) as pool:
            # Different callers deliberately reuse the ID. One wins the race.
            command = a | {"id": "race", "seat": "12B"}
            codes = list(
                pool.map(
                    lambda user: request(p, command, user, expect=None), ["a", "b"]
                )
            )
        assert sorted(codes) == [200, 422]
        for user, code in zip(["a", "b"], codes):
            assert request(p, command, user, expect=code) == request(
                p, path="/v2/commands/race", who=user, expect=code
            )
            assert request(p, path=feed, who=user)["available"] == ["12C"]
    print(
        "Timed-out commit resolved by original intent and concurrent callers converged"
    )


def mobile(root):
    journal = root.parent / "client.json"
    with server(root, "--crash-after", "checkout") as (p, proc):
        subprocess.run([swift, "start", str(p), journal], check=True, timeout=20)
        assert proc.wait(timeout=5) == 86
    with server(root, port=p):
        subprocess.run([swift, "resume", str(p), journal], check=True, timeout=20)
        assert len(list(root.glob("*-Capture.fake"))) == 1


with tempfile.TemporaryDirectory() as tmp:
    if "--swift" in sys.argv:
        mobile(Path(tmp) / "mobile")
    recovery(Path(tmp) / "faults")
    devices(Path(tmp) / "devices")
    stress(Path(tmp) / "pressure")
    timeout_and_race(Path(tmp) / "race")
