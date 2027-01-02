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
    /// How high it may get. What has no room then scrolls inside it.
    let room: CGFloat
    /// Shows the agent's own screen, for what cannot be answered here.
    let showsScreen: () -> Void
    @ViewState private var chosen: Choice?
    /// The answer that takes own words, while they are written.
    @ViewState private var writing: Choice?
    @ViewState private var words = ""
    @FocusState private var focused: Bool
    /// What stands over the command.
    @ViewState private var above: CGFloat = 0
    @Environment(\.dynamicTypeSize) private var textSize
    @ViewState private var standing = Standing()
    @Environment(\.accessibilityVoiceOverEnabled) private var isSpoken

    private var height: CGFloat { compact ? Size.field : Size.button }

    private var spacing: CGFloat { compact ? Space.x10 : Space.x12 }

    /// The offer of more under a part that scrolls.
    private var offer: CGFloat { max(Size.control, TextRole.captionStrong.height(textSize)) }

    /// How high the upper part has to be to show some of the command.
    private var command: CGFloat {
        guard reader.question?.code != nil, writing == nil else { return 0 }
        return above + spacing + CodeLines.edge
            + AskedLayout.lines * TextRole.mono.height(textSize) + offer
    }

    var body: some View {
        Group {
            if let question = reader.question {
                let answer = max(height, TextRole.button.height(textSize) + Space.x16) + offer
                // Another question begins at its top.
                let id = [question.text, question.code]
                if AskedLayout.isLow(room - spacing, command: command, answer: answer) {
                    AtMost(height: room) {
                        Whole {
                            VStack(alignment: .leading, spacing: spacing) {
                                asked(question)
                                answers(question)
                            }
                        }
                        .id(id)
                    }
                } else {
                    AskedLayout(room: room, spacing: spacing, command: command) {
                        Whole { asked(question) }.id(id)
                        Whole { answers(question) }
                    }
                }
            } else {
                VStack(alignment: .leading, spacing: spacing) {
                    if reader.failure == nil { LoadingLine(text: "Reading the question…") }
                    outcome
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .onAppear { standing.show(reader.question) }
        .onDisappear { standing.show(nil) }
        .onChange(of: reader.question, initial: true) { _, question in
            standing.show(question)
            chosen = question?.choices.first { $0.isRecommended && !$0.writes }
            writing = nil
            words = ""
        }
    }

    /// All there is to know before an answer.
    private func asked(_ question: Question) -> some View {
        VStack(alignment: .leading, spacing: spacing) {
            VStack(alignment: .leading, spacing: spacing) {
                // Without answers the button under it leads there already.
                if question.cut, !question.choices.isEmpty { showsAll }
                heading(question)
                if writing == nil, let explanation = question.explanation {
                    Text(verbatim: explanation).type(.detail).foregroundStyle(Theme.secondary)
                        .neverCut()
                }
            }
            .background { measure(\.size.height, $above) }
            if writing == nil, let code = question.code { CodeExcerpt(code: code) }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func answers(_ question: Question) -> some View {
        VStack(alignment: .leading, spacing: spacing) {
            Group {
                if !machine.control {
                    Text(
                        "Watching only. To type from here, connect again with a code for May type."
                    ).type(.caption)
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
            }
            .disabled(reader.busy || machine.state != .connected)
            outcome
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .background {
            // VoiceOver presses what it reads, wherever that has moved to.
            if !isSpoken {
                GeometryReader { room in
                    PlaceProbe(moved: room.frame(in: .global)) { standing.move(to: $0) }
                }
            }
        }
    }

    @ViewBuilder
    private var outcome: some View {
        if let failure = reader.failure {
            ErrorLine(text: failure)
        } else if let note = reader.note {
            Text(verbatim: note).type(.caption).foregroundStyle(Theme.secondary)
        }
    }

    /// The hub could not make out all of what is asked: the agent's own screen
    /// has it.
    private var showsAll: some View {
        let offer = Text("Show all of it?").type(.contentStrong).foregroundStyle(Theme.ink)
        return ViewThatFits(in: .horizontal) {
            HStack(spacing: Space.x12) {
                offer
                Spacer(minLength: 0)
                Button("Show all", action: showsScreen).buttonStyle(.smallPill)
            }
            VStack(alignment: .leading, spacing: Space.x10) {
                offer.neverCut()
                Button("Show all", action: showsScreen)
                    .buttonStyle(.pill(.standard, height: height))
            }
        }
    }

    private func heading(_ question: Question) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: Space.x8) {
            Icon(question.kind == .approval ? .shield : .messageCircleQuestion)
                .foregroundStyle(question.kind == .approval ? Theme.attention : Theme.secondary)
                .alignmentGuide(.firstTextBaseline) { $0.height * 0.78 }
            Text(verbatim: question.heading).type(.title).foregroundStyle(Theme.ink)
                .neverCut()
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
                    Text(verbatim: choice.name).neverCut()
                }
                .buttonStyle(.pill(kind(choice, first: index == 0), height: height))
            }
        }
        .takesTaps(standing.takes(question))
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
        .takesTaps(standing.takes(question))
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
                let name = Text(verbatim: choice.writes ? String(localized: "Other…") : choice.name)
                    .type(.content).foregroundStyle(Theme.ink).neverCut()
                if choice.isRecommended {
                    ViewThatFits(in: .horizontal) {
                        HStack(spacing: Space.x8) {
                            name
                            recommended
                        }
                        VStack(alignment: .leading, spacing: Space.x4) {
                            name
                            recommended
                        }
                    }
                } else {
                    name
                }
                if let explanation = choice.explanation {
                    Text(verbatim: explanation).type(.control).foregroundStyle(Theme.secondary)
                        .neverCut()
                }
            }
            .multilineTextAlignment(.leading)
            Spacer(minLength: 0)
        }
        .padding(.vertical, compact ? Space.x10 : Space.x12)
        .contentShape(Rectangle())
    }

    private var recommended: some View {
        Text("Recommended").type(.caption).foregroundStyle(Theme.secondary)
            .padding(.horizontal, Space.x6)
            .background(Theme.fill, in: RoundedRectangle(cornerRadius: Radius.small))
    }

    private var ownWords: some View {
        VStack(spacing: Space.x12) {
            TextField(text: $words, axis: .vertical) {
                Text("Your answer").foregroundStyle(Theme.tertiary)
            }
            .accessibilityLabel("Your answer")
            .type(.content)
            .foregroundStyle(Theme.ink)
            .lineLimit(2...6)
            .focused($focused)
            .padding(.horizontal, Space.x12)
            .padding(.vertical, Space.x10)
            .background(Theme.fill, in: RoundedRectangle(cornerRadius: Radius.field))
            ViewThatFits(in: .horizontal) {
                HStack(spacing: Space.x8) {
                    back
                    submit.frame(minWidth: 104).fixedSize(horizontal: true, vertical: false)
                }
                VStack(spacing: Space.x8) {
                    submit
                    back
                }
            }
        }
    }

    private var back: some View {
        Button("Back to the answers") {
            writing = nil
            focused = false
        }
        .buttonStyle(.pill(.standard, height: height))
    }

    private var submit: some View {
        Button("Answer") {
            guard let writing else { return }
            let words = words.trimmingCharacters(in: .whitespacesAndNewlines)
            answer(writing, own: words.isEmpty ? nil : words)
        }
        .buttonStyle(.pill(.primary, height: height))
        .disabled(!canSend)
        .takesTaps(standing.takes(reader.question))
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
        // It may ask something else already that is not drawn yet.
        guard standing.takes(reader.question) else { return }
        reader.pick(choice, own: words, session: session.id, on: machine)
    }
}

