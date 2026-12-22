#!/usr/bin/env python3
"""Synthetic protocol-3 child for the integration test. Never opens a device."""

import json
import select
import struct
import subprocess
import sys
import time

if "--protocol" in sys.argv:
    print(3)
    sys.exit()

width, height = 320, 640
frame = subprocess.check_output(
    [
        "ffmpeg",
        "-loglevel",
        "error",
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=320x640",
        "-frames:v",
        "1",
        "-c:v",
        "libx264",
        "-threads",
        "1",
        "-profile:v",
        "baseline",
        "-f",
        "h264",
        "-",
    ]
)
print(
    json.dumps(
        {
            "protocol": 3,
            "ready": True,
            "width": 160,
            "height": 320,
            "encoded_width": width,
            "encoded_height": height,
        }
    ),
    file=sys.stderr,
    flush=True,
)
while True:
    if select.select([sys.stdin], [], [], 0.09)[0]:
        line = sys.stdin.readline()
        if not line:
            break
    sys.stdout.buffer.write(
        struct.pack(">IBQ", len(frame), 1, time.monotonic_ns() // 1000) + frame
    )
    sys.stdout.buffer.flush()
