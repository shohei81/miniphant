import MphantFFI
import SwiftUI

/// What an agent did, one thing after the other along a line: a row each, and
/// under a row that is open what went into it and what came out.
struct DeskStepsView<Detail: View>: View {
    let steps: [DeskStep]
    /// More steps follow right away: the line goes on to them.
    let unbroken: Bool
    /// The one the cursor is on.
    let here: UInt64?
    /// It has the frame of what has the keyboard.
    let framed: Bool
    /// Those that are open.
    let opened: [UInt64]
    /// A click on a step; `open` when it shows or hides what is in it.
    let onClick: (_ step: UInt64, _ open: Bool) -> Void
    /// A click on the way to the subagents a step started.
    let onFollow: (_ step: UInt64) -> Void
    /// Where the row of a step is in the conversation; nowhere once it is
    /// gone.
    let onPlace: (_ step: UInt64, _ frame: CGRect?) -> Void
    @ViewBuilder let detail: (DeskStep) -> Detail

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(steps, id: \.seq) { step in
                let open = opened.contains(step.seq)
                StepRow(step: step, here: step.seq == here, framed: framed, open: open) {
                    onClick(step.seq, $0)
                }
                .overlay(alignment: .trailing) {
                    if !step.subagents.isEmpty {
                        LeadButton(several: step.subagents.count > 1) { onFollow(step.seq) }
                            .frame(width: StepRow.lead)
                    }
                }
                .onGeometryChange(for: CGRect.self) {
                    $0.frame(in: .named(conversationDocument))
                } action: {
                    onPlace(step.seq, $0)
                }
                .onDisappear { onPlace(step.seq, nil) }
                .id(StepID(seq: step.seq))
                if open {
                    detail(step)
                        .padding(.leading, StepRow.words)
                        .padding(.trailing, Space.x8)
                        .padding(.top, Space.x4)
                        .padding(.bottom, Space.x8)
                }
            }
        }
        .padding(.leading, Space.x16)
        .overlay(alignment: .leading) {
            Line(vertical: true)
                .padding(.vertical, unbroken ? 0 : Space.x4)
                .padding(.leading, 7)
        }
    }
}

/// Names a step in a scroll view, where its number may be that of its block.
struct StepID: Hashable {
    let seq: UInt64
}

/// Something an agent did, in one line: what, to what, and at the right how
/// much it changed or how long it took. In danger if it failed.
private struct StepRow: View {
    let step: DeskStep
    let here: Bool
    let framed: Bool
    let open: Bool
    let onClick: (_ open: Bool) -> Void
    @Environment(\.appLanguage) private var lang
    @Environment(\.theme) private var theme
    @ViewState private var hovered = false

    static let height: CGFloat = 28
    /// Where its words begin.
    static let words = Space.x8 + Size.icon + Space.x10
    /// What the way to its subagents takes at its end.
    static let lead: CGFloat = 32

    var body: some View {
        Button {
            onClick(true)
        } label: {
            HStack(spacing: Space.x8) {
                Group {
                    if step.running {
                        Spinner().accessibilityHidden(true)
                    } else {
                        Icon(stepIcon(kind: step.kind))
                            .foregroundStyle(step.failed ? theme.danger : theme.secondary)
                    }
                }
                .frame(width: Size.icon)
                .padding(.trailing, Space.x2)
                Text(step.title)
                    .font(TextStyle.step.font())
                    .foregroundStyle(step.failed ? theme.danger : theme.ink)
                    .lineLimit(1)
                    .layoutPriority(1)
                Text(target)
                    .font(Font(theme.mono.font()))
                    .foregroundStyle(theme.secondary)
                    .lineLimit(1)
                    .truncationMode(step.kind == .run ? .tail : .middle)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .help(step.target ?? "")
                trailing
            }
            .padding(.leading, Space.x8)
            .padding(.trailing, step.subagents.isEmpty ? Space.x8 : Self.lead)
            .frame(height: Self.height)
            .background(
                here ? theme.pressed : hovered ? theme.fill : .clear,
                in: RoundedRectangle(cornerRadius: Radius.row)
            )
            .holdsKeyboard(here && framed, radius: Radius.row)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hovered = $0 }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel([step.title, step.target].compactMap { $0 }.joined(separator: " "))
        .accessibilityValue(state)
        .accessibilityAddTraits(here ? [.isButton, .isSelected] : .isButton)
        .accessibilityAction { onClick(true) }
    }

    /// A command of several lines on one.
    private var target: String {
        (step.target ?? "").split(whereSeparator: \.isNewline).joined(separator: " ⏎ ")
    }

    private var trailing: some View {
        HStack(spacing: Space.x8) {
            if step.failed, step.tookMs == nil {
                Text(lang.t("failed", "失敗")).foregroundStyle(theme.danger)
            } else if let took = step.tookMs, step.added == nil, step.removed == nil {
                Text(durationText(ms: took, japanese: lang == .ja))
                    .foregroundStyle(step.failed ? theme.danger : theme.tertiary)
            }
            LineCounts(added: step.added, removed: step.removed)
        }
        .font(TextStyle.detail.font())
        .monospacedDigit()
        .fixedSize()
    }

