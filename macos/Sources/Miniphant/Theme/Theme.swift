import AppKit
import SwiftUI

/// Black on white, or white on black. Every fill and line is the ink at a
/// low opacity. Two colours exist and both are signals: attention (it waits
/// for you) and danger (it failed, or it ends something). No other colour
/// is defined anywhere else in the app.
struct Theme: Equatable, Sendable {
    let isDark: Bool
    /// Every surface: window, sidebar, sheets, bars.
    let background: Color
    /// Text, icons, the primary button, a switch that is on.
    let ink: Color
    /// Second lines, labels, tool steps, unselected tabs.
    let secondary: Color
    /// Placeholders.
    let tertiary: Color
    /// The selected row and tab, your message, default buttons, wells.
    let fill: Color
    /// Hover and pressed of the above; the track of a switch that is off.
    let fillPressed: Color
    /// Card and field outlines, dividers.
    let line: Color
    /// It waits for you. Only ever a dot.
    let attention: Color
    /// It failed, or it ends something.
    let danger: Color
    /// The label of a danger button.
    let onDanger: Color
    /// The knob of a switch that is off.
    let knob: Color

    static let light = Theme(
        isDark: false, background: rgb(0xFFFFFF), ink: 0x0D0D0D, secondary: 0.56, tertiary: 0.36,
        fill: 0.05, fillPressed: 0.09, line: 0.10, attention: rgb(0xFF9500), danger: rgb(0xFF3B30))

    static let dark = Theme(
        isDark: true, background: rgb(0x000000), ink: 0xF5F5F5, secondary: 0.60, tertiary: 0.40,
        fill: 0.09, fillPressed: 0.15, line: 0.15, attention: rgb(0xFF9F0A), danger: rgb(0xFF453A))

    /// Everything but the background and the two signals is `ink` at an opacity.
    private init(
        isDark: Bool, background: Color, ink: UInt32, secondary: Double, tertiary: Double,
        fill: Double, fillPressed: Double, line: Double, attention: Color, danger: Color
    ) {
        let ink = Self.rgb(ink)
        self.isDark = isDark
        self.background = background
        self.ink = ink
        self.secondary = ink.opacity(secondary)
        self.tertiary = ink.opacity(tertiary)
        self.fill = ink.opacity(fill)
        self.fillPressed = ink.opacity(fillPressed)
        self.line = ink.opacity(line)
        self.attention = attention
        self.danger = danger
        onDanger = Self.rgb(0xFFFFFF)
        knob = Self.rgb(0xFFFFFF)
    }

    private static func rgb(_ hex: UInt32) -> Color {
        Color(
            .sRGB, red: Double((hex >> 16) & 0xff) / 255, green: Double((hex >> 8) & 0xff) / 255,
            blue: Double(hex & 0xff) / 255)
    }
}

/// Which theme the app wears: the system's, or one chosen in Settings.
enum ThemeChoice: String, CaseIterable, Identifiable {
    case system, light, dark

    var id: String { rawValue }

    var label: String {
        switch self {
        case .system: "Follow system"
        case .light: "Light"
        case .dark: "Dark"
        }
    }

    private static let key = "theme"

    /// The stored choice; the system's appearance until one is made.
    static var stored: ThemeChoice {
        UserDefaults.standard.string(forKey: key).flatMap(ThemeChoice.init) ?? .system
    }

    /// Remembers the choice and gives the whole app its appearance, so the
    /// platform's own menus, sheets and text selection follow.
    @MainActor
    func apply() {
        UserDefaults.standard.set(rawValue, forKey: Self.key)
        // Through `shared`: the choice is first applied while the app starts,
        // before `NSApp` is set.
        NSApplication.shared.appearance =
            switch self {
            case .system: nil
            case .light: NSAppearance(named: .aqua)
            case .dark: NSAppearance(named: .darkAqua)
            }
    }
}

private struct ThemeKey: EnvironmentKey {
    static let defaultValue = Theme.light
}

extension EnvironmentValues {
    /// The theme every view draws with.
    var theme: Theme {
        get { self[ThemeKey.self] }
        set { self[ThemeKey.self] = newValue }
    }
}

/// Gives its content the theme of the appearance it is shown in. The window
/// has one at its root; so does every sheet, which is a window of its own.
struct Themed<Content: View>: View {
    @ViewBuilder let content: Content
    @Environment(\.colorScheme) private var colorScheme

    var body: some View {
        let theme = colorScheme == .dark ? Theme.dark : Theme.light
        content
            .environment(\.theme, theme)
            .foregroundStyle(theme.ink)
            .tint(theme.ink)
    }
}

/// The only distances between things.
enum Space {
    static let x2: CGFloat = 2
    static let x4: CGFloat = 4
    static let x6: CGFloat = 6
    static let x8: CGFloat = 8
    static let x10: CGFloat = 10
    static let x12: CGFloat = 12
    static let x14: CGFloat = 14
    static let x16: CGFloat = 16
    static let x20: CGFloat = 20
    static let x24: CGFloat = 24
    static let x48: CGFloat = 48
}

