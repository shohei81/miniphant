import HubSession
import LayoutRules
import MphantFFI
import SwiftUI

/// What was said in a session, from its harness's transcript. As the session's
/// execution it is the steps alone, all of them in full.
struct ConversationView: View {
    let model: AppModel
    let machine: HubSession
    let window: DeskWindow
    let ref: SessionRef
    /// Only what the agent did.
    var execution = false
    /// Nothing stands below it.
    var alone = false

    @Environment(\.appLanguage) private var lang
    @ViewState private var known = KnownEntries()
    @ViewState private var talk = TalkSelection()

    var body: some View {
        let chat = machine.sessionChat(for: ref.session)
        let running = window.works
        let entries = known.entries(of: chat.messages, running: running)
        let shown = execution ? entries.filter { !$0.block.steps.isEmpty } : entries
        Group {
            if let failure = chat.failure, chat.messages.isEmpty {
                EmptyNote(failure)
            } else if execution, chat.loaded, shown.isEmpty {
                EmptyNote(
                    lang.t("No steps", "手順なし"))
            } else if chat.loaded, chat.messages.isEmpty, window.outgoing.isEmpty, !running {
                EmptyNote(
                    lang.t("Write the first message", "最初のメッセージをどうぞ"))
            } else {
                ConversationColumn(
                    entries: shown, sent: window.outgoing,
                    turns: execution ? Turn.starting(in: entries) : [:],
                    cursor: ConversationCursor(
                        window, hasKeyboard: model.desk.shown.hasKeyboard(window)),
                    move: model.desk.moves[window.id],
                    execution: execution, alone: alone, talk: talk, actions: actions
                )
                .of(ref)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .contentShape(Rectangle())
        .simultaneousGesture(
            TapGesture().onEnded {
                click(.window(window: window.id, part: .reading))
            }
        )
        .onChange(of: known.blocks, initial: true) { _, blocks in
            model.desk.setBlocks(blocks, of: ref)
        }
        .environment(\.openURL, OpenURLAction(handler: open))
    }

    private func click(_ click: DeskClick) {
        // To have let go of what one selected is none.
        if !talk.hasJustSelected { model.desk.click(click) }
    }

    private var actions: ConversationActions {
        ConversationActions(
            click: click,
            selected: { model.desk.select($0, to: $1, in: window.id) },
            quote: { model.desk.run("read.quote") },
            scrolled: { model.desk.scrolled(window.id, to: $0) },
            arrival: { model.desk.arrival(in: window.id) },
            detail: { model.desk.detail(of: $0, in: ref) },
            picture: { [machine, session = ref.main] path in
                try? await machine.download(session: session, path: path)
            })
    }

    /// A link of the agent's: a page of the session's machine opens in a window, any
    /// other in the browser, and a file of the session's folder, `src/a.rs:120`, here.
    private func open(_ url: URL) -> OpenURLAction.Result {
        guard url.scheme == nil || url.isFileURL else {
            if WebLink.allows(url) {
                follow(.link(window: window.id, link: url.absoluteString))
            } else {
                model.desk.say(WebLink.copy(url))
            }
            return .handled
        }
        let name = url.isFileURL ? url.path : url.relativeString.removingPercentEncoding ?? ""
        let folder = machine.session(id: ref.main)?.cwd.map { $0 + "/" } ?? ""
        let parts = name.split(separator: ":", omittingEmptySubsequences: false)
        let line = parts.count > 1 ? parts.dropFirst().first.flatMap { UInt32($0) } : nil
        var path = line == nil ? name : String(parts[0])
        if !folder.isEmpty, path.hasPrefix(folder) { path.removeFirst(folder.count) }
        guard !path.isEmpty, !path.hasPrefix("/") else {
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(path, forType: .string)
            model.desk.say(
                lang.t(
                    "Copied: “\(path)” is outside of the session's folder",
                    "コピーしました。「\(path)」はセッションのフォルダの外にあります"))
            return .handled
        }
        follow(.file(window: window.id, path: path, line: line))
        return .handled
    }

    /// After the click on the message itself, which gives that the keyboard.
    private func follow(_ click: DeskClick) {
        DispatchQueue.main.async { model.desk.click(click) }
    }
}

/// The entries of a conversation, made anew only where a message changed: an
/// agent that writes changes the last one many times a second.
@MainActor
private final class KnownEntries {
    private var messages: [ChatMessage] = []
    private var running = false
    private var entries: [Entry] = []
    /// What the desk knows of them.
    private(set) var blocks: [DeskBlock] = []

    func entries(of messages: [ChatMessage], running: Bool) -> [Entry] {
        if messages != self.messages || running != self.running {
            entries = Entry.grouping(messages, running: running, known: entries)
            blocks = entries.map(\.block)
            (self.messages, self.running) = (messages, running)
        }
        return entries
    }
}

/// What the column tells the desk, and asks it.
struct ConversationActions {
    let click: (DeskClick) -> Void
    /// The pointer selected this text, up to that message or step.
    var selected: (_ text: String, _ seq: UInt64) -> Void = { _, _ in }
    var quote: () -> Void = {}
    /// The block or step in the middle now.
    let scrolled: (UInt64) -> Void
    /// The one a conversation begins at that has just come into its window,
    /// when that is not its end; tells once.
    var arrival: () -> UInt64? = { nil }
    let detail: (UInt64) -> StepDetail?
    /// A file of the session, by its path.
    let picture: (String) async -> Data?
}

/// What of a window its conversation is drawn by. Not all of it: the text of
/// the composer changes with every key.
struct ConversationCursor: Equatable {
    var window: UInt32 = 0
    /// Whether the cursor is drawn: the user went to it, or copied there.
    var shows = false
    /// The messages have the keyboard.
    var hasKeyboard = false
    var block: UInt64?
    var step: UInt64?
    var unfolded: [UInt64] = []
    var opened: [UInt64] = []
    var whole: [UInt64] = []
    /// What the pointer selected is still selected.
    var selects = false
}

extension ConversationCursor {
    init(_ window: DeskWindow, hasKeyboard: Bool) {
        self.init(
            window: window.id,
            shows: window.marked && window.focused && window.part == .reading,
            hasKeyboard: hasKeyboard,
            block: window.block, step: window.step, unfolded: window.unfolded,
            opened: window.opened, whole: window.whole, selects: window.selects)
    }
}

/// One centred column that follows its end while the end is on show. The
/// desk's cursor stands on one block of it, or on a step in one.
struct ConversationColumn: View, Equatable {
    let entries: [Entry]
    /// What was sent and is not among them yet.
    var sent: [DeskOutgoing] = []
    var turns: [UInt64: Turn] = [:]
    let cursor: ConversationCursor
    var move: DeskModel.ConversationMove?
    var execution = false
    var alone = false
    let talk: TalkSelection
    let actions: ConversationActions

    @ViewState private var scroll = ConversationScroll()
    /// What is drawn since the user left the end.
    @ViewState private var part: DrawnPart?
    /// Where it is to begin, until that is loaded.
    @ViewState private var awaited: UInt64?

    /// The actions do the same as before.
    nonisolated static func == (one: Self, other: Self) -> Bool {
        one.entries == other.entries && one.sent == other.sent && one.turns == other.turns
            && one.cursor == other.cursor && one.move == other.move
            && one.execution == other.execution
    }

    /// Drawn anew only when something of it changed, and for each session from
    /// its end on: where another one was scrolled to says nothing about it.
    func of(_ session: SessionRef) -> some View {
        equatable().modifier(KeepsImages(load: actions.picture)).id(session)
    }

    var body: some View {
        let rows = rows
        let drawn = drawn(of: rows)
        let _ = prepareSelection()
        GeometryReader { pane in
            ScrollView {
                VStack(spacing: 0) {
                    VStack(alignment: .leading, spacing: execution ? 0 : Space.x12) {
                        ForEach(entries.filter { shows($0, in: drawn) }) { entry in
                            if let turn = turns[entry.id] {
                                TurnHead(turn: turn)
                                    .padding(.top, entry.id == entries.first?.id ? 0 : Space.x16)
                                    .padding(.bottom, Space.x4)
                            }
                            row(entry, in: drawn)
                        }
                        if drawn.to == nil {
                            ForEach(sent, id: \.key) { message in
                                VStack(alignment: .trailing, spacing: 0) {
                                    UserMessage(
                                        text: message.text, files: message.files.map(TileFile.init)
                                    ) { show($0.path) }
                                    .environment(\.talkSeq, seq(of: message))
                                    if message.waits {
                                        WaitingLine {
                                            actions.click(
                                                .takeBack(window: cursor.window, key: message.key))
                                        }
                                    }
                                }
                            }
                        }
                    }
                    .readingColumn(centre: pane.size.width)
                    .padding(.top, execution ? Space.x20 : Space.x14)
                    .padding(.bottom, alone ? Space.x16 : 0)
                    Color.clear.frame(height: Size.line)
                }
                // A short conversation rests on the composer.
                .frame(
                    maxWidth: .infinity, minHeight: pane.size.height,
                    alignment: execution ? .top : .bottom
                )
                .takesTextPointer()
                .modifier(Sweeps(talk: talk, scroll: scroll))
                .coordinateSpace(.named(conversationDocument))
                .overlayScrollers()
                .background(
                    ConversationScrollProbe(
                        scroll: scroll,
                        drawing: DrawnRows(rows: rows, part: drawn, open: open),
                        chosen: chosen, row: row(of:), onScroll: scrolled))
            }
            .clipped()
        }
        .environment(\.talkSelection, talk)
        .onChange(of: cursor.selects) { _, selects in
            // It was copied, or dropped.
            if !selects, !talk.isTracking { talk.clear() }
        }
        .onDisappear { talk.leave() }
        .onChange(of: DrawnRows(rows: rows, open: open)) { old, now in
            // At the end the rows that went out of sight are let go.
            guard !scroll.atEnd else {
                part = nil
                return
            }
            guard !drawn.suits(rows) else { return }
            let centre = old.open == now.open ? scroll.centre : chosen?.seq
            part = .around(centre ?? drawn.from, in: rows)
        }
        .onChange(of: sent) { _, now in
            // What was just sent is looked at, wherever one was.
            if !now.isEmpty { toEnd() }
        }
        .onChange(of: cursor.opened + cursor.whole) {
            // What a step opened to is read from its start.
            guard let step = cursor.step, cursor.opened.contains(step) else { return }
            part = drawn
            DispatchQueue.main.async {
                scroll.reveal(.init(row: .init(seq: step, step: true), top: true))
            }
        }
        .onChange(of: move) { _, move in
            if let move { go(move.goal) }
        }
        .onAppear {
            awaited = actions.arrival()
            arrive()
        }
        .onChange(of: entries.last?.id) { arrive() }
    }

    // MARK: - What is selected

    /// Those on their way stand after all others, in their order. Their keys are
    /// any numbers.
    private func seq(of message: DeskOutgoing) -> UInt64 {
        .max - UInt64(sent.count) + UInt64(sent.firstIndex { $0.key == message.key } ?? 0)
    }

    private func prepareSelection() {
        talk.scroll = scroll
        talk.texts = texts
        talk.onSelect = actions.selected
        talk.onQuote = actions.quote
        talk.onClick = { seq in
            let window = cursor.window
            if let entry = entries.last(where: { $0.id <= seq }), seq <= entry.lastStep ?? entry.id
            {
                actions.click(
                    entry.message == nil
                        ? .step(window: window, seq: seq, open: false)
                        : .block(window: window, seq: seq, fold: false))
            } else {
                actions.click(.window(window: window, part: .reading))
            }
        }
    }

    /// All that can be selected, also what is not drawn now.
    private func texts() -> [TalkText] {
        func plain(_ text: String, seq: UInt64) -> TalkText {
            TalkText(part: .init(seq: seq, index: 0)) { NSAttributedString(string: text) }
        }
        return entries.flatMap { entry -> [TalkText] in
            guard let message = entry.message else {
                guard isOpen(entry) else { return [] }
                return entry.block.steps.filter { cursor.opened.contains($0.seq) }.flatMap { step in
                    actions.detail(step.seq).map { detail in
                        StepDetailView.parts(
                            of: step, detail, whole: cursor.whole.contains(step.seq)
                        ).enumerated().map { index, part in
                            TalkText(
                                part: .init(seq: step.seq, index: index),
                                gap: index == 0 ? "\n\n" : "\n"
                            ) { NSAttributedString(string: part.text) }
                        }
                    } ?? []
                }
            }
            return switch message.role {
            case .agent: Markdown.texts(of: entry.document, seq: entry.id)
            case .user, .problem: [plain(message.text, seq: entry.id)]
            case .stopped, .action: []
            }
        } + sent.map { plain($0.text, seq: seq(of: $0)) }
    }

    // MARK: - What is drawn

    /// The rows there are, by their numbers: a message, a folded line, a step.
    private var rows: [UInt64] {
        entries.flatMap { isOpen($0) ? $0.block.steps.map(\.seq) : [$0.id] }
    }

    /// The blocks and steps the user opened.
    private var open: [UInt64] { cursor.unfolded + cursor.opened + cursor.whole }

    /// The row the cursor is on.
    private var chosen: ConversationScroll.Row? {
        cursor.step.map { .init(seq: $0, step: true) } ?? cursor.block.map { .init(seq: $0) }
    }

    private func drawn(of rows: [UInt64]) -> DrawnPart {
        part?.moved(to: rows) ?? .end(of: rows)
    }

    /// The row that one is in now: a step may have been folded since.
    private func row(of row: ConversationScroll.Row) -> ConversationScroll.Row {
        guard let entry = entries.last(where: { $0.id <= row.seq }) else { return row }
        return row.step && isOpen(entry) ? row : .init(seq: entry.id)
    }

    /// Its steps are on show.
    private func isOpen(_ entry: Entry) -> Bool {
        !entry.block.steps.isEmpty
            && (execution || !entry.block.folds || cursor.unfolded.contains(entry.id))
    }

    /// Any of its rows is in that part.
    private func shows(_ entry: Entry, in drawn: DrawnPart) -> Bool {
        isOpen(entry) ? entry.block.steps.contains { drawn.has($0.seq) } : drawn.has(entry.id)
    }

    private func row(_ entry: Entry, in drawn: DrawnPart) -> some View {
        let steps = isOpen(entry) ? entry.block.steps.filter { drawn.has($0.seq) } : []
        func isOne(_ seq: UInt64) -> Bool { steps.contains { $0.seq == seq } }
        return EntryView(
            entry: entry, steps: steps,
            isHere: cursor.shows && cursor.block == entry.id && cursor.step == nil,
            step: cursor.shows ? cursor.step.flatMap { isOne($0) ? $0 : nil } : nil,
            framed: cursor.shows && cursor.hasKeyboard && cursor.block == entry.id,
            opened: cursor.opened.filter(isOne), whole: cursor.whole.filter(isOne),
            execution: execution, window: cursor.window, actions: actions,
            onPlace: { scroll.put(step: $0, at: $1) }
        )
        .equatable()
        .padding(.top, entry.joins && !execution ? Space.x4 - Space.x12 : 0)
        .id(entry.id)
        .onGeometryChange(for: CGRect.self) {
            $0.frame(in: .named(conversationDocument))
        } action: {
            scroll.put(block: entry.id, at: $0)
        }
        .onDisappear { scroll.put(block: entry.id, at: nil) }
    }

    /// A file of a message, beside the conversation.
    private func show(_ path: String) {
        actions.click(.attachment(window: cursor.window, path: path))
    }

    // MARK: - Moving through it

    /// Goes to where it is to begin, once that has been loaded.
    private func arrive() {
        guard let seq = awaited, let last = entries.last, seq <= last.lastStep ?? last.id else {
            return
        }
        // After the first layout, which stands at the end.
        DispatchQueue.main.async {
            guard awaited != nil else { return }
            awaited = nil
            go(.reveal(seq))
        }
    }

    private func toEnd() {
        part = nil
        scroll.toEnd()
    }

    private func go(_ goal: DeskModel.ConversationMove.Goal) {
        switch goal {
        case .reveal(let seq):
            // It is there: nothing is left to arrive at.
            _ = actions.arrival()
            if entries.last?.id == seq || entries.last?.lastStep == seq { return toEnd() }
            let rows = rows
            let drawn = drawn(of: rows)
            part = drawn.has(seq) ? drawn : .around(seq, in: rows)
            // A step is meant only when it is not all of its block.
            let block = entries.last { $0.id <= seq }?.id ?? seq
            let isStep = cursor.step == seq
            scroll.reveal(.init(row: .init(seq: isStep ? seq : block, step: isStep)))
        case .by(.top):
            part = .start(of: rows)
            scroll.toTop()
        case .by(.bottom):
            toEnd()
        case .by(.lines(let count)):
            if !scroll.scroll(by: CGFloat(count) * TextStyle.chat.lineHeight) {
                step(by: Int(count))
            }
        case .by(.halfPages(let count)):
            if !scroll.scroll(by: CGFloat(count) * scroll.shown.height / 2) {
                step(by: count > 0 ? entries.count : -entries.count)
            }
        }
    }

    /// Has the drawn part move along where one comes near its edge, and tells
    /// the desk which block is in the middle now.
    private func scrolled() {
        if !scroll.atEnd {
            let near = scroll.shown.height
            let rows = rows
            let drawn = drawn(of: rows)
            let isNear =
                scroll.above < near && drawn.from != rows.first
                || scroll.below < near && drawn.to != nil
            part = isNear ? .around(scroll.centre ?? drawn.from, in: rows) : drawn
        }
        guard awaited == nil, let seq = scroll.middle, seq != cursor.step ?? cursor.block
        else { return }
        actions.scrolled(seq)
    }

    /// Where nothing is left to scroll the cursor goes on by itself, so that
    /// every message can be reached, also in a conversation that fits.
    private func step(by count: Int) {
        guard let at = entries.firstIndex(where: { $0.id == cursor.block }) else { return }
        let to = min(max(0, at + count), entries.count - 1)
        guard to != at else { return }
        DispatchQueue.main.async { actions.scrolled(entries[to].id) }
    }
}

/// Selects from where the pointer goes down beside the texts. A button there
/// takes it first, and a text by itself.
private struct Sweeps: ViewModifier {
    let talk: TalkSelection
    let scroll: ConversationScroll
    @GestureState private var isDown = false

    func body(content: Content) -> some View {
        content
            .gesture(
                DragGesture(minimumDistance: 3, coordinateSpace: .named(conversationDocument))
                    .updating($isDown) { _, isDown, _ in isDown = true }
                    .onChanged { drag in
                        guard let start = scroll.inWindow(drag.startLocation),
                            let point = scroll.inWindow(drag.location)
                        else { return }
                        talk.sweep(from: start, to: point)
                    }
                    .onEnded { _ in talk.endSweep() }
            )
            // Also when it was taken away.
            .onChange(of: isDown) { _, isDown in if !isDown { talk.endSweep() } }
    }
}

extension View {
    /// A drag that begins on this selects nothing: it is there to be pressed,
    /// or a picture.
    func keepsDrags() -> some View { gesture(DragGesture(minimumDistance: 3)) }

    /// Takes the pointer all over, also beside what is in it, and shows it as
    /// over a text near the column. What lies on it has its own.
    fileprivate func takesTextPointer() -> some View {
        background {
            let area = Color.clear.contentShape(Rectangle())
            if #available(macOS 15, *) {
                area.pointerStyle(.horizontalText)
            } else {
                area
            }
        }
    }
}

/// Keeps the pictures the messages in a view name for as long as it is there.
private struct KeepsImages: ViewModifier {
    @ViewState private var images: MarkdownImages

