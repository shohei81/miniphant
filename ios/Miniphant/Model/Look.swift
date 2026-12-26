import MphantFFI
import SwiftUI

/// What the app and its terminals stand on: one of Miniphant's own grounds,
/// or a member of a theme. Every other colour is made from its terminal's, by
/// the rule all the apps share (`colorPalette`).
struct Ground: Hashable, Sendable {
    /// What the app keeps of the choice; for a theme, its name.
    let name: String
    let isDark: Bool
    let terminal: TerminalColors
    let palette: ColorPalette

    fileprivate init(_ name: String, dark: Bool, _ terminal: TerminalColors) {
        self.name = name
        isDark = dark
        self.terminal = terminal
        palette = colorPalette(colors: terminal)
    }

    /// Miniphant's own terminal theme on another ground.
    private init(own name: String, dark: Bool, background: UInt32, foreground: UInt32? = nil) {
        var colors = ownColors(dark: dark)
        colors.background = background
        if let foreground { colors.foreground = foreground }
        self.init(name, dark: dark, colors)
    }

    static let white = Ground("white", dark: false, ownColors(dark: false))
    static let paper = Ground(own: "paper", dark: false, background: 0xFAF6EE, foreground: 0x1F1B16)
    static let graphite = Ground("graphite", dark: true, ownColors(dark: true))
    static let midnight = Ground(
        own: "midnight", dark: true, background: 0x0F1424, foreground: 0xDFE5F5)
    static let black = Ground(own: "black", dark: true, background: 0x000000)

    static let light = [white, paper]
    static let dark = [graphite, midnight, black]

    var title: String {
        switch name {
        case "white": String(localized: "White")
        case "paper": String(localized: "Paper")
        case "graphite": String(localized: "Graphite")
        case "midnight": String(localized: "Midnight")
        case "black": String(localized: "Black")
        default: name
        }
    }

    /// The name and the side say all of it.
    static func == (one: Ground, other: Ground) -> Bool {
        one.name == other.name && one.isDark == other.isDark
    }

    func hash(into hasher: inout Hasher) {
        hasher.combine(name)
        hasher.combine(isDark)
    }
}

/// A theme that comes with the app, with a light and a dark member or only
/// one of them, which then counts for both.
struct ColorFamily: Hashable, Sendable {
    let name: String
    let light: Ground?
    let dark: Ground?

    static let all = themeFamilies().map { family in
        ColorFamily(
            name: family.name, light: family.light.map { Ground(family.name, dark: false, $0) },
            dark: family.dark.map { Ground(family.name, dark: true, $0) })
    }

    static func named(_ name: String) -> ColorFamily? { all.first { $0.name == name } }

    func member(dark wanted: Bool) -> Ground {
        (wanted ? dark ?? light : light ?? dark) ?? .graphite
    }
}

/// The ground for light and the one for dark.
struct Look: Hashable, Sendable {
    /// Of Miniphant's own.
    var light = Ground.white
    var dark = Ground.graphite
    /// In their place.
    var family: ColorFamily?

    func ground(_ scheme: ColorScheme) -> Ground {
        family?.member(dark: scheme == .dark) ?? (scheme == .dark ? dark : light)
    }

    /// Whether the app is light or dark; `nil` follows the phone. With a
    /// theme that has only one of them there is no choice.
    func scheme(_ choice: ThemeChoice) -> ColorScheme? {
        guard let family else { return choice.scheme }
        if family.light == nil { return .dark }
        return family.dark == nil ? .light : choice.scheme
    }
}

private struct LookKey: EnvironmentKey {
    static let defaultValue = Look()
}

extension EnvironmentValues {
    var look: Look {
        get { self[LookKey.self] }
        set { self[LookKey.self] = newValue }
    }

    var ground: Ground { look.ground(colorScheme) }
    var palette: ColorPalette { ground.palette }
}

enum ThemeChoice: String, CaseIterable {
    case system, light, dark

    var title: String {
        switch self {
        case .system: String(localized: "Automatic")
        case .light: String(localized: "Light")
        case .dark: String(localized: "Dark")
        }
    }

    fileprivate var scheme: ColorScheme? {
        switch self {
        case .system: nil
        case .light: .light
        case .dark: .dark
        }
    }
}

/// How large the app's text is beside what the phone's own setting makes of
/// it, told in points of a message.
enum TextScale {
    static let points: ClosedRange<CGFloat> = 13...22
    static let usual: CGFloat = 16
}

private struct TextScaleKey: EnvironmentKey {
    static let defaultValue: CGFloat = 1
}

extension EnvironmentValues {
    /// By how much the user made text larger or smaller here.
    var textScale: CGFloat {
        get { self[TextScaleKey.self] }
        set { self[TextScaleKey.self] = newValue }
    }

    /// How large `size` points are drawn.
    func scaled(_ size: CGFloat) -> CGFloat {
        TextRole.scaled(size, dynamicTypeSize) * textScale
    }
}
