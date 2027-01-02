// swift-tools-version: 6.0
import PackageDescription

// `Generated/` and `vendor/` are produced by build-app.sh: the UniFFI bindings
// and static library of crates/mphant-ffi, and the prebuilt libghostty.
let generated = "\(Context.packageDirectory)/Generated"

let package = Package(
    name: "Miniphant",
    platforms: [.macOS(.v14)],
    // The rules shared with the iOS app.
    dependencies: [.package(path: "../apple")],
    targets: [
        .executableTarget(
            name: "Miniphant",
            dependencies: [
                "MphantFFI", "GhosttyKit", "DeviceRules", "HubSession",
                .product(name: "NotificationRules", package: "apple"),
                .product(name: "CodeRules", package: "apple"),
                .product(name: "UsageRules", package: "apple"),
                .product(name: "LayoutRules", package: "apple"),
                .product(name: "ConnectionRules", package: "apple"),
                .product(name: "PageRules", package: "apple"),
            ],
            path: "Sources/Miniphant",
            // Only scripts/pictures has the app worked from outside.
            swiftSettings: Context.environment["MPHANT_PICTURES"] == nil
                ? [] : [.define("PICTURES")],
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
        .testTarget(name: "MiniphantTests", dependencies: ["Miniphant"]),
        // The hub connection shared with the iOS app. Its sources are in
        // ../apple/Sources/HubSession (linked here, as a package cannot reach
        // outside its folder); each app builds it against its own bindings.
        .target(
            name: "HubSession",
            dependencies: ["MphantFFI"], path: "Sources/HubSession"),
        // What the list of devices says, apart from the bindings, so `swift
        // test` can check it. The rules shared with the iOS app are in
        // ../apple.
        .target(name: "DeviceRules", path: "Sources/DeviceRules"),
        .testTarget(
            name: "DeviceRulesTests", dependencies: ["DeviceRules"],
            path: "Tests/DeviceRulesTests"),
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
