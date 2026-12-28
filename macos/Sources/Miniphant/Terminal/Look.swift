import AppKit
import MphantFFI
import Observation
import SwiftUI

/// The look the whole window shares with its terminals, as the desk makes it of
/// the settings.
@MainActor
@Observable
final class Look {
    static let shared = Look()

    /// The ground of a window: how opaque it is, from 0 to 1, and how much the
    /// desktop behind it is blurred.
    struct Ground: Equatable {
        var opacity = 1.0
        var blur: UInt32 = 0
    }

    private(set) var theme = Theme.light
    private(set) var ground = Ground()

    /// The font terminals have by themselves, when the system has it. Known from the
    /// first terminal on that draws with it; until one is up, as it was last.
    @ObservationIgnored private(set) var terminalFont = UserDefaults.standard.string(
        forKey: fontKey)

    private static let fontKey = "terminalFont"

    /// Those the setting names.
    nonisolated static func families(_ font: String?) -> [String] {
        (font ?? "").split(separator: ",").map { $0.trimmingCharacters(in: .whitespaces) }
            .filter { !$0.isEmpty }
    }

    func show(_ look: DeskLook) {
        let next = Theme(look)
        if theme != next { theme = next }
        let ground = Ground(opacity: look.opacity, blur: look.blur)
        if self.ground != ground { self.ground = ground }
    }

    /// The font a terminal draws with that wears none of the settings' own. The
    /// one built into libghostty is not among the system's; the app's own stands
    /// in for it. Whether that is news.
    func learn(font: CTFont) -> Bool {
        let name = CTFontCopyFamilyName(font) as String
        let found = CTFontCreateWithFontDescriptor(
            CTFontDescriptorCreateWithAttributes(
                [kCTFontFamilyNameAttribute: name] as CFDictionary), 12, nil)
        let family = CTFontCopyFamilyName(found) as String == name ? name : nil
        guard family != terminalFont else { return false }
        terminalFont = family
        UserDefaults.standard.set(family, forKey: Self.fontKey)
        return true
    }
}
