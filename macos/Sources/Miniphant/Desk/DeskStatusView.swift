import MphantFFI
import SwiftUI

/// The one line under the windows, in segments: the mode on a ground of its
/// own colour, the session of the focused window with its branch and what
/// changed there, or the last message; at the right the keys typed so far, those
/// that count now, how many sessions wait, and the place in the text. A prompt is
/// typed in it.
struct DeskStatusView: View {
    let status: DeskStatusLine
    let mode: DeskMode
    let prompt: DeskPrompt?
    /// Of what the focused window shows beside a session's own screen.
    let detailIcon: String?
    let onType: (String) -> Void
    /// The key of a command, for the tooltips.
    var key: (String) -> String? = { _ in nil }
    /// A click on a key, the branch, the sessions that wait or a button at the
    /// end, by the command.
    let onRun: (String) -> Void
    @Environment(\.appLanguage) private var lang
    @Environment(\.theme) private var theme

    nonisolated static let height: CGFloat = 26

    var body: some View {
        VStack(spacing: 0) {
            Line()
            let (out, keys) = moment
            HStack(spacing: Self.gap) {
                HStack(spacing: Space.x10) {
                    // Without Vim there are no modes to name.
                    if !status.mode.isEmpty { modeSegment }
                    if let out { MomentView(key: out, onRun: onRun) }
                }
                MomentRoom(
                    kept: keys.prefix { $0.back }.count,
                    share: prompt == nil && status.message == nil ? 0.6 : 1
                ) {
                    HStack(spacing: Self.gap) {
                        middle
                        if !status.pending.isEmpty {
                            Spacer(minLength: 0)
                            KeyText(keys: status.pending)
                                .foregroundStyle(theme.ink)
                        }
                    }
                    ForEach(keys.indices, id: \.self) { MomentView(key: keys[$0], onRun: onRun) }
                }
                .clipped()
                .accessibilityElement(children: .contain)
                if status.waiting > 0 { waiting }
                if !status.ruler.isEmpty {
                    Text(status.ruler)
                        .font(TextStyle.detail.font())
                        .monospacedDigit()
                        .foregroundStyle(theme.secondary)
                        .fixedSize()
                }
                // What a window alone in its tab has no head for, and all the rest.
                HStack(spacing: 0) {
                    EndButton(
                        icon: .columns, says: lang.t("Split to the right", "右に分割"),
                        key: key("window.vsplit")
                    ) { onRun("window.vsplit") }
                    EndButton(
                        icon: .ellipsis, says: lang.t("Everything one can do", "すべてのコマンド"),
                        key: key("help.commands")
                    ) { onRun("help.commands") }
                }
                .padding(.leading, -Space.x6)
            }
            .padding(.trailing, Space.x6)
            .frame(maxHeight: .infinity)
        }
        .frame(height: Self.height)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(lang.t("Status line", "ステータス行"))
    }

    nonisolated fileprivate static let gap = Space.x14

    /// In a program the way out stands right beside the mode.
    private var moment: (out: DeskMomentKey?, keys: [DeskMomentKey]) {
        guard mode == .program, let first = status.moment.first, first.back else {
            return (nil, status.moment)
        }
        return (first, Array(status.moment.dropFirst()))
    }

    private var modeSegment: some View {
        let look =
            switch mode {
            case .normal, .prompt, .pick: theme.modeNormal
            case .insert: theme.modeInsert
            case .visual, .visualLine: theme.modeVisual
            case .program: theme.modeProgram
            }
        return Text(status.mode)
            .font(TextStyle.label.font(.semibold))
            .tracking(0.24)
            .foregroundStyle(look.ink)
            .fixedSize()
            .padding(.horizontal, Space.x12)
            // The longest of them, so that a change moves nothing.
            .frame(minWidth: 92)
            .frame(maxHeight: .infinity)
            .background(look.ground)
            .accessibilityLabel(lang.t("Mode", "モード") + ", " + status.mode)
    }

