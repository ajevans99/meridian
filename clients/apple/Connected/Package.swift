// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "Connected",
    platforms: [.iOS(.v17), .macOS(.v13)],
    products: [
        .library(name: "Connected", targets: ["Connected"]),
        .executable(name: "connected-smoke", targets: ["Smoke"]),
    ],
    targets: [
        .target(name: "Connected"),
        .executableTarget(name: "Smoke", dependencies: ["Connected"]),
        .testTarget(name: "ConnectedTests", dependencies: ["Connected"]),
    ]
)