    init(load: @escaping (String) async -> Data?) {
        _images = ViewState(initialValue: MarkdownImages(load: load))
    }

    func body(content: Content) -> some View { content.environment(\.markdownImages, images) }
}

/// One thing in the column: a message, or the steps an agent took in a row
/// (`chatBlocks`, the rule every app shows a conversation by).
struct Entry: Identifiable, Equatable {
    /// None for steps.
    let message: ChatMessage?
    /// What the agent said in it.
    let document: Markdown.Document
    /// What the desk knows of it.
    let block: DeskBlock
    /// Steps right below other steps: they stand close to them.
    private(set) var joins = false

    var id: UInt64 { block.seq }
    var lastStep: UInt64? { block.steps.last?.seq }

    private init(_ message: ChatMessage) {
        self.message = message
        document = message.role == .agent ? Markdown.document(message.text) : .init()
        block = DeskBlock(
            seq: message.seq, user: message.role == .user, text: message.text, steps: [],
            folds: false, tookMs: nil,
            code: document.code,
            files: message.files.map {
                DeskAttachment(name: $0.name, path: $0.path, picture: $0.picture, size: $0.size)
            })
    }

    private init(steps: ArraySlice<ChatMessage>, tookMs: UInt64?, running: Bool) {
        message = nil
        document = .init()
        block = DeskBlock(
            seq: steps.first!.seq, user: false, text: "",
            steps: steps.map { DeskStep($0, running: running) },
            folds: tookMs != nil, tookMs: tookMs, code: [], files: [])
    }

