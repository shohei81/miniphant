import MphantFFI
import SwiftUI

/// What the app and its terminals stand on. Every other colour is made from
/// it, by the rule all the apps share (`colorPalette`).
enum Ground: String, CaseIterable, Sendable {
    case white, paper
    case graphite, midnight, black

    static let light: [Ground] = [.white, .paper]
    static let dark: [Ground] = [.graphite, .midnight, .black]

    var isDark: Bool { Self.dark.contains(self) }

    var title: String {
        switch self {
        case .white: String(localized: "White")
        case .paper: String(localized: "Paper")
        case .graphite: String(localized: "Graphite")
        case .midnight: String(localized: "Midnight")
        case .black: String(localized: "Black")
        }
    }

    /// Miniphant's own terminal theme on this ground.
    var terminal: TerminalColors {
        var colors = ownColors(dark: isDark)
        switch self {
        case .white, .graphite: break
        case .paper: (colors.background, colors.foreground) = (0xFAF6EE, 0x1F1B16)
        case .midnight: (colors.background, colors.foreground) = (0x0F1424, 0xDFE5F5)
        case .black: colors.background = 0x000000
        }
        return colors
    }

    var palette: ColorPalette { Self.palettes[self]! }

    private static let palettes = Dictionary(
        uniqueKeysWithValues: allCases.map { ($0, colorPalette(colors: $0.terminal)) })
}

/// The ground for light and the one for dark.
struct Look: Hashable, Sendable {
    var light = Ground.white
    var dark = Ground.graphite

    func ground(_ scheme: ColorScheme) -> Ground { scheme == .dark ? dark : light }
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

    var scheme: ColorScheme? {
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
