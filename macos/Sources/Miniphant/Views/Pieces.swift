import AppKit
import CodeRules
import LayoutRules
import SwiftUI

// The pieces every screen is built from. Each has one implementation here,
// so a row, a card or a button is the same thing wherever it appears, and no
// screen holds a colour, a size or a distance of its own.

// MARK: - Marks

/// What a row has to say about its item. The default state has no mark.
enum Mark: Equatable {
    case none
    /// It is doing something now.
    case working
    /// It waits for you.
    case attention
    /// It finished and was not looked at yet.
    case unseen

    /// The mark in words, for VoiceOver.
    var label: String {
        switch self {
        case .none: ""
        case .working: "working"
        case .attention: "waits for you"
        case .unseen: "finished"
        }
    }
}

/// A mark in the slot reserved for it: the slot keeps its size whatever it
/// holds, so a change of state never moves what is beside it.
struct MarkView: View {
    let mark: Mark
    @Environment(\.theme) private var theme

    var body: some View {
        Group {
            switch mark {
            case .none: Color.clear
            case .working: Spinner()
            case .attention: dot(theme.attention)
            case .unseen: dot(theme.ink)
            }
        }
        .frame(width: Size.spinner, height: Size.spinner)
        .accessibilityHidden(mark == .none)
        .accessibilityLabel(mark.label)
    }

    private func dot(_ color: Color) -> some View {
        Circle().fill(color).frame(width: Size.mark, height: Size.mark)
    }
}

/// The attention dot by itself, beside a tab's title.
struct AttentionDot: View {
    @Environment(\.theme) private var theme

    var body: some View {
        Circle()
            .fill(theme.attention)
            .frame(width: Size.mark, height: Size.mark)
            .accessibilityLabel(Mark.attention.label)
    }
}

/// A small turning ring: something is under way. Motion is the signal, so it
/// has no colour. Turned by a layer animation, which costs nothing while it runs.
struct Spinner: NSViewRepresentable {
    @Environment(\.theme) private var theme

    func makeNSView(context: Context) -> SpinnerLayerView {
        SpinnerLayerView()
    }

    func updateNSView(_ view: SpinnerLayerView, context: Context) {
        view.setColors(track: NSColor(theme.fillPressed), arc: NSColor(theme.secondary))
    }

    func sizeThatFits(
        _ proposal: ProposedViewSize, nsView: SpinnerLayerView, context: Context
    ) -> CGSize? {
        CGSize(width: Size.spinner, height: Size.spinner)
    }
}

final class SpinnerLayerView: NSView {
    private let track = CAShapeLayer()
    private let arc = CAShapeLayer()

    init() {
        super.init(frame: NSRect(x: 0, y: 0, width: Size.spinner, height: Size.spinner))
        wantsLayer = true
        let bounds = CGRect(x: 0, y: 0, width: Size.spinner, height: Size.spinner)
        let ring = bounds.insetBy(dx: Size.spinnerStroke / 2, dy: Size.spinnerStroke / 2)
        for shape in [track, arc] {
            shape.frame = bounds
            shape.path = CGPath(ellipseIn: ring, transform: nil)
            shape.fillColor = nil
            shape.lineWidth = Size.spinnerStroke
            shape.lineCap = .round
            layer?.addSublayer(shape)
        }
        // A quarter of the ring is drawn stronger, and that quarter turns.
        arc.strokeEnd = 0.25
        setAccessibilityElement(true)
        setAccessibilityRole(.progressIndicator)
        setAccessibilityLabel(Mark.working.label)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not used")
    }

    func setColors(track: NSColor, arc: NSColor) {
        self.track.strokeColor = track.cgColor
        self.arc.strokeColor = arc.cgColor
    }

    /// A layer loses its animations when it leaves a window.
    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        guard window != nil, arc.animation(forKey: "turn") == nil else { return }
        let turn = CABasicAnimation(keyPath: "transform.rotation.z")
        turn.fromValue = 0
        turn.toValue = -2 * Double.pi
        turn.duration = 0.8
        turn.repeatCount = .infinity
        turn.isRemovedOnCompletion = false
        arc.add(turn, forKey: "turn")
    }
}

/// How loud a call is, as six bars: the last moments of sound, newest last.
struct LevelBars: View {
    /// Levels from 0 to 1.
    let levels: [Double]
    @Environment(\.theme) private var theme

    var body: some View {
        HStack(spacing: Size.levelBar) {
            ForEach(Array(levels.enumerated()), id: \.offset) { _, level in
                Capsule()
                    .fill(theme.ink)
                    .frame(
                        width: Size.levelBar,
                        height: max(Size.levelBar, min(1, level) * Size.levelHeight))
            }
        }
        .frame(height: Size.levelHeight)
        .accessibilityHidden(true)
    }
}

// MARK: - Lists

/// A row of a list: a name, a second line, and one trailing mark. The same
/// height in every state.
struct Row: View {
    let name: String
    /// A second line, for the choices of a sheet; lists have none.
    var detail = ""
    var mark = Mark.none
    /// When it last did something, in seconds since the Unix epoch; the
    /// trailing slot shows the age when no mark takes it.
    var activeAt: UInt64?
    var selected = false
    /// At half strength: its machine cannot be reached.
    var dimmed = false
    let action: () -> Void
    @Environment(\.theme) private var theme

