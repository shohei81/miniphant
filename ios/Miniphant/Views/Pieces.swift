import MphantFFI
import SwiftUI

// One implementation of each piece of docs/visual-design.md, used everywhere.

// MARK: - Marks

/// What a row's one trailing slot holds: the first that applies.
enum Mark: Equatable {
    case working
    case attention
    /// Finished, not yet seen.
    case unseen
    case age(String)
    case none

    var label: String {
        switch self {
        case .working: String(localized: "working")
        case .attention: String(localized: "waits for you")
        case .unseen: String(localized: "finished")
        case .age, .none: ""
        }
    }

    /// The mark of a session by its status, else the age of its last activity.
    static func of(_ session: Session, now: Date = .now) -> Mark {
        switch session.status {
        case .working: .working
        case .blocked: .attention
        case .done: .unseen
        case .idle, .unknown: age(session.activeAt, now: now)
        }
    }

    /// The age of something last active at `activeAt` (Unix seconds).
    static func age(_ activeAt: UInt64?, now: Date = .now) -> Mark {
        guard let activeAt else { return .none }
        return .age(ageText(seconds: now.timeIntervalSince1970 - Double(activeAt)))
    }
}

/// How long ago something was, in one short unit.
func ageText(seconds: Double) -> String {
    let minutes = Int(max(seconds, 0)) / 60
    return switch minutes {
    case 0: String(localized: "now")
    case ..<60: String(localized: "\(minutes) min")
    case ..<(24 * 60): String(localized: "\(minutes / 60) h")
    case ..<(7 * 24 * 60): String(localized: "\(minutes / (24 * 60)) d")
    default: String(localized: "\(minutes / (7 * 24 * 60)) w")
    }
}

/// A turning ring, the one thing that moves.
struct Spinner: View {
    var size: CGFloat = 14
    @Environment(\.accessibilityReduceMotion) private var still

    var body: some View {
        TimelineView(.animation(paused: still)) { context in
            let turn = context.date.timeIntervalSinceReferenceDate.truncatingRemainder(
                dividingBy: 0.9)
            ZStack {
                Circle().stroke(Theme.fillPressed, lineWidth: 1.75)
                Circle().trim(from: 0, to: 0.27)
                    .stroke(Theme.secondary, style: StrokeStyle(lineWidth: 1.75, lineCap: .round))
                    .rotationEffect(.degrees(turn / 0.9 * 360))
            }
        }
        .frame(width: size, height: size)
        .accessibilityElement()
        .accessibilityLabel("Working")
    }
}

struct Dot: View {
    var color = Theme.ink

    var body: some View {
        Circle().fill(color).frame(width: Size.dot, height: Size.dot)
    }
}

struct MarkView: View {
    let mark: Mark

    var body: some View {
        Group {
            switch mark {
            case .working: Spinner()
            case .attention: Dot(color: Theme.attention)
            case .unseen: Dot()
            case .age(let text): Text(text).type(.caption).foregroundStyle(Theme.tertiary)
            case .none: Color.clear.frame(height: 1)
            }
        }
        .frame(minWidth: Size.slot, alignment: .trailing)
    }
}

/// An agent's mark on a square of its own, at the head of a session's row.
struct AgentTile: View {
    let agent: String?

    var body: some View {
        AgentMark(agent: agent, size: 20)
            .foregroundStyle(Theme.ink)
            .frame(minWidth: Size.tile, minHeight: Size.tile)
            .background(Theme.fill, in: RoundedRectangle(cornerRadius: Radius.field))
    }
}

/// A large icon on a tile, over what a page or a card is about.
struct Badge: View {
    let symbol: Symbol
    let size: CGFloat
    var color = Theme.ink

    var body: some View {
        Icon(symbol, size: size / 2)
            .foregroundStyle(color)
            .frame(minWidth: size, minHeight: size)
            .background(Theme.fill, in: RoundedRectangle(cornerRadius: Radius.panel))
            .accessibilityHidden(true)
    }
}

// MARK: - Rows

/// The name, one trailing slot, and what else is known on a second line,
/// after an icon where there is one.
struct Row: View {
    var symbol: Symbol?
    let name: String
    var detail: String?
    var note: String?

