// swift-tools-version: 6.2
import PackageDescription

let package = Package(
    name: "TestFlightUpdates",
    platforms: [.iOS(.v17), .macOS(.v14)],
    products: [.library(name: "TestFlightUpdates", targets: ["TestFlightUpdates"])],
    targets: [
        .target(name: "TestFlightUpdates"),
        .testTarget(name: "TestFlightUpdatesTests", dependencies: ["TestFlightUpdates"]),
    ]
)
