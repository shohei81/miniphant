import MphantFFI
import SwiftUI

/// A bot's conversation in one centred column: what was said, what the bot
/// did, what waits for the user's decision, and at the bottom the composer,
/// or the bar of a call in its place.
struct BotChatView: View {
    let model: AppModel
    let machine: MachineConnection
    let bot: Bot

    @ViewState private var draft = ""
    @ViewState private var sendError: String?
    /// Whether the end of the conversation is in view; only then does new
    /// text scroll it.
    @ViewState private var atBottom = true
    /// The height of the message list, to tell its resizing from scrolling.
    @ViewState private var viewport: CGFloat = 0
    /// The height of the conversation, to tell its growing from scrolling.
    @ViewState private var extent: CGFloat = 0
    @ViewState private var search = ChatSearch()

    private static let bottom = "bottom"
    /// Read where the conversation is measured, which is off the main actor.
    private nonisolated static let content = "content"

    private var ref: BotRef { BotRef(machine: machine.id, bot: bot.name) }

    var body: some View {
        let chat = machine.chat(for: bot.name)
        let approvals = machine.approvals.filter { $0.bot == bot.name }
        let found = search.on ? search.matches(in: chat.messages) : []
        // Matches are counted from the newest, the last in the conversation.
        let current = found.isEmpty ? nil : min(search.at, found.count - 1)
        let marks =
            found.isEmpty
            ? nil
            : ChatMarks(needle: search.needle, match: current.map { found[found.count - 1 - $0] })
        VStack(spacing: 0) {
            if chat.loaded, chat.messages.isEmpty, approvals.isEmpty, chat.failure == nil {
                EmptyNote("Say something to \(bot.title)")
            } else {
                conversation(chat, approvals: approvals, marks: marks)
            }
            dock
        }
        .overlay(alignment: .topTrailing) {
            if search.on {
                SearchField(
                    text: $search.needle, total: found.count, current: current,
                    focusRequests: search.focusRequests,
                    onNext: { search.step(1, in: chat.messages) },
                    onPrevious: { search.step(-1, in: chat.messages) }, onClose: endFind
                )
                .padding(Space.x12)
            }
        }
        // Again whenever the bot behind this view changes; reconnects reload
        // through the machine.
        .task(id: ref) { await machine.loadHistory(for: bot.name) }
        .onExitCommand(perform: stop)
        .onChange(of: model.findRequest) { _, request in
            switch request.kind {
            case .open: search.open()
            case .next: search.on ? search.step(1, in: chat.messages) : search.open()
            case .previous: search.on ? search.step(-1, in: chat.messages) : search.open()
            }
        }
        // A search starts at the newest match.
        .onChange(of: search.needle) { search.show(0) }
    }

    /// Ends the search and gives the keyboard back to the composer.
    private func endFind() {
        search.on = false
        model.focusPrompt()
    }

    // MARK: - Conversation

    private func conversation(
        _ chat: ChatLog, approvals: [Approval], marks: ChatMarks?
    ) -> some View {
        GeometryReader { pane in
            ScrollViewReader { proxy in
                ScrollView {
                    VStack(spacing: 0) {
                        column(chat, approvals: approvals, marks: marks)
                        Color.clear
                            .frame(height: Size.line)
                            .id(Self.bottom)
                            .onGeometryChange(for: Position.self) { marker in
                                // Within a line or two of the end counts as at the end.
                                let viewport = marker.bounds(of: .scrollView)?.height ?? 0
                                return Position(
                                    atBottom: marker.frame(in: .scrollView).maxY
                                        <= viewport + Space.x48,
                                    viewport: viewport,
                                    extent: marker.frame(in: .named(Self.content)).maxY)
                            } action: { position in
                                let moved =
                                    position.viewport != viewport || position.extent != extent
                                viewport = position.viewport
                                extent = position.extent
                                if atBottom, !position.atBottom, moved {
                                    // The conversation grew past its end, by a card
                                    // or a long answer, or what sits below the list
                                    // grew over it; nobody scrolled away.
                                    proxy.scrollTo(Self.bottom, anchor: .bottom)
                                } else {
                                    atBottom = position.atBottom
                                }
                            }
                    }
                    .coordinateSpace(.named(Self.content))
                    // A short conversation rests on the composer.
                    .frame(maxWidth: .infinity, minHeight: pane.size.height, alignment: .bottom)
                    .overlayScrollers()
                }
                // Nothing of the conversation shows through the header above it.
                .clipped()
                .onChange(of: Progress(chat, approvals: approvals.count, busy: bot.busy)) {
                    if atBottom { proxy.scrollTo(Self.bottom, anchor: .bottom) }
                }
                .onChange(of: chat.loaded) {
                    proxy.scrollTo(Self.bottom, anchor: .bottom)
                }
                .onAppear {
                    proxy.scrollTo(Self.bottom, anchor: .bottom)
                }
                .onChange(of: search.scrollRequests) {
                    guard let match = search.current(in: chat.messages),
                        let entry = Entry.grouping(chat.messages).first(where: {
                            $0.contains(match.seq)
                        })
                    else { return }
                    // Whoever searches is looking elsewhere than at the end.
                    atBottom = false
                    // The list only builds the rows near what is in view:
                    // first to the row, then to the place inside it.
                    proxy.scrollTo(entry.id, anchor: .center)
                    Task {
                        try? await Task.sleep(for: .milliseconds(50))
                        proxy.scrollTo(
                            MessagePart(seq: match.seq, part: match.part), anchor: .center)
                    }
                }
            }
        }
    }