    var body: some View {
        Button(action: action) {
            HStack(spacing: Space.x8) {
                VStack(alignment: .leading, spacing: 0) {
                    Text(name)
                        .text(.name)
                        .lineLimit(1)
                    if !detail.isEmpty {
                        DetailText(detail)
                            .lineLimit(1)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                Group {
                    if mark != .none {
                        MarkView(mark: mark)
                    } else if let activeAt {
                        TimelineView(.everyMinute) { context in
                            Text(age(activeAt, now: context.date))
                                .text(.detail)
                                .foregroundStyle(theme.tertiary)
                                .lineLimit(1)
                                .fixedSize()
                        }
                    }
                }
                .frame(width: Size.rowSlot, alignment: .trailing)
            }
            .frame(minHeight: Size.row)
            .padding(.vertical, detail.isEmpty ? 0 : Space.x6)
            .opacity(dimmed ? Strength.dimmed : 1)
        }
        .buttonStyle(RowStyle(selected: selected, inset: 0))
        .accessibilityLabel(detail.isEmpty ? name : "\(name), \(detail)")
        .accessibilityValue(
            mark != .none ? mark.label : activeAt.map { age($0, now: Date()) } ?? ""
        )
        .accessibilityAddTraits(selected ? [.isButton, .isSelected] : .isButton)
    }

    private func age(_ at: UInt64, now: Date) -> String {
        Age.text(seconds: now.timeIntervalSince1970 - Double(at))
    }
}

/// A row of one line, for the pages of the settings.
struct NavRow: View {
    let title: String
    let selected: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Text(title)
                .text(.body, selected ? .medium : .regular)
                .lineLimit(1)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .buttonStyle(RowStyle(selected: selected, inset: Space.x8))
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

private struct RowStyle: ButtonStyle {
    let selected: Bool
    /// The space above and below the row's text.
    let inset: CGFloat

    func makeBody(configuration: Configuration) -> some View {
        Face(selected: selected, inset: inset, configuration: configuration)
    }

    private struct Face: View {
        let selected: Bool
        let inset: CGFloat
        let configuration: Configuration
        @Environment(\.theme) private var theme

        var body: some View {
            let shape = RoundedRectangle(cornerRadius: Radius.control)
            configuration.label
                .padding(.horizontal, Space.x12)
                .padding(.vertical, inset)
                .background(
                    configuration.isPressed ? theme.fillPressed : selected ? theme.fill : .clear,
                    in: shape
                )
                .contentShape(shape)
        }
    }
}

/// The name above a group of rows: the machine they are on.
struct SectionHeader: View {
    let title: String

    var body: some View {
        DetailText(title, style: .label)
            .lineLimit(1)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, Space.x10)
            .padding(.top, Space.x10)
            .padding(.bottom, Space.x4)
            .accessibilityAddTraits(.isHeader)
    }
}

/// A second line, a label above a field or a group: small, in secondary.
struct DetailText: View {
    let text: String
    let style: TextStyle
    @Environment(\.theme) private var theme

    init(_ text: String, style: TextStyle = .detail) {
        self.text = text
        self.style = style
    }

    var body: some View {
        Text(text)
            .text(style)
            .foregroundStyle(theme.secondary)
    }
}

/// One choice of `Tabs`.
struct TabItem<Value: Hashable>: Identifiable {
    let value: Value
    let title: String
    /// Something behind this tab waits for the user.
    var attention = false

    var id: Value { value }
}

/// Text tabs; the selected one sits on a fill pill.
struct Tabs<Value: Hashable>: View {
    @Environment(\.theme) private var theme
    @Binding var selection: Value
    let items: [TabItem<Value>]
    /// The tabs share the width equally.
    var fills = false

    var body: some View {
        HStack(spacing: Space.x2) {
            ForEach(items) { item in
                Button {
                    selection = item.value
                } label: {
                    HStack(spacing: Space.x6) {
                        Text(item.title)
                        if item.attention { AttentionDot() }
                    }
                    .frame(maxWidth: fills ? .infinity : nil)
                }
                .buttonStyle(TabStyle(title: item.title, selected: selection == item.value))
                .accessibilityAddTraits(selection == item.value ? .isSelected : [])
            }
        }
        .padding(3)
        .background(theme.tabTray, in: RoundedRectangle(cornerRadius: Radius.control))
        .tactileGrain(strength: 0.9)
        .overlay(
            RoundedRectangle(cornerRadius: Radius.control).strokeBorder(
                theme.line.opacity(0.6), lineWidth: Size.line)
        )
        .transaction { $0.animation = nil }
    }
}

/// A pill that is on or off by itself, for choosing several of a few.
struct ChoicePill: View {
    let title: String
    @Binding var isOn: Bool

    var body: some View {
        Button(title) { isOn.toggle() }
            .buttonStyle(TabStyle(title: title, selected: isOn))
            .accessibilityAddTraits(isOn ? .isSelected : [])
    }
}

private struct TabStyle: ButtonStyle {
    let title: String
    let selected: Bool

    func makeBody(configuration: Configuration) -> some View {
        Face(title: title, selected: selected, configuration: configuration)
    }

    private struct Face: View {
        let title: String
        let selected: Bool
        @ViewState private var hovered = false
        let configuration: Configuration
        @Environment(\.theme) private var theme

        var body: some View {
            configuration.label
                .font(TextStyle.body.font(selected ? .medium : .regular))
                .foregroundStyle(selected ? theme.ink : theme.secondary)
                .lineLimit(1)
                // The selected title is set heavier; its place is kept at
                // that width so choosing a tab moves nothing.
                .background(alignment: .leading) {
                    Text(title).font(TextStyle.body.font(.medium)).hidden()
                }
                .padding(.horizontal, Space.x12)
                .frame(height: Size.tab)
                .background {
                    RoundedRectangle(cornerRadius: Radius.tab)
                        .fill(
                            configuration.isPressed
                                ? theme.fillPressed
                                : selected ? theme.activeTab : hovered ? theme.fill : .clear
                        )
                        .shadow(
                            color: .black.opacity(selected ? (theme.isDark ? 0.28 : 0.08) : 0),
                            radius: 2, y: 1
                        )
                        .overlay(
                            RoundedRectangle(cornerRadius: Radius.tab).strokeBorder(
                                selected ? theme.borderStrong : .clear, lineWidth: 0.5))
                }
                .onHover { hovered = $0 }
                .contentShape(RoundedRectangle(cornerRadius: Radius.tab))
        }
    }
}

// MARK: - Buttons

/// The app's buttons: pills.
struct PillButtonStyle: ButtonStyle {
    enum Kind {
        /// The usual button, on a fill.
        case normal
        /// The one thing a view is for, in ink. At most one per view.
        case primary
        /// Ends a call, or confirms something destructive.
        case danger
        /// Text only, for what leads elsewhere.
        case plain
        /// The background with a hairline: only the sidebar's New button.
        case outline
    }

    var kind = Kind.normal
    var height = Size.button

    func makeBody(configuration: Configuration) -> some View {
        Face(kind: kind, height: height, configuration: configuration)
    }

    private struct Face: View {
        let kind: Kind
        let height: CGFloat
        let configuration: Configuration
        @Environment(\.theme) private var theme
        @Environment(\.isEnabled) private var isEnabled
        @ViewState private var hovered = false

        var body: some View {
            configuration.label
                .font(TextStyle.body.font(.medium))
                .foregroundStyle(foreground)
                .lineLimit(1)
                .padding(.horizontal, padding)
                .frame(height: height)
                .background(background, in: RoundedRectangle(cornerRadius: Radius.control))
                .overlay {
                    if kind == .outline {
                        RoundedRectangle(cornerRadius: Radius.control)
                            .strokeBorder(theme.borderStrong, lineWidth: 0.5)
                    }
                }
                .contentShape(RoundedRectangle(cornerRadius: Radius.control))
                .opacity(isEnabled ? 1 : Strength.dimmed)
                .onHover { hovered = $0 }
        }

        private var padding: CGFloat {
            if kind == .plain { return Space.x4 }
            return height < Size.button ? Space.x12 : Space.x16
        }

        private var foreground: Color {
            switch kind {
            case .normal, .outline: theme.ink
            case .primary: theme.onAccent
            case .danger: theme.onDanger
            case .plain: hovered && isEnabled ? theme.ink : theme.secondary
            }
        }

        private var background: Color {
            let pressed = configuration.isPressed
            switch kind {
            case .normal:
                return isEnabled && (hovered || pressed) ? theme.fillPressed : theme.fill
            case .primary: return theme.accent.opacity(pressed ? Strength.pressed : 1)
            case .danger: return theme.danger.opacity(pressed ? Strength.pressed : 1)
            case .plain: return .clear
            case .outline:
                return isEnabled && (hovered || pressed) ? theme.fill : theme.activeTab
            }
        }
    }
}

extension ButtonStyle where Self == PillButtonStyle {
    static var pill: PillButtonStyle { PillButtonStyle() }

    static func pill(
        _ kind: PillButtonStyle.Kind = .normal, height: CGFloat = Size.button
    ) -> Self {
        PillButtonStyle(kind: kind, height: height)
    }
}

/// A round button that is only an icon. `label` says what it does, to
/// VoiceOver and as its tooltip; `on` marks what it switches as active.
struct IconButton: View {
    let symbol: String
    let label: String
    var on = false
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Image(systemName: symbol)
        }
        .buttonStyle(IconButtonStyle(on: on))
        .help(label)
        .accessibilityLabel(label)
        .accessibilityAddTraits(on ? .isSelected : [])
    }
}

