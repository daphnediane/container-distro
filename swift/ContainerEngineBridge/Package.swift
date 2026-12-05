// swift-tools-version: 6.2
/*
 * Copyright (c) 2026 Daphne Pfister
 * SPDX-License-Identifier: BSD-2-Clause
 * See LICENSE file for full license text
 */

import PackageDescription

let package = Package(
    name: "ContainerEngineBridge",
    platforms: [.macOS("15")],
    products: [
        .library(name: "ContainerEngineBridge", type: .static, targets: ["ContainerEngineBridge"])
    ],
    dependencies: [
        .package(url: "https://github.com/apple/container.git", exact: "1.7.1"),
        .package(url: "https://github.com/Brendonovich/swift-rs", from: "1.0.9"),
        .package(url: "https://github.com/apple/swift-log.git", from: "1.10.1"),
    ],
    targets: [
        .target(
            name: "ContainerEngineBridge",
            dependencies: [
                .product(name: "ContainerAPIClient", package: "container"),
                .product(name: "ContainerResource", package: "container"),
                .product(name: "SwiftRs", package: "swift-rs"),
                .product(name: "Logging", package: "swift-log"),
            ]
        )
    ]
)
