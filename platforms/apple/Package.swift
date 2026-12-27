// swift-tools-version: 5.9
// NEXARY Apple AOT SwiftPM Bridge (NX-019, NX-020, ADR-006: strictly AOT, zero JIT)
import PackageDescription

let package = Package(
    name: "NexaryKit",
    platforms: [
        .macOS(.v13),
        .iOS(.v16)
    ],
    products: [
        .library(name: "NexaryKit", targets: ["NexaryKit"])
    ],
    targets: [
        .systemLibrary(
            name: "CNexaryAbi",
            path: "Sources/CNexaryAbi"
        ),
        .target(
            name: "NexaryKit",
            dependencies: ["CNexaryAbi"],
            path: "Sources/NexaryKit"
        )
    ]
)
