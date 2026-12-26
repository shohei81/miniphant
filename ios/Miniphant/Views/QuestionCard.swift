import HubSession
import MphantFFI
import SwiftUI

/// What a session waits for and its answers, the same over the composer and
/// in the list. An approval's buttons act at once; a question's answer is
/// chosen first, the recommended one from the start, and then sent.
struct QuestionCard: View {
    let machine: HubSession
    let session: Session
    let reader: QuestionReader
    /// Lower buttons, where several cards share a page.
    var compact = false
    /// Shows the agent's own screen, for what cannot be answered here.
    let showsScreen: () -> Void
    @ViewState private var chosen: Choice?
    /// The answer that takes own words, while they are written.
    @ViewState private var writing: Choice?
    @ViewState private var words = ""
    @FocusState private var focused: Bool

    private var height: CGFloat { compact ? Size.field : Size.button }

    var body: some View {
        VStack(alignment: .leading, spacing: compact ? Space.x10 : Space.x12) {
            if let question = reader.question {
                heading(question)
                if writing == nil {
                    if let explanation = question.explanation {
                        Text(verbatim: explanation).type(.detail).foregroundStyle(Theme.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    if let code = question.code { CodeExcerpt(code: code) }
                }
                if !machine.control {
                    Text("This phone is connected read-only.").type(.caption)
                        .foregroundStyle(Theme.secondary)
                } else if writing != nil {
                    ownWords
                } else if question.choices.isEmpty {
                    Button("Answer in the agent’s screen", action: showsScreen)
                        .buttonStyle(.pill(.primary, height: height))
                } else if question.kind == .approval {
                    approval(question)
                } else {
                    rows(question)
                }
            } else if reader.failure == nil {
                LoadingLine(text: "Reading the question…")
            }
            if let failure = reader.failure {
                ErrorLine(text: failure)
            } else if let note = reader.note {
                Text(verbatim: note).type(.caption).foregroundStyle(Theme.secondary)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .disabled(reader.busy || machine.state != .connected)
        .onChange(of: reader.question, initial: true) { _, question in
            chosen = question?.choices.first { $0.isRecommended && !$0.writes }
            writing = nil
            words = ""
        }
    }

    private func heading(_ question: Question) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: Space.x8) {
            Icon(question.kind == .approval ? .shield : .messageCircleQuestion)
                .foregroundStyle(question.kind == .approval ? Theme.attention : Theme.secondary)
                .alignmentGuide(.firstTextBaseline) { $0.height * 0.78 }
            Text(verbatim: question.heading).type(.title).foregroundStyle(Theme.ink)
                .fixedSize(horizontal: false, vertical: true)
                .accessibilityAddTraits(.isHeader)
        }
    }

    // MARK: - Answers

    private func approval(_ question: Question) -> some View {
        VStack(spacing: compact ? Space.x6 : Space.x8) {
            ForEach(Array(question.buttons.enumerated()), id: \.offset) { index, choice in
                Button {
                    if choice.writes { write(choice) } else { answer(choice) }
                } label: {
                    Text(verbatim: choice.name)
                }
                .buttonStyle(.pill(kind(choice, first: index == 0), height: height))
            }
        }
    }

    private func kind(_ choice: Choice, first: Bool) -> PillStyle.Kind {
        switch choice.kind {
        case .allow: first ? .primary : .standard
        case .allowMore, .pick: .standard
        case .deny: .danger
        }
    }

    private func rows(_ question: Question) -> some View {
        VStack(spacing: Space.x8) {
            VStack(spacing: 0) {
                ForEach(Array(question.choices.enumerated()), id: \.offset) { _, choice in
                    Button {
                        if choice.writes { write(choice) } else { chosen = choice }
                    } label: {
                        row(choice)
                    }
                    .buttonStyle(.plain)
                    .accessibilityAddTraits(chosen == choice ? .isSelected : [])
                }
            }
            .padding(.vertical, -Space.x4)
            .sensoryFeedback(.selection, trigger: chosen)
            Button("Answer") { if let chosen { answer(chosen) } }
                .buttonStyle(.pill(.primary, height: height))
                .disabled(chosen == nil)
        }
    }

    private func row(_ choice: Choice) -> some View {
        HStack(alignment: .top, spacing: Space.x12) {
            if choice.writes {
                Icon(.pencil).foregroundStyle(Theme.secondary).padding(.top, 1)
            } else {
                Circle()
                    .strokeBorder(
                        chosen == choice ? Theme.accent : Theme.tertiary,
                        lineWidth: chosen == choice ? 6 : 1.5
                    )
                    .frame(width: 20, height: 20)
                    .padding(.top, 1)
            }
            VStack(alignment: .leading, spacing: 0) {
                HStack(spacing: Space.x8) {
                    Text(verbatim: choice.writes ? String(localized: "Other…") : choice.name)
                        .type(.content).foregroundStyle(Theme.ink)
                    if choice.isRecommended {
                        Text("Recommended").type(.caption).foregroundStyle(Theme.secondary)
                            .padding(.horizontal, Space.x6)
                            .background(Theme.fill, in: RoundedRectangle(cornerRadius: Radius.small))
                    }
                }
                if let explanation = choice.explanation {
                    Text(verbatim: explanation).type(.control).foregroundStyle(Theme.secondary)
                }
            }
            .multilineTextAlignment(.leading)
            Spacer(minLength: 0)
        }
        .padding(.vertical, compact ? Space.x10 : Space.x12)
        .contentShape(Rectangle())
    }

    private var ownWords: some View {
        VStack(spacing: Space.x12) {
            TextField(text: $words, axis: .vertical) {
                Text("Your answer").foregroundStyle(Theme.tertiary)
            }
            .type(.content)
            .foregroundStyle(Theme.ink)
            .lineLimit(2...6)
            .focused($focused)
            .padding(.horizontal, Space.x12)
            .padding(.vertical, Space.x10)
            .background(Theme.fill, in: RoundedRectangle(cornerRadius: Radius.field))
            HStack(spacing: Space.x8) {
                Button("Back to the answers") {
                    writing = nil
                    focused = false
                }
                .buttonStyle(.pill(.standard, height: height))
                Button("Answer") {
                    guard let writing else { return }
                    let words = words.trimmingCharacters(in: .whitespacesAndNewlines)
                    answer(writing, own: words.isEmpty ? nil : words)
                }
                .buttonStyle(.pill(.primary, height: height))
                .frame(width: 104)
                .disabled(!canSend)
            }
        }
    }

    /// A refusal needs no reason.
    private var canSend: Bool {
        writing?.kind == .deny || !words.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    private func write(_ choice: Choice) {
        writing = choice
        focused = true
    }

    private func answer(_ choice: Choice, own words: String? = nil) {
        reader.pick(choice, own: words, session: session.id, on: machine)
    }
}

/// An answer given here, one quiet line in the conversation.
struct AnswerLine: View {
    let answer: Answer

    var body: some View {
        HStack(spacing: Space.x6) {
            Icon(answer.symbol, size: 16).foregroundStyle(Theme.tertiary)
            Text(verbatim: answer.text).type(.control).foregroundStyle(Theme.secondary).lineLimit(1)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .combine)
    }
}

/// The command or the change a question is about: six lines, all of it when
/// asked for.
struct CodeExcerpt: View {
    let code: String
    @ViewState private var whole = false

    private static let shown = 6

    var body: some View {
        let lines = code.split(separator: "\n", omittingEmptySubsequences: false)
        VStack(alignment: .leading, spacing: 0) {
            CodeLines(
                lines: (whole ? lines : Array(lines.prefix(Self.shown))).map(String.init),
                selectable: false)
            if lines.count > Self.shown {
                Button(whole ? "Show less" : "Show all") { whole.toggle() }
                    .buttonStyle(.plain)
                    .type(.caption)
                    .foregroundStyle(Theme.secondary)
                    .frame(minHeight: Size.control)
                    .padding(.horizontal, Space.x12)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Theme.code, in: RoundedRectangle(cornerRadius: Radius.control))
    }
}

/// Code as it is, its lines wrapped; those of a change in the colours of
/// what they do.
struct CodeLines: View {
    let lines: [String]
    /// Text to select has to be the text itself; other text breaks where it
    /// is easier to read.
    var selectable = true

    var body: some View {
        let patch = Question.isPatch(lines.joined(separator: "\n"))
        LazyVStack(alignment: .leading, spacing: 0) {
            ForEach(Array(lines.enumerated()), id: \.offset) { _, line in
                let sign = patch ? Self.sign(of: line) : nil
                let text = Text(verbatim: line.isEmpty ? " " : selectable ? line : unbroken(line))
                Group {
                    if selectable { text.textSelection(.enabled) } else { text }
                }
                    .type(.mono)
                    .foregroundStyle(Theme.ink)
                    .padding(.horizontal, Space.x12)
                    .padding(.vertical, 1)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(
                        sign == "+" ? Theme.addedLine : sign == "-" ? Theme.removedLine : Theme.clear)
            }
        }
        .padding(.vertical, Space.x8)
    }

    /// Whether a line of a change was added or removed; line numbers may
    /// stand before the sign.
    private static func sign(of line: String) -> Character? {
        if line.hasPrefix("+++") || line.hasPrefix("---") { return nil }
        let rest = line.drop { $0.isWhitespace || $0.isNumber }
        return rest.first.flatMap { "+-".contains($0) ? $0 : nil }
    }
}
