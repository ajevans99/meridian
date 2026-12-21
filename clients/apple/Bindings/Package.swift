// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "Bindings",
    platforms: [.iOS(.v17)],
    products: [
        .library(name: "MeridianClient", targets: ["MeridianClient"]),
        .library(name: "MeridianLab", targets: ["MeridianLab"]),
    ],
    targets: [
        .binaryTarget(name: "meridian_clientFFI", path: "meridian_clientFFI.xcframework"),
        .binaryTarget(name: "meridian_labFFI", path: "meridian_labFFI.xcframework"),
        .target(name: "MeridianClient", dependencies: ["meridian_clientFFI"]),
        .target(name: "MeridianLab", dependencies: ["meridian_labFFI"]),
    ]
)
