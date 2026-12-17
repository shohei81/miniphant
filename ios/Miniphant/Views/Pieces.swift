import LayoutRules
import MphantFFI
import SwiftUI

// One implementation of each piece of docs/visual-design.md, used everywhere.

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
        case .working: "working"
        case .attention: "waits for you"
        case .unseen: "finished"
        case .age, .none: ""
        }
    }

    /// The mark of a session in `status`, else the age of its last activity.
    static func of(_ session: Session, now: Date = .now) -> Mark {
        switch session.state {
        case .working: .working
        case .blocked: .attention
        case .done: .unseen
        case .idle, .unknown: age(session.activeAt, now: now)
        }
    }

    /// The age of something last active at `activeAt` (Unix seconds).
    static func age(_ activeAt: UInt64?, now: Date = .now) -> Mark {
        guard let activeAt else { return .none }
        return .age(Age.text(seconds: now.timeIntervalSince1970 - Double(activeAt)))
    }
}

struct Spinner: View {
    var body: some View {
        ProgressView()
            .controlSize(.small)
            .tint(Theme.ink)
            .accessibilityLabel("Working")
    }
}

struct Dot: View {
    var color: Color = Theme.ink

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
            case .age(let text): Text(text).font(.caption13).foregroundStyle(Theme.tertiary)
            case .none: Color.clear
            }
        }
        .frame(width: Size.slot, alignment: .trailing)
    }
}

/// One line: the name and one trailing slot. 52 tall in every state.
struct Row: View {
    let name: String
    let mark: Mark

    var body: some View {
        HStack(spacing: Space.x12) {
            Text(name)
                .font(.content)
                .foregroundStyle(Theme.ink)
                .lineLimit(1)
                .truncationMode(.tail)
            Spacer(minLength: 0)
            MarkView(mark: mark)
        }
        .frame(minHeight: Size.row)
        .padding(.horizontal, Space.x16)
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
        .accessibilityValue(mark.label)
    }
}

/// A section header in the lists: tertiary, shown only when more than one
/// machine is paired; `name · offline` for a machine that is not connected.
struct SectionHeader: View {
    let text: String

    var body: some View {
        Text(text)
            .font(.caption13)
            .foregroundStyle(Theme.tertiary)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, Space.x16)
            .padding(.top, Space.x16)
            .padding(.bottom, Space.x4)
    }
}

/// An empty list: one short line of secondary text.
struct EmptyLine: View {
    let text: String

    var body: some View {
        Text(text)
            .font(.control)
            .foregroundStyle(Theme.secondary)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(Space.x16)
    }
}

/// What failed, in one direct sentence in red under the thing that failed.
struct ErrorLine: View {
    let text: String

    var body: some View {
        Text(text)
            .font(.control)
            .foregroundStyle(Theme.danger)
            .frame(maxWidth: .infinity, alignment: .leading)
            .textSelection(.enabled)
    }
}

/// Exact text on a fill: an approval's input, a code block, a command.
struct Well: View {
    let text: String
    /// For text a machine wrote, such as an error: its lines wrap at the
    /// well's width instead of scrolling sideways.
    var wraps = false

    var body: some View {
        if wraps {
            line.frame(maxWidth: .infinity, alignment: .leading)
                .background(Theme.fill, in: RoundedRectangle(cornerRadius: Radius.control))
        } else {
            ScrollView(.horizontal, showsIndicators: false) { line }
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(Theme.fill, in: RoundedRectangle(cornerRadius: Radius.control))
        }
    }

    private var line: some View {
        Text(text)
            .font(.code)
            .foregroundStyle(Theme.ink)
            .textSelection(.enabled)
            .padding(.horizontal, Space.x12)
            .padding(.vertical, Space.x10)
    }
}

/// A hairline card with radius 20: approvals, questions.
struct Card<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: Space.x12) { content }
            .padding(Space.x16)
            .frame(maxWidth: .infinity, alignment: .leading)
            .overlay(RoundedRectangle(cornerRadius: Radius.card).stroke(Theme.line, lineWidth: 1))
    }
}