    private func column(
        _ chat: ChatLog, approvals: [Approval], marks: ChatMarks?
    ) -> some View {
        VStack(alignment: .leading, spacing: Space.x14) {
            if let failure = chat.failure {
                ErrorLine(message: failure, style: .chat)
            }
            LazyVStack(alignment: .leading, spacing: Space.x14) {
                ForEach(Entry.grouping(chat.messages)) { entry in
                    EntryView(
                        model: model, machine: machine, bot: bot, entry: entry, marks: marks
                    ) {
                        // The answer comes at the end of the conversation.
                        atBottom = true
                    }
                }
            }
            ForEach(Array(approvals.enumerated()), id: \.element.id) { index, approval in
                ApprovalCard(
                    model: model,
                    pending: AppModel.PendingApproval(machine: machine, approval: approval),
                    primary: index == 0)
            }
            // Before the first word or step of a turn there is nothing else
            // to show that the bot is at it.
            if bot.busy, chat.messages.allSatisfy(\.done) {
                Spinner()
            }
        }
        .frame(maxWidth: Size.column)
        .frame(maxWidth: .infinity)
        .padding(.horizontal, Space.x24)
        .padding(.bottom, Space.x14)
    }

    /// Where the end of the conversation is, in a list of this height.
    private struct Position: Equatable {
        let atBottom: Bool
        let viewport: CGFloat
        let extent: CGFloat
    }

    /// What grows as a conversation moves on; a change means "follow it".
    private struct Progress: Equatable {
        let count: Int
        let lastLength: Int
        let approvals: Int
        let busy: Bool

        @MainActor
        init(_ chat: ChatLog, approvals: Int, busy: Bool) {
            count = chat.messages.count
            lastLength = chat.messages.last?.text.utf8.count ?? 0
            self.approvals = approvals
            self.busy = busy
        }
    }

    // MARK: - Dock

    private var dock: some View {
        VStack(alignment: .leading, spacing: Space.x8) {
            if let call = model.call, call.ref == ref {
                if case .ended(let obstacle) = call.phase {
                    // What the hub also wrote into the conversation is
                    // shown there, with what can be done about it.
                    if call.problem == nil {
                        CallEnded(model: model, obstacle: obstacle)
                    }
                    composer
                } else {
                    CallBar(model: model, call: call, title: bot.title)
                }
            } else {
                composer
            }
            if let sendError {
                ErrorLine(message: sendError)
            }
        }
        .frame(maxWidth: Size.column)
        .frame(maxWidth: .infinity)
        .padding(.horizontal, Space.x24)
        .padding(.bottom, Size.dockInset)
    }

    private var composer: some View {
        Composer(
            text: $draft,
            placeholder: machine.control
                ? "Message \(bot.title)" : "This device is paired read-only",
            isEnabled: machine.control, canStop: bot.busy,
            focusRequests: model.promptFocusRequests, onSend: send, onStop: stop)
    }

    /// The hub takes a message even while the bot is busy and queues it.
    private func send() {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard machine.control, !text.isEmpty else { return }
        draft = ""
        atBottom = true
        Task {
            do {
                try await machine.say(text, to: bot.name)
                sendError = nil
            } catch {
                // Give the words back rather than lose them.
                if draft.isEmpty { draft = text }
                sendError = error.userMessage
            }
        }
    }