/// An icon button that opens a menu under itself.
struct IconMenu: View {
    let symbol: String
    let label: String
    let entries: () -> [MenuEntry]
    @ViewState private var anchor = MenuAnchor()

    var body: some View {
        IconButton(symbol: symbol, label: label) {
            anchor.show(entries())
        }
        .background(MenuAnchorView(anchor: anchor))
    }
}

private struct IconButtonStyle: ButtonStyle {
    let on: Bool

    func makeBody(configuration: Configuration) -> some View {
        Face(on: on, configuration: configuration)
    }

    private struct Face: View {
        let on: Bool
        let configuration: Configuration
        @Environment(\.theme) private var theme
        @Environment(\.isEnabled) private var isEnabled
        @ViewState private var hovered = false

        var body: some View {
            configuration.label
                .font(.system(size: Size.icon))
                .foregroundStyle(on ? theme.ink : theme.secondary)
                .frame(width: Size.iconButton, height: Size.iconButton)
                .background(background, in: Circle())
                .contentShape(Circle())
                .opacity(isEnabled ? 1 : Strength.dimmed)
                .onHover { hovered = $0 }
        }

        private var background: Color {
            if isEnabled, configuration.isPressed { return theme.fillPressed }
            return on || (isEnabled && hovered) ? theme.fill : .clear
        }
    }
}

/// The round button inside the composer: sends, or stops a running turn.
/// The same place and size either way.
struct SendButton: View {
    @Environment(\.appLanguage) private var lang
    enum Role {
        /// Nothing to send yet.
        case idle
        case send
        case stop
    }

    let role: Role
    let action: () -> Void
    @Environment(\.theme) private var theme
    @Environment(\.isEnabled) private var isEnabled

    var body: some View {
        Button(action: action) {
            Image(systemName: role == .stop ? "stop.fill" : "arrow.up")
                .font(.system(size: role == .stop ? Space.x10 : Size.icon, weight: .semibold))
                .foregroundStyle(
                    role == .idle
                        ? theme.tertiary : role == .send ? theme.onAccent : theme.background
                )
                .frame(width: Size.send, height: Size.send)
                .background(
                    role == .idle ? theme.fill : role == .send ? theme.accent : theme.ink,
                    in: Circle()
                )
                .contentShape(Circle())
        }
        .buttonStyle(.plain)
        .disabled(role == .idle)
        .opacity(isEnabled ? 1 : Strength.dimmed)
        .help(role == .stop ? lang.localized("Stop") : lang.localized("Send"))
        .accessibilityLabel(role == .stop ? lang.localized("Stop") : lang.localized("Send"))
    }
}

