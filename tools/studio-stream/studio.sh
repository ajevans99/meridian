#!/bin/sh
set -eu
test "$(uname)" = Darwin
test -z "${CI:-}" || { echo "Run from a trusted local login only" >&2; exit 1; }
cd "$(dirname "$0")"
swift build -c release
exec .build/release/StudioMenu "$PWD/.venv/bin/python" "$PWD/host/studio.py" "$1"
