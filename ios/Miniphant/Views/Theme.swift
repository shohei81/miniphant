import MphantFFI
import SwiftUI
import UIKit

/// The tokens of docs/visual-design.md. Each takes its value from the ground
/// the user chose for light or dark (`Look`), through the palette all the
/// apps share. No colour literal is written in any view.
enum Theme {
    /// One colour of the palette, looked up where it is drawn.
    struct Token: ShapeStyle {
        fileprivate let value: @Sendable (ColorPalette) -> UInt32?

        func resolve(in environment: EnvironmentValues) -> Color {
            value(environment.palette).map { Color(uiColor: uiColor($0)) } ?? .clear
        }
    }

    /// The ground of everything, terminals too.
    static let background = Token { $0.background }
    static let ink = Token { $0.ink }
    static let secondary = Token { $0.secondary }
    static let tertiary = Token { $0.tertiary }
    /// Panels.
    static let raised = Token { $0.raised }
    /// Cards in a page: settings, machines, agents to start.
    static let card = Token { $0.card }
    static let code = Token { $0.code }
    static let fill = Token { $0.fill }
    static let fillPressed = Token { $0.pressed }
    static let line = Token { $0.line }
    /// Your message.
    static let bubble = Token { $0.bubble }
    /// The primary button, links, what is switched on.
    static let accent = Token { $0.accent }
    static let onAccent = Token { $0.onAccent }
    static let accentSoft = Token { $0.accentSoft }
    /// It waits for you.
    static let attention = Token { $0.attention }
    /// The same where it is text.
    static let attentionText = Token { $0.modeProgram }
    static let danger = Token { $0.danger }
    static let addedText = Token { $0.added }
    static let addedLine = Token { $0.addedLine }
    static let removedText = Token { $0.removed }
    static let removedLine = Token { $0.removedLine }
    /// The label on what is ink.
    static let onInk = background
    static let clear = Token { _ in nil }

    /// Over what a question or the list has come before.
    static let scrim = Color.black.opacity(0.4)

    /// Under what floats over other content.
    static func shadow(_ scheme: ColorScheme) -> Color {
        Color(white: 0, opacity: scheme == .dark ? 0.30 : 0.10)
    }

    /// The colours of drawings, each `0xRRGGBBAA`.
    static func drawing(on ground: Ground) -> RenderPalette {
        func opaque(_ color: UInt32) -> UInt32 { color << 8 | 0xFF }
        let (palette, ansi) = (ground.palette, ground.terminal.ansi)
        return RenderPalette(
            fg: opaque(palette.ink), muted: opaque(palette.secondary), border: opaque(palette.line),
            surface: opaque(palette.code), accent: opaque(palette.accent),
            success: opaque(palette.added), warning: opaque(palette.attention),
            error: opaque(palette.danger),
            // The terminal theme's blue, yellow, green, magenta, cyan and red.
            series: [ansi[4], ansi[3], ansi[2], ansi[5], ansi[6], ansi[1]].map(opaque))
    }
}

/// The colour `0xRRGGBB`, as terminals and the palette name them.
func uiColor(_ hex: UInt32) -> UIColor {
    UIColor(
        red: CGFloat((hex >> 16) & 0xFF) / 255, green: CGFloat((hex >> 8) & 0xFF) / 255,
        blue: CGFloat(hex & 0xFF) / 255, alpha: 1)
}

extension Color {
    /// For the few places that take no token, such as marked-up text.
    init(hex: UInt32) { self.init(uiColor: uiColor(hex)) }
}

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
}

enum Radius {
    /// Keys, inline code.
    static let small: CGFloat = 4
    /// Rows, keys of the row, code blocks.
    static let control: CGFloat = 8
    /// Buttons, fields, segments, the tile an agent's mark is on.
    static let field: CGFloat = 12
    /// Panels, cards, your message.
    static let panel: CGFloat = 16
}

enum Size {
    static let row: CGFloat = 52
    static let button: CGFloat = 48
    static let smallButton: CGFloat = 36
    static let field: CGFloat = 44
    /// A session in the list.
    static let session: CGFloat = 60
    static let key: CGFloat = 40
    /// A step in its line; close to each other, as they are read, not aimed at.
    static let step: CGFloat = 36
    static let iconButton: CGFloat = 44
    static let tab: CGFloat = 36
    static let send: CGFloat = 36
    static let control: CGFloat = 32
    static let tile: CGFloat = 40
    static let dot: CGFloat = 8
    static let slot: CGFloat = 28
    static var hairline: CGFloat { 1 / max(UITraitCollection.current.displayScale, 1) }
    /// What your message leaves free at the left at least.
    static let bubbleIndent: CGFloat = 56
    /// How wide things get in a wide window: a conversation, cards and forms,
    /// and the one column there is without a machine.
    static let conversation: CGFloat = 700
    static let form: CGFloat = 640
    static let alone: CGFloat = 480
}

/// The sizes text has. All of them grow with the text size of the phone, or
/// the one chosen in Settings.
enum TextRole {
    /// Messages, row names, settings rows.
    case content
    case contentStrong
    /// Buttons.
    case button
    /// What explains a question; steps.
    case detail
    /// Controls, buttons, steps.
    case control
    case controlStrong
    /// Second lines, captions, ages, section headers.
    case caption
    case captionStrong
    /// The title of a page.
    case title
    /// The one sentence of an empty page.
    case headline
    case code
    /// A command or a path among words.
    case mono

    /// What stands between two lines, for lines as tall as the design has them.
    private var leading: CGFloat {
        switch self {
        case .content, .contentStrong: 4
        case .detail, .mono, .code: 3
        case .control, .caption: 2.5
        default: 0
        }
    }

    private var look: (size: CGFloat, weight: Font.Weight, design: Font.Design) {
        switch self {
        case .content: (16, .regular, .default)
        case .contentStrong: (16, .semibold, .default)
        case .button: (16, .medium, .default)
        case .detail: (15, .regular, .default)
        case .control: (14, .regular, .default)
        case .controlStrong: (14, .medium, .default)
        case .caption: (13, .regular, .default)
        case .captionStrong: (13, .semibold, .default)
        case .title: (17, .semibold, .default)
        case .headline: (20, .semibold, .default)
        case .code: (12, .regular, .monospaced)
        case .mono: (13, .regular, .monospaced)
        }
    }

    func font(_ environment: EnvironmentValues) -> Font {
        .system(size: environment.scaled(look.size), weight: look.weight, design: look.design)
    }

    /// A line of it with the room to the next.
    func height(_ type: DynamicTypeSize) -> CGFloat {
        UIFont.systemFont(ofSize: Self.scaled(look.size, type)).lineHeight
            + Self.scaled(leading, type)
    }

    func lineSpacing(_ environment: EnvironmentValues) -> CGFloat { environment.scaled(leading) }

    /// `size` points as they are at the text size `type`.
    static func scaled(_ size: CGFloat, _ type: DynamicTypeSize) -> CGFloat {
        guard type != .large else { return size }
        return UIFontMetrics(forTextStyle: .body).scaledValue(
            for: size,
            compatibleWith: UITraitCollection(
                preferredContentSizeCategory: UIContentSizeCategory(type)))
    }
}

private struct TextRoleModifier: ViewModifier {
    let role: TextRole
    @Environment(\.self) private var environment

    func body(content: Content) -> some View {
        content.font(role.font(environment)).lineSpacing(role.lineSpacing(environment))
    }
}

extension View {
    func type(_ role: TextRole) -> some View { modifier(TextRoleModifier(role: role)) }
}