/// Tells where it is, as if nothing around it were scrolled: that moves with
/// what comes and goes above it, and stays when the user scrolls.
struct PlaceProbe: UIViewRepresentable {
    /// Any other value has it look again.
    let moved: CGRect
    let tell: (CGRect) -> Void

    func makeUIView(context: Context) -> Probe {
        let probe = Probe()
        probe.isUserInteractionEnabled = false
        return probe
    }

    func updateUIView(_ probe: Probe, context: Context) {
        probe.tell = tell
        probe.setNeedsLayout()
    }

    final class Probe: UIView {
        var tell: ((CGRect) -> Void)?

        override func layoutSubviews() {
            super.layoutSubviews()
            guard window != nil else { return }
            let place = place
            // Not within the update of the views that this one is part of.
            DispatchQueue.main.async { [weak self] in self?.tell?(place) }
        }

        var place: CGRect {
            var (top, scrolled): (UIView, CGPoint) = (self, .zero)
            while let above = top.superview {
                top = above
                guard let scroll = above as? UIScrollView else { continue }
                scrolled.x += scroll.contentOffset.x
                scrolled.y += scroll.contentOffset.y
            }
            return convert(bounds, to: top).offsetBy(dx: scrolled.x, dy: scrolled.y)
        }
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

extension View {
    /// Buttons that do nothing yet look so. They are others once they do: a
    /// press that began before is not theirs.
    fileprivate func takesTaps(_ takes: Bool) -> some View { disabled(!takes).id(takes) }