/// How strongly a thing is drawn when it is not at full strength.
enum Strength {
    /// Disabled, or on a machine that cannot be reached. Never another colour.
    static let dimmed: Double = 0.5
    /// A primary or danger button while it is held down.
    static let pressed: Double = 0.8
}

enum Radius {
    /// Fields and selects.
    static let field: CGFloat = 8
    /// Rows and wells.
    static let row: CGFloat = 10
    /// Cards and settings groups.
    static let card: CGFloat = 14
    /// Your message.
    static let bubble: CGFloat = 18
}

/// The fixed sizes of the pieces and the regions of the window.
enum Size {
    static let line: CGFloat = 1
    /// How wide the line between two panes is to grab.
    static let dividerGrip: CGFloat = 8
    /// The strip at the top of the sidebar and of a pane.
    static let header: CGFloat = 52
    static let sidebar: CGFloat = 260
    /// Above and below the two lines of a row, as the mockups have it.
    static let rowInset: CGFloat = 7
    /// The conversation, and the inbox's cards.
    static let column: CGFloat = 680
    static let settingsList: CGFloat = 200
    static let settingsColumn: CGFloat = 720
    static let settingsRow: CGFloat = 52
    static let button: CGFloat = 30
    /// A button inside a settings row.
    static let smallButton: CGFloat = 28
    static let iconButton: CGFloat = 30
    /// What the window's three buttons take of a strip they sit over.
    static let windowButtons: CGFloat = 84
    /// Under the composer, as the mockups have it.
    static let dockInset: CGFloat = 18
    static let icon: CGFloat = 14
    static let tab: CGFloat = 28
    static let field: CGFloat = 30
    static let select: CGFloat = 28
    static let composer: CGFloat = 44
    /// The round button inside the composer, and the buttons of a call.
    static let send: CGFloat = 32
    static let mark: CGFloat = 8
    static let spinner: CGFloat = 13
    static let spinnerStroke: CGFloat = 1.5
    static let switchWidth: CGFloat = 36
    static let switchHeight: CGFloat = 22
    static let levelBar: CGFloat = 2.5
    static let levelHeight: CGFloat = 18
    /// How much of the column your message may take.
    static let bubbleShare: CGFloat = 0.78
    static let sheet: CGFloat = 440
    static let wideSheet: CGFloat = 520
    static let dialog: CGFloat = 380
    static let editor: CGFloat = 120
    /// A notes file being read or edited.
    static let notes: CGFloat = 320
    /// What the platform's text editor keeps free at each side of its text.
    static let editorInset: CGFloat = 5
    /// A field inside a settings row.
    static let settingsField: CGFloat = 260
    /// A field that holds a small number.
    static let numberField: CGFloat = 64
    /// The words typed into a search field.
    static let searchText: CGFloat = 180
    /// How tall the fields of a sheet grow before they scroll.
    static let sheetFields: CGFloat = 600
    /// A QR code, large enough for a phone held at arm's length.
    static let code: CGFloat = 220
    static let window = CGSize(width: 1180, height: 760)
    static let minWindow = CGSize(width: 760, height: 480)
}

/// The text levels. Hierarchy comes from weight and from the text colour,
/// not from size: there are few sizes, and each has one line height.
enum TextStyle {
    /// Labels, rows of settings, buttons.
    case body
    /// The name in a row.
    case name
    /// Second lines, and labels above fields.
    case detail
    /// The label above a group of rows.
    case label
    /// The line under a card's title.
    case cardDetail
    /// The conversation.
    case chat
    /// A tool step.
    case step
    /// The name in a pane's header.
    case header
    /// The title of a settings page.
    case title
    /// Code, JSON, commands and terminal text.
    case mono

    var size: CGFloat {
        switch self {
        case .body, .step: 13
        case .name: 13.5
        case .detail, .label, .cardDetail, .mono: 12
        case .chat, .header: 14
        case .title: 20
        }
    }

    var lineHeight: CGFloat {
        switch self {
        case .body, .name, .header, .label: 18
        case .detail: 16
        case .cardDetail: 17
        case .chat: 22
        case .step: 20
        case .title: 26
        case .mono: 19
        }
    }

    func font(_ weight: Font.Weight = .regular) -> Font {
        .system(size: size, weight: weight, design: self == .mono ? .monospaced : .default)
    }

    /// What the line height adds to the font's own, shared out between lines
    /// and, half each, above the first and below the last.
    @MainActor var leading: CGFloat {
        if let known = Self.leadings[self] { return known }
        let font =
            self == .mono
            ? NSFont.monospacedSystemFont(ofSize: size, weight: .regular)
            : NSFont.systemFont(ofSize: size)
        let leading = max(0, lineHeight - NSLayoutManager().defaultLineHeight(for: font))
        Self.leadings[self] = leading
        return leading
    }

    @MainActor private static var leadings: [TextStyle: CGFloat] = [:]
}

extension View {
    /// Sets text in one of the app's levels, with its line height.
    @MainActor
    func text(_ style: TextStyle, _ weight: Font.Weight = .regular) -> some View {
        font(style.font(weight))
            .lineSpacing(style.leading)
            .padding(.vertical, style.leading / 2)
    }
}