    var body: some View {
        HStack(spacing: Space.x12) {
            if let symbol { Icon(symbol).foregroundStyle(Theme.secondary) }
            VStack(alignment: .leading, spacing: Space.x2) {
                Text(verbatim: name).type(.content).foregroundStyle(Theme.ink)
                    .truncationMode(.middle)
                if let detail {
                    Text(verbatim: detail).type(.caption).foregroundStyle(Theme.secondary)
                        .truncationMode(.head)
                }
            }
            .lineLimit(1)
            Spacer(minLength: 0)
            if let note {
                Text(verbatim: note).type(.caption).foregroundStyle(Theme.tertiary)
            }
        }
        .padding(.vertical, Space.x8)
        .frame(minHeight: Size.row)
        .padding(.horizontal, Space.x16)
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
    }
}

/// The name of a group of cards or rows, quiet, above it.
struct SectionHeader<Trailing: View>: View {
    let text: String
    @ViewBuilder let trailing: Trailing

    var body: some View {
        HStack(spacing: Space.x8) {
            Text(verbatim: text).accessibilityAddTraits(.isHeader)
            Spacer(minLength: 0)
            trailing
        }
        .type(.caption)
        .foregroundStyle(Theme.secondary)
    }
}

extension SectionHeader where Trailing == EmptyView {
    init(_ text: String) {
        self.init(text: text) { EmptyView() }
    }
}

/// An empty list: one short line of secondary text.
struct EmptyLine: View {
    let text: LocalizedStringResource

    var body: some View {
        Text(text)
            .type(.control)
            .foregroundStyle(Theme.secondary)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(Space.x16)
    }
}

/// A page with nothing on it yet: what is missing, and what to do about it.
struct EmptyPage<Actions: View>: View {
    let symbol: Symbol
    let title: LocalizedStringResource
    var detail: String?
    @ViewBuilder let actions: Actions