    /// All lines of a text, where it would get an ellipsis for want of room.
    fileprivate func neverCut() -> some View { fixedSize(horizontal: false, vertical: true) }

    /// Behind what is measured.
    fileprivate func measure(_ side: KeyPath<GeometryProxy, CGFloat>, _ into: Binding<CGFloat>)
        -> some View
    {
        GeometryReader { room in
            let side = room[keyPath: side]
            Color.clear.onChange(of: side, initial: true) { into.wrappedValue = side }
        }
    }
}

/// What is asked over the answers, no higher than `room`. The answers keep
/// their height as long as they leave the other enough of it.
struct AskedLayout: Layout {
    let room: CGFloat
    let spacing: CGFloat
    /// The height at which `lines` lines of the command show.
    let command: CGFloat

    /// So much of a command is always on show, at any size of the text.
    static let lines: CGFloat = 3

    /// Whether there is no room for so much of the command and an `answer`:
    /// then both scroll as one.
    static func isLow(_ room: CGFloat, command: CGFloat, answer: CGFloat) -> Bool {
        command > 0 && command + answer > room
    }

    private func heights(_ views: Subviews, _ width: CGFloat?) -> (asked: CGFloat, answers: CGFloat)
    {
        let whole = views.map {
            $0.sizeThatFits(ProposedViewSize(width: width, height: nil)).height
        }
        return Self.heights(
            asked: whole[0], answers: whole[1], room: room - spacing, command: command)
    }

    /// Of `room`, all but the space between the two.
    static func heights(
        asked: CGFloat, answers: CGFloat, room: CGFloat, command: CGFloat = 0
    ) -> (asked: CGFloat, answers: CGFloat) {
        guard asked + answers > room else { return (asked, answers) }
        // The answers scroll before the command shrinks further.
        let answers = min(answers, max(room - asked, min(room * 0.4, room - command)))
        return (max(room - answers, 0), answers)
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let (asked, answers) = heights(subviews, proposal.width)
        let width =
            proposal.width ?? subviews.map { $0.sizeThatFits(.unspecified).width }.max() ?? 0
        return CGSize(width: width, height: asked + spacing + answers)
    }

    func placeSubviews(
        in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
    ) {
        let (asked, answers) = heights(subviews, bounds.width)
        subviews[0].place(
            at: bounds.origin, proposal: ProposedViewSize(width: bounds.width, height: asked))
        subviews[1].place(
            at: CGPoint(x: bounds.minX, y: bounds.minY + asked + spacing),
            proposal: ProposedViewSize(width: bounds.width, height: answers))
    }
}

/// As high as what is in it, up to `height`.
private struct AtMost: Layout {
    let height: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let whole = subviews[0].sizeThatFits(ProposedViewSize(width: proposal.width, height: nil))
        return CGSize(width: proposal.width ?? whole.width, height: min(whole.height, height))
    }

    func placeSubviews(
        in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
    ) {
        subviews[0].place(at: bounds.origin, proposal: ProposedViewSize(bounds.size))
    }
}

/// Shows all of its content, or scrolls and says that there is more.
private struct Whole<Content: View>: View {
    @ViewBuilder let content: Content
    /// How much of it is there, how much fits, and where it ends now.
    @ViewState private var height: CGFloat = 0
    @ViewState private var shown: CGFloat = 0
    @ViewState private var end: CGFloat = 0

