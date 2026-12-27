import HubSession
import MphantFFI
import SwiftUI

/// The steps of a turn, one under the other along a line; a tap opens one.
struct Timeline: View {
    let steps: [ChatMessage]
    let open: (ChatMessage) -> Void

    var body: some View {
        VStack(spacing: 0) {
            ForEach(steps, id: \.seq) { step in
                Button {
                    open(step)
                } label: {
                    StepRow(step: step)
                }
                .buttonStyle(StepStyle())
            }
        }
        .padding(.leading, Space.x14)
        .overlay(alignment: .leading) {
            Rectangle().fill(Theme.line).frame(width: 1).padding(.leading, Space.x8)
        }
    }

    private struct StepStyle: ButtonStyle {
        func makeBody(configuration: Configuration) -> some View {
            configuration.label
                .padding(.leading, Space.x10)
                .background(
                    configuration.isPressed ? Theme.fillPressed : Theme.clear,
                    in: RoundedRectangle(cornerRadius: Radius.control))
        }
    }
}

/// One thing an agent did: what, on what, and what came of it.
struct StepRow: View {
    let step: ChatMessage
    /// As tall as a finger needs in a list of its own.
    var height = Size.step

    var body: some View {
        HStack(spacing: Space.x10) {
            Icon(step.stepSymbol, size: 18)
                .foregroundStyle(step.failed ? Theme.danger : Theme.secondary)
            HStack(alignment: .firstTextBaseline, spacing: Space.x8) {
                Text(verbatim: step.stepTitle).type(.detail)
                    .foregroundStyle(step.failed ? Theme.danger : Theme.ink)
                    .layoutPriority(1)
                if let target = step.step?.target {
                    Text(verbatim: target.split(separator: "\n").first.map(String.init) ?? target)
                        .type(.mono).foregroundStyle(Theme.secondary)
                        .truncationMode(step.step?.kind == .run ? .tail : .middle)
                }
            }
            .lineLimit(1)
            Spacer(minLength: 0)
            StepResult(step: step)
        }
        .frame(minHeight: height)
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
    }
}

private struct AgentWaitsKey: EnvironmentKey {
    static let defaultValue = false
}

extension EnvironmentValues {
    /// The agent waits for an answer: the step it asks about has not begun,
    /// and nothing of it turns or counts.
    var agentWaits: Bool {
        get { self[AgentWaitsKey.self] }
        set { self[AgentWaitsKey.self] = newValue }
    }
}

/// What came of a step: lines changed, else the time it took.
struct StepResult: View {
    let step: ChatMessage
    @Environment(\.agentWaits) private var waits

    var body: some View {
        if !step.done {
            if !waits { Spinner() }
        } else if let edit = step.step, edit.added != nil || edit.removed != nil {
            Counts(added: edit.added ?? 0, removed: edit.removed ?? 0)
        } else if let took = step.stepTook {
            Text(verbatim: step.failed ? "\(String(localized: "Failed")) · \(took)" : took)
                .type(.caption).monospacedDigit().fixedSize()
                .foregroundStyle(step.failed ? Theme.danger : Theme.secondary)
        } else if step.failed {
            Text("Failed").type(.caption).foregroundStyle(Theme.danger).fixedSize()
        }
    }
}

/// The whole of a step: what went in, what came out, when and how long.
struct StepSheet: View {
    let model: AppModel
    let session: Session
    let open: OpenSession
    /// The one it is in: the session's, or a subagent's.
    let conversation: String
    let step: ChatMessage
    @Environment(\.dismiss) private var dismiss
    @Environment(\.agentWaits) private var waits
    @ViewState private var detail: StepDetail?
    @ViewState private var failure: String?

    var body: some View {
        VStack(spacing: 0) {
            SheetHeader(title: step.stepTitle, close: { dismiss() }) {
                Icon(step.stepSymbol).foregroundStyle(step.failed ? Theme.danger : Theme.secondary)
            } trailing: {
                if let detail {
                    ShareLink(
                        item: [detail.input, detail.output].compactMap { $0 }.joined(
                            separator: "\n\n")
                    ) {
                        IconSpot(symbol: .share, size: 20)
                    }
                    .accessibilityLabel("Share")
                }
            }
            ScrollView {
                VStack(alignment: .leading, spacing: Space.x16) {
                    when
                    if let ids = step.step?.subagents, !ids.isEmpty {
                        StartedSubagents(ids: ids, subagents: open.subagents) {
                            dismiss()
                            model.path.append(.subagent(open.ref, id: $0))
                        }
                        .watchesSubagents(of: session, open, model)
                    }
                    if let failure {
                        ErrorLine(text: failure)
                    } else if let detail {
                        part(inputTitle, detail.input)
                        if let output = detail.output, !output.isEmpty {
                            part(String(localized: "Output"), output)
                            if detail.cut {
                                Text("The last 64 KB")
                                    .type(.caption).foregroundStyle(Theme.tertiary)
                            }
                        } else {
                            Text(
                                step.done
                                    ? "No output"
                                    : waits ? "Waiting for your answer" : "Still running"
                            )
                            .type(.control).foregroundStyle(Theme.secondary)
                        }
                    } else {
                        LoadingLine(text: "Reading the step…")
                    }
                }
                .padding(.horizontal, Space.x16)
                .padding(.bottom, Space.x24)
            }
        }
        .sheetPage(detents: [.medium, .large])
        // Again when it ends: then its output is there.
        .task(id: step.done) {
            do {
                detail = try await open.machine.stepDetail(session: conversation, seq: step.seq)
                failure = nil
            } catch {
                if !Task.isCancelled { failure = error.userMessage }
            }
        }
    }

