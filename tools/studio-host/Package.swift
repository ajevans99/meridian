// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "StudioHost",
    platforms: [.macOS(.v13)],
    products: [.executable(name: "studio-host", targets: ["StudioHost"])],
    targets: [
        .executableTarget(name: "StudioHost"),
        .testTarget(name: "StudioHostTests", dependencies: ["StudioHost"]),
    ]
)