    /// `running`: the conversation's last turn still runs. Of `known`, those
    /// whose message is the same are taken over.
    static func grouping(
        _ messages: [ChatMessage], running: Bool, known: [Entry] = []
    ) -> [Entry] {
        let known = Dictionary(
            known.compactMap { $0.message == nil ? nil : ($0.id, $0) }, uniquingKeysWith: { $1 })
        func made(_ message: ChatMessage) -> Entry {
            if let old = known[message.seq], old.message == message { return old }
            return Entry(message)
        }
        let lines = messages.map {
            StepLine(role: $0.role, done: $0.done, failed: $0.failed, at: $0.at)
        }
        var entries: [Entry] = []
        for block in chatBlocks(lines: lines, running: running) {
            var entry =
                switch block {
                case .message(let index):
                    made(messages[Int(index)])
                case .steps(let start, let end):
                    Entry(steps: messages[Int(start)..<Int(end)], tookMs: nil, running: running)
                case .folded(let start, let end, _, let seconds):
                    Entry(
                        steps: messages[Int(start)..<Int(end)], tookMs: seconds * 1000,
                        running: false)
                }
            entry.joins = entry.message == nil && entries.last.map { $0.message == nil } ?? false
            entries.append(entry)
        }
        return entries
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
            tookMs: step?.tookMs, failed: message.failed, running: running && !message.done,
            subagents: step?.subagents ?? [])
    }
}

