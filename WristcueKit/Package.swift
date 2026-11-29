// swift-tools-version:6.0
import PackageDescription

// The protocol between the watch and the PC companion: frames, pairing, session keys.
// No UI and no Bluetooth here, so it builds and tests on Linux (Docker swift:6.4-noble)
// against the same fixtures as the Rust side (fixtures/protocol/).
let package = Package(
    name: "WristcueKit",
    platforms: [.iOS(.v17), .watchOS(.v10), .macOS(.v14)],
    products: [
        .library(name: "WristcueKit", targets: ["WristcueKit"]),
    ],
    targets: [
        .target(name: "WristcueKit"),
        .testTarget(name: "WristcueKitTests", dependencies: ["WristcueKit"]),
    ],
    swiftLanguageModes: [.v5]
)
