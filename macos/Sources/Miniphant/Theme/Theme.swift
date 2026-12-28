import AppKit
import MphantFFI
import SwiftUI

/// The colours of the whole window, made from those of its terminals, so that
/// sidebar, conversation and terminals are one: the user's terminal theme, or
/// Miniphant's own. No other colour is defined anywhere else in the app.
struct Theme: Hashable, Sendable {
    let isDark: Bool
    /// The one ground: sidebar, windows, terminals, bars. The window paints
    /// it; what stands on it does not.
    let background: Color
    /// Text, icons, a switch that is on.
    let ink: Color
    /// Second lines, labels, tool steps.
    let secondary: Color
    /// Placeholders, ages, line numbers.
    let tertiary: Color
    /// Panels: the composer, the picker, sheets.
    let raised: Color
    /// Groups on the ground: settings, notices.
    let card: Color
    /// Your message.
    let bubble: Color
    /// The well that code sits in.
    let code: Color
    /// The chosen row, default buttons, key caps.
    let fill: Color
    /// Hover and pressed of the above; a switch that is off.
    let pressed: Color
    /// Hairlines between regions and around panels.
    let line: Color
    let accent: Color
    /// The label on an accent.
    let onAccent: Color
    /// Selected text.
    let accentSoft: Color
    /// It waits for you. Only ever a dot.
    let attention: Color
    /// It failed, or it ends something.
    let danger: Color
    /// In the diff view only: the sign and the line of what was added and
    /// removed.
    let added: Color
    let addedLine: Color
    let removed: Color
    let removedLine: Color
    /// Further hues of the terminal, for charts alone.
    let magenta: Color
    let cyan: Color
    /// The mode in the status line.
    let modeNormal: Mode
    let modeInsert: Mode
    let modeVisual: Mode
    let modeProgram: Mode

    /// A ground, and the words on it.
    struct Mode: Hashable, Sendable {
        let ground: Color
        let ink: Color

        fileprivate init(_ ground: UInt32, _ ink: UInt32) {
            self.ground = Color(rgb: ground)
            self.ink = Color(rgb: ink)
        }
    }
    /// The terminals' font, for code, texts and keys.
    let mono: MonoFont

    /// The label of a danger button.
    var onDanger: Color { isDark ? background : raised }

    static let light = Theme(ownColors(dark: false))
    static let dark = Theme(ownColors(dark: true))

    /// From the colours of a terminal, whose `ansi` are all 16.
    init(_ colors: TerminalColors) {
        self.init(colors, colorPalette(colors: colors), mono: MonoFont())
    }

    init(_ look: DeskLook) {
        self.init(look.colors, look.palette, mono: MonoFont(families: Look.families(look.font)))
    }

    private init(_ colors: TerminalColors, _ palette: ColorPalette, mono: MonoFont) {
        magenta = Color(rgb: palette.magenta)
        cyan = Color(rgb: colors.ansi[6])
        isDark = palette.dark
        background = Color(rgb: palette.background)
        ink = Color(rgb: palette.ink)
        secondary = Color(rgb: palette.secondary)
        tertiary = Color(rgb: palette.tertiary)
        raised = Color(rgb: palette.raised)
        card = Color(rgb: palette.card)
        bubble = Color(rgb: palette.bubble)
        code = Color(rgb: palette.code)
        fill = Color(rgb: palette.fill)
        pressed = Color(rgb: palette.pressed)
        line = Color(rgb: palette.line)
        accent = Color(rgb: palette.accent)
        onAccent = Color(rgb: palette.onAccent)
        accentSoft = Color(rgb: palette.accentSoft)
        attention = Color(rgb: palette.attention)
        danger = Color(rgb: palette.danger)
        added = Color(rgb: palette.added)
        addedLine = Color(rgb: palette.addedLine)
        removed = Color(rgb: palette.removed)
        removedLine = Color(rgb: palette.removedLine)
        modeNormal = Mode(palette.modeNormal, palette.onModeNormal)
        modeInsert = Mode(palette.modeInsert, palette.onModeInsert)
        modeVisual = Mode(palette.modeVisual, palette.onModeVisual)
        modeProgram = Mode(palette.modeProgram, palette.onModeProgram)
        self.mono = mono
    }
}

extension Color {
    /// `0xRRGGBB`, as the desk writes colours.
    init(rgb: UInt32) {
        self.init(
            .sRGB, red: Double(rgb >> 16 & 0xFF) / 255, green: Double(rgb >> 8 & 0xFF) / 255,
            blue: Double(rgb & 0xFF) / 255)
    }
}

/// The font of everything monospaced: the one of the terminals.
struct MonoFont: Hashable, Sendable {
    /// A family; the system's own when nil.
    var family: String?
    var size: CGFloat = 12

    init(family: String? = nil, size: CGFloat = 12) {
        self.family = family
        self.size = size
    }

