// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "StudioStream",
    platforms: [.macOS(.v13)],
    products: [.library(name: "StudioStream", targets: ["StudioStream"])],
    targets: [
        .target(name: "StudioStream"),
        .testTarget(name: "StudioStreamTests", dependencies: ["StudioStream"]),
    ]
)