// MARK: - Menus

/// One line of a menu opened by a piece of the app. The menu itself is the
/// platform's.
struct MenuEntry {
    fileprivate enum Kind {
        case item(on: Bool, enabled: Bool, action: () -> Void)
        case header
        case separator
    }

    fileprivate let title: String
    fileprivate let kind: Kind

    static func item(
        _ title: String, on: Bool = false, enabled: Bool = true, action: @escaping () -> Void
    ) -> MenuEntry {
        MenuEntry(title: title, kind: .item(on: on, enabled: enabled, action: action))
    }

    /// A word above the items that follow.
    static func header(_ title: String) -> MenuEntry {
        MenuEntry(title: title, kind: .header)
    }

    static var separator: MenuEntry { MenuEntry(title: "", kind: .separator) }
}

/// Where a menu opens: the view it belongs to.
@MainActor
final class MenuAnchor {
    fileprivate weak var view: NSView?

    /// Opens the menu under the view, or, for a choice among options, with
    /// the chosen one over it.
    func show(_ entries: [MenuEntry], overChosen: Bool = false) {
        guard let view else { return }
        let menu = NSMenu()
        menu.autoenablesItems = false
        var chosen: NSMenuItem?
        for entry in entries {
            switch entry.kind {
            case .separator:
                menu.addItem(.separator())
            case .header:
                menu.addItem(.sectionHeader(title: entry.title))
            case .item(let on, let enabled, let action):
                let target = MenuTarget(action)
                let item = NSMenuItem(
                    title: entry.title, action: #selector(MenuTarget.run), keyEquivalent: "")
                item.target = target
                // The item keeps its target alive.
                item.representedObject = target
                item.isEnabled = enabled
                item.state = on ? .on : .off
                if on { chosen = item }
                menu.addItem(item)
            }
        }
        // Once the click that asked for it is done with: the menu then
        // follows the pointer by itself, and the button is no longer held.
        Task { @MainActor in
            if overChosen {
                menu.popUp(positioning: chosen, at: .zero, in: view)
            } else {
                menu.popUp(
                    positioning: nil, at: NSPoint(x: 0, y: view.bounds.height + Space.x4),
                    in: view)
            }
        }
    }
}

private final class MenuTarget: NSObject {
    private let action: () -> Void

    init(_ action: @escaping () -> Void) {
        self.action = action
    }

    @objc func run() {
        action()
    }
}

struct MenuAnchorView: NSViewRepresentable {
    let anchor: MenuAnchor

    func makeNSView(context: Context) -> NSView {
        let view = TopLeftView()
        anchor.view = view
        return view
    }

    func updateNSView(_ view: NSView, context: Context) {
        anchor.view = view
    }

    private final class TopLeftView: NSView {
        override var isFlipped: Bool { true }
    }
}

// MARK: - Cards and wells

/// A hairline box around something that asks for a decision.
struct Card<Content: View>: View {
    @ViewBuilder let content: Content
    @Environment(\.theme) private var theme

    var body: some View {
        VStack(alignment: .leading, spacing: Space.x12) {
            content
        }
        .padding(Space.x14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(theme.cardFill, in: RoundedRectangle(cornerRadius: Radius.card))
        .overlay(
            RoundedRectangle(cornerRadius: Radius.card).strokeBorder(
                theme.line, lineWidth: Size.cardLine)
        )
    }
}

/// The top of a card: what it is about, and who asks.
struct CardTitle: View {
    let title: String
    let detail: String
    @Environment(\.theme) private var theme

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(title)
                .text(.chat, .semibold)
            Text(detail)
                .text(.cardDetail)
                .foregroundStyle(theme.secondary)
        }
        .textSelection(.enabled)
    }
}

/// The patch that machine text sits in: code, JSON, a terminal's last lines.
/// It scrolls rather than wrap what a machine laid out.
struct Well: View {
    let text: String
    /// Lines shown before the well scrolls.
    /// `nil` shows every line, as a code block in a message does.
    var maxLines: Int? = 12
    /// For prose a machine wrote, such as an error: its lines wrap at the
    /// well's width instead of scrolling sideways.
    var wraps = false
    /// Which part this is of a text shown in several, for a search's marks.
    var part = 0
    @Environment(\.theme) private var theme

    var body: some View {
        ScrollView(wraps ? .vertical : maxLines == nil ? .horizontal : [.horizontal, .vertical]) {
            MarkedText(text, part: part)
                .text(.mono)
                .textSelection(.enabled)
                .fixedSize(horizontal: !wraps, vertical: true)
                .overlayScrollers()
                .padding(.horizontal, Space.x12)
                .padding(.vertical, Space.x10)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .frame(maxHeight: maxLines.map { CGFloat($0) * TextStyle.mono.lineHeight + Space.x20 })
        .fixedSize(horizontal: false, vertical: true)
        .background(theme.fill, in: RoundedRectangle(cornerRadius: Radius.control))
    }
}

// MARK: - Composer

/// The card at the bottom of a conversation: raised, radius 28, with the
/// lift shadow, whose 0.5 point ring is its only outline. The composer's
/// two rows sit in it, and a call's bar in their place.
struct ComposerShell<Content: View>: View {
    @ViewBuilder let content: Content
    @Environment(\.theme) private var theme

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: Radius.sheet)
        content
            .frame(minHeight: Size.composer)
            .background(theme.raised, in: shape)
            .overlay(
                shape.strokeBorder(
                    theme.isDark ? Color.white.opacity(0.12) : Color.black.opacity(0.10),
                    lineWidth: 0.5)
            )
            // The lift: in light two soft shadows, in dark one deeper one.
            .shadow(
                color: .black.opacity(theme.isDark ? 0.30 : 0.03),
                radius: theme.isDark ? 12 : 3, y: theme.isDark ? 8 : 2
            )
            .shadow(color: .black.opacity(theme.isDark ? 0 : 0.03), radius: 14, y: 10)
            .contentShape(shape)
    }
}