    var body: some View {
        VStack(spacing: Space.x12) {
            Icon(symbol, size: 40).foregroundStyle(Theme.tertiary).padding(.bottom, Space.x4)
            VStack(spacing: Space.x6) {
                Text(title).type(.headline).foregroundStyle(Theme.ink)
                if let detail {
                    Text(verbatim: detail).type(.detail).foregroundStyle(Theme.secondary)
                        .padding(.horizontal, Space.x12)
                }
            }
            .multilineTextAlignment(.center)
            actions.padding(.top, Space.x4)
        }
        .padding(.horizontal, Space.x16)
        .padding(.bottom, 40)
        .measured(Size.alone)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// Opens this app's page in the system's settings.
@MainActor
func openSystemSettings() {
    if let url = URL(string: UIApplication.openSettingsURLString) { UIApplication.shared.open(url) }
}

/// What failed, in one direct sentence in red under the thing that failed.
struct ErrorLine: View {
    let text: String

    var body: some View {
        Text(text)
            .type(.control)
            .foregroundStyle(Theme.danger)
            .frame(maxWidth: .infinity, alignment: .leading)
            .textSelection(.enabled)
    }
}

/// A spinner leading the line it belongs to.
struct LoadingLine: View {
    private let text: Text

    init(text: LocalizedStringResource) { self.text = Text(text) }

    /// What a program says it does, in its own words.
    init(verbatim: String) { text = Text(verbatim: verbatim) }

    var body: some View {
        HStack(spacing: Space.x8) {
            Spinner()
            text.type(.control).foregroundStyle(Theme.secondary)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// Exact text on a surface of its own, such as a command or an error in a
/// program's words.
struct Well: View {
    let text: String
    /// Its lines wrap at the well's width instead of scrolling sideways.
    var wraps = false

    var body: some View {
        Group {
            if wraps {
                line
            } else {
                ScrollView(.horizontal, showsIndicators: false) { line }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Theme.code, in: RoundedRectangle(cornerRadius: Radius.control))
    }

    private var line: some View {
        Text(verbatim: text)
            .type(.mono)
            .foregroundStyle(Theme.ink)
            .textSelection(.enabled)
            .padding(.horizontal, Space.x12)
            .padding(.vertical, Space.x10)
    }
}

// MARK: - Panels and cards

private struct Panel: ViewModifier {
    let surface: Theme.Token
    let floats: Bool
    @Environment(\.colorScheme) private var scheme

    func body(content: Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: Radius.panel)
        content.clipShape(shape)
            // Of the surface alone, or every word on it had a shadow too.
            .background {
                shape.fill(surface)
                    .shadow(color: floats ? Theme.shadow(scheme) : .clear, radius: 12, y: 4)
            }
            .overlay(shape.stroke(Theme.line, lineWidth: Size.hairline))
    }
}

extension View {
    /// The one kind of panel: raised, a hairline around it, and a shadow only
    /// where it floats over other content.
    func panel(_ surface: Theme.Token = Theme.raised, floats: Bool = false) -> some View {
        modifier(Panel(surface: surface, floats: floats))
    }
}

/// A card of rows, split by hairlines that begin where the rows' words do.
/// Each row draws the one under itself; the last one's falls outside the
/// card and is cut off.
struct CardGroup<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        VStack(spacing: 0) { content }
            .padding(.bottom, -Size.hairline)
            .panel(Theme.card)
    }
}

/// A row of a card: an icon, what it is, a second line where there is more
/// to say, and a value and one control at the right. A value the title leaves
/// no room for stands under it.
struct CardRow<Control: View>: View {
    var symbol: Symbol?
    let title: String
    var detail: String?
    var value: RowValue?
    /// It ends or removes something.
    var destructive = false
    @ViewBuilder let control: Control

    var body: some View {
        HStack(spacing: Space.x14) {
            if let symbol {
                Icon(symbol).foregroundStyle(destructive ? Theme.danger : Theme.secondary)
            }
            HStack(spacing: value == nil ? Space.x14 : Space.x6) {
                words.frame(maxWidth: .infinity, alignment: .leading)
                control
            }
        }
        .padding(.vertical, 9)
        .frame(minHeight: Size.row)
        .overlay(alignment: .bottom) {
            Hairline().padding(.leading, symbol == nil ? 0 : 20 + Space.x14)
                .padding(.trailing, -Space.x14)
        }
        .padding(.leading, Space.x16)
        .padding(.trailing, Space.x14)
        .contentShape(Rectangle())
    }

    @ViewBuilder
    private var words: some View {
        let title = Text(verbatim: title).type(.content)
            .foregroundStyle(destructive ? Theme.danger : Theme.ink)
        let detail = detail.map {
            Text(verbatim: $0).type(.caption).foregroundStyle(Theme.secondary)
        }
        if let value {
            TitleAndValue {
                title
                value
                detail
            }
        } else {
            VStack(alignment: .leading, spacing: TitleAndValue.spacing) {
                title
                detail
            }
        }
    }
}

extension CardRow where Control == EmptyView {
    init(
        symbol: Symbol? = nil, title: String, detail: String? = nil, value: RowValue? = nil,
        destructive: Bool = false
    ) {
        self.init(
            symbol: symbol, title: title, detail: detail, value: value, destructive: destructive
        ) { EmptyView() }
    }
}

/// What is set or chosen in a row, on one line; an agent with its mark.
struct RowValue: View {
    let text: String
    /// `.some(nil)` is a shell's.
    var mark: String??

    var body: some View {
        HStack(spacing: Space.x6) {
            if let mark { AgentMark(agent: mark, size: 16) }
            Text(verbatim: text).type(.detail).lineLimit(1).truncationMode(.middle)
        }
        .foregroundStyle(Theme.secondary)
    }
}

/// A title, its value and maybe a line under the title: the value stands at
/// the right as long as both fit on one line whole, else under the others.
struct TitleAndValue: Layout {
    static let spacing: CGFloat = 3

    private func arranged(_ views: Subviews, in width: CGFloat) -> (size: CGSize, places: [CGRect])
    {
        let (title, value) = (views[0], views[1])
        let ideal = value.sizeThatFits(.unspecified)
        let isBeside =
            title.sizeThatFits(.unspecified).width + Space.x8 + ideal.width <= width
        let column = isBeside ? width - ideal.width - Space.x8 : width
        var places = Array(repeating: CGRect.zero, count: views.count)
        var height: CGFloat = 0
        for index in isBeside ? [0, 2] : [0, 2, 1] where index < views.count {
            let size = views[index].sizeThatFits(ProposedViewSize(width: column, height: nil))
            if height > 0 { height += Self.spacing }
            places[index] = CGRect(origin: CGPoint(x: 0, y: height), size: size)
            height += size.height
        }
        if isBeside {
            height = max(height, ideal.height)
            places[1] = CGRect(
                x: width - ideal.width, y: (height - ideal.height) / 2, width: ideal.width,
                height: ideal.height)
        }
        return (CGSize(width: width, height: height), places)
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let whole = [0, 1].map { subviews[$0].sizeThatFits(.unspecified).width }.reduce(Space.x8, +)
        let width = proposal.width.map { $0.isFinite ? $0 : whole } ?? whole
        return arranged(subviews, in: width).size
    }

    func placeSubviews(
        in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
    ) {
        for (view, place) in zip(subviews, arranged(subviews, in: bounds.width).places) {
            view.place(
                at: CGPoint(x: bounds.minX + place.minX, y: bounds.minY + place.minY),
                proposal: ProposedViewSize(place.size))
        }
    }
}

/// The sign that a row leads to a page of its own.
struct Leads: View {
    var body: some View {
        Icon(.chevronRight, size: 18).foregroundStyle(Theme.tertiary)
    }
}

/// The check on the row that is chosen among a few.
struct Chosen: View {
    let chosen: Bool

    var body: some View {
        Icon(.check).foregroundStyle(Theme.accent).opacity(chosen ? 1 : 0)
    }
}

/// A row of a card that can be pressed.
struct CardButtonStyle: ButtonStyle {
    @Environment(\.isEnabled) private var enabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .opacity(enabled ? 1 : 0.5)
            .background(configuration.isPressed ? Theme.fillPressed : Theme.clear)
            .answersPointer(RoundedRectangle(cornerRadius: Radius.field))
    }
}

/// A row in a panel: the panel's own surface until it is pressed.
struct RowStyle: ButtonStyle {
    /// It is what Return would take.
    var chosen = false
    @Environment(\.isEnabled) private var enabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .padding(.horizontal, Space.x10)
            .frame(minHeight: Size.row)
            .background(
                configuration.isPressed || chosen ? Theme.fillPressed : Theme.clear,
                in: RoundedRectangle(cornerRadius: Radius.field)
            )
            .opacity(enabled ? 1 : 0.5)
            .contentShape(Rectangle())
            .answersPointer(RoundedRectangle(cornerRadius: Radius.field))
    }
}

/// A page of cards that scrolls.
struct CardPage<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.x20) { content }
                .padding(.horizontal, Space.x16)
                .padding(.top, Space.x8)
                .padding(.bottom, Space.x24)
                .measured(Size.form + 2 * Space.x16)
        }
        .scrollDismissesKeyboard(.interactively)
    }
}

