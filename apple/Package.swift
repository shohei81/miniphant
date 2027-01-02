// swift-tools-version: 6.0
import PackageDescription

// The rules the macOS and iOS apps share: what they decide apart from
// showing it, with nothing from AppKit, UIKit or the client core, so
// `swift test` checks them on a Mac with the Command Line Tools alone.
//
// Sources/HubSession, the hub connection both apps share, is not a target
// here: it needs the client core's bindings, which each app generates for
// itself. macos/Package.swift (through a link) and ios/project.yml build it.
let rules = [
    // What the apps notify about and withdraw.
    "NotificationRules",
    // The QR code an invitation is shown as.
    "CodeRules",
    // What is left of each engine's usage windows, in words.
    "UsageRules",
    // The widths of the Mac window's sidebar and reading column, and a row's
    // age.
    "LayoutRules",
    // What a failed Check connection asks to look at.
    "ConnectionRules",
    // Where the web view of a page may go, and the picture of one for an agent.
    "PageRules",
]

let package = Package(
    name: "MiniphantShared",
    platforms: [.macOS(.v14), .iOS(.v17)],
    products: rules.map { .library(name: $0, targets: [$0]) },
    targets: rules.flatMap { name -> [Target] in
        [
            .target(name: name),
            .testTarget(name: "\(name)Tests", dependencies: [.target(name: name)]),
        ]
    }
)