// MARK: - Settings

/// A section of a settings page: a label above a group. Content that is a
/// group of its own already, such as a bot's connectors, is not `grouped`.
struct SettingsSection<Content: View>: View {
    let label: String
    var grouped = true
    @ViewBuilder let content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: Space.x8) {
            DetailText(label, style: .label)
                .padding(.horizontal, Space.x4)
                .accessibilityAddTraits(.isHeader)
            if grouped {
                SettingsGroup { content }
            } else {
                content
            }
        }
    }
}

/// One hairline card whose rows are split by a line.
struct SettingsGroup<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        _VariadicView.Tree(Rows()) { content }
    }

    private struct Rows: _VariadicView_UnaryViewRoot {
        func body(children: _VariadicView.Children) -> some View {
            Outline {
                VStack(spacing: 0) {
                    ForEach(children) { child in
                        if child.id != children.first?.id { Line() }
                        child
                    }
                }
            }
        }
    }

    private struct Outline<Inner: View>: View {
        @ViewBuilder let inner: Inner
        @Environment(\.theme) private var theme

        var body: some View {
            inner.overlay(
                RoundedRectangle(cornerRadius: Radius.card)
                    .strokeBorder(theme.line, lineWidth: Size.line))
        }
    }
}

/// A row of a settings group: a label, optionally a second line, and one
/// control at the right. `failure` says in red, under the label, why what
/// the row stands for does not work.
struct SettingsRow<Control: View>: View {
    let label: String
    var detail: String?
    var failure: String?
    @ViewBuilder let control: Control

    var body: some View {
        HStack(spacing: Space.x12) {
            VStack(alignment: .leading, spacing: 0) {
                Text(label)
                    .text(.body)
                if let detail {
                    DetailText(detail)
                        .fixedSize(horizontal: false, vertical: true)
                }
                if let failure {
                    ErrorLine(message: failure, style: .detail)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            control
        }
        .padding(.horizontal, Space.x14)
        .padding(.vertical, Space.x8)
        .frame(minHeight: Size.settingsRow)
        .accessibilityElement(children: .contain)
    }
}

extension SettingsRow where Control == EmptyView {
    init(label: String, detail: String? = nil, failure: String? = nil) {
        self.init(label: label, detail: detail, failure: failure) {}
    }
}

/// On or off. Ink when on.
struct Switch: View {
    @Environment(\.appLanguage) private var lang
    let label: String
    @Binding var isOn: Bool
    @Environment(\.theme) private var theme
    @Environment(\.isEnabled) private var isEnabled

    var body: some View {
        Button {
            isOn.toggle()
        } label: {
            let inset = Space.x2
            Circle()
                .fill(isOn ? theme.onAccent : theme.knob)
                .padding(inset)
                .frame(width: Size.switchHeight, height: Size.switchHeight)
                .frame(width: Size.switchWidth, alignment: isOn ? .trailing : .leading)
                .background(isOn ? theme.accent : theme.fillPressed, in: Capsule())
                .contentShape(Capsule())
        }
        .buttonStyle(.plain)
        .opacity(isEnabled ? 1 : Strength.dimmed)
        .accessibilityLabel(label)
        .accessibilityValue(isOn ? lang.localized("On") : lang.localized("Off"))
        .accessibilityAddTraits(.isToggle)
    }
}

/// One option of a `Select`.
struct SelectOption<Value: Hashable> {
    let value: Value
    let title: String
    /// The word above the group of options this one starts.
    var header: String?
}

/// A choice among a few options: the chosen one in a hairline box, the rest
/// in the platform's menu.
struct Select<Value: Hashable>: View {
    let label: String
    @Binding var selection: Value
    let options: [SelectOption<Value>]
    /// Takes the width it is given, like a field, instead of its own.
    var wide = false
    /// As tall as a field, for standing beside one.
    var tall = false
    @Environment(\.theme) private var theme
    @Environment(\.isEnabled) private var isEnabled
    @ViewState private var anchor = MenuAnchor()

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: Radius.control)
        Button {
            anchor.show(entries, overChosen: true)
        } label: {
            HStack(spacing: Space.x6) {
                Text(options.first { $0.value == selection }?.title ?? "")
                    .text(.body)
                    .lineLimit(1)
                    .frame(maxWidth: wide ? .infinity : nil, alignment: .leading)
                Image(systemName: "chevron.down")
                    .font(.system(size: Space.x10, weight: .medium))
            }
            .padding(.leading, Space.x10)
            .padding(.trailing, Space.x8)
            .frame(height: wide || tall ? Size.field : Size.select)
            .overlay(shape.strokeBorder(theme.line, lineWidth: Size.line))
            .contentShape(shape)
        }
        .buttonStyle(.plain)
        .background(MenuAnchorView(anchor: anchor))
        .opacity(isEnabled ? 1 : Strength.dimmed)
        .accessibilityLabel(label)
        .accessibilityValue(options.first { $0.value == selection }?.title ?? "")
    }

