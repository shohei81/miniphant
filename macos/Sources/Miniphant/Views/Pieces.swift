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
    func label(in lang: AppLanguage.ResolvedLanguage) -> String {
        switch self {
        case .none: ""
        case .working: lang.t("working", "作業中")
        case .attention: lang.t("waits for you", "あなたを待っています")
        case .unseen: lang.t("finished", "完了")
        }
    }
}

/// A mark in the slot reserved for it: the slot keeps its size whatever it
/// holds, so a change of state never moves what is beside it.
struct MarkView: View {
    let mark: Mark
    @Environment(\.appLanguage) private var lang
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
        .accessibilityLabel(mark.label(in: lang))
    }

    private func dot(_ color: Color) -> some View {
        Circle().fill(color).frame(width: Size.mark, height: Size.mark)
    }
}

/// The attention dot by itself, beside a tab's title.
struct AttentionDot: View {
    @Environment(\.appLanguage) private var lang
    @Environment(\.theme) private var theme

    var body: some View {
        Circle()
            .fill(theme.attention)
            .frame(width: Size.mark, height: Size.mark)
            .accessibilityLabel(Mark.attention.label(in: lang))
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
        view.setColors(track: NSColor(theme.pressed), arc: NSColor(theme.secondary))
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
        setAccessibilityLabel(Mark.working.label(in: L10n.now))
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

// MARK: - Lists

/// A row of one line, for the pages of the settings.
struct NavRow: View {
    let icon: Glyph
    let title: String
    let selected: Bool
    let action: () -> Void
    @Environment(\.theme) private var theme

    var body: some View {
        Button(action: action) {
            HStack(spacing: Space.x10) {
                Icon(icon)
                    .foregroundStyle(selected ? theme.ink : theme.secondary)
                Text(title)
                    .text(.name, selected ? .medium : .regular)
                    .lineLimit(1)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
        .buttonStyle(RowStyle(selected: selected))
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

struct RowStyle: ButtonStyle {
    var selected = false

    func makeBody(configuration: Configuration) -> some View {
        configuration.label.rowFace(selected: selected, chosen: configuration.isPressed)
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

// MARK: - Buttons

/// The app's buttons: pills.
struct PillButtonStyle: ButtonStyle {
    enum Kind {
        /// The usual button, on a fill.
        case normal
        /// The one thing a view is for, in ink. At most one per view.
        case primary
        /// Confirms something destructive.
        case danger
        /// Text only, for what leads elsewhere.
        case plain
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
                .background(background, in: RoundedRectangle(cornerRadius: Radius.row))
                .contentShape(RoundedRectangle(cornerRadius: Radius.row))
                .opacity(isEnabled ? 1 : Strength.dimmed)
                .onHover { hovered = $0 }
        }

        private var padding: CGFloat {
            kind == .plain ? Space.x4 : Space.x14
        }

        private var foreground: Color {
            switch kind {
            case .normal: theme.ink
            case .primary: theme.onAccent
            case .danger: theme.onDanger
            case .plain: hovered && isEnabled ? theme.ink : theme.secondary
            }
        }

        private var background: Color {
            let pressed = configuration.isPressed
            switch kind {
            case .normal:
                return isEnabled && (hovered || pressed) ? theme.pressed : theme.fill
            case .primary: return theme.accent.opacity(pressed ? Strength.pressed : 1)
            case .danger: return theme.danger.opacity(pressed ? Strength.pressed : 1)
            case .plain: return .clear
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

/// A button that is only an icon. `label` says what it does, to
/// VoiceOver and as its tooltip; `on` marks what it switches as active.
struct IconButton: View {
    let icon: Glyph
    let label: String
    var on = false
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Icon(icon)
        }
        .buttonStyle(IconButtonStyle(on: on))
        .help(label)
        .accessibilityLabel(label)
        .accessibilityAddTraits(on ? .isSelected : [])
    }
}

struct IconButtonStyle: ButtonStyle {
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
                .foregroundStyle(on ? theme.ink : theme.secondary)
                .frame(width: Size.iconButton, height: Size.iconButton)
                .background(background, in: RoundedRectangle(cornerRadius: Radius.row))
                .contentShape(RoundedRectangle(cornerRadius: Radius.row))
                .opacity(isEnabled ? 1 : Strength.dimmed)
                .onHover { hovered = $0 }
        }

        private var background: Color {
            if isEnabled, configuration.isPressed { return theme.pressed }
            return on || (isEnabled && hovered) ? theme.fill : .clear
        }
    }
}

// MARK: - Menus

/// An item of a menu, with its icon.
struct MenuButton: View {
    let icon: String?
    let title: String
    let action: () -> Void

    init(_ icon: Glyph, _ title: String, action: @escaping () -> Void) {
        self.init(icon: icon.rawValue, title, action: action)
    }

    init(icon: String?, _ title: String, action: @escaping () -> Void) {
        self.icon = icon
        self.title = title
        self.action = action
    }

    var body: some View {
        Button(action: action) {
            Label {
                Text(title)
            } icon: {
                if let image = icon.flatMap({ Icons.image($0, size: Size.icon) }) {
                    Image(nsImage: image)
                }
            }
            .labelStyle(.titleAndIcon)
        }
    }
}

/// Opens the menu of a choice among options. The menu itself is the
/// platform's.
@MainActor
private final class MenuAnchor {
    weak var view: NSView?

    struct Entry {
        let title: String
        let on: Bool
        let action: () -> Void
    }

    /// Opens the menu with the chosen entry over the view.
    func show(_ entries: [Entry]) {
        guard let view else { return }
        let menu = NSMenu()
        menu.autoenablesItems = false
        var chosen: NSMenuItem?
        for entry in entries {
            let target = MenuTarget(entry.action)
            let item = NSMenuItem(
                title: entry.title, action: #selector(MenuTarget.run), keyEquivalent: "")
            item.target = target
            // The item keeps its target alive.
            item.representedObject = target
            item.state = entry.on ? .on : .off
            if entry.on { chosen = item }
            menu.addItem(item)
        }
        // Once the click that asked for it is done with: the menu then
        // follows the pointer by itself, and the button is no longer held.
        Task { @MainActor in
            menu.popUp(positioning: chosen, at: .zero, in: view)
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

/// What can be done with a thing, behind three dots.
struct MoreMenu<Items: View>: View {
    let label: String
    @ViewBuilder let items: Items
    @Environment(\.theme) private var theme

    var body: some View {
        Menu {
            items
        } label: {
            if let dots = Icons.image(Glyph.ellipsis.rawValue, size: Size.icon) {
                Image(nsImage: dots).renderingMode(.template)
            }
        }
        .menuStyle(.button)
        .buttonStyle(.plain)
        .menuIndicator(.hidden)
        .foregroundStyle(theme.secondary)
        .frame(width: Size.iconButton, height: Size.iconButton)
        .contentShape(Rectangle())
        .fixedSize()
        .help(label)
        .accessibilityLabel(label)
    }
}

private struct MenuAnchorView: NSViewRepresentable {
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

// MARK: - Wells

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
    @Environment(\.theme) private var theme

    var body: some View {
        ScrollView(wraps ? .vertical : maxLines == nil ? .horizontal : [.horizontal, .vertical]) {
            Text(text)
                .mono()
                .textSelection(.enabled)
                .fixedSize(horizontal: !wraps, vertical: true)
                .overlayScrollers()
                .padding(.horizontal, Space.x12)
                .padding(.vertical, Space.x10)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .frame(maxHeight: maxLines.map { CGFloat($0) * theme.mono.lineHeight + Space.x20 })
        .fixedSize(horizontal: false, vertical: true)
        .background(theme.fill, in: RoundedRectangle(cornerRadius: Radius.row))
    }
}

// MARK: - Settings

/// A section of a settings page: a label above a group.
struct SettingsSection<Content: View>: View {
    let label: String
    @ViewBuilder let content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: Space.x8) {
            DetailText(label, style: .label)
                .accessibilityAddTraits(.isHeader)
            SettingsGroup { content }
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
                        if child.id != children.first?.id {
                            Line().padding(.leading, Space.x16)
                        }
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
            let shape = RoundedRectangle(cornerRadius: Radius.panel)
            inner
                .background(theme.card, in: shape)
                .overlay(shape.strokeBorder(theme.line, lineWidth: Size.line))
        }
    }
}

/// A row of a settings group: an icon, a label, optionally a second line, and
/// one control at the right.
struct SettingsRow<Control: View>: View {
    let icon: Glyph
    let label: String
    var detail: String?
    /// The second line is a path.
    var isPath = false
    /// The second line says what is wrong.
    var failed = false
    @ViewBuilder let control: Control
    @Environment(\.theme) private var theme

    var body: some View {
        HStack(spacing: Space.x12) {
            Icon(icon).foregroundStyle(theme.secondary)
            VStack(alignment: .leading, spacing: 0) {
                Text(label)
                    .font(TextStyle.name.font())
                    .frame(minHeight: TextStyle.body.lineHeight)
                if let detail {
                    Group {
                        if isPath {
                            Text(detail).mono(size: TextStyle.detail.size)
                        } else {
                            Text(detail).text(.detail)
                        }
                    }
                    .foregroundStyle(failed ? theme.danger : theme.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            control
        }
        .padding(.horizontal, Space.x16)
        .padding(.vertical, Space.x8)
        .frame(minHeight: Size.settingsRow)
        .accessibilityElement(children: .contain)
    }
}

extension SettingsRow where Control == EmptyView {
    init(icon: Glyph, label: String, detail: String? = nil) {
        self.init(icon: icon, label: label, detail: detail) {}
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
                .fill(.white)
                .padding(inset)
                .frame(width: Size.switchHeight, height: Size.switchHeight)
                .frame(width: Size.switchWidth, alignment: isOn ? .trailing : .leading)
                .background(isOn ? theme.accent : theme.pressed, in: Capsule())
                .contentShape(Capsule())
        }
        .buttonStyle(.plain)
        .opacity(isEnabled ? 1 : Strength.dimmed)
        .accessibilityLabel(label)
        .accessibilityValue(isOn ? lang.t("On", "オン") : lang.t("Off", "オフ"))
        .accessibilityAddTraits(.isToggle)
    }
}

/// A choice of two or three, all of them on show.
struct Segments<Value: Hashable>: View {
    let label: String
    let selection: Value
    let options: [SelectOption<Value>]
    let choose: (Value) -> Void
    @Environment(\.theme) private var theme

    var body: some View {
        HStack(spacing: 0) {
            ForEach(options, id: \.value) { option in
                let on = option.value == selection
                Button {
                    if !on { choose(option.value) }
                } label: {
                    Text(option.title)
                        .font(TextStyle.body.font(on ? .medium : .regular))
                        .foregroundStyle(on ? theme.ink : theme.secondary)
                        .padding(.horizontal, Space.x10)
                        .frame(height: Space.x24)
                        .background(
                            on ? theme.pressed : .clear, in: RoundedRectangle(cornerRadius: 6)
                        )
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(on ? .isSelected : [])
            }
        }
        .padding(Space.x2)
        .background(theme.fill, in: RoundedRectangle(cornerRadius: Radius.row))
        .fixedSize()
        .accessibilityElement(children: .contain)
        .accessibilityLabel(label)
    }
}

/// One option of a `Select`.
struct SelectOption<Value: Hashable> {
    let value: Value
    let title: String
}

/// A choice among a few options: the chosen one on a button, the rest in the
/// platform's menu.
struct Select<Value: Hashable>: View {
    let label: String
    @Binding var selection: Value
    let options: [SelectOption<Value>]
    /// Takes the width it is given, like a field, instead of its own.
    var wide = false
    @Environment(\.theme) private var theme
    @Environment(\.isEnabled) private var isEnabled
    @ViewState private var anchor = MenuAnchor()

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: Radius.row)
        Button {
            anchor.show(entries)
        } label: {
            HStack(spacing: Space.x6) {
                Text(options.first { $0.value == selection }?.title ?? "")
                    .font(TextStyle.body.font(.medium))
                    .lineLimit(1)
                    .frame(maxWidth: wide ? .infinity : nil, alignment: .leading)
                Icon(.chevronsUpDown, size: Size.smallIcon)
            }
            .padding(.horizontal, Space.x14)
            .frame(height: Size.button)
            .background(theme.fill, in: shape)
            .contentShape(shape)
        }
        .buttonStyle(.plain)
        .background(MenuAnchorView(anchor: anchor))
        .opacity(isEnabled ? 1 : Strength.dimmed)
        .accessibilityLabel(label)
        .accessibilityValue(options.first { $0.value == selection }?.title ?? "")
    }

    private var entries: [MenuAnchor.Entry] {
        options.map { option in
            .init(title: option.title, on: option.value == selection) {
                selection = option.value
            }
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
                RoundedRectangle(cornerRadius: Radius.row)
                    .strokeBorder(theme.line, lineWidth: Size.line)
            )
            .opacity(isEnabled ? 1 : Strength.dimmed)
    }
}

/// A text field in a hairline box, its prompt in tertiary. `secure` hides
/// what is typed.
struct TextBox: View {
    /// What the field is for, to VoiceOver; the visible label sits above it.
    let label: String
    var prompt = ""
    @Binding var text: String
    var secure = false
    @Environment(\.theme) private var theme

    var body: some View {
        // An empty prompt keeps the label from standing in as one.
        let prompt = Text(prompt).foregroundStyle(theme.tertiary)
        Group {
            if secure {
                SecureField(label, text: $text, prompt: prompt)
            } else {
                TextField(label, text: $text, prompt: prompt)
            }
        }
        .labelsHidden()
        .accessibilityLabel(label)
        .fieldBox()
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

/// One direct sentence about what failed, under the thing that failed.
struct ErrorLine: View {
    let message: String
    var style = TextStyle.body
    @Environment(\.theme) private var theme

    var body: some View {
        Text(message)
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

/// Moves the AppKit scroll view that `ScrollerProbe` is in by a distance, which
/// SwiftUI cannot, and tells of the user's own scrolling.
@MainActor
final class Scroller {
    fileprivate weak var probe: NSView?
    var onScroll: (() -> Void)?

    /// Half of what is on show, for the keys that move by that much.
    var half: CGFloat { (probe?.enclosingScrollView?.contentView.bounds.height ?? 0) / 2 }

    /// Whether that moved anything: not where there is nothing left to scroll.
    @discardableResult
    func scroll(by distance: CGFloat) -> Bool {
        guard let view = probe?.enclosingScrollView, let document = view.documentView else {
            return false
        }
        let clip = view.contentView
        // The title bar lies over the top of a view that reaches under it.
        let least = -view.contentInsets.top
        let most = max(
            least, document.frame.height + view.contentInsets.bottom - clip.bounds.height)
        // The document is flipped, as SwiftUI lays it out.
        let y = min(max(least, clip.bounds.minY + distance), most)
        // A rest of a point or two shows nothing new.
        guard abs(y - clip.bounds.minY) >= Space.x4 else { return false }
        clip.scroll(to: CGPoint(x: clip.bounds.minX, y: y))
        view.reflectScrolledClipView(clip)
        onScroll?()
        return true
    }
}

struct ScrollerProbe: NSViewRepresentable {
    let scroller: Scroller

    func makeNSView(context: Context) -> Probe {
        let probe = Probe()
        probe.scroller = scroller
        scroller.probe = probe
        return probe
    }

    func updateNSView(_ probe: Probe, context: Context) {}

    final class Probe: NSView {
        weak var scroller: Scroller?

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            NotificationCenter.default.removeObserver(self)
            guard window != nil, let view = enclosingScrollView else { return }
            NotificationCenter.default.addObserver(
                self, selector: #selector(scrolled),
                name: NSScrollView.didLiveScrollNotification, object: view)
        }

        @objc private func scrolled() { scroller?.onScroll?() }
    }
}

// MARK: - Codes

/// A QR code for a camera to read, black for a white ground in either theme:
/// not every scanner reads a code that is light on dark.
struct QRCode: View {
    /// Rows of modules, true where one is dark. The quiet zone around them is
    /// whoever draws the ground's.
    private let modules: [[Bool]]
    @Environment(\.displayScale) private var scale

    init(text: String) {
        modules = qrModules(of: text)
    }

    var body: some View {
        // Each module is a whole number of device pixels, or some would come
        // out wider than others.
        let count = CGFloat(max(1, modules.count))
        let side = max(1, (Size.code * scale / count).rounded(.down)) / scale
        Canvas { context, _ in
            // One path for all of them, so neighbours leave no seam.
            var dark = Path()
            for (y, row) in modules.enumerated() {
                for (x, module) in row.enumerated() where module {
                    dark.addRect(
                        CGRect(
                            x: CGFloat(x) * side, y: CGFloat(y) * side, width: side, height: side))
                }
            }
            context.fill(dark, with: .color(.black))
        }
        .frame(width: side * count, height: side * count)
        .accessibilityLabel(L10n.now.t("QR code", "QRコード"))
    }
}

// MARK: - Connecting

/// What a machine or a device is, large, on a tile.
struct Badge: View {
    let icon: String
    @Environment(\.theme) private var theme

    var body: some View {
        Icon(icon, size: 28)
            .foregroundStyle(theme.ink)
            .frame(width: Size.badge, height: Size.badge)
            .background(theme.fill, in: RoundedRectangle(cornerRadius: Radius.panel))
    }
}

/// Six digits that two screens show, in two groups of three.
struct Digits: View {
    let number: String
    @Environment(\.theme) private var theme

    var body: some View {
        HStack(spacing: Space.x16) {
            ForEach(Array(number.split(separator: " ").enumerated()), id: \.offset) { _, group in
                Text(group)
            }
        }
        .font(.system(size: 44, weight: .semibold))
        .monospacedDigit()
        .tracking(1.8)
        .foregroundStyle(theme.ink)
        .frame(height: 52)
        .fixedSize()
        // One digit after the other, as they are compared.
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(number.map(String.init).joined(separator: " "))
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
            Button(lang.t("Cancel", "キャンセル")) { dismiss() }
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
