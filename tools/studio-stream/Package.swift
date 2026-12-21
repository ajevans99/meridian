// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "StudioStream",
    platforms: [.macOS(.v13)],
    products: [.library(name: "StudioStream", targets: ["StudioStream"])],
    targets: [
        .target(name: "StudioStream"),
        .executableTarget(name: "CaptureBridge", dependencies: ["StudioStream"]),
        .executableTarget(name: "StudioMenu"),
        .testTarget(name: "StudioStreamTests", dependencies: ["StudioStream"]),
    ]
)
