import HubSession
import LayoutRules
import MphantFFI
import SwiftUI

/// What was said in a session, from its harness's transcript: one centred
/// column that follows its end while the end is in view. The desk's cursor
/// stands on one block of it, or on a step in one. As the session's execution
/// it is the steps alone, all of them in full.
struct ConversationView: View {
    let model: AppModel
    let machine: HubSession
    let window: DeskWindow
    let ref: SessionRef
    /// Only what the agent did.
    var execution = false

    @Environment(\.appLanguage) private var lang
    /// Whether the end is in view; only then does new text scroll it.
    @ViewState private var atBottom = true
    @ViewState private var viewport: CGFloat = 0
    @ViewState private var extent: CGFloat = 0
    /// Where the blocks near the view are, for the one in the middle.
    @ViewState private var places = Places()
    @ViewState private var scroller = Scroller()

    /// Not observed: it changes with every point scrolled.
    private final class Places {
        var frames: [UInt64: CGRect] = [:]
        var steps: [UInt64: CGRect] = [:]
        var height: CGFloat = 0

        /// The step in the middle, or else the block.
        var middle: UInt64? { nearest(steps, within: 0) ?? nearest(frames, within: .infinity) }

        private func nearest(_ frames: [UInt64: CGRect], within distance: CGFloat) -> UInt64? {
            func away(_ frame: CGRect) -> CGFloat {
                abs(frame.midY - height / 2) - frame.height / 2
            }
            return frames.min { away($0.value) < away($1.value) }
                .flatMap { away($0.value) <= distance ? $0.key : nil }
        }
    }