/// Cards under a quiet name, and under them what there is to know about them.
struct CardSection<Content: View>: View {
    var title: String?
    var footer: String?
    @ViewBuilder let content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: Space.x8) {
            if let title { SectionHeader(title).padding(.horizontal, Space.x16) }
            content
            if let footer {
                Text(verbatim: footer).type(.caption).foregroundStyle(Theme.secondary)
                    .padding(.horizontal, Space.x16)
            }
        }
    }
}

// MARK: - Controls

/// Rounded-rectangle buttons, 48 tall, or small beside something.
struct PillStyle: ButtonStyle {
    enum Kind {
        case standard, primary, danger
    }

    var kind = Kind.standard
    var height = Size.button
    var fullWidth = true
    @Environment(\.isEnabled) private var enabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .type(height < Size.field ? .controlStrong : .button)
            .multilineTextAlignment(.center)
            .foregroundStyle(foreground)
            .padding(.horizontal, height < Size.field ? Space.x12 : Space.x16)
            .padding(.vertical, Space.x6)
            .frame(maxWidth: fullWidth ? .infinity : nil, minHeight: height)
            .background(
                background(configuration.isPressed),
                in: RoundedRectangle(cornerRadius: Radius.field)
            )
            .contentShape(RoundedRectangle(cornerRadius: Radius.field))
            .answersPointer(RoundedRectangle(cornerRadius: Radius.field))
    }

    private var foreground: Theme.Token {
        guard enabled else { return Theme.tertiary }
        return switch kind {
        case .standard: Theme.ink
        case .primary: Theme.onAccent
        case .danger: Theme.danger
        }
    }

    private func background(_ pressed: Bool) -> some ShapeStyle {
        kind == .primary && enabled
            ? Theme.accent.opacity(pressed ? 0.85 : 1)
            : (pressed ? Theme.fillPressed : Theme.fill).opacity(1)
    }
}