    private var entries: [MenuEntry] {
        options.flatMap { option -> [MenuEntry] in
            let item = MenuEntry.item(option.title, on: option.value == selection) {
                selection = option.value
            }
            return option.header.map { [.header($0), item] } ?? [item]
        }
    }
}

// MARK: - Fields

extension View {
    /// The look of a field: a hairline box with round corners, no bezel.
    func fieldBox(minHeight: CGFloat = Size.field) -> some View {
        modifier(FieldBox(minHeight: minHeight))
    }
}

private struct FieldBox: ViewModifier {
    let minHeight: CGFloat
    @Environment(\.theme) private var theme
    @Environment(\.isEnabled) private var isEnabled

    func body(content: Content) -> some View {
        content
            .textFieldStyle(.plain)
            .font(TextStyle.body.font())
            .padding(.horizontal, Space.x10)
            .frame(minHeight: minHeight)
            .overlay(
                RoundedRectangle(cornerRadius: Radius.control)
                    .strokeBorder(theme.line, lineWidth: Size.line)
            )
            .opacity(isEnabled ? 1 : Strength.dimmed)
    }
}

/// A text field in a hairline box, its prompt in tertiary. `lines` lets it
/// grow with what is typed; `secure` hides what is typed.
struct TextBox: View {
    /// What the field is for, to VoiceOver; the visible label sits above it.
    let label: String
    var prompt = ""
    @Binding var text: String
    var secure = false
    var lines: ClosedRange<Int>?
    @Environment(\.theme) private var theme

    var body: some View {
        // An empty prompt keeps the label from standing in as one.
        let prompt = Text(prompt).foregroundStyle(theme.tertiary)
        Group {
            if secure {
                SecureField(label, text: $text, prompt: prompt)
            } else if let lines {
                TextField(label, text: $text, prompt: prompt, axis: .vertical)
                    .lineLimit(lines)
                    .padding(.vertical, Space.x6)
            } else {
                TextField(label, text: $text, prompt: prompt)
            }
        }
        .labelsHidden()
        .accessibilityLabel(label)
        .fieldBox()
    }
}

/// Text of many lines in a hairline box, such as instructions or notes. It
/// scrolls inside itself; `editable` false still lets its text be selected.
struct TextArea: View {
    /// What the text is, to VoiceOver; the visible label sits above it.
    let label: String
    @Binding var text: String
    var height = Size.editor
    var editable = true

    var body: some View {
        TextEditor(text: editable ? $text : .constant(text))
            .scrollContentBackground(.hidden)
            .scrollIndicators(.never)
            // The editor's text starts where a field's does.
            .padding(.horizontal, -Size.editorInset)
            .padding(.vertical, Space.x6)
            .frame(height: height)
            .fieldBox()
            .accessibilityLabel(label)
    }
}

/// A control with its label above it and, optionally, a note below.
struct Field<Content: View>: View {
    let label: String
    var note: String?
    @ViewBuilder let content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: Space.x4) {
            DetailText(label)
            content
                .labelsHidden()
            if let note {
                DetailText(note)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(label)
    }
}

/// A date or a time of day in a field. The platform's own control, which
/// knows calendars, without its bezel.
struct DateField: NSViewRepresentable {
    @Binding var selection: Date
    let elements: NSDatePicker.ElementFlags
    @Environment(\.theme) private var theme

    func makeCoordinator() -> Coordinator {
        Coordinator(selection: $selection)
    }

    func makeNSView(context: Context) -> NSDatePicker {
        let picker = NSDatePicker()
        picker.datePickerStyle = .textField
        picker.datePickerElements = elements
        picker.isBezeled = false
        picker.isBordered = false
        picker.drawsBackground = false
        picker.font = .systemFont(ofSize: TextStyle.body.size)
        picker.target = context.coordinator
        picker.action = #selector(Coordinator.changed(_:))
        return picker
    }

    func updateNSView(_ picker: NSDatePicker, context: Context) {
        context.coordinator.selection = $selection
        if picker.dateValue != selection { picker.dateValue = selection }
        picker.textColor = NSColor(theme.ink)
    }

    @MainActor
    final class Coordinator: NSObject {
        var selection: Binding<Date>

        init(selection: Binding<Date>) {
            self.selection = selection
        }

        @objc func changed(_ picker: NSDatePicker) {
            selection.wrappedValue = picker.dateValue
        }
    }
}

// MARK: - Lines of text

/// Where there is nothing to show: one short line, optionally one button.
struct EmptyNote<Action: View>: View {
    let text: String
    @ViewBuilder let action: Action
    @Environment(\.theme) private var theme