    /// The first of them that the system has.
    init(families: [String]) {
        let has = { (family: String) in
            NSFont(descriptor: .init(fontAttributes: [.family: family]), size: 12)?.familyName
                == family
        }
        self.init(family: families.count > 1 ? families.first(where: has) : families.first)
    }

    /// The same font at another size, for key caps and code between words.
    func sized(_ size: CGFloat) -> MonoFont { MonoFont(family: family, size: size) }

    func font(_ weight: NSFont.Weight = .regular) -> NSFont {
        if let family {
            let descriptor = NSFontDescriptor(fontAttributes: [
                .family: family, .traits: [NSFontDescriptor.TraitKey.weight: weight],
            ])
            if let font = NSFont(descriptor: descriptor, size: size), font.familyName == family {
                return font
            }
        }
        return .monospacedSystemFont(ofSize: size, weight: weight)
    }

    /// 20 for a font of 12.
    var lineHeight: CGFloat {
        let font = font()
        return max(size + 8, ceil(font.ascender - font.descender))
    }
}

/// Whether the app is light or dark, by the names the configuration file has.
enum ThemeChoice: String, CaseIterable, Identifiable {
    case system, light, dark

    var id: String { rawValue }

    func label(in lang: AppLanguage.ResolvedLanguage) -> String {
        switch self {
        case .system: lang.t("Automatic", "自動")
        case .light: lang.t("Light", "ライト")
        case .dark: lang.t("Dark", "ダーク")
        }
    }

    /// Gives the whole app its appearance, so the platform's own menus,
    /// sheets and text selection follow.
    @MainActor
    func apply() {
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

/// Gives its content the theme of the app. The window has one at its root; so
/// does every sheet, which is a window of its own.
struct Themed<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        let theme = Look.shared.theme
        content
            .environment(\.theme, theme)
            // A terminal theme may be dark on a light system.
            .environment(\.colorScheme, theme.isDark ? .dark : .light)
            .foregroundStyle(theme.ink)
            .tint(theme.accent)
    }
}

// MARK: - Panels

extension View {
    /// The one look of what lies on the ground: composer, question, picker,
    /// offers, hints, popup. `floats` when it covers something: only then has
    /// it a shadow. A panel that holds a terminal has the terminal's `ground`.
    func panel(floats: Bool = false, ground: Color? = nil) -> some View {
        modifier(Panel(floats: floats, ground: ground))
    }

    /// The look of a row in a panel or the sidebar, whose height it has.
    /// `selected` also under the pointer; `chosen` where the keyboard stands.
    func rowFace(selected: Bool = false, chosen: Bool = false) -> some View {
        modifier(RowFace(selected: selected, chosen: chosen))
    }

    /// The one frame that says which part of a window has the keyboard.
    func holdsKeyboard(_ holds: Bool, radius: CGFloat) -> some View {
        modifier(KeyboardFrame(holds: holds, radius: radius))
    }

    /// Text in the terminals' font.
    func mono(_ weight: NSFont.Weight = .regular, size: CGFloat? = nil) -> some View {
        modifier(MonoText(weight: weight, size: size))
    }
}

private struct Panel: ViewModifier {
    let floats: Bool
    let ground: Color?
    @Environment(\.theme) private var theme

    func body(content: Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: Radius.panel)
        content
            .clipShape(shape)
            .background {
                shape.fill(ground ?? theme.raised)
                    .shadow(
                        color: .black.opacity(floats ? (theme.isDark ? 0.45 : 0.16) : 0),
                        radius: floats ? 20 : 0, y: floats ? 8 : 0)
            }
            .overlay(shape.strokeBorder(theme.line, lineWidth: Size.line))
    }
}

private struct KeyboardFrame: ViewModifier {
    let holds: Bool
    let radius: CGFloat
    @Environment(\.theme) private var theme

    func body(content: Content) -> some View {
        content.overlay {
            if holds {
                RoundedRectangle(cornerRadius: radius)
                    .strokeBorder(theme.accent)
                    .allowsHitTesting(false)
            }
        }
    }
}

private struct RowFace: ViewModifier {
    let selected: Bool
    let chosen: Bool
    @Environment(\.theme) private var theme

    func body(content: Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: Radius.row)
        content
            .padding(.horizontal, Space.x10)
            .frame(minHeight: Size.row)
            .background(chosen ? theme.pressed : selected ? theme.fill : .clear, in: shape)
            .contentShape(shape)
    }
}

private struct MonoText: ViewModifier {
    let weight: NSFont.Weight
    let size: CGFloat?
    @Environment(\.theme) private var theme