extension ButtonStyle where Self == PillStyle {
    static var pill: PillStyle { PillStyle() }
    static func pill(_ kind: PillStyle.Kind, height: CGFloat = Size.button) -> PillStyle {
        PillStyle(kind: kind, height: height)
    }
    /// As wide as its words, beside something else.
    static var smallPill: PillStyle { PillStyle(height: Size.smallButton, fullWidth: false) }
}

extension ButtonStyle where Self == CardButtonStyle {
    static var cardRow: CardButtonStyle { CardButtonStyle() }
}

/// Icons side by side on one capsule: what a page's header holds at its ends.
struct Capsules<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        HStack(spacing: -Space.x2) { content }
            .background(Theme.fill, in: Capsule())
    }
}

/// An icon to press, as large as a finger needs.
struct IconButton: View {
    let symbol: Symbol
    let label: LocalizedStringKey
    var size: CGFloat = 22
    let action: () -> Void

    init(
        _ symbol: Symbol, _ label: LocalizedStringKey, size: CGFloat = 22,
        action: @escaping () -> Void
    ) {
        self.symbol = symbol
        self.label = label
        self.size = size
        self.action = action
    }

    var body: some View {
        Button(action: action) { IconSpot(symbol: symbol, size: size) }
            .buttonStyle(.plain)
            .answersPointer(Circle())
            .accessibilityLabel(label)
    }
}

/// The icon of a button or a menu in the place a finger needs.
struct IconSpot: View {
    let symbol: Symbol
    var size: CGFloat = 22
    @Environment(\.isEnabled) private var enabled

    var body: some View {
        Icon(symbol, size: size)
            .foregroundStyle(enabled ? Theme.ink : Theme.tertiary)
            .frame(width: Size.iconButton, height: Size.iconButton)
            .contentShape(Rectangle())
    }
}

/// A choice between two or three things that fill the page below it.
struct Segments<Value: Hashable>: View {
    let options: [(value: Value, label: String)]
    @Binding var selection: Value

    var body: some View {
        HStack(spacing: 0) {
            ForEach(options, id: \.value) { option in
                let selected = option.value == selection
                Button {
                    selection = option.value
                } label: {
                    Text(verbatim: option.label)
                        .type(selected ? .controlStrong : .control)
                        .lineLimit(1)
                        .foregroundStyle(selected ? Theme.ink : Theme.secondary)
                        .frame(maxWidth: .infinity, minHeight: Size.control)
                        .background(
                            selected ? Theme.fillPressed : Theme.clear,
                            in: RoundedRectangle(cornerRadius: Radius.control)
                        )
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(selected ? .isSelected : [])
            }
        }
        .padding(Space.x4)
        .background(Theme.fill, in: RoundedRectangle(cornerRadius: Radius.field))
        .sensoryFeedback(.selection, trigger: selection)
    }
}

/// What narrows a list, outlined until it is chosen.
struct ChipLabel: View {
    var label: String?
    var symbol: Symbol?
    var leads: Symbol?
    let selected: Bool

