#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
apple=clients/apple
out="$PWD/target/apple"
mkdir -p "$out"
case "$(uname -s)" in
    Darwin) suffix=dylib ;;
    Linux) suffix=so ;;
    *) echo 'Expected Linux or macOS' >&2; exit 1 ;;
esac

cargo build --locked -p meridian-client -p meridian-lab --lib --bins --features meridian-client/cli
flags=()
for lib in meridian_client meridian_lab; do
    target/debug/uniffi-bindgen generate --library "target/debug/lib$lib.$suffix" \
        --language swift --out-dir "$out" --no-format
    flags+=(-Xcc "-fmodule-map-file=$out/${lib}FFI.modulemap" "-l$lib")
done
if [[ "$suffix" == so ]]; then
    prefix="${SQLITE_PREFIX:-/usr}"
    mkdir -p "$out/sqlite"
    printf 'module SQLite3 [system] { header "%s/include/sqlite3.h" link "sqlite3" export * }\n' "$prefix" > "$out/sqlite/module.modulemap"
    flags+=(-I "$out/sqlite" -L "$prefix/lib/$(gcc -dumpmachine)")
fi
swiftc -D DEBUG -swift-version 5 -L target/debug -Xlinker -rpath -Xlinker "$PWD/target/debug" \
   "${flags[@]}" "$out"/meridian_*.swift "$apple"/Contract.swift "$apple"/Host/*.swift \
   "$apple"/Tests/HostTests.swift -o "$out/host-tests"
"$out/host-tests" > "$out/swift.json"
target/debug/trace > "$out/native.json"
python3 - "$out" <<'PY'
from pathlib import Path
import json, sys
out = Path(sys.argv[1])
assert json.loads((out / "native.json").read_text()) == json.loads((out / "swift.json").read_text())
print("Swift and Rust state/effect traces agree. SQLite interruption and recovery checks passed.")
PY

python3 scripts/contract.py --mutate --out "$out/mutation"
if swiftc -typecheck "$out/mutation/clients/apple/Contract.swift" "$apple/Host/Presentation.swift" 2>"$out/mutation.log"; then
    echo "Missing Swift case compiled" >&2
    exit 1
fi
grep -F 'verificationRequired' "$out/mutation.log"