    private static var tolerance: CGFloat { 2 }

    var body: some View {
        let scrolls = shown > 0 && height > shown + Self.tolerance
        let hasMore = end > shown + Self.tolerance
        ScrollViewReader { place in
            VStack(spacing: 0) {
                ScrollView {
                    content
                        .background { measure(\.size.height, $height) }
                        .background {
                            GeometryReader { room in
                                let end = room.frame(in: .named("whole")).maxY
                                Color.clear.onChange(of: end, initial: true) { self.end = end }
                            }
                        }
                    Color.clear.frame(height: 0).id("end")
                }
                .scrollBounceBehavior(.basedOnSize)
                .coordinateSpace(.named("whole"))
                .background { measure(\.size.height, $shown) }
                if scrolls {
                    Button {
                        withAnimation { place.scrollTo("end", anchor: .bottom) }
                    } label: {
                        HStack(spacing: Space.x6) {
                            Icon(.chevronDown, size: 16)
                            Text("More below").type(.captionStrong)
                        }
                        .foregroundStyle(Theme.ink)
                        .frame(maxWidth: .infinity, minHeight: Size.control)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .overlay(alignment: .top) { Hairline() }
                    // Its place stays, or the last lines would move.
                    .opacity(hasMore ? 1 : 0)
                    .disabled(!hasMore)
                    .accessibilityHidden(!hasMore)
                }
            }
        }
    }
}

/// The command or the change a question is about, all of it.
struct CodeExcerpt: View {
    let code: String

    var body: some View {
        CodeLines(
            lines: code.split(separator: "\n", omittingEmptySubsequences: false).map(String.init),
            selectable: false
        )
        .background(Theme.code, in: RoundedRectangle(cornerRadius: Radius.control))
        // As one and as it is, also what is not in sight.
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(verbatim: code))
    }
}

/// Code as it is, its lines wrapped; those of a change in the colours of
/// what they do.
struct CodeLines: View {
    let lines: [String]
    /// Text to select has to be the text itself; other text breaks where it
    /// is easier to read.
    var selectable = true
    /// The addresses of the session's machine in it lead to their pages.
    var links = false
    /// The room over the first line and under the last.
    static let edge = Space.x8

    /// Lines that look the same are one text, which is laid out and selected as
    /// one.
    struct Block: Equatable {
        let sign: Character?
        var lines: [String]

        /// A text any longer has no room in the picture it is drawn into.
        static let most = 100
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(Self.blocks(of: lines).enumerated()), id: \.offset) { _, block in
                let shown = block.lines.map {
                    $0.isEmpty ? " " : selectable ? $0 : unbroken($0)
                }
                let text = shown.joined(separator: "\n")
                Group {
                    if links {
                        LinkedText(text).textSelection(.enabled)
                    } else if selectable {
                        Text(verbatim: text).textSelection(.enabled)
                    } else {
                        Text(verbatim: text)
                    }
                }
                .type(.mono)
                .foregroundStyle(Theme.ink)
                .neverCut()
                .padding(.horizontal, Space.x12)
                .padding(.vertical, 1)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(
                    block.sign == "+"
                        ? Theme.addedLine : block.sign == "-" ? Theme.removedLine : Theme.clear)
            }
        }
        .padding(.vertical, Self.edge)
    }

    static func blocks(of lines: [String]) -> [Block] {
        let patch = Question.isPatch(lines.joined(separator: "\n"))
        var blocks: [Block] = []
        for line in lines {
            let sign = patch ? sign(of: line) : nil
            if let last = blocks.last, last.sign == sign, last.lines.count < Block.most {
                blocks[blocks.count - 1].lines.append(line)
            } else {
                blocks.append(Block(sign: sign, lines: [line]))
            }
        }
        return blocks
    }

    /// Whether a line of a change was added or removed; line numbers may
    /// stand before the sign.
    private static func sign(of line: String) -> Character? {
        if line.hasPrefix("+++") || line.hasPrefix("---") { return nil }
        let rest = line.drop { $0.isWhitespace || $0.isNumber }
        return rest.first.flatMap { "+-".contains($0) ? $0 : nil }
    }
}