    var body: some View {
        let chat = machine.sessionChat(for: ref.session)
        let running = machine.session(id: ref.session)?.status == .working
        let entries = Entry.grouping(chat.messages, running: running)
        let shown = execution ? entries.filter { !$0.block.steps.isEmpty } : entries
        let turns = execution ? Turn.starting(in: entries) : [:]
        let sent =
            execution
            ? []
            : DeskModel.SentMessage.missing(
                model.desk.sent[ref] ?? [], in: chat.messages, working: running)
        Group {
            if let failure = chat.failure, chat.messages.isEmpty {
                EmptyNote(failure)
            } else if execution, chat.loaded, shown.isEmpty {
                EmptyNote(
                    lang.t(
                        "The agent has not done anything in this session yet",
                        "このセッションではまだ何も実行されていません"))
            } else if chat.loaded, chat.messages.isEmpty, sent.isEmpty, !running {
                EmptyNote(
                    lang.t(
                        "Nothing was said in this session yet", "このセッションではまだ何も発言されていません"
                    ))
            } else {
                column(shown, sent: sent, turns: turns)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .contentShape(Rectangle())
        .simultaneousGesture(
            TapGesture().onEnded {
                model.desk.click(.window(window: window.id, part: .reading))
            }
        )
        .onChange(of: entries.map(\.block), initial: true) { _, blocks in
            model.desk.setBlocks(blocks, of: ref)
        }
        .onChange(of: [chat.messages.count, running ? 1 : 0]) {
            model.desk.settleSent(of: ref, in: chat.messages, working: running)
        }
        .environment(\.openURL, OpenURLAction(handler: open))
        .environment(
            \.markdownImages,
            MarkdownImages { [machine, session = ref.session] path in
                try? await machine.download(session: session, path: path)
            })
    }

    /// A link of the agent's: a page goes to the browser, and a file of the
    /// session's folder, `src/a.rs:120`, opens in the window.
    private func open(_ url: URL) -> OpenURLAction.Result {
        guard url.scheme == nil || url.isFileURL else {
            if WebLink.allows(url) { return .systemAction }
            model.desk.say(WebLink.refusal(of: url), error: true)
            return .handled
        }
        let name = url.isFileURL ? url.path : url.relativeString.removingPercentEncoding ?? ""
        let folder = machine.session(id: ref.session)?.cwd.map { $0 + "/" } ?? ""
        let parts = name.split(separator: ":", omittingEmptySubsequences: false)
        let line = parts.count > 1 ? parts.dropFirst().first.flatMap { UInt32($0) } : nil
        var path = line == nil ? name : String(parts[0])
        if !folder.isEmpty, path.hasPrefix(folder) { path.removeFirst(folder.count) }
        guard !path.isEmpty, !path.hasPrefix("/") else {
            model.desk.say(
                lang.t(
                    "“\(path)” is not in the session's folder",
                    "「\(path)」はセッションのフォルダの外にあります"), error: true)
            return .handled
        }
        model.desk.click(.file(window: window.id, path: path, line: line))
        return .handled
    }

    /// A file of a message, beside the conversation.
    private func show(_ file: TileFile) {
        model.desk.click(.attachment(window: window.id, path: file.path))
    }

    private func column(
        _ entries: [Entry], sent: [DeskModel.SentMessage], turns: [UInt64: Turn]
    ) -> some View {
        GeometryReader { pane in
            ScrollViewReader { proxy in
                ScrollView {
                    VStack(spacing: 0) {
                        LazyVStack(alignment: .leading, spacing: execution ? 0 : Space.x12) {
                            ForEach(entries) { entry in
                                if let turn = turns[entry.id] {
                                    TurnHead(turn: turn)
                                        .padding(
                                            .top, entry.id == entries.first?.id ? 0 : Space.x16
                                        )
                                        .padding(.bottom, Space.x4)
                                }
                                row(entry)
                            }
                            ForEach(sent, id: \.at) { message in
                                UserMessage(text: message.text, files: message.files, open: show)
                            }
                        }
                        .readingColumn()
                        .padding(.top, execution ? Space.x20 : Space.x14)
                        .padding(.bottom, execution ? Space.x16 : 0)
                        Color.clear
                            .frame(height: Size.line)
                            .id(ConversationMarks.bottom)
                            .onGeometryChange(for: ConversationPosition.self) { marker in
                                let viewport = marker.bounds(of: .scrollView)?.height ?? 0
                                return ConversationPosition(
                                    below: marker.frame(in: .scrollView).maxY - viewport,
                                    viewport: viewport,
                                    extent: marker.frame(in: .named(ConversationMarks.content)).maxY
                                )
                            } action: { position in
                                let moved =
                                    position.viewport != viewport || position.extent != extent
                                viewport = position.viewport
                                extent = position.extent
                                if atBottom, moved, position.below > 1 {
                                    // It grew past its end, or what lies below
                                    // it grew; nobody scrolled away.
                                    proxy.scrollTo(ConversationMarks.bottom, anchor: .bottom)
                                } else {
                                    // Within a line or two counts as at the end.
                                    atBottom = position.below <= Space.x48
                                }
                            }
                    }
                    .coordinateSpace(.named(ConversationMarks.content))
                    // A short conversation rests on the composer.
                    .frame(
                        maxWidth: .infinity, minHeight: pane.size.height,
                        alignment: execution ? .top : .bottom
                    )
                    .overlayScrollers()
                    .background(ScrollerProbe(scroller: scroller))
                }
                .clipped()
                .onAppear {
                    proxy.scrollTo(ConversationMarks.bottom, anchor: .bottom)
                    scroller.onScroll = { follow() }
                }
                .onChange(of: pane.size.height, initial: true) { places.height = $1 }
                .onChange(of: sent) { _, now in
                    // What was just sent is looked at, wherever one was.
                    guard !now.isEmpty else { return }
                    atBottom = true
                    proxy.scrollTo(ConversationMarks.bottom, anchor: .bottom)
                }
                .onChange(of: Progress(entries)) {
                    if atBottom { proxy.scrollTo(ConversationMarks.bottom, anchor: .bottom) }
                }
                .onChange(of: window.opened + window.whole) {
                    // What a step opened to is read from its start.
                    guard let step = window.step, window.opened.contains(step) else { return }
                    atBottom = false
                    DispatchQueue.main.async {
                        guard let row = places.steps[step], row.minY < 0 || row.maxY > places.height
                        else { return }
                        proxy.scrollTo(StepID(seq: step), anchor: .top)
                    }
                }
                .onChange(of: model.desk.moves[window.id]) { _, move in
                    guard let move else { return }
                    switch move.goal {
                    case .reveal(let seq):
                        let last = entries.last?.id == seq || entries.last?.lastStep == seq
                        atBottom = last
                        // A step is meant only when it is not all of its block.
                        let step = window.step == seq ? places.steps[seq] : nil
                        if let frame = step ?? places.frames[seq], frame.minY >= 0,
                            frame.maxY <= places.height
                        {
                            return
                        }
                        if last {
                            proxy.scrollTo(ConversationMarks.bottom, anchor: .bottom)
                        } else if step != nil {
                            proxy.scrollTo(StepID(seq: seq), anchor: UnitPoint.center)
                        } else {
                            proxy.scrollTo(
                                entries.last { $0.id <= seq }?.id ?? seq, anchor: UnitPoint.center)
                        }
                    case .by(.top):
                        atBottom = false
                        if let first = entries.first { proxy.scrollTo(first.id, anchor: .top) }
                    case .by(.bottom):
                        atBottom = true
                        proxy.scrollTo(ConversationMarks.bottom, anchor: .bottom)
                    case .by(.lines(let count)):
                        if scroller.scroll(by: CGFloat(count) * TextStyle.chat.lineHeight) {
                            atBottom = false
                        } else {
                            step(by: Int(count), in: entries)
                        }
                    case .by(.halfPages(let count)):
                        if scroller.scroll(by: CGFloat(count) * places.height / 2) {
                            atBottom = false
                        } else {
                            step(by: count > 0 ? entries.count : -entries.count, in: entries)
                        }
                    }
                }
            }
        }
    }

    /// Tells the desk which block is in the middle now, once the rows that
    /// came into view are laid out.
    private func follow() {
        DispatchQueue.main.async {
            guard let seq = places.middle, seq != window.step ?? window.block else { return }
            model.desk.scrolled(window.id, to: seq)
        }
    }

    /// Where nothing is left to scroll the cursor goes on by itself, so that
    /// every message can be reached, also in a conversation that fits.
    private func step(by count: Int, in entries: [Entry]) {
        guard let at = entries.firstIndex(where: { $0.id == window.block }) else { return }
        let to = min(max(0, at + count), entries.count - 1)
        guard to != at else { return }
        DispatchQueue.main.async { model.desk.scrolled(window.id, to: entries[to].id) }
    }

    private func row(_ entry: Entry) -> some View {
        EntryView(
            model: model, entry: entry, window: window, ref: ref, execution: execution
        ) { seq, frame in places.steps[seq] = frame }
        .id(entry.id)
        .onGeometryChange(for: CGRect.self) {
            $0.frame(in: .scrollView)
        } action: {
            places.frames[entry.id] = $0
        }
        .onDisappear { places.frames[entry.id] = nil }
    }

    /// What grows as a conversation moves on; a change means "follow it".
    private struct Progress: Equatable {
        let count: Int
        let length: Int

        init(_ entries: [Entry]) {
            count = entries.count
            let last = entries.last?.block
            length = (last?.text.utf8.count ?? 0) + (last?.steps.count ?? 0)
        }
    }
}

/// Names in a conversation's scroll view, outside the view so the layout
/// code that runs off the main actor can read them.
private enum ConversationMarks {
    static let bottom = "bottom"
    nonisolated static let content = "content"
}

/// Where the end of a conversation is, in a list of this height.
private struct ConversationPosition: Equatable {
    /// How far it is below what is in view.
    let below: CGFloat
    let viewport: CGFloat
    let extent: CGFloat
}

/// One thing in the column: a message, or the steps an agent took in a row
/// (`chatBlocks`, the rule every app shows a conversation by).
struct Entry: Identifiable {
    /// None for steps.
    let message: ChatMessage?
    /// What the desk knows of it.
    let block: DeskBlock

    var id: UInt64 { block.seq }
    var lastStep: UInt64? { block.steps.last?.seq }

    private init(_ message: ChatMessage) {
        self.message = message
        block = DeskBlock(
            seq: message.seq, user: message.role == .user, text: message.text, steps: [],
            folds: false, tookMs: nil,
            code: message.role == .agent ? Markdown.code(in: message.text) : [],
            files: message.files.map {
                DeskAttachment(name: $0.name, path: $0.path, picture: $0.picture, size: $0.size)
            })
    }

    private init(steps: ArraySlice<ChatMessage>, tookMs: UInt64?, running: Bool) {
        message = nil
        block = DeskBlock(
            seq: steps.first!.seq, user: false, text: "",
            steps: steps.map { DeskStep($0, running: running) },
            // While their turn runs all of them are on show.
            folds: tookMs != nil, tookMs: tookMs, code: [], files: [])
    }

    /// `running`: the conversation's last turn still runs.
    static func grouping(_ messages: [ChatMessage], running: Bool) -> [Entry] {
        let lines = messages.map {
            StepLine(role: $0.role, done: $0.done, failed: $0.failed, at: $0.at)
        }
        return chatBlocks(lines: lines, running: running).map { block in
            switch block {
            case .message(let index):
                Entry(messages[Int(index)])
            case .steps(let start, let end):
                Entry(steps: messages[Int(start)..<Int(end)], tookMs: nil, running: running)
            case .folded(let start, let end, _, let seconds):
                Entry(
                    steps: messages[Int(start)..<Int(end)], tookMs: seconds * 1000, running: false)
            }
        }
    }
}

extension DeskStep {
    /// `running`: so does the agent. While it waits for an answer the step
    /// that asked stands still.
    fileprivate init(_ message: ChatMessage, running: Bool) {
        let step = message.step
        self.init(
            seq: message.seq, kind: step?.kind ?? .tool, title: step?.title ?? message.text,
            target: step?.target, added: step?.added, removed: step?.removed,
            tookMs: step?.tookMs, failed: message.failed, running: running && !message.done)
    }
}

private struct EntryView: View {
    let model: AppModel
    let entry: Entry
    let window: DeskWindow
    let ref: SessionRef
    let execution: Bool
    /// Where a step on show is.
    let onPlace: (_ step: UInt64, _ frame: CGRect?) -> Void
    @Environment(\.appLanguage) private var lang
    @Environment(\.theme) private var theme

    var body: some View {
        // The user went to it, or copied it, and not one of its steps.
        let here =
            window.marked && window.focused && window.part == .reading
            && window.block == entry.id && window.step == nil
        content
            .frame(maxWidth: .infinity, alignment: .leading)
            .background {
                if here {
                    // Around the text and beyond the column, so nothing moves.
                    RoundedRectangle(cornerRadius: Radius.field)
                        .fill(theme.fill)
                        .padding(.horizontal, -Space.x12)
                        .padding(.vertical, -Space.x8)
                }
            }
            .contentShape(Rectangle())
            .simultaneousGesture(TapGesture().onEnded { click(fold: false) })
            .accessibilityElement(children: .contain)
            .accessibilityAddTraits(here ? .isSelected : [])
    }

    private func click(fold: Bool) {
        model.desk.click(.block(window: window.id, seq: entry.id, fold: fold))
    }

    @ViewBuilder private var content: some View {
        if let message = entry.message {
            said(message)
                .help(
                    Date(timeIntervalSince1970: TimeInterval(message.at))
                        .formatted(date: .abbreviated, time: .shortened))
        } else if entry.block.folds, !execution {
            let open = window.unfolded.contains(entry.id)
            VStack(alignment: .leading, spacing: Space.x6) {
                FoldLine(
                    summary: deskStepsSummary(
                        steps: entry.block.steps, tookMs: entry.block.tookMs, japanese: lang == .ja),
                    open: open
                ) { click(fold: true) }
                if open { steps }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        } else {
            steps
        }
    }

    private var steps: some View {
        DeskStepsView(
            steps: entry.block.steps, unbroken: execution,
            here: window.marked && window.focused && window.part == .reading
                ? window.step : nil,
            opened: window.opened,
            onClick: { seq, open in
                model.desk.click(.step(window: window.id, seq: seq, open: open))
            }, onPlace: onPlace
        ) { step in
            DetailOfStep(
                model: model, step: step, ref: ref, whole: window.whole.contains(step.seq)
            ) {
                model.desk.click(.step(window: window.id, seq: step.seq, open: true))
            }
        }
    }

    @ViewBuilder
    private func said(_ message: ChatMessage) -> some View {
        switch message.role {
        case .user:
            UserMessage(text: message.text, files: message.files.map(TileFile.init)) { file in
                model.desk.click(.attachment(window: window.id, path: file.path))
            }
        case .agent:
            if message.text.isEmpty, !message.done {
                Spinner()
            } else {
                MarkdownView(source: message.text)
            }
        case .problem:
            // The harness's own words; what to do about it happens in its
            // terminal.
            ErrorLine(message: message.text, style: .chat)
        case .stopped:
            DetailText(lang.t("You stopped it here", "ここで停止しました"))
        case .action:
            // Steps are never a message of their own.
            EmptyView()
        }
    }
}

/// A view of its own, as only it is to follow what the desk hears of a step.
private struct DetailOfStep: View {
    let model: AppModel
    let step: DeskStep
    let ref: SessionRef
    let whole: Bool
    let more: () -> Void

    var body: some View {
        StepDetailView(
            step: step, detail: model.desk.detail(of: step.seq, in: ref), whole: whole, more: more)
    }
}

/// What the user asked for and how much was done for it: the head of its steps
/// in a session's execution.
struct Turn: Equatable {
    let text: String
    let at: Int64
    var steps = 0
    /// Together, as far as the turn is over.
    var tookMs: UInt64?

    /// The turns, by the first block of steps in each.
    static func starting(in entries: [Entry]) -> [UInt64: Turn] {
        var turns: [UInt64: Turn] = [:]
        var said: ChatMessage?
        var first: UInt64?
        for entry in entries {
            if let message = entry.message {
                if message.role == .user { (said, first) = (message, nil) }
                continue
            }
            guard let said else { continue }
            let start = first ?? entry.id
            first = start
            var turn = turns[start] ?? Turn(text: said.text, at: said.at, tookMs: 0)
            turn.steps += entry.block.steps.count
            turn.tookMs = turn.tookMs.flatMap { sum in entry.block.tookMs.map { sum + $0 } }
            turns[start] = turn
        }
        return turns
    }
}

private struct TurnHead: View {
    let turn: Turn
    @Environment(\.appLanguage) private var lang
    @Environment(\.theme) private var theme

    var body: some View {
        HStack(spacing: Space.x8) {
            Text(turn.text.split(whereSeparator: \.isNewline).joined(separator: " "))
                .font(TextStyle.body.font(.semibold))
                .foregroundStyle(theme.ink)
                .lineLimit(1)
                .frame(maxWidth: .infinity, alignment: .leading)
            Text(facts)
                .font(TextStyle.detail.font())
                .monospacedDigit()
                .foregroundStyle(theme.tertiary)
                .fixedSize()
        }
        .frame(height: TextStyle.name.lineHeight)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isHeader)
    }

    private var facts: String {
        let at = Date(timeIntervalSince1970: TimeInterval(turn.at))
        let day =
            Calendar.current.isDateInToday(at)
            ? at.formatted(date: .omitted, time: .shortened)
            : at.formatted(date: .abbreviated, time: .shortened)
        let steps = lang.t(
            turn.steps == 1 ? "1 step" : "\(turn.steps) steps", "\(turn.steps)ステップ")
        let took =
            turn.tookMs.map { durationText(ms: $0, japanese: lang == .ja) }
            ?? lang.t("running", "実行中")
        return [day, steps, took].joined(separator: " · ")
    }
}

/// What the user said.
private struct UserMessage: View {
    let text: String
    let files: [TileFile]
    let open: (TileFile) -> Void
    @Environment(\.readingColumn) private var column
    @Environment(\.theme) private var theme

    var body: some View {
        VStack(alignment: .trailing, spacing: Space.x6) {
            if !files.isEmpty { FileTiles(files: files, trailing: true, onOpen: open) }
            if !text.isEmpty {
                Text(text)
                    .text(.chat)
                    .textSelection(.enabled)
                    .padding(.horizontal, Space.x14)
                    .padding(.vertical, Space.x8)
                    .background(theme.bubble, in: RoundedRectangle(cornerRadius: Radius.panel))
                    .frame(maxWidth: column * Size.bubbleShare, alignment: .trailing)
            }
        }
        .frame(maxWidth: .infinity, alignment: .trailing)
    }
}

/// The steps of a finished turn as one line, `Read 2 files, ran 3 commands ·
/// 18 s ›`, that opens to them in place, its `›` turned to `⌄`.
private struct FoldLine: View {
    let summary: String
    let open: Bool
    let toggle: () -> Void
    @Environment(\.appLanguage) private var lang
    @Environment(\.theme) private var theme

    var body: some View {
        Button(action: toggle) {
            HStack(spacing: Space.x4) {
                Text(summary)
                Icon(open ? .chevronDown : .chevronRight, size: Size.smallIcon)
                    .foregroundStyle(theme.tertiary)
            }
            .text(.step)
            .foregroundStyle(theme.secondary)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(summary)
        .accessibilityValue(open ? lang.t("open", "展開") : lang.t("folded", "折りたたみ"))
    }
}

extension View {
    /// Centres the view in the reading column, whose width follows the space
    /// it is offered (`Layout.column`).
    fileprivate func readingColumn() -> some View { modifier(ReadingColumn()) }
}

private struct ReadingColumnKey: EnvironmentKey {
    static let defaultValue = CGFloat(LayoutRules.Layout.columnMin)
}

extension EnvironmentValues {
    /// How wide the reading column around a view is.
    var readingColumn: CGFloat {
        get { self[ReadingColumnKey.self] }
        set { self[ReadingColumnKey.self] = newValue }
    }
}

private struct ReadingColumn: ViewModifier {
    @ViewState private var centre: CGFloat = 0

    func body(content: Content) -> some View {
        let column = CGFloat(LayoutRules.Layout.column(centre: Double(centre)))
        content
            .frame(maxWidth: column)
            .environment(\.readingColumn, column)
            .frame(maxWidth: .infinity)
            .padding(.horizontal, Space.x24)
            .onGeometryChange(for: CGFloat.self) {
                $0.size.width
            } action: {
                centre = $0
            }
    }
}
