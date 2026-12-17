// swift-tools-version: 6.0
import PackageDescription

// `Generated/` and `vendor/` are produced by build-app.sh: the UniFFI bindings
// and static library of crates/mphant-ffi, and the prebuilt libghostty.
let generated = "\(Context.packageDirectory)/Generated"

let package = Package(
    name: "Miniphant",
    platforms: [.macOS(.v14)],
    targets: [
        .executableTarget(
            name: "Miniphant",
            dependencies: [
                "MphantFFI", "GhosttyKit", "NotificationRules", "ImportRules", "DeviceRules",
                "CodeRules",
                "SessionRules", "UsageRules", "LayoutRules",
            ],
            path: "Sources/Miniphant",
            linkerSettings: [
                // What libghostty needs from the system.
                .linkedFramework("Metal"),
                .linkedFramework("MetalKit"),
                .linkedFramework("QuartzCore"),
                .linkedFramework("CoreGraphics"),
                .linkedFramework("CoreText"),
                .linkedFramework("IOKit"),
                .linkedFramework("IOSurface"),
                .linkedFramework("Carbon"),
                .linkedLibrary("z"),
                .linkedLibrary("c++"),
            ]
        ),
        // What the app notifies about and withdraws, apart from showing it,
        // so `swift test` can check it without the client core or banners.
        .target(name: "NotificationRules", path: "Sources/NotificationRules"),
        .testTarget(
            name: "NotificationRulesTests", dependencies: ["NotificationRules"],
            path: "Tests/NotificationRulesTests"),
        // Which bot an archive's import names, and the name a new bot gets
        // from its title, so `swift test` can check them.
        .target(name: "ImportRules", path: "Sources/ImportRules"),
        .testTarget(
            name: "ImportRulesTests", dependencies: ["ImportRules"],
            path: "Tests/ImportRulesTests"),
        // The devices paired with the hub on this Mac, as `mphd devices`
        // lists them, so `swift test` can check reading that list.
        .target(name: "DeviceRules", path: "Sources/DeviceRules"),
        .testTarget(
            name: "DeviceRulesTests", dependencies: ["DeviceRules"],
            path: "Tests/DeviceRulesTests"),
        // The QR code the pairing sheet shows, so `swift test` can check that
        // a scanner reads the exact pairing link back from it.
        .target(name: "CodeRules", path: "Sources/CodeRules"),
        .testTarget(
            name: "CodeRulesTests", dependencies: ["CodeRules"],
            path: "Tests/CodeRulesTests"),
        // Which folders New session offers, so `swift test` can check their
        // order.
        .target(name: "SessionRules", path: "Sources/SessionRules"),
        .testTarget(
            name: "SessionRulesTests", dependencies: ["SessionRules"],
            path: "Tests/SessionRulesTests"),
        // What is left of each engine's usage windows, in words, so `swift
        // test` can check them.
        // The widths of the window's regions and a row's age, so `swift test`
        // can check them without the window.
        .target(name: "LayoutRules", path: "Sources/LayoutRules"),
        .testTarget(
            name: "LayoutRulesTests", dependencies: ["LayoutRules"],
            path: "Tests/LayoutRulesTests"),
        .target(name: "UsageRules", path: "Sources/UsageRules"),
        .testTarget(
            name: "UsageRulesTests", dependencies: ["UsageRules"],
            path: "Tests/UsageRulesTests"),
        .target(
            name: "MphantFFI",
            dependencies: ["mphant_ffiFFI"],
            path: "Generated/MphantFFI",
            linkerSettings: [
                // An explicit directory holding only the static archive, so the
                // linker cannot pick the dylib that cargo builds next to it.
                .unsafeFlags(["-L\(generated)/lib"]),
                .linkedLibrary("mphant_ffi"),
            ]
        ),
        .systemLibrary(name: "mphant_ffiFFI", path: "Generated/mphant_ffiFFI"),
        .binaryTarget(name: "GhosttyKit", path: "vendor/GhosttyKit.xcframework"),
    ]
)
