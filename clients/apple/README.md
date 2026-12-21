# Booking Lab for Apple

This development app embeds two isolated Rust modules. The SwiftUI screen and TCA reducer send semantic intents through a session actor to MeridianClient. MeridianLab is a synthetic World transport. The lab account and the traveler snapshot have separate SQLite stores. An interrupted purchase resumes by querying the original identifier. Deleting the local database leaves the lab account available for simulated sign-in. This app has no credentials, live payment path or server connection.

## Host tests

From the repository root run `clients/apple/test-host.sh`. Use Swift 6, Python 3 and the pinned Rust toolchain. Linux also needs gcc and SQLite development headers. Set `SQLITE_PREFIX` if SQLite is outside `/usr`.

This compiles both UniFFI bindings and the Swift session host. The runner compares five state and effect rows against Rust in `target/apple/` and attempts a Swift build with one unsupported generated stage. Tests re-create the actor and SQLite handles at ten interruption boundaries. Before the first durable save, the user must submit the restored selection explicitly. After the save, the same purchase key resolves on resume. The suite also tests migration, unsafe state, remote competition, a lost reply, account recovery and identifier overflow.

## Simulator

On an Apple Silicon Mac with Xcode, a recent iOS simulator runtime and XcodeGen, run `clients/apple/simulator.sh`. It runs the host tests, builds Rust archives for iOS devices and the simulator, links the matching static libraries and named UniFFI module maps, generates the Xcode project and launches a temporary iPhone simulator. The script records a lost purchase response, terminates the app, relaunches, waits for confirmation and saves `target/apple/recovery.mp4`. No device signing is required. The simulator is deleted on exit.

For manual inspection open the generated MeridianBooking project. Select 12A, choose the lost-reply simulation and use Check order. The local-loss control exercises account recovery. SwiftUI previews cover all twelve public stages. Generated modules, SQLite databases, build products and recordings stay outside Git.
