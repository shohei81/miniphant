import AppKit
import MphantFFI
import Observation
import SwiftUI

/// The look the whole window shares with its terminals: their colours and
/// font, and how much of the desktop their configuration lets through.
@MainActor
@Observable
final class Look {
    static let shared = Look()

    /// The same for the light and the dark appearance: they are those of the
    /// terminals now, which follow the appearance themselves if their theme
    /// does.
    private(set) var themes: Themes
    private(set) var ground = GhosttyRuntime.Ground()
    /// The colours are those of the user's own terminal theme.
    private(set) var themed = false

    @ObservationIgnored private var colors = ownColors(dark: false)
    /// The terminal's font, when the system has it. Known from the first
    /// terminal on; until one is up, as it was last.
    @ObservationIgnored private var family = UserDefaults.standard.string(forKey: fontKey)

    private static let fontKey = "terminalFont"

    private init() {
        themes = Self.themes(ownColors(dark: false), family: nil)
        read()
        NotificationCenter.default.addObserver(
            forName: GhosttyRuntime.configDidChange, object: nil, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.read() }
        }
    }

    private static func themes(_ colors: TerminalColors, family: String?) -> Themes {
        let theme = Theme(colors, mono: MonoFont(family: family))
        return Themes(light: theme, dark: theme)
    }

    private func read() {
        guard let runtime = GhosttyRuntime.shared else { return }
        colors = runtime.colors
        themes = Self.themes(colors, family: family)
        ground = runtime.ground
        themed = runtime.themed
    }

    /// The font a terminal draws with. The one built into libghostty is not
    /// among the system's; the app's own stands in for it.
    func use(font: CTFont) {
        let name = CTFontCopyFamilyName(font) as String
        let found = CTFontCreateWithFontDescriptor(
            CTFontDescriptorCreateWithAttributes(
                [kCTFontFamilyNameAttribute: name] as CFDictionary), 12, nil)
        let family = CTFontCopyFamilyName(found) as String == name ? name : nil
        guard family != self.family else { return }
        self.family = family
        UserDefaults.standard.set(family, forKey: Self.fontKey)
        themes = Self.themes(colors, family: family)
    }
}
