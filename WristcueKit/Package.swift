// swift-tools-version:6.0
import PackageDescription

// The protocol between the watch and the PC companion: frames, fragmentation, pairing and
// session crypto. No UI and no Bluetooth here, so it builds and tests on Linux (Docker
// swift:6.4-noble) against the same fixtures as the Rust side (fixtures/protocol/).
//
// Crypto comes from CryptoKit on Apple platforms and from swift-crypto (the same API) on
// Linux, where CryptoKit does not exist; the app itself never links swift-crypto.
let package = Package(
    name: "WristcueKit",
    platforms: [.iOS(.v17), .watchOS(.v10), .macOS(.v14)],
    products: [
        .library(name: "WristcueKit", targets: ["WristcueKit"]),
    ],
    dependencies: [
        .package(url: "https://github.com/apple/swift-crypto.git", "3.0.0"..<"6.0.0"),
    ],
    targets: [
        .target(
            name: "WristcueKit",
            dependencies: [
                .product(name: "Crypto", package: "swift-crypto", condition: .when(platforms: [.linux])),
            ]
        ),
        .testTarget(name: "WristcueKitTests", dependencies: ["WristcueKit"]),
    ],
    swiftLanguageModes: [.v5]
)