    var body: some View {
        HStack(spacing: Space.x6) {
            if let symbol { Icon(symbol, size: 16) }
            if let label {
                Text(verbatim: label).type(selected ? .controlStrong : .control).lineLimit(1)
            }
            if let leads { Icon(leads, size: 14) }
        }
        .foregroundStyle(selected ? Theme.ink : Theme.secondary)
        .padding(.horizontal, label == nil ? Space.x10 : Space.x12)
        .frame(minHeight: Size.control)
        .background(selected ? Theme.fill : Theme.clear, in: Capsule())
        .overlay(Capsule().strokeBorder(selected ? Theme.clear : Theme.line, lineWidth: 1))
        // As tall as a finger needs, drawn or not.
        .padding(.vertical, Space.x6)
        .contentShape(Rectangle())
        .padding(.vertical, -Space.x6)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

struct Chip: View {
    let label: String
    var symbol: Symbol?
    let selected: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) { ChipLabel(label: label, symbol: symbol, selected: selected) }
            .buttonStyle(.plain)
            .answersPointer(Capsule())
    }
}

/// A one-line field on a fill, with a glass when it searches and a cross to
/// empty it.
struct FieldBox: View {
    let placeholder: LocalizedStringResource
    @Binding var text: String
    var searches = false
    /// It came up to be written into.
    var takesKeyboard = false
    var keys: Keys?
    var submit: () -> Void = {}
    @FocusState private var focused: Bool

    var body: some View {
        HStack(spacing: Space.x10) {
            if searches { Icon(.search, size: 18).foregroundStyle(Theme.tertiary) }
            TextField(text: $text) { Text(placeholder).foregroundStyle(Theme.tertiary) }
                .accessibilityLabel(placeholder)
                .type(.content)
                .foregroundStyle(Theme.ink)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .submitLabel(searches ? .search : .done)
                .onSubmit(submit)
                .focused($focused)
                .onAppear { if takesKeyboard { focused = true } }
                .takesKeys(keys, has: focused) { focused = true }
            if searches, !text.isEmpty {
                Button {
                    text = ""
                } label: {
                    Icon(.x, size: 16).foregroundStyle(Theme.tertiary)
                        .frame(width: 28, height: Size.field).contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Clear")
            }
        }
        .padding(.horizontal, Space.x12)
        .frame(minHeight: Size.field)
        .background(Theme.fill, in: RoundedRectangle(cornerRadius: Radius.field))
    }
}

/// A field of a form, its name quiet above it.
struct LabelledField<Field: View>: View {
    let label: LocalizedStringKey
    @ViewBuilder let field: Field

    var body: some View {
        VStack(alignment: .leading, spacing: Space.x6) {
            Text(label).type(.caption).foregroundStyle(Theme.secondary).accessibilityHidden(true)
            field
                .accessibilityLabel(label)
                .type(.content)
                .foregroundStyle(Theme.ink)
                .padding(.horizontal, Space.x12)
                .frame(minHeight: Size.field)
                .background(Theme.fill, in: RoundedRectangle(cornerRadius: Radius.field))
        }
    }
}

/// A switch in the app's accent.
struct Switch: View {
    let label: String
    @Binding var isOn: Bool
    @Environment(\.palette) private var palette

    var body: some View {
        Toggle(isOn: $isOn) { Text(verbatim: label) }
            .labelsHidden()
            .tint(Color(hex: palette.accent))
    }
}

struct CopyButton: View {
    let text: String
    var label: LocalizedStringKey = "Copy"
    @ViewState private var copied = false

    var body: some View {
        Button {
            UIPasteboard.general.string = text
            copied = true
        } label: {
            HStack(spacing: Space.x6) {
                Icon(copied ? .check : .copy, size: 16)
                Text(copied ? "Copied" : label)
            }
            .frame(minHeight: Size.control)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .sensoryFeedback(.success, trigger: copied) { _, now in now }
        .task(id: copied) {
            guard copied else { return }
            try? await Task.sleep(for: .seconds(2))
            copied = false
        }
    }
}

/// `+N −N`, for a file, a step or a whole tree.
struct Counts: View {
    let added: UInt32
    let removed: UInt32

    var body: some View {
        HStack(spacing: Space.x4) {
            if added > 0 || removed == 0 {
                Text(verbatim: "+\(added)").foregroundStyle(Theme.addedText)
            }
            if removed > 0 { Text(verbatim: "−\(removed)").foregroundStyle(Theme.removedText) }
        }
        .type(.caption)
        .monospacedDigit()
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(Int(added)) added, \(Int(removed)) removed")
    }
}

/// A hairline over the full width, or the full height.
struct Hairline: View {
    var vertical = false