    /// Interrupts what the bot is doing.
    private func stop() {
        guard machine.control, bot.busy else { return }
        model.stopBot(ref)
    }
}

/// One thing in the column: a message, or the steps a bot took in a row,
/// which sit together as one block. A line Miniphant wrote itself, saying
/// that another engine answers from here on, is not one of the bot's steps.
private enum Entry: Identifiable {
    case message(ChatMessage)
    case steps([ChatMessage])

    var id: UInt64 {
        switch self {
        case .message(let message): message.seq
        case .steps(let steps): steps[0].seq
        }
    }

    func contains(_ seq: UInt64) -> Bool {
        switch self {
        case .message(let message): message.seq == seq
        case .steps(let steps): steps.contains { $0.seq == seq }
        }
    }

    static func grouping(_ messages: [ChatMessage]) -> [Entry] {
        var entries: [Entry] = []
        for message in messages {
            let step = message.role == .action && !message.engineChanged
            if step, case .steps(let steps) = entries.last {
                entries[entries.count - 1] = .steps(steps + [message])
            } else {
                entries.append(step ? .steps([message]) : .message(message))
            }
        }
        return entries
    }
}

/// A piece of a message as the conversation shows it: a paragraph of an
/// answer, one step of several. It names the place a search scrolls to.
struct MessagePart: Hashable {
    let seq: UInt64
    let part: Int
}

/// What a search of the conversation marks in it: its words, and the match
/// it is at.
private struct ChatMarks {
    let needle: String
    let match: ChatSearch.Match?

    func marks(for message: ChatMessage) -> SearchMarks {
        SearchMarks(
            needle: needle,
            current: match.flatMap {
                $0.seq == message.seq ? .init(part: $0.part, match: $0.match) : nil
            })
    }
}

/// The search of a conversation: its words, where they stand in what is
/// loaded of it, and the match the search is at.
@MainActor
@Observable
private final class ChatSearch {
    /// A match: the message, the part of it as shown, and its place among
    /// that part's matches.
    struct Match: Equatable {
        let seq: UInt64
        let part: Int
        let match: Int
    }

    /// True while the search field is on show.
    var on = false
    var needle = ""
    /// The match the search is at, counted from 0 at the newest one.
    private(set) var at = 0
    /// Bumped to give the search field the keyboard.
    private(set) var focusRequests = 0
    /// Bumped to bring the match the search is at into view.
    private(set) var scrollRequests = 0
    /// Messages as the texts they are shown in. Kept, because a conversation
    /// is searched again with every letter typed and every word that arrives.
    @ObservationIgnored private var shown: [UInt64: (text: String, parts: [String])] = [:]

    func open() {
        on = true
        focusRequests += 1
        scrollRequests += 1
    }

    /// Makes the match `position` from the newest the one the search is at.
    func show(_ position: Int) {
        at = position
        scrollRequests += 1
    }

    /// Goes on by `offset` matches towards older messages, and round again.
    func step(_ offset: Int, in messages: [ChatMessage]) {
        let found = matches(in: messages).count
        guard found > 0 else { return }
        show((min(at, found - 1) + offset + found) % found)
    }

    func current(in messages: [ChatMessage]) -> Match? {
        let found = matches(in: messages)
        return found.isEmpty ? nil : found[found.count - 1 - min(at, found.count - 1)]
    }

    /// Every place the words stand in the conversation, oldest first.
    func matches(in messages: [ChatMessage]) -> [Match] {
        guard !needle.isEmpty else { return [] }
        var found: [Match] = []
        for message in messages {
            for (part, text) in parts(of: message).enumerated() {
                for match in SearchMarks.ranges(of: needle, in: text).indices {
                    found.append(Match(seq: message.seq, part: part, match: match))
                }
            }
        }
        return found
    }

    /// The texts a message is shown in: the blocks of an answer, with their
    /// markup gone, or the message itself.
    private func parts(of message: ChatMessage) -> [String] {
        guard message.role == .bot else { return [message.text] }
        if let known = shown[message.seq], known.text == message.text { return known.parts }
        let parts = Markdown.blocks(message.text).map(\.shown)
        shown[message.seq] = (message.text, parts)
        return parts
    }
}

private struct EntryView: View {
    let model: AppModel
    let machine: MachineConnection
    let bot: Bot
    let entry: Entry
    /// What a search of the conversation marks; `nil` while there is none.
    let marks: ChatMarks?
    /// Runs when the bot was asked to answer a failed message again.
    let onRetry: () -> Void
    @Environment(\.theme) private var theme

