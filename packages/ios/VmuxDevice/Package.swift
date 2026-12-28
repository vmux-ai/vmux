// swift-tools-version: 5.9

import PackageDescription

let package = Package(
    name: "VmuxDevice",
    platforms: [
        .iOS(.v15),
        .macOS(.v13),
    ],
    products: [
        .library(
            name: "VmuxDevice",
            targets: ["VmuxDevice"]
        ),
    ],
    targets: [
        .target(
            name: "VmuxDevice"
        ),
        .testTarget(
            name: "VmuxDeviceTests",
            dependencies: ["VmuxDevice"]
        ),
    ]
)