    var body: some View {
        VStack(spacing: Space.x12) {
            Text(text)
                .text(.body)
                .foregroundStyle(theme.secondary)
                .multilineTextAlignment(.center)
                .textSelection(.enabled)
                .frame(maxWidth: Size.sheet)
            action
        }
        .padding(Space.x24)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

extension EmptyNote where Action == EmptyView {
    init(_ text: String) {
        self.init(text: text) {}
    }
}

/// Something is being fetched: a spinner leading the line it belongs to.
struct LoadingLine: View {
    let text: String
    @Environment(\.theme) private var theme

    var body: some View {
        HStack(spacing: Space.x8) {
            Spinner()
                .accessibilityHidden(true)
            Text(text)
                .text(.body)
                .foregroundStyle(theme.secondary)
        }
        .accessibilityElement(children: .combine)
    }
}

/// Something Miniphant itself notes between two turns of a conversation,
/// such as who answers from here on: one small centred line, drawn as
/// lightly as text gets, so the conversation reads on across it.
struct QuietLine: View {
    let text: String
    @Environment(\.theme) private var theme

    var body: some View {
        MarkedText(text)
            .text(.detail)
            .foregroundStyle(theme.tertiary)
            .lineLimit(1)
            .truncationMode(.middle)
            .frame(maxWidth: .infinity)
    }
}

/// One direct sentence about what failed, under the thing that failed.
struct ErrorLine: View {
    let message: String
    var style = TextStyle.body
    @Environment(\.theme) private var theme

    var body: some View {
        MarkedText(message)
            .text(style)
            .foregroundStyle(theme.danger)
            .textSelection(.enabled)
            .fixedSize(horizontal: false, vertical: true)
    }
}

/// The 1 px line between regions and between the rows of a group.
struct Line: View {
    var vertical = false
    @Environment(\.theme) private var theme

    var body: some View {
        Rectangle()
            .fill(theme.line)
            .frame(width: vertical ? Size.line : nil, height: vertical ? nil : Size.line)
            .accessibilityHidden(true)
    }
}

// MARK: - Search

/// What a search marks in the text it is shown over: every place its words
/// stand and, when the search is at one of them, which.
struct SearchMarks: Equatable {
    let needle: String
    /// The match the search is at, if it is in this text.
    var current: Place?

    /// A match in a text shown in several parts, such as the paragraphs of
    /// a message: the part, and the match's place among that part's.
    struct Place: Equatable {
        var part = 0
        let match: Int
    }

    /// Where `needle` stands in `text`, whatever its case and accents.
    static func ranges(of needle: String, in text: String) -> [Range<String.Index>] {
        var found: [Range<String.Index>] = []
        var rest = text.startIndex..<text.endIndex
        while !needle.isEmpty,
            let range = text.range(
                of: needle, options: [.caseInsensitive, .diacriticInsensitive], range: rest),
            !range.isEmpty
        {
            found.append(range)
            rest = range.upperBound..<text.endIndex
        }
        return found
    }
}

private struct SearchMarksKey: EnvironmentKey {
    static let defaultValue: SearchMarks? = nil
}

extension EnvironmentValues {
    /// What the search of the pane marks in the text below here; `nil`
    /// while nothing is searched for.
    var searchMarks: SearchMarks? {
        get { self[SearchMarksKey.self] }
        set { self[SearchMarksKey.self] = newValue }
    }
}

/// Text that shows what a search found in it: every match on the pressed
/// fill, and the one the search is at in ink, as a primary button is drawn.
/// No colour.
struct MarkedText: View {
    let text: AttributedString
    let part: Int
    @Environment(\.theme) private var theme
    @Environment(\.searchMarks) private var marks

    init(_ text: AttributedString, part: Int = 0) {
        self.text = text
        self.part = part
    }

    init(_ text: String, part: Int = 0) {
        self.init(AttributedString(text), part: part)
    }

    var body: some View {
        Text(marks.map(marked) ?? text)
    }

    private func marked(_ marks: SearchMarks) -> AttributedString {
        let plain = String(text.characters)
        // Every place is found in the text as it is, then marked in a copy.
        var places: [Range<AttributedString.Index>] = []
        var index = text.startIndex
        var from = plain.startIndex
        for range in SearchMarks.ranges(of: marks.needle, in: plain) {
            let start = text.index(
                index, offsetByCharacters: plain.distance(from: from, to: range.lowerBound))
            index = text.index(start, offsetByCharacters: plain[range].count)
            from = range.upperBound
            places.append(start..<index)
        }
        var marked = text
        for (match, place) in places.enumerated() {
            if marks.current == SearchMarks.Place(part: part, match: match) {
                marked[place].backgroundColor = theme.ink
                marked[place].foregroundColor = theme.background
            } else {
                marked[place].backgroundColor = theme.fillPressed
            }
        }
        return marked
    }
}

/// The field a search of what a pane shows is typed into: a pill holding the
/// words, how much was found, and the two ways through it. A search starts
/// at the newest match, the one furthest down. Return and the upward button
/// go on to the one before it, Shift-Return and the downward button come
/// back, and Esc ends the search.
struct SearchField: View {
    @Environment(\.appLanguage) private var lang
    @Binding var text: String
    /// How many places the words stand in; `nil` while that is not known.
    let total: Int?
    /// The match the search is at, counted from 0 at the newest.
    let current: Int?
    /// Bumped to give the field the keyboard.
    let focusRequests: Int
    let onNext: () -> Void
    let onPrevious: () -> Void
    let onClose: () -> Void
    @Environment(\.theme) private var theme
    @FocusState private var focused: Bool

    var body: some View {
        HStack(spacing: Space.x2) {
            TextField(
                lang.localized("Find"), text: $text,
                prompt: Text(lang.localized("Find")).foregroundStyle(theme.tertiary)
            )
            .textFieldStyle(.plain)
            .font(TextStyle.body.font())
            .focused($focused)
            .onSubmit(onNext)
            .onKeyPress(.return, phases: .down) { press in
                guard press.modifiers.contains(.shift) else { return .ignored }
                onPrevious()
                return .handled
            }
            .onExitCommand(perform: onClose)
            .frame(width: Size.searchText)
            // The widest count keeps the place, so the buttons stay where
            // they are while the count changes.
            Text("0000 of 0000")
                .hidden()
                .overlay(alignment: .trailing) { Text(count).fixedSize() }
                .font(TextStyle.detail.font())
                .monospacedDigit()
                .foregroundStyle(theme.secondary)
                .padding(.horizontal, Space.x6)
                .accessibilityElement()
                .accessibilityLabel(count)
            Group {
                IconButton(
                    symbol: "chevron.up", label: lang.localized("Next match"), action: onNext)
                IconButton(
                    symbol: "chevron.down", label: lang.localized("Previous match"),
                    action: onPrevious)
            }
            .disabled((total ?? 0) == 0)
        }
        .padding(.leading, Space.x14)
        .padding(.trailing, Space.x2)
        .padding(.vertical, Space.x2)
        .background(theme.background, in: RoundedRectangle(cornerRadius: Radius.control))
        .overlay(
            RoundedRectangle(cornerRadius: Radius.control).strokeBorder(
                theme.line, lineWidth: Size.line)
        )
        .onAppear { focused = true }
        .onChange(of: focusRequests) { focused = true }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(lang.localized("Find"))
    }

    /// What was found, in a few words; nothing before anything was typed.
    private var count: String {
        guard !text.isEmpty, let total else { return "" }
        if total == 0 { return lang.localized("No matches") }
        if let current { return "\(current + 1) of \(total)" }
        return total == 1 ? "1 match" : "\(total) matches"
    }
}

// MARK: - Scrolling

extension View {
    /// For what a scroll view scrolls: its scrollers lie over the content
    /// and show only while it moves. With a mouse attached the platform
    /// would otherwise give them a strip of their own, which narrows the
    /// list and takes it off the rails of what stands still around it.
    func overlayScrollers() -> some View {
        background(OverlayScrollers())
    }
}

private struct OverlayScrollers: NSViewRepresentable {
    func makeNSView(context: Context) -> Probe {
        Probe()
    }

    func updateNSView(_ probe: Probe, context: Context) {
        probe.apply()
    }

    final class Probe: NSView {
        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            NotificationCenter.default.removeObserver(self)
            guard window != nil else { return }
            // A scroll view takes the system's style again whenever that changes.
            NotificationCenter.default.addObserver(
                self, selector: #selector(styleChanged),
                name: NSScroller.preferredScrollerStyleDidChangeNotification, object: nil)
            apply()
        }

        func apply() {
            guard let scrollView = enclosingScrollView, scrollView.scrollerStyle != .overlay
            else { return }
            scrollView.scrollerStyle = .overlay
        }

        /// After the scroll view has followed the change itself.
        @objc private func styleChanged() {
            Task { @MainActor [weak self] in self?.apply() }
        }
    }
}

// MARK: - Codes

/// A QR code for a camera to read. Dark on light in either theme: not every
/// scanner reads a code that is light on dark.
struct QRCode: View {
    /// Rows of modules, true where one is dark; the quiet zone is not in them.
    private let modules: [[Bool]]
    /// The modules of quiet zone a scanner wants around a code.
    private static let quiet = 4