    var body: some View {
        switch entry {
        case .steps(let steps):
            VStack(alignment: .leading, spacing: 0) {
                ForEach(steps, id: \.seq) { step in
                    StepLine(message: step)
                        .help(time(of: step))
                        .environment(\.searchMarks, marks?.marks(for: step))
                        .id(MessagePart(seq: step.seq, part: 0))
                }
            }
        case .message(let message):
            content(message)
                .help(time(of: message))
                .environment(\.searchMarks, marks?.marks(for: message))
        }
    }

    @ViewBuilder
    private func content(_ message: ChatMessage) -> some View {
        switch message.role {
        case .user:
            bubble(message.text)
        case .routine:
            VStack(alignment: .trailing, spacing: Space.x4) {
                DetailText("From a routine")
                bubble(message.text)
            }
        case .bot:
            if message.text.isEmpty, !message.done {
                Spinner()
            } else {
                MarkdownView(source: message.text, message: message.seq)
            }
        case .action:
            if message.engineChanged {
                QuietLine(text: message.text)
            } else {
                StepLine(message: message)
            }
        case .problem:
            ProblemLine(
                model: model, machine: machine, bot: bot, message: message, onRetry: onRetry)
        }
    }

    /// Your message: a fill bubble at the right.
    private func bubble(_ text: String) -> some View {
        MarkedText(text)
            .text(.chat)
            .textSelection(.enabled)
            .padding(.horizontal, Space.x14)
            .padding(.vertical, Space.x8)
            .background(theme.fill, in: RoundedRectangle(cornerRadius: Radius.bubble))
            .frame(maxWidth: Size.column * Size.bubbleShare, alignment: .trailing)
            .frame(maxWidth: .infinity, alignment: .trailing)
    }

    private func time(of message: ChatMessage) -> String {
        Date(timeIntervalSince1970: TimeInterval(message.at))
            .formatted(date: .abbreviated, time: .shortened)
    }
}

/// Something the bot did, on one line of secondary text. A spinner leads it
/// while it runs; it is red if it failed.
private struct StepLine: View {
    let message: ChatMessage
    @Environment(\.theme) private var theme

    var body: some View {
        HStack(spacing: Space.x8) {
            if !message.done {
                Spinner()
                    .accessibilityHidden(true)
            }
            MarkedText(message.text)
                .text(.step)
                .foregroundStyle(message.failed ? theme.danger : theme.secondary)
                .lineLimit(1)
                .truncationMode(.tail)
                .textSelection(.enabled)
        }
        .accessibilityElement(children: .combine)
        .accessibilityValue(!message.done ? Mark.working.label : message.failed ? "failed" : "")
    }
}

/// Something that waits for the user's decision: what would be done, who
/// asks, the exact input, and the two answers.
struct ApprovalCard: View {
    let model: AppModel
    let pending: AppModel.PendingApproval
    /// Whether Allow is the one primary button of the view it is in.
    var primary = true
    /// Leads to the asking bot's chat, where the card is shown outside it.
    var opensChat = false

    var body: some View {
        let machine = pending.machine
        Card {
            CardTitle(title: pending.approval.title, detail: asking)
            if !pending.approval.detail.isEmpty {
                Well(text: pending.approval.detail)
            }
            HStack(spacing: Space.x8) {
                if opensChat, let bot = pending.approval.bot {
                    Button("Open chat") {
                        model.bot = BotRef(machine: machine.id, bot: bot)
                        model.show(.bots)
                    }
                    .buttonStyle(.pill(.plain))
                }
                if !machine.control {
                    DetailText("This device is paired read-only")
                }
                Spacer(minLength: 0)
                Group {
                    Button("Deny") { model.decide(pending.ref, allow: false) }
                        .buttonStyle(.pill)
                    Button("Allow") { model.decide(pending.ref, allow: true) }
                        .buttonStyle(.pill(primary ? .primary : .normal))
                }
                .disabled(!machine.control || model.deciding.contains(pending.ref))
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Approval: \(pending.approval.title)")
    }

    /// Who asks, and on which machine when there are several.
    private var asking: String {
        let asker =
            // In the bot's own chat its machine is already known.
            opensChat && model.machines.count > 1
            ? "\(pending.asker) on \(pending.machine.name)" : pending.asker
        return "\(asker) asks before it does this"
    }
}