    private var when: some View {
        let at = Date(timeIntervalSince1970: TimeInterval(step.at))
        let time = at.formatted(
            date: Calendar.current.isDateInToday(at) ? .omitted : .abbreviated, time: .standard)
        return HStack(spacing: Space.x14) {
            if step.failed { Text("Failed").foregroundStyle(Theme.danger) }
            if let took = step.stepTook { Text(verbatim: took).foregroundStyle(Theme.secondary) }
            Text("began at \(time)").foregroundStyle(Theme.tertiary)
        }
        .type(.control)
        .monospacedDigit()
    }

    private var inputTitle: String {
        switch step.step?.kind {
        case .run: String(localized: "Command")
        case .edit: String(localized: "Change")
        default: String(localized: "Input")
        }
    }

    private func part(_ title: String, _ text: String) -> some View {
        VStack(alignment: .leading, spacing: Space.x8) {
            SectionHeader(text: title) { CopyIcon(text: text) }
            CodeLines(
                lines: text.split(separator: "\n", omittingEmptySubsequences: false).map(
                    String.init)
            )
            .background(Theme.code, in: RoundedRectangle(cornerRadius: Radius.control))
        }
    }
}

/// Copies what is beside it.
struct CopyIcon: View {
    let text: String
    var label: LocalizedStringKey = "Copy"
    var color = Theme.secondary
    @ViewState private var copied = false

    var body: some View {
        Button {
            UIPasteboard.general.string = text
            copied = true
        } label: {
            Icon(copied ? .check : .copy, size: 18)
                .foregroundStyle(color)
                // Larger to touch than it takes room.
                .padding(Space.x12)
                .contentShape(Rectangle())
                .padding(-Space.x12)
        }
        .buttonStyle(.plain)
        .accessibilityLabel(copied ? "Copied" : label)
        .sensoryFeedback(.success, trigger: copied) { _, now in now }
        .task(id: copied) {
            guard copied else { return }
            try? await Task.sleep(for: .seconds(2))
            copied = false
        }
    }
}

/// The top of a sheet: what it is, and the way out.
struct SheetHeader<Mark: View, Trailing: View>: View {
    let title: String
    let close: () -> Void
    @ViewBuilder let mark: Mark
    @ViewBuilder let trailing: Trailing

    var body: some View {
        HStack(spacing: Space.x10) {
            mark
            Text(verbatim: title).type(.title).foregroundStyle(Theme.ink).lineLimit(1)
                .accessibilityAddTraits(.isHeader)
            Spacer(minLength: 0)
            HStack(spacing: -Space.x4) {
                trailing
                IconButton(.x, "Close", size: 20, action: close)
            }
        }
        .padding(.leading, Space.x16)
        .padding(.trailing, Space.x4)
        .frame(minHeight: Size.button)
        .padding(.top, Space.x14)
    }
}

extension SheetHeader where Trailing == EmptyView {
    init(title: String, close: @escaping () -> Void, @ViewBuilder mark: () -> Mark) {
        self.init(title: title, close: close, mark: mark) { EmptyView() }
    }
}

private struct SheetPage: ViewModifier {
    let detents: Set<PresentationDetent>
    @Environment(\.palette) private var palette

    func body(content: Content) -> some View {
        content
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            .presentationDetents(detents)
            .presentationDragIndicator(.visible)
            .presentationBackground(Color(hex: palette.raised))
            .presentationCornerRadius(Radius.panel)
    }
}

extension View {
    /// A sheet on the surface of panels, as high as `detents` say.
    func sheetPage(detents: Set<PresentationDetent>) -> some View {
        modifier(SheetPage(detents: detents))
    }
}

/// Everything the agent ran in a session, the newest first.
struct ExecutionPage: View {
    let model: AppModel
    let session: Session
    let open: OpenSession
    let chat: ChatLog
    @ViewState private var filter = StepFilter.all
    @ViewState private var opened: OpenedStep?
    @Environment(\.agentWaits) private var waits