    @ViewBuilder private var middle: some View {
        if let prompt {
            HStack(spacing: Space.x6) {
                Text(prompt.label)
                    .font(TextStyle.body.font())
                    .foregroundStyle(theme.secondary)
                    .fixedSize()
                DeskField(
                    text: prompt.text, startsOnly: true, style: .body, label: prompt.label,
                    onType: onType
                )
                .id(prompt.label)
            }
        } else if let message = status.message {
            // A click on what it offers does it.
            Button {
                onRun(message.command)
            } label: {
                HStack(spacing: Space.x6) {
                    if message.error { Icon(.circleAlert, size: Size.smallIcon) }
                    KeyedText(text: message.text, keys: message.keys)
                }
                .foregroundStyle(message.error ? theme.danger : theme.ink)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .focusable(false)
            .allowsHitTesting(!message.command.isEmpty)
            .help(message.text)
        } else {
            HStack(spacing: Space.x14) {
                HStack(spacing: Space.x6) {
                    if let icon = status.icon {
                        AgentMark(icon: icon, size: Size.smallIcon)
                    }
                    if let machine = status.machine { MachineName(machine) }
                    if let number = status.number {
                        Text(number).monospacedDigit().foregroundStyle(theme.tertiary)
                    }
                    Text(status.name)
                        .foregroundStyle(theme.ink)
                }
                .layoutPriority(1)
                if !status.detail.isEmpty {
                    HStack(spacing: Space.x6) {
                        if let detailIcon { Icon(detailIcon, size: Size.smallIcon) }
                        Text(status.detail).truncationMode(.middle)
                    }
                }
                if status.branch != nil || status.added != nil || status.removed != nil {
                    changes
                }
            }
            .font(TextStyle.detail.font())
            .foregroundStyle(theme.secondary)
            .lineLimit(1)
        }
    }

    /// The branch and how much changed there: a click shows what.
    private var changes: some View {
        let words = lang.t("Show the changes", "変更を表示")
        return Button {
            onRun("diff.show")
        } label: {
            HStack(spacing: Space.x14) {
                if let branch = status.branch {
                    HStack(spacing: Space.x6) {
                        Icon(.gitBranch, size: Size.smallIcon, label: lang.t("Branch", "ブランチ"))
                        Text(branch).truncationMode(.middle)
                    }
                }
                LineCounts(added: status.added, removed: status.removed)
                    .fixedSize()
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .focusable(false)
        .help([words, key("diff.show")].compactMap { $0 }.joined(separator: "  "))
        .accessibilityHint(words)
    }

    private var waiting: some View {
        let words =
            status.waiting == 1
            ? lang.t("1 session waits for you", "1個のセッションが待っています")
            : lang.t(
                "\(status.waiting) sessions wait for you",
                "\(status.waiting)個のセッションが待っています")
        return Button {
            onRun("waiting.next")
        } label: {
            HStack(spacing: Space.x6) {
                AttentionDot()
                Text("\(status.waiting)")
                    .font(TextStyle.detail.font())
                    .monospacedDigit()
                    .foregroundStyle(theme.ink)
                if !status.waitingKey.isEmpty { KeyLabel(keys: status.waitingKey) }
            }
            .fixedSize()
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help(words)
        .accessibilityLabel(words)
    }
}

/// A quiet button at the end of the status line, for whoever has a pointer.
private struct EndButton: View {
    let icon: Glyph
    let says: String
    let key: String?
    let action: () -> Void
    @Environment(\.theme) private var theme
    @ViewState private var hovered = false

    var body: some View {
        Button(action: action) {
            Icon(icon, size: Size.smallIcon)
                .foregroundStyle(hovered ? theme.ink : theme.tertiary)
                .frame(width: Space.x24)
                .frame(maxHeight: .infinity)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .focusable(false)
        .onHover { hovered = $0 }
        .help([says, key].compactMap { $0 }.joined(separator: "  "))
        .accessibilityLabel(says)
    }
}

/// What the status line is about, and right of it the keys that count now, as
/// many as there is room for: they go from the end, but not the first `kept`.
struct MomentRoom: Layout {
    let kept: Int
    /// How much of the width what it is about may ask for before they go.
    let share: CGFloat

    /// How many keys of these widths there is room for.
    static func count(
        of widths: [CGFloat], kept: Int, beside wanted: CGFloat, in width: CGFloat
    ) -> Int {
        var taken = wanted
        for (index, one) in widths.enumerated() {
            taken += DeskStatusView.gap + one
            if index >= kept, taken > width { return index }
        }
        return widths.count
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        CGSize(
            width: proposal.width ?? 600, height: proposal.height ?? DeskStatusView.height)
    }

    func placeSubviews(
        in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
    ) {
        guard let middle = subviews.first else { return }
        let gap = DeskStatusView.gap
        let widths = subviews.dropFirst().map { $0.sizeThatFits(.unspecified).width }
        let wanted = min(middle.sizeThatFits(.unspecified).width, bounds.width * share)
        let count = Self.count(of: widths, kept: kept, beside: wanted, in: bounds.width)
        let taken = widths.prefix(count).reduce(0) { $0 + gap + $1 }
        middle.place(
            at: CGPoint(x: bounds.minX, y: bounds.midY), anchor: .leading,
            proposal: .init(width: max(0, bounds.width - taken), height: bounds.height))
        var x = bounds.maxX - taken + gap
        for (index, view) in subviews.dropFirst().enumerated() {
            // Out of sight and out of reach.
            let place = index < count ? x : bounds.maxX + 10_000
            view.place(
                at: CGPoint(x: place, y: bounds.midY), anchor: .leading,
                proposal: .init(width: widths[index], height: bounds.height))
            x += widths[index] + gap
        }
    }
}