    init(text: String) {
        modules = qrModules(of: text)
    }

    var body: some View {
        Canvas { context, size in
            let side = size.width / CGFloat(modules.count + 2 * Self.quiet)
            // One path for all of them, so neighbours leave no seam.
            var dark = Path()
            for (y, row) in modules.enumerated() {
                for (x, module) in row.enumerated() where module {
                    dark.addRect(
                        CGRect(
                            x: CGFloat(x + Self.quiet) * side, y: CGFloat(y + Self.quiet) * side,
                            width: side, height: side))
                }
            }
            context.fill(dark, with: .color(Theme.light.ink))
        }
        .background(Theme.light.background)
        .frame(width: Size.code, height: Size.code)
        .accessibilityLabel("QR code")
    }
}

// MARK: - Sheets

/// A sheet: a title, what it is for, its fields, and the buttons at the
/// bottom right. Esc cancels and Return confirms, through the buttons'
/// own shortcuts.
struct SheetFrame<Content: View, Actions: View>: View {
    let title: String
    var message: String?
    var width = Size.sheet
    @ViewBuilder let content: Content
    @ViewBuilder let actions: Actions

    var body: some View {
        // A sheet is a window of its own.
        Themed {
            Surface(title: title, message: message, width: width) {
                content
            } actions: {
                actions
            }
        }
    }

    private struct Surface<Inner: View, Buttons: View>: View {
        let title: String
        let message: String?
        let width: CGFloat
        @ViewBuilder let inner: Inner
        @ViewBuilder let actions: Buttons
        @Environment(\.theme) private var theme

        var body: some View {
            VStack(alignment: .leading, spacing: Space.x16) {
                VStack(alignment: .leading, spacing: Space.x4) {
                    Text(title)
                        .text(.header, .semibold)
                        .accessibilityAddTraits(.isHeader)
                    if let message {
                        Text(message)
                            .text(.body)
                            .foregroundStyle(theme.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                if Inner.self != EmptyView.self {
                    // As tall as its fields, and the sheet with it, up to
                    // a height every screen has; beyond that they scroll.
                    ScrollView { fields.overlayScrollers() }
                        .scrollBounceBehavior(.basedOnSize)
                        .frame(maxHeight: Size.sheetFields)
                        .fixedSize(horizontal: false, vertical: true)
                }
                HStack(spacing: Space.x8) {
                    actions
                }
                .frame(maxWidth: .infinity, alignment: .trailing)
            }
            .padding(Space.x20)
            .frame(width: width)
            .background(theme.background)
        }

        private var fields: some View {
            VStack(alignment: .leading, spacing: Space.x16) {
                inner
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
    }
}

/// A question with two answers. `destructive` makes the confirming button
/// the danger one; that is the only place a destructive action is red.
struct ConfirmSheet: View {
    @Environment(\.appLanguage) private var lang
    let title: String
    let message: String
    let confirm: String
    var destructive = false
    let action: () -> Void
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        SheetFrame(title: title, message: message, width: Size.dialog) {
        } actions: {
            Button(lang.localized("Cancel")) { dismiss() }
                .buttonStyle(.pill)
                .keyboardShortcut(.cancelAction)
            Button(confirm) {
                dismiss()
                action()
            }
            .buttonStyle(.pill(destructive ? .danger : .primary))
            .keyboardShortcut(.defaultAction)
        }
    }
}