private struct EntryView: View, Equatable {
    let entry: Entry
    /// Those of its steps that are on show.
    let steps: [DeskStep]
    /// The cursor is drawn on it, and not on one of its steps.
    let isHere: Bool
    /// The step the cursor is drawn on.
    let step: UInt64?
    /// What the cursor is on has the frame of what has the keyboard.
    let framed: Bool
    /// Its steps that are open, and those that show all lines.
    let opened: [UInt64]
    let whole: [UInt64]
    let execution: Bool
    let window: UInt32
    let actions: ConversationActions
    /// Where a step on show is.
    let onPlace: (_ step: UInt64, _ frame: CGRect?) -> Void
    @Environment(\.appLanguage) private var lang
    @Environment(\.theme) private var theme

    /// The actions do the same as before.
    nonisolated static func == (one: Self, other: Self) -> Bool {
        one.entry == other.entry && one.steps == other.steps && one.isHere == other.isHere
            && one.step == other.step && one.framed == other.framed && one.opened == other.opened
            && one.whole == other.whole
            && one.execution == other.execution && one.window == other.window
    }

    var body: some View {
        content
            .environment(\.talkSeq, entry.id)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background {
                if isHere {
                    // Around the text and beyond the column, so nothing moves.
                    RoundedRectangle(cornerRadius: Radius.field)
                        .fill(theme.fill)
                        .holdsKeyboard(framed, radius: Radius.field)
                        .padding(.horizontal, -Space.x12)
                        .padding(.vertical, -Space.x8)
                }
            }
            .takesTextPointer()
            .simultaneousGesture(TapGesture().onEnded { click(fold: false) })
            .accessibilityElement(children: .contain)
            .accessibilityAddTraits(isHere ? .isSelected : [])
    }

