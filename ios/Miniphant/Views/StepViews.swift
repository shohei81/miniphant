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
    /// The page it is opened on.
    let from: Screen
    @Environment(\.dismiss) private var dismiss
    @Environment(\.agentWaits) private var waits
    @Environment(\.pageLinks) private var links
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
                            model.open(.subagent(open.ref, id: $0), from: from)
                        }
                        .watchesSubagents(of: session, open, model)
                    }
                    if let links, let page = step.step?.target.flatMap(links.place), page.isFile {
                        Button("Open the page") {
                            dismiss()
                            links.open(page)
                        }
                        .buttonStyle(.smallPill)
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
        .opensPages(links?.leaving { dismiss() })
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
                    String.init), links: true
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
    @Bindable var state: ExecutionState
    @Environment(\.agentWaits) private var waits

    var body: some View {
        let running = chat.messages.filter { $0.role == .action && !$0.done }
        let turns = ExecutionTurn.grouping(
            chat.messages.filter { $0.done || $0.role != .action }, by: state.filter)
        RowList(rows: rows(running: running, turns), place: state.place) { row in
            content(of: row).padding(.top, spaceAbove(row))
        }
        .page(
            String(localized: "Execution"),
            detail: "\(session.name) · \(stepCount(chat.messages))"
        )
        .sheet(item: $state.opened) { opened in
            if let step = chat.messages.first(where: { $0.seq == opened.id }) {
                StepSheet(
                    model: model, session: session, open: open, conversation: session.id,
                    step: step,
                    from: .execution(open.ref)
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
                        label: filter.title, symbol: filter.symbol, selected: state.filter == filter
                    ) {
                        state.filter = filter
                    }
                }
                let filter = state.filter
                let other = !StepFilter.shown.contains(filter)
                Menu {
                    Picker("More kinds", selection: $state.filter) {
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
        .sensoryFeedback(.selection, trigger: state.filter)
    }

    private func now(_ step: ChatMessage) -> some View {
        Button {
            state.opened = OpenedStep(id: step.seq)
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

    // MARK: - Its rows

    private enum StepRowKind: Identifiable {
        case filters
        case running(ChatMessage)
        /// Why there are no steps.
        case nothing
        case turn(ExecutionTurn)
        case step(ChatMessage, isFirst: Bool)

        enum ID: Hashable {
            case filters, nothing
            case running(UInt64)
            case turn(UInt64)
            case step(UInt64)
        }

        var id: ID {
            switch self {
            case .filters: .filters
            case .running(let step): .running(step.seq)
            case .nothing: .nothing
            case .turn(let turn): .turn(turn.id)
            case .step(let step, _): .step(step.seq)
            }
        }
    }

    private func rows(running: [ChatMessage], _ turns: [ExecutionTurn]) -> [StepRowKind] {
        let isEmpty = !chat.loaded || turns.isEmpty && running.isEmpty
        return [.filters] + running.map(StepRowKind.running) + (isEmpty ? [.nothing] : [])
            + turns.flatMap { turn in
                [.turn(turn)]
                    + turn.steps.enumerated().map { .step($0.element, isFirst: $0.offset == 0) }
            }
    }

    private func spaceAbove(_ row: StepRowKind) -> CGFloat {
        switch row {
        case .filters: Space.x4
        case .running, .nothing, .turn: Space.x20
        case .step(_, let isFirst): isFirst ? Space.x4 : 0
        }
    }

    @ViewBuilder
    private func content(of row: StepRowKind) -> some View {
        switch row {
        case .filters: filters
        case .running(let step): now(step)
        case .nothing: nothing
        case .turn(let turn): heading(turn)
        // Under each other their lines are one.
        case .step(let step, _): Timeline(steps: [step]) { state.opened = OpenedStep(id: $0.seq) }
        }
    }

    @ViewBuilder
    private var nothing: some View {
        if chat.loaded {
            VStack(alignment: .leading, spacing: Space.x20) {
                Text(state.filter == .all ? "No steps" : "No steps of this kind")
                    .type(.control).foregroundStyle(Theme.secondary)
                if state.filter != .all {
                    Button("Show all steps") { state.filter = .all }.buttonStyle(.smallPill)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        } else if let failure = chat.failure {
            ErrorLine(text: failure)
        } else {
            LoadingLine(text: "Reading the conversation…")
        }
    }

    private func heading(_ turn: ExecutionTurn) -> some View {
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