    func body(content: Content) -> some View {
        let mono = size.map(theme.mono.sized) ?? theme.mono
        let font = mono.font(weight)
        let leading = max(0, mono.lineHeight - ceil(font.ascender - font.descender))
        content
            .font(Font(font))
            .lineSpacing(leading)
            .padding(.vertical, leading / 2)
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
    static let x18: CGFloat = 18
    static let x20: CGFloat = 20
    static let x24: CGFloat = 24
    static let x48: CGFloat = 48
}

/// How strongly a thing is drawn when it is not at full strength.
enum Strength {
    /// Disabled, or on a machine that cannot be reached. Never another colour.
    static let dimmed: Double = 0.5
    /// Numbers that may be others by now.
    static let old: Double = 0.55
    /// A primary or danger button while it is held down.
    static let pressed: Double = 0.8
    /// The black over the window behind a sheet, in light and in dark.
    static let scrim: Double = 0.25
    static let scrimDark: Double = 0.5
}

enum Radius {
    /// Under 20 tall: inline code, key caps.
    static let small: CGFloat = 4
    /// Rows, tabs, buttons, fields, wells of code.
    static let row: CGFloat = 8
    /// What stands in a card: the row the keyboard is on, a theme's tile.
    static let field: CGFloat = 12
    /// Panels, cards, sheets, your message.
    static let panel: CGFloat = 16
}

/// The fixed sizes of the pieces and the regions of the window.
enum Size {
    /// A hairline: one device pixel.
    @MainActor static var line: CGFloat { 1 / (NSScreen.main?.backingScaleFactor ?? 2) }
    /// The outline of a card that must hold up next to a fill.
    static let cardLine: CGFloat = 1
    /// How wide the line between two panes is to grab.
    static let dividerGrip: CGFloat = 8
    /// A row of the sidebar's lists, and the trailing slot of its mark or age.
    static let row: CGFloat = 32
    static let rowSlot: CGFloat = 28
    /// The line a picker's query is typed in.
    static let query: CGFloat = 40
    static let settingsList: CGFloat = 208
    static let settingsRow: CGFloat = 56
    static let settingsSheet = CGSize(width: 840, height: 660)
    /// The ground with its letters on a theme tile.
    static let themeTile: CGFloat = 64
    static let button: CGFloat = 32
    static let iconButton: CGFloat = 28
    /// An icon in a row or a line of text, and in the slot of a list that
    /// keeps the names beside it on one rail.
    static let icon: CGFloat = 16
    /// An icon in the quiet lines of 12: status line, heads, usage.
    static let smallIcon: CGFloat = 14
    static let iconSlot: CGFloat = 20
    /// An icon in the composer and in headers.
    static let largeIcon: CGFloat = 18
    static let tab: CGFloat = 28
    static let field: CGFloat = 30
    static let mark: CGFloat = 8
    static let spinner: CGFloat = 13
    static let spinnerStroke: CGFloat = 1.5
    static let switchWidth: CGFloat = 38
    static let switchHeight: CGFloat = 22
    /// How much of the column your message may take.
    static let bubbleShare: CGFloat = 0.78
    static let sheet: CGFloat = 440
    static let dialog: CGFloat = 380
    /// How tall the fields of a sheet grow before they scroll: as tall as the
    /// screen leaves room for, beside the sheet's title, buttons and the
    /// window's title bar, and never less than every screen has.
    @MainActor static var sheetFields: CGFloat {
        let screen = NSScreen.main?.visibleFrame.height ?? 0
        return max(600, screen - 240)
    }
    /// The sheet with the code, the same in each of its states.
    static let inviteSheet = CGSize(width: 440, height: 642)
    /// The white tile of its code, enough for a phone held at arm's length, and
    /// what the sheet has beside that.
    static let codeTile: CGFloat = 270
    static var besideCode: CGFloat { inviteSheet.height - codeTile }
    /// The card of a machine that wants in.
    static let requestCard: CGFloat = 420
    static let badge: CGFloat = 56
    /// The strip at the top left by which the window is moved, with the
    /// window's own buttons in its middle, and what the system's title bar
    /// takes of it.
    static let strip: CGFloat = 44
    static let titleBar: CGFloat = 28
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
    /// The conversation.
    case chat
    /// A tool step.
    case step
    /// The name in a pane's header.
    case header
    /// The title of a settings page.
    case title

    var size: CGFloat {
        switch self {
        case .body, .step: 13
        case .detail, .label: 12
        case .name, .chat, .header: 14
        case .title: 18
        }
    }

    var lineHeight: CGFloat {
        switch self {
        case .body, .step, .header: 20
        case .detail, .label: 16
        case .name, .chat: 22
        case .title: 24
        }
    }

    func font(_ weight: Font.Weight = .regular) -> Font {
        .system(size: size, weight: weight)
    }

    /// What the line height adds to the font's own, shared out between lines
    /// and, half each, above the first and below the last.
    @MainActor var leading: CGFloat {
        if let known = Self.leadings[self] { return known }
        let leading = max(
            0, lineHeight - NSLayoutManager().defaultLineHeight(for: .systemFont(ofSize: size)))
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