    private func click(fold: Bool) {
        actions.click(.block(window: window, seq: entry.id, fold: fold))
    }

    @ViewBuilder private var content: some View {
        if let message = entry.message {
            said(message)
                .help(
                    Date(timeIntervalSince1970: TimeInterval(message.at))
                        .formatted(date: .abbreviated, time: .shortened))
        } else if entry.block.folds, !execution {
            VStack(alignment: .leading, spacing: Space.x6) {
                FoldLine(
                    summary: deskStepsSummary(
                        steps: entry.block.steps, tookMs: entry.block.tookMs, japanese: lang == .ja),
                    open: !steps.isEmpty
                ) { click(fold: true) }
                if !steps.isEmpty { list }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        } else {
            list
        }
    }

    private var list: some View {
        DeskStepsView(
            steps: steps, unbroken: execution, here: step, framed: framed, opened: opened,
            onClick: { seq, open in
                actions.click(.step(window: window, seq: seq, open: open))
            }, onFollow: { actions.click(.follow(window: window, seq: $0)) }, onPlace: onPlace
        ) { step in
            DetailOfStep(
                step: step, whole: whole.contains(step.seq), detail: actions.detail
            ) {
                actions.click(.step(window: window, seq: step.seq, open: true))
            }
        }
    }

    @ViewBuilder
    private func said(_ message: ChatMessage) -> some View {
        switch message.role {
        case .user:
            UserMessage(text: message.text, files: message.files.map(TileFile.init)) { file in
                actions.click(.attachment(window: window, path: file.path))
            }
        case .agent:
            if message.text.isEmpty, !message.done {
                Spinner()
            } else {
                MarkdownView(document: entry.document)
                    .transformEnvironment(\.markdownImages) { $0 = $0?.of(message) }
            }
        case .problem:
            // The harness's own words; what to do about it happens in its
            // terminal.
            Prose(key: .init(content: .plain(message.text, danger: true), fills: true))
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
    let step: DeskStep
    let whole: Bool
    let detail: (UInt64) -> StepDetail?
    let more: () -> Void

    var body: some View {
        StepDetailView(step: step, detail: detail(step.seq), whole: whole, more: more)
            .environment(\.talkSeq, step.seq)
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
            if !files.isEmpty {
                FileTiles(files: files, trailing: true, onOpen: open).keepsDrags()
            }
            if !text.isEmpty {
                Prose(key: .init(content: .plain(text)))
                    .padding(.horizontal, Space.x14)
                    .padding(.vertical, Space.x8)
                    .background(theme.bubble, in: RoundedRectangle(cornerRadius: Radius.panel))
                    .frame(maxWidth: column * Size.bubbleShare, alignment: .trailing)
            }
        }
        .frame(maxWidth: .infinity, alignment: .trailing)
    }
}

/// Under a message that waits for its machine: that it does, and the way back
/// into the composer.
private struct WaitingLine: View {
    let takeBack: () -> Void
    @Environment(\.appLanguage) private var lang
    @Environment(\.theme) private var theme

    var body: some View {
        HStack(spacing: Space.x6) {
            Icon(.clock, size: Size.smallIcon).foregroundStyle(theme.secondary)
            DetailText(lang.t("Sends once connected", "接続したら送信"))
            IconButton(
                icon: .undo, label: lang.t("Put back into the message", "入力欄に戻す"),
                action: takeBack
            )
            .keepsDrags()
        }
    }
}

/// Steps that are done as one line, `Read 2 files, ran 3 commands · 18 s ›`,
/// that opens to them in place, its `›` turned to `⌄`.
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
            // As wide as the ground it has under the cursor.
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .keepsDrags()
        .accessibilityLabel(summary)
        .accessibilityValue(open ? lang.t("open", "展開") : lang.t("folded", "折りたたみ"))
    }
}

extension View {
    /// Centres the view in the reading column of a window this wide.
    fileprivate func readingColumn(centre: CGFloat) -> some View {
        let column = CGFloat(LayoutRules.Layout.column(centre: Double(centre)))
        return frame(maxWidth: column)
            .environment(\.readingColumn, column)
            .frame(maxWidth: .infinity)
            .padding(.horizontal, Space.x24)
    }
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