    var body: some View {
        let running = chat.messages.filter { $0.role == .action && !$0.done }
        let turns = ExecutionTurn.grouping(
            chat.messages.filter { $0.done || $0.role != .action }, by: filter)
        ScrollView {
            LazyVStack(alignment: .leading, spacing: Space.x20) {
                filters.padding(.top, Space.x4)
                ForEach(running, id: \.seq) { step in now(step) }
                if !chat.loaded {
                    if let failure = chat.failure {
                        ErrorLine(text: failure)
                    } else {
                        LoadingLine(text: "Reading the conversation…")
                    }
                } else if turns.isEmpty, running.isEmpty {
                    Text(filter == .all ? "No steps" : "No steps of this kind")
                        .type(.control).foregroundStyle(Theme.secondary)
                    if filter != .all {
                        Button("Show all steps") { filter = .all }.buttonStyle(.smallPill)
                    }
                }
                ForEach(turns) { turn in section(turn) }
            }
            .padding(.horizontal, Space.x16)
            .padding(.bottom, Space.x24)
        }
        .page(
            String(localized: "Execution"),
            detail: "\(session.name) · \(stepCount(chat.messages))"
        )
        .sheet(item: $opened) { opened in
            if let step = chat.messages.first(where: { $0.seq == opened.id }) {
                StepSheet(
                    model: model, session: session, open: open, conversation: session.id, step: step
                )
            }
        }
    }

    private var filters: some View {
        // They pass the edge where the words or the type are long.
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: Space.x6) {
                ForEach(StepFilter.shown, id: \.self) { filter in
                    Chip(
                        label: filter.title, symbol: filter.symbol, selected: self.filter == filter
                    ) {
                        self.filter = filter
                    }
                }
                let other = !StepFilter.shown.contains(filter)
                Menu {
                    Picker("More kinds", selection: $filter) {
                        ForEach(StepFilter.more, id: \.self) { filter in
                            if let symbol = filter.symbol {
                                Label {
                                    Text(verbatim: filter.title)
                                } icon: {
                                    Image(menu: symbol)
                                }
                                .tag(filter)
                            }
                        }
                    }
                } label: {
                    ChipLabel(
                        label: other ? filter.title : nil,
                        symbol: other ? filter.symbol : .listFilter,
                        selected: other)
                }
                .plainMenu()
                .accessibilityLabel("More kinds")
            }
        }
        .scrollClipDisabled()
        .sensoryFeedback(.selection, trigger: filter)
    }

    private func now(_ step: ChatMessage) -> some View {
        Button {
            opened = OpenedStep(id: step.seq)
        } label: {
            VStack(alignment: .leading, spacing: Space.x4) {
                HStack(spacing: Space.x10) {
                    if waits {
                        Icon(step.stepSymbol, size: 15).foregroundStyle(Theme.secondary)
                    } else {
                        Spinner(size: 15)
                    }
                    Text(verbatim: step.stepTitle).type(.detail).fontWeight(.semibold)
                        .foregroundStyle(Theme.ink)
                    Spacer(minLength: 0)
                    if !waits {
                        TimelineView(.periodic(from: .now, by: 1)) { context in
                            let ran = context.date.timeIntervalSince1970 - TimeInterval(step.at)
                            Text(
                                verbatim: durationText(
                                    ms: UInt64(max(ran, 0)) * 1000, japanese: speaksJapanese)
                            )
                            .type(.caption).monospacedDigit().foregroundStyle(Theme.secondary)
                        }
                    }
                }
                if let target = step.step?.target {
                    Text(verbatim: target).type(.mono).foregroundStyle(Theme.ink).lineLimit(3)
                        .multilineTextAlignment(.leading)
                        .padding(.leading, 15 + Space.x10)
                }
            }
            .padding(.horizontal, Space.x16)
            .padding(.top, Space.x12)
            .padding(.bottom, Space.x14)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .buttonStyle(.cardRow)
        .panel()
    }

    private func section(_ turn: ExecutionTurn) -> some View {
        VStack(alignment: .leading, spacing: Space.x4) {
            HStack(spacing: Space.x8) {
                Text(
                    verbatim: turn.said?.split(separator: "\n").first.map(String.init)
                        ?? String(localized: "Before your first message")
                )
                .type(.captionStrong).foregroundStyle(Theme.ink).lineLimit(1)
                .accessibilityAddTraits(.isHeader)
                Spacer(minLength: 0)
                Text(turn.at, format: .dateTime.hour().minute())
                    .type(.caption).monospacedDigit().foregroundStyle(Theme.secondary)
            }
            Timeline(steps: turn.steps) { opened = OpenedStep(id: $0.seq) }
        }
    }
}

/// `14 steps`.
func stepCount(_ messages: [ChatMessage]) -> String {
    String(localized: "\(messages.count { $0.role == .action }) steps")
}

/// The step whose sheet is open, by its number.
struct OpenedStep: Identifiable {
    let id: UInt64
}