    private var state: String {
        var parts: [String] = []
        if step.running { parts.append(Mark.working.label(in: lang)) }
        if step.failed { parts.append(lang.t("failed", "失敗")) }
        if let added = step.added { parts.append("+\(added)") }
        if let removed = step.removed { parts.append("−\(removed)") }
        if let took = step.tookMs { parts.append(durationText(ms: took, japanese: lang == .ja)) }
        parts.append(open ? lang.t("open", "展開") : lang.t("folded", "折りたたみ"))
        return parts.joined(separator: ", ")
    }
}

/// At the end of a step: leads to the agents it started.
private struct LeadButton: View {
    let several: Bool
    let action: () -> Void
    @Environment(\.appLanguage) private var lang

    var body: some View {
        IconButton(
            icon: .bot,
            label: several
                ? lang.t("Show the subagents", "サブエージェントを表示")
                : lang.t("Open the subagent's conversation", "サブエージェントの会話を開く"),
            action: action
        )
        .focusable(false)
    }
}

/// `+18 −4`, in the colours of changes; nothing when nothing is known.
struct LineCounts: View {
    let added: UInt32?
    let removed: UInt32?
    @Environment(\.theme) private var theme

    var body: some View {
        if added != nil || removed != nil {
            HStack(spacing: Space.x4) {
                // None is not worth a word.
                if let added, added > 0 {
                    Text("+\(added)").foregroundStyle(theme.added)
                }
                if let removed, removed > 0 {
                    Text("−\(removed)").foregroundStyle(theme.removed)
                }
            }
            .monospacedDigit()
            .accessibilityElement(children: .combine)
        }
    }
}

/// What went into a step and what came out of it: the end of what is long,
/// until all of it is asked for.
struct StepDetailView: View {
    let step: DeskStep
    /// Nothing before it was read.
    let detail: StepDetail?
    /// All of it, however long.
    let whole: Bool
    /// Shows the rest.
    let more: () -> Void
    @Environment(\.appLanguage) private var lang
    @Environment(\.theme) private var theme

    /// How many lines of each part are shown at first.
    private static let lines = Int(stepLines())

    var body: some View {
        if let detail {
            VStack(alignment: .leading, spacing: Space.x8) {
                let command = step.kind == .run
                if command || !detail.input.isEmpty {
                    part(
                        command ? "$ " + detail.input : detail.input, patch: step.kind == .edit,
                        // The end of an output tells how it went; what went in
                        // is read from its start.
                        end: false, cut: false)
                }
                // That an edit went well its patch says already.
                if let output = detail.output, !output.isEmpty, step.kind != .edit || step.failed {
                    if !detail.input.isEmpty { Line() }
                    part(output, patch: false, end: true, cut: detail.cut)
                }
            }
            .padding(.horizontal, Space.x12)
            .padding(.vertical, Space.x8)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(theme.code, in: RoundedRectangle(cornerRadius: Radius.row))
        } else {
            LoadingLine(text: lang.t("Reading it", "読み込み中"))
        }
    }

    /// `cut`: even the hub has only the end of it.
    @ViewBuilder
    private func part(_ text: String, patch: Bool, end: Bool, cut: Bool) -> some View {
        let all = text.split(separator: "\n", omittingEmptySubsequences: false)
        let shown =
            whole || all.count <= Self.lines
            ? all[...] : end ? all.suffix(Self.lines) : all.prefix(Self.lines)
        let left = all.count - shown.count
        VStack(alignment: .leading, spacing: 0) {
            Text(patch ? coloured(shown) : linked(shown))
                .mono()
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
            if left > 0 {
                Button(action: more) {
                    HStack {
                        Text(
                            end
                                ? lang.t("\(left) more lines above", "上にあと\(left)行")
                                : lang.t("\(left) more lines", "あと\(left)行"))
                        Spacer()
                        KeyLabel(keys: "⏎")
                    }
                    .font(TextStyle.detail.font())
                    .foregroundStyle(theme.secondary)
                    .frame(height: Space.x20)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            } else if cut {
                DetailText(lang.t("The last part of the output", "出力の最後の部分"))
            }
        }
    }

    /// A server says in its output where it is.
    private func linked(_ lines: ArraySlice<Substring>) -> AttributedString {
        var text = AttributedString(lines.joined(separator: "\n"))
        text.linkPages(in: theme)
        return text
    }

    private func coloured(_ lines: ArraySlice<Substring>) -> AttributedString {
        var text = AttributedString()
        for (index, line) in lines.enumerated() {
            var part = AttributedString(index == 0 ? line : "\n" + line)
            // The names of the file before and after say what the step's row does.
            let quiet = line.hasPrefix("--- ") || line.hasPrefix("+++ ")
            switch quiet ? "@" : line.first {
            case "+": part.foregroundColor = theme.added
            case "-", "−": part.foregroundColor = theme.removed
            case "@": part.foregroundColor = theme.tertiary
            default: break
            }
            text += part
        }
        return text
    }
}
