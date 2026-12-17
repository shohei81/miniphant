// swift-tools-version: 6.0
import PackageDescription

// The rules the macOS and iOS apps share: what they decide apart from
// showing it, with nothing from AppKit, UIKit or the client core, so
// `swift test` checks them on a Mac with the Command Line Tools alone.
let rules = [
    // What the apps notify about and withdraw.
    "NotificationRules",
    // The QR code a pairing link is shown as, and read back from.
    "CodeRules",
    // Which folders New session offers, and a session's right pane.
    "SessionRules",
    // The names bots get from their titles, and from an archive's import.
    "ImportRules",
    // What is left of each engine's usage windows, in words.
    "UsageRules",
    // The widths of the Mac window's regions, and a row's age.
    "LayoutRules",
    // Hub addresses, and what a failed Check connection asks to look at.
    "ConnectionRules",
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
