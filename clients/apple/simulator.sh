#!/usr/bin/env bash
# Apple Silicon, Xcode, XcodeGen and rustup. All output stays local.
set -euo pipefail
cd "$(dirname "$0")/../.."
apple="$PWD/clients/apple"
out="$PWD/target/apple"
"$apple/test-host.sh"
rustup target add aarch64-apple-ios aarch64-apple-ios-sim
export IPHONEOS_DEPLOYMENT_TARGET=17.0
for target in aarch64-apple-ios aarch64-apple-ios-sim; do
    for package in meridian-client meridian-lab; do
        cargo rustc --locked --release --lib --target "$target" -p "$package" --crate-type staticlib
    done
done
# Xcode flattens static XCFramework headers into one include directory.
# Use each generated module map by its original name, as in the host tests.
mkdir -p "$apple/Bindings/Sources"
for lib in meridian_client meridian_lab; do
    cp "$out/$lib.swift" "$apple/Bindings/Sources/"
done
cd "$apple"
xcodegen generate
# Create a temporary simulator to avoid altering a developer's installed apps.
runtime=$(xcrun simctl list runtimes available -j | python3 -c 'import json,sys; print([x["identifier"] for x in json.load(sys.stdin)["runtimes"] if ".iOS-" in x["identifier"]][-1])')
udid=$(xcrun simctl create MeridianCI com.apple.CoreSimulator.SimDeviceType.iPhone-16 "$runtime")
trap 'xcrun simctl delete "$udid"' EXIT
xcodebuild -project MeridianBooking.xcodeproj -scheme MeridianBooking -skipMacroValidation \
    -destination "platform=iOS Simulator,id=$udid" -derivedDataPath "$out/derived" build
xcrun simctl bootstatus "$udid" -b
bundle=org.meridianair.BookingLab
xcrun simctl install "$udid" "$out/derived/Build/Products/Debug-iphonesimulator/MeridianBooking.app"
if [[ "${STUDIO_LINK:-0}" == 1 ]]; then
    python3 ../../scripts/studio_link.py --simulator "$udid"
    exit 0
fi
stage="$(xcrun simctl get_app_container "$udid" "$bundle" data)/Documents/lab-stage.txt"
wait_for_stage() {
    for _ in {1..45}; do
        if [[ -e "$stage" ]] && [[ $(cat "$stage") == "$1" ]]; then return; fi
        sleep 1
    done
    echo "Missing $1 stage" >&2
    exit 1
}
xcrun simctl io "$udid" recordVideo --force "$out/recovery.mp4" &
recording=$!
sleep 2
xcrun simctl launch "$udid" "$bundle" --record --lose-reply
wait_for_stage unknown
sleep 2
xcrun simctl terminate "$udid" "$bundle"
xcrun simctl launch "$udid" "$bundle" --record
wait_for_stage confirmed
sleep 2
kill -INT "$recording"
wait "$recording" || true
test -s "$out/recovery.mp4"