    var body: some View {
        Rectangle().fill(Theme.line)
            .frame(width: vertical ? Size.hairline : nil, height: vertical ? nil : Size.hairline)
    }
}

/// Where a page stands, and the app it belongs to.
struct Column: Equatable {
    let place: Columns.Place
    let model: AppModel

    static func == (one: Column, other: Column) -> Bool { one.place == other.place }

    /// Whether the page has room at its sides.
    var isWide: Bool { place != .only }
}

private struct ColumnKey: EnvironmentKey {
    static let defaultValue: Column? = nil
}

extension EnvironmentValues {
    /// `nil` in the lists.
    var column: Column? {
        get { self[ColumnKey.self] }
        set { self[ColumnKey.self] = newValue }
    }
}

private struct Measured: ViewModifier {
    let most: CGFloat
    @Environment(\.column) private var column

    func body(content: Content) -> some View {
        let most = column?.isWide == true ? most : nil
        content.frame(maxWidth: most).frame(maxWidth: most == nil ? nil : .infinity)
    }
}

extension View {
    /// Asks before something that cannot be undone. On an iPad the question
    /// points at the button or row it came from (`at`), on a phone it belongs to
    /// the page: each place has it, and one of the two shows it.
    @ViewBuilder
    func asks<Answers: View, Message: View>(
        _ title: LocalizedStringKey, isPresented: Binding<Bool>, at control: Bool,
        @ViewBuilder answers: () -> Answers, @ViewBuilder message: () -> Message
    ) -> some View {
        if control == (UIDevice.current.userInterfaceIdiom == .pad) {
            confirmationDialog(
                title, isPresented: isPresented, titleVisibility: .visible, actions: answers,
                message: message)
        } else {
            self
        }
    }

    /// Under a pointer it is lit as the system's buttons are.
    func answersPointer(_ shape: some Shape) -> some View {
        contentShape(.hoverEffect, shape).hoverEffect(.highlight)
    }

    /// No wider than `most` and in the middle, in a window with columns.
    func measured(_ most: CGFloat) -> some View { modifier(Measured(most: most)) }
}

/// The arrow back to where the page came from, or the cross that leaves it.
struct BackButton: View {
    var symbol = Symbol.chevronLeft
    /// Where it leads when that is not the page before.
    var goBack: (() -> Void)?
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        IconButton(symbol, "Back") { if let goBack { goBack() } else { dismiss() } }
    }
}

/// The app's own arrow in place of the system's switches the swipe from the
/// edge off with it; this switches it on again.
private struct SwipesBack: UIViewControllerRepresentable {
    /// Of its column.
    let isFirst: Bool
    /// What is on the page goes back by it first.
    let instead: (() -> Void)?

    func makeUIViewController(context: Context) -> Controller { Controller() }
    func updateUIViewController(_ controller: Controller, context: Context) {
        controller.isFirst = isFirst
        controller.instead = instead
    }

    final class Controller: UIViewController, UIGestureRecognizerDelegate {
        override func viewDidAppear(_ animated: Bool) {
            super.viewDidAppear(animated)
            navigationController?.interactivePopGestureRecognizer?.delegate = self
        }

        var isFirst = false
        var instead: (() -> Void)?

        func gestureRecognizerShouldBegin(_ gesture: UIGestureRecognizer) -> Bool {
            // On the first page there is nowhere to go, and trying hangs.
            guard !isFirst, (navigationController?.viewControllers.count ?? 0) > 1 else {
                return false
            }
            guard let instead else { return true }
            instead()
            return false
        }

        /// Not only once nothing below wants the touch any more.
        func gestureRecognizer(
            _ gesture: UIGestureRecognizer,
            shouldBeRequiredToFailBy other: UIGestureRecognizer
        ) -> Bool { true }
    }
}

private struct Page<Title: View>: ViewModifier {
    /// `nil` on the first pages.
    let back: Symbol?
    let goBack: (() -> Void)?
    let swipe: (() -> Void)?
    let title: Title
    @Environment(\.palette) private var palette
    @Environment(\.column) private var column