struct CardTitle: View {
    let title: String
    let detail: String

    var body: some View {
        VStack(alignment: .leading, spacing: Space.x2) {
            Text(title).font(.title14).foregroundStyle(Theme.ink)
            Text(detail).font(.caption13).foregroundStyle(Theme.secondary)
        }
    }
}

/// Rounded-rectangle buttons, 44 tall, radius 12, label 14 medium.
struct PillStyle: ButtonStyle {
    enum Kind {
        case standard, primary, danger, plain
    }

    var kind = Kind.standard
    var fullWidth = false
    @Environment(\.isEnabled) private var enabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.controlMedium)
            .lineLimit(1)
            .foregroundStyle(foreground)
            .padding(.horizontal, Space.x16)
            .frame(minHeight: Size.button)
            .frame(maxWidth: fullWidth ? .infinity : nil)
            .background(
                background(configuration.isPressed),
                in: RoundedRectangle(cornerRadius: Radius.control)
            )
            .opacity(enabled ? 1 : 0.5)
            .contentShape(RoundedRectangle(cornerRadius: Radius.control))
    }

    private var foreground: Color {
        switch kind {
        case .standard: Theme.ink
        case .primary: Theme.onInk
        case .danger: .white
        case .plain: Theme.secondary
        }
    }

    private func background(_ pressed: Bool) -> Color {
        switch kind {
        case .standard: pressed ? Theme.fillPressed : Theme.fill
        case .primary: pressed ? Theme.ink.opacity(0.85) : Theme.ink
        case .danger: pressed ? Theme.danger.opacity(0.85) : Theme.danger
        case .plain: pressed ? Theme.fill : .clear
        }
    }
}

extension ButtonStyle where Self == PillStyle {
    static var pill: PillStyle { PillStyle() }
    static func pill(_ kind: PillStyle.Kind, fullWidth: Bool = false) -> PillStyle {
        PillStyle(kind: kind, fullWidth: fullWidth)
    }
}

/// The two-line title of a pushed screen: the name, then its details.
struct TwoLineTitle: View {
    let name: String
    let detail: String

    var body: some View {
        VStack(spacing: 0) {
            Text(name).font(.title14).foregroundStyle(Theme.ink).lineLimit(1)
            Text(detail).font(.caption13).foregroundStyle(Theme.secondary).lineLimit(1)
                .truncationMode(.tail)
        }
        .accessibilityElement(children: .combine)
    }
}

/// Text tabs; the selected one on a fill, radius 12, medium weight, 36 tall.
struct TextTabs<Value: Hashable>: View {
    let tabs: [(value: Value, label: String)]
    @Binding var selection: Value

    var body: some View {
        HStack(spacing: Space.x4) {
            ForEach(tabs, id: \.value) { tab in
                let selected = tab.value == selection
                Button(tab.label) { selection = tab.value }
                    .font(selected ? .controlMedium : .control)
                    .foregroundStyle(selected ? Theme.ink : Theme.secondary)
                    .frame(maxWidth: .infinity, minHeight: Size.tab)
                    .background(
                        selected ? Theme.fill : .clear,
                        in: RoundedRectangle(cornerRadius: Radius.control)
                    )
                    .buttonStyle(.plain)
                    .accessibilityAddTraits(selected ? .isSelected : [])
            }
        }
        .padding(.horizontal, Space.x16)
        .padding(.vertical, Space.x8)
    }
}

/// A full-width hairline.
struct Hairline: View {
    var body: some View {
        Rectangle().fill(Theme.line).frame(height: Size.hairline)
    }
}

extension View {
    /// The screen's surface under a navigation bar of the same colour.
    func screen() -> some View {
        background(Theme.background)
            .toolbarBackground(Theme.background, for: .navigationBar)
            .navigationBarTitleDisplayMode(.inline)
    }
}