    private var isFirst: Bool {
        switch column?.place {
        case .main(let isFirst), .beside(let isFirst): isFirst
        case .only, nil: false
        }
    }

    func body(content: Content) -> some View {
        content
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background { Rectangle().fill(Theme.background).ignoresSafeArea() }
            .background {
                SwipesBack(isFirst: isFirst, instead: swipe).frame(width: 0, height: 0)
                    .accessibilityHidden(true)
            }
            .toolbarBackground(Color(hex: palette.background), for: .navigationBar)
            .toolbarBackground(.visible, for: .navigationBar)
            .navigationBarTitleDisplayMode(.inline)
            .navigationBarBackButtonHidden()
            .toolbar {
                if let back { HeaderItem(.topBarLeading) { leading(back) } }
                ToolbarItem(placement: .principal) { title }
            }
    }

    /// The first page of a column came from nowhere: it has the button of the
    /// list, and beside a session the cross that closes the column.
    @ViewBuilder
    private func leading(_ back: Symbol) -> some View {
        switch (column?.place, column?.model) {
        case (.main, let model?):
            Capsules {
                ListButton(model: model)
                if !isFirst || back == .x || goBack != nil {
                    BackButton(symbol: back, goBack: goBack)
                }
            }
        case (.beside(isFirst: true), let model?):
            Capsules { IconButton(.x, "Close") { model.closeBeside() } }
        default: Capsules { BackButton(symbol: back, goBack: goBack) }
        }
    }
}

extension View {
    /// A page on the app's ground, under a header of the same colour. `swipe`: what the
    /// swipe from the edge does instead of going back.
    func page<Title: View>(
        back: Symbol? = .chevronLeft, goBack: (() -> Void)? = nil, swipe: (() -> Void)? = nil,
        @ViewBuilder title: () -> Title
    ) -> some View {
        modifier(Page(back: back, goBack: goBack, swipe: swipe, title: title()))
    }

    func page(_ title: String, detail: String? = nil, back: Symbol? = .chevronLeft) -> some View {
        page(back: back) { PageTitle(name: title, detail: detail) }
    }
}

/// What a page shows and, under it, of what; an agent's mark before a
/// session's name.
struct PageTitle: View {
    /// `.some(nil)` is a shell's.
    var agent: String??
    let name: String
    var detail: String?

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: Space.x6) {
                if let agent { AgentMark(agent: agent, size: 16) }
                Text(verbatim: name).type(.title)
            }
            .foregroundStyle(Theme.ink)
            if let detail {
                Text(verbatim: detail).type(.caption).foregroundStyle(Theme.secondary)
            }
        }
        .lineLimit(1)
        .dynamicTypeSize(...DynamicTypeSize.xLarge)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isHeader)
    }
}

/// What a page's header holds at one of its ends, on a surface of its own:
/// newer systems would put another one under it.
struct HeaderItem<Content: View>: ToolbarContent {
    let placement: ToolbarItemPlacement
    let content: Content

    init(_ placement: ToolbarItemPlacement, @ViewBuilder content: () -> Content) {
        self.placement = placement
        self.content = content()
    }

    var body: some ToolbarContent {
        if #available(iOS 26.0, *) {
            ToolbarItem(placement: placement) { content }.sharedBackgroundVisibility(.hidden)
        } else {
            ToolbarItem(placement: placement) { content }
        }
    }
}

extension View {
    /// A menu's label as it is drawn, without the room and the tint a button
    /// of the system's puts around it.
    func plainMenu() -> some View {
        menuStyle(.button).buttonStyle(.plain).answersPointer(Capsule())
    }
}

/// The one thing a page is for, at its bottom, where a thumb is.
struct BottomButton<Label: View>: View {
    var kind = PillStyle.Kind.primary
    let action: () -> Void
    @ViewBuilder let label: Label

    var body: some View {
        Button(action: action) { HStack(spacing: Space.x8) { label } }
            .buttonStyle(.pill(kind))
            .padding(.horizontal, Space.x16)
            .padding(.vertical, Space.x8)
            .measured(Size.form + 2 * Space.x16)
            .background(Theme.background)
    }
}
