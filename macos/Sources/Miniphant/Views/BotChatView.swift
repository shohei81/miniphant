import BotRules
import HubSession
import LayoutRules
import MphantFFI
import SwiftUI

/// A bot's conversation in one centred column: what was said, what the bot
/// did, what waits for the user's decision, and at the bottom the composer,
/// or the bar of a call in its place.
struct BotChatView: View {
    @Environment(\.appLanguage) private var lang
    let model: AppModel
    let machine: HubSession
    let bot: Bot

    @ViewState private var draft = ""
    @ViewState private var sendError: String?
    /// Whether the end of the conversation is in view; only then does new
    /// text scroll it.
    @ViewState private var atBottom = true

    private var ref: BotRef { BotRef(machine: machine.id, bot: bot.name) }

    var body: some View {
        VStack(spacing: 0) {
            Conversation(
                model: model, machine: machine, chat: machine.chat(for: bot.name), bot: bot,
                approvals: machine.approvals.filter { $0.bot == bot.name }, busy: bot.busy,
                empty: lang.t("Say something to \(bot.title)", "\(bot.title) に話しかけましょう"),
                atBottom: $atBottom
            ) {}
            dock
        }
        // Again whenever the bot behind this view changes; reconnects reload
        // through the machine.
        .task(id: ref) { await machine.loadHistory(for: bot.name) }
        .onExitCommand(perform: stop)
        // The end of the conversation is seen when it is in view with the
        // app in front: when either comes about, and with each new message.
        .onChange(
            of: SeenPoint(atBottom: atBottom, last: machine.chat(for: bot.name).messages.last?.seq)
        ) {
            if atBottom { model.chatSeen(ref) }
        }
        .onReceive(NotificationCenter.default.publisher(for: NSWindow.didBecomeKeyNotification)) {
            _ in
            if atBottom { model.chatSeen(ref) }
        }
    }

    private struct SeenPoint: Equatable {
        let atBottom: Bool
        let last: UInt64?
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
        .dock()
    }

    private var composer: some View {
        Composer(
            text: $draft,
            placeholder: machine.control
                ? lang.t("Message \(bot.title)", "\(bot.title) にメッセージを送る")
                : lang.localized("This device is paired read-only"),
            isEnabled: machine.control, canStop: bot.busy,
            focusRequests: model.promptFocusRequests, more: more, onSend: send, onStop: stop
        ) {
            if machine.control, bot.modes.count > 1 {
                permissionSwitch
            }
        } trailing: {
            EmptyView()
        }
    }

    /// What `+` offers in a bot's chat: a call.
    private var more: [MenuEntry] {
        guard machine.control, machine.state == .connected else { return [] }
        return [.item(lang.t("Call \(bot.title)", "\(bot.title) に電話する")) { model.startCall(ref) }]
    }

    /// The harness's modes in which it still asks before it acts; the hub
    /// offers no others.
    private var permissionSwitch: some View {
        let current = bot.modes.first { $0.id == bot.mode } ?? bot.modes[0]
        return ComposerMenu(title: current.name, label: lang.t("Permission mode", "権限モード")) {
            [
                .header(
                    lang.t(
                        "Modes in which \(bot.title) asks before acting",
                        "\(bot.title) が実行前に確認するモード"))
            ]
                + bot.modes.map { mode in
                    .item(mode.name, on: mode.id == current.id) {
                        Task {
                            do {
                                try await machine.setMode(mode.id, of: bot.name)
                                sendError = nil
                            } catch {
                                sendError = error.userMessage
                            }
                        }
                    }
                }
        }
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

extension View {
    /// Sets what sits under a conversation, the composer and its lines, in
    /// the conversation's column.
    func dock() -> some View {
        readingColumn(extra: Size.composerOverhang)
            .padding(.bottom, Size.dockInset)
    }

    /// Centres the view in the reading column, whose width follows the
    /// space it is offered (`Layout.column`), plus `extra`.
    func readingColumn(extra: CGFloat = 0) -> some View {
        modifier(ReadingColumn(extra: extra))
    }
}

private struct ReadingColumnKey: EnvironmentKey {
    static let defaultValue = CGFloat(Layout.columnMin)
}

extension EnvironmentValues {
    /// How wide the reading column around a view is.
    var readingColumn: CGFloat {
        get { self[ReadingColumnKey.self] }
        set { self[ReadingColumnKey.self] = newValue }
    }
}

private struct ReadingColumn: ViewModifier {
    let extra: CGFloat
    @ViewState private var centre: CGFloat = 0

    func body(content: Content) -> some View {
        content
            .frame(maxWidth: CGFloat(Layout.column(centre: Double(centre))) + extra)
            .environment(\.readingColumn, CGFloat(Layout.column(centre: Double(centre))))
            .frame(maxWidth: .infinity)
            .padding(.horizontal, max(Space.x24 - extra / 2, 0))
            .onGeometryChange(for: CGFloat.self) {
                $0.size.width
            } action: {
                centre = $0
            }
    }
}

/// What was said, in one centred column that follows its end while the end
/// is in view, and can be searched: a bot's conversation or a session's.
/// `trailer` comes after the last message, for what waits for the user.
struct Conversation<Trailer: View>: View {
    let model: AppModel
    let machine: HubSession
    let chat: ChatLog
    /// The bot it is with; `nil` for a session, whose problems offer nothing
    /// to do but read them.
    let bot: Bot?
    var approvals: [Approval] = []
    /// Working on something; a spinner shows it until the first word.
    let busy: Bool
    /// The line shown while nothing was said yet.
    let empty: String
    /// Something below the messages waits for the user even while nothing
    /// was said, so the empty line gives way to it.
    var waits = false
    /// A message the trailer shows itself, left out of the list.
    var shownBelow: UInt64?
    @Binding var atBottom: Bool
    @ViewBuilder let trailer: Trailer

    /// The height of the message list, to tell its resizing from scrolling.
    @ViewState private var viewport: CGFloat = 0
    /// The height of the conversation, to tell its growing from scrolling.
    @ViewState private var extent: CGFloat = 0
    @ViewState private var search = ChatSearch()
    /// The folded steps opened, by their first step.
    @ViewState private var opened: Set<UInt64> = []
    @Environment(\.pane) private var pane

    var body: some View {
        let found = search.on ? search.matches(in: chat.messages) : []
        // Matches are counted from the newest, the last in the conversation.
        let current = found.isEmpty ? nil : min(search.at, found.count - 1)
        let marks =
            found.isEmpty
            ? nil
            : ChatMarks(needle: search.needle, match: current.map { found[found.count - 1 - $0] })
        Group {
            if chat.loaded, chat.messages.isEmpty, approvals.isEmpty, chat.failure == nil, !waits {
                EmptyNote(empty)
            } else {
                conversation(marks: marks)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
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
        .onChange(of: model.findRequest) { _, request in
            guard pane.focused else { return }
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

    private func conversation(marks: ChatMarks?) -> some View {
        GeometryReader { pane in
            ScrollViewReader { proxy in
                ScrollView {
                    VStack(spacing: 0) {
                        column(marks: marks)
                        Color.clear
                            .frame(height: Size.line)
                            .id(ConversationMarks.bottom)
                            .onGeometryChange(for: ConversationPosition.self) { marker in
                                // Within a line or two of the end counts as at the end.
                                let viewport = marker.bounds(of: .scrollView)?.height ?? 0
                                return ConversationPosition(
                                    atBottom: marker.frame(in: .scrollView).maxY
                                        <= viewport + Space.x48,
                                    viewport: viewport,
                                    extent: marker.frame(in: .named(ConversationMarks.content)).maxY
                                )
                            } action: { position in
                                let moved =
                                    position.viewport != viewport || position.extent != extent
                                viewport = position.viewport
                                extent = position.extent
                                if atBottom, !position.atBottom, moved {
                                    // The conversation grew past its end, by a card
                                    // or a long answer, or what sits below the list
                                    // grew over it; nobody scrolled away.
                                    proxy.scrollTo(ConversationMarks.bottom, anchor: .bottom)
                                } else {
                                    atBottom = position.atBottom
                                }
                            }
                    }
                    .coordinateSpace(.named(ConversationMarks.content))
                    // A short conversation rests on the composer.
                    .frame(maxWidth: .infinity, minHeight: pane.size.height, alignment: .bottom)
                    .overlayScrollers()
                }
                // Nothing of the conversation shows through the header above it.
                .clipped()
                .onChange(of: Progress(chat, approvals: approvals.count, busy: busy)) {
                    if atBottom { proxy.scrollTo(ConversationMarks.bottom, anchor: .bottom) }
                }
                .onChange(of: chat.loaded) {
                    proxy.scrollTo(ConversationMarks.bottom, anchor: .bottom)
                }
                .onAppear {
                    proxy.scrollTo(ConversationMarks.bottom, anchor: .bottom)
                }
                .onChange(of: search.scrollRequests) {
                    guard let match = search.current(in: chat.messages),
                        let entry = Entry.grouping(chat.messages, running: busy).first(where: {
                            $0.contains(match.seq)
                        })
                    else { return }
                    // A match among folded steps opens them.
                    if case .folded = entry { opened.insert(entry.id) }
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

    private func column(marks: ChatMarks?) -> some View {
        VStack(alignment: .leading, spacing: Space.x14) {
            if let failure = chat.failure {
                ErrorLine(message: failure, style: .chat)
            }
            LazyVStack(alignment: .leading, spacing: Space.x14) {
                ForEach(
                    Entry.grouping(chat.messages.filter { $0.seq != shownBelow }, running: busy)
                ) { entry in
                    EntryView(
                        model: model, machine: machine, bot: bot, entry: entry, marks: marks,
                        opened: $opened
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
            trailer
            // Before the first word or step of a turn there is nothing else
            // to show that it is at it.
            if busy, chat.messages.allSatisfy(\.done) {
                Spinner()
            }
        }
        .readingColumn()
        .padding(.bottom, Space.x14)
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
}

/// One thing in the column: a message, the steps of a turn that runs one
/// per line, or the steps of a turn that is over folded into one line
/// (`chatBlocks`, the rule every app shows a conversation by). A line
/// Miniphant wrote itself, saying that another engine answers from here on,
/// is not one of the bot's steps.
private enum Entry: Identifiable {
    case message(ChatMessage)
    case steps([ChatMessage])
    case folded([ChatMessage], summary: String, failed: Bool)

    var id: UInt64 {
        switch self {
        case .message(let message): message.seq
        case .steps(let steps), .folded(let steps, _, _): steps[0].seq
        }
    }

    func contains(_ seq: UInt64) -> Bool {
        switch self {
        case .message(let message): message.seq == seq
        case .steps(let steps), .folded(let steps, _, _): steps.contains { $0.seq == seq }
        }
    }

    /// `running`: the conversation's last turn still runs.
    static func grouping(_ messages: [ChatMessage], running: Bool) -> [Entry] {
        let lines = messages.map { message in
            MphantFFI.StepLine(
                said: message.role == .user || message.role == .routine,
                step: message.role == .action && !message.engineChanged,
                done: message.done, failed: message.failed, at: message.at)
        }
        return chatBlocks(lines: lines, running: running).map { block in
            switch block {
            case .message(let index):
                .message(messages[Int(index)])
            case .steps(let start, let end):
                .steps(Array(messages[Int(start)..<Int(end)]))
            case .folded(let start, let end, let failed, let summary):
                .folded(Array(messages[Int(start)..<Int(end)]), summary: summary, failed: failed)
            }
        }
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
    @Environment(\.appLanguage) private var lang
    let model: AppModel
    let machine: HubSession
    /// `nil` in a session's conversation.
    let bot: Bot?
    let entry: Entry
    @Environment(\.readingColumn) private var column
    /// What a search of the conversation marks; `nil` while there is none.
    let marks: ChatMarks?
    /// The folded steps opened, by their first step.
    @Binding var opened: Set<UInt64>
    /// Runs when the bot was asked to answer a failed message again.
    let onRetry: () -> Void
    @Environment(\.theme) private var theme

    var body: some View {
        switch entry {
        case .steps(let steps):
            stepLines(steps)
        case .folded(let steps, let summary, let failed):
            let open = opened.contains(entry.id)
            VStack(alignment: .leading, spacing: 0) {
                FoldLine(summary: summary, failed: failed, open: open) {
                    if open { opened.remove(entry.id) } else { opened.insert(entry.id) }
                }
                if open {
                    stepLines(steps)
                        .padding(.top, Space.x4)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.bottom, Space.x8)
            .overlay(alignment: .bottom) {
                Rectangle().fill(theme.line).frame(height: Size.line)
            }
        case .message(let message):
            if message.role == .bot, message.done, !message.text.isEmpty {
                Reply(message: message) { content(message) }
                    .help(time(of: message))
                    .environment(\.searchMarks, marks?.marks(for: message))
            } else {
                content(message)
                    .help(time(of: message))
                    .environment(\.searchMarks, marks?.marks(for: message))
            }
        }
    }

    private func stepLines(_ steps: [ChatMessage]) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(steps, id: \.seq) { step in
                StepLine(message: step)
                    .help(time(of: step))
                    .environment(\.searchMarks, marks?.marks(for: step))
                    .id(MessagePart(seq: step.seq, part: 0))
            }
        }
    }

    @ViewBuilder
    private func content(_ message: ChatMessage) -> some View {
        switch message.role {
        case .user:
            bubble(message.text)
        case .routine:
            VStack(alignment: .trailing, spacing: Space.x4) {
                DetailText(lang.t("From a routine", "ルーチンから"))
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
            if let bot {
                ProblemLine(
                    model: model, machine: machine, bot: bot, message: message, onRetry: onRetry)
            } else {
                // A session's problem is the harness's own words; what to
                // do about it happens in its terminal.
                ErrorLine(message: message.text, style: .chat)
            }
        }
    }

    /// Your message: a fill bubble at the right.
    private func bubble(_ text: String) -> some View {
        MarkedText(text)
            .text(.chat)
            .textSelection(.enabled)
            .padding(.horizontal, Space.x14)
            .padding(.vertical, Space.x8)
            .background(theme.userBubble, in: RoundedRectangle(cornerRadius: Radius.card))
            .overlay {
                RoundedRectangle(cornerRadius: Radius.card)
                    .stroke(theme.accent.opacity(theme.isDark ? 0.22 : 0.16), lineWidth: 0.5)
            }
            .frame(maxWidth: column * Size.bubbleShare, alignment: .trailing)
            .frame(maxWidth: .infinity, alignment: .trailing)
    }

    private func time(of message: ChatMessage) -> String {
        Date(timeIntervalSince1970: TimeInterval(message.at))
            .formatted(date: .abbreviated, time: .shortened)
    }
}

/// The steps of a finished turn as one line, `Worked · N steps · T ›`,
/// that opens to them in place, its `›` turned to `⌄`.
private struct FoldLine: View {
    let summary: String
    let failed: Bool
    let open: Bool
    let toggle: () -> Void
    @Environment(\.theme) private var theme

    var body: some View {
        Button(action: toggle) {
            HStack(spacing: Space.x4) {
                Text(summary)
                Image(systemName: open ? "chevron.down" : "chevron.right")
                    .font(.system(size: Space.x10, weight: .semibold))
            }
            .text(.step)
            .foregroundStyle(failed ? theme.danger : theme.secondary)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(summary)
        .accessibilityValue(open ? "open" : "folded")
        .accessibilityHint(open ? "Folds the steps" : "Shows the steps")
    }
}

/// A finished reply, with one Copy button laid under it, drawn only while
/// the pointer is over the reply or the button has the keyboard. It copies the
/// reply as Markdown.
private struct Reply<Content: View>: View {
    @Environment(\.appLanguage) private var lang
    let message: ChatMessage
    @ViewBuilder let content: Content
    @ViewState private var hovered = false
    @ViewState private var overButton = false
    @FocusState private var focused: Bool

    private var shown: Bool { hovered || overButton || focused }

    var body: some View {
        // Laid over the space below the reply, so it takes no room of its own.
        content
            .frame(maxWidth: .infinity, alignment: .leading)
            .overlay(alignment: .bottomLeading) {
                IconButton(symbol: "doc.on.doc", label: lang.localized("Copy")) {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(message.text, forType: .string)
                }
                .focused($focused)
                // Over the button counts as over the reply.
                .onHover { overButton = $0 }
                .opacity(shown ? 1 : 0)
                .allowsHitTesting(shown)
                .alignmentGuide(.bottom) { $0[.top] - Space.x4 }
            }
            .onHover { hovered = $0 }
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
/// asks, the exact input, and the two answers. A step in a bot's browser
/// shows the page, the element and what the form holds.
struct ApprovalCard: View {
    @Environment(\.appLanguage) private var lang
    let model: AppModel
    let pending: AppModel.PendingApproval
    /// Whether Allow is the one primary button of the view it is in.
    var primary = true
    /// Leads to the asking bot's chat, where the card is shown outside it.
    var opensChat = false
    /// Leads to the asking bot's browser while it is open, unless the card
    /// is shown under it.
    var offersBrowser = true

    var body: some View {
        let machine = pending.machine
        let ask = BrowserAsk(pending.approval)
        Card {
            CardTitle(title: ask?.action ?? pending.approval.title, detail: asking(ask))
            if let picture = pending.approval.picture {
                ApprovalPictureView(picture: picture)
            }
            if let ask {
                BrowserAskView(ask: ask)
            } else if !pending.approval.detail.isEmpty {
                Well(text: pending.approval.detail)
            }
            HStack(spacing: Space.x8) {
                if opensChat, let bot = pending.approval.bot {
                    Button(lang.localized("Open chat")) {
                        model.bot = BotRef(machine: machine.id, bot: bot)
                        model.botPage = nil
                        model.botBrowser = nil
                        model.show(.bots)
                    }
                    .buttonStyle(.pill(.plain))
                }
                if offersBrowser, ask != nil, let bot = pending.approval.bot,
                    machine.bot(named: bot)?.browser == true
                {
                    Button(lang.localized("Watch")) {
                        model.showBrowser(BotRef(machine: machine.id, bot: bot))
                    }
                    .buttonStyle(.pill(.plain))
                    .help(lang.t("See the page in the bot's browser", "ボットのブラウザでページを見る"))
                }
                if !machine.control {
                    DetailText(lang.localized("This device is paired read-only"))
                }
                Spacer(minLength: 0)
                Group {
                    Button(lang.localized("Deny")) { model.decide(pending.ref, allow: false) }
                        .buttonStyle(.pill)
                    Button(lang.localized("Allow")) { model.decide(pending.ref, allow: true) }
                        .buttonStyle(.pill(primary ? .primary : .normal))
                }
                .disabled(!machine.control || model.deciding.contains(pending.ref))
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(
            lang.t("Approval: \(pending.approval.title)", "承認：\(pending.approval.title)"))
    }

    /// Who asks, on which machine when there are several, and where it
    /// would act unless the browser's page below says so.
    private func asking(_ ask: BrowserAsk?) -> String {
        let asker =
            // In the bot's own chat its machine is already known.
            opensChat && model.machines.count > 1
            ? lang.t(
                "\(pending.asker) on \(pending.machine.name)",
                "\(pending.machine.name) の \(pending.asker)")
            : pending.asker
        guard ask == nil else {
            return lang.t(
                "\(asker) asks before it does this in its browser", "\(asker) がブラウザでの実行前に確認しています")
        }
        let destination = pending.approval.destination.map { " · \($0)" } ?? ""
        return lang.t(
            "\(asker) asks before it does this\(destination)", "\(asker) が実行前に確認しています\(destination)"
        )
    }
}

/// What an approval would act on, with that marked in it, at most as tall
/// as a well; nothing when the JPEG cannot be read.
struct ApprovalPictureView: View {
    let picture: ApprovalPicture
    @Environment(\.theme) private var theme

    var body: some View {
        if let image = approvalImage(jpeg: picture.jpeg) {
            Image(decorative: image, scale: 1)
                .resizable()
                .aspectRatio(
                    CGSize(width: max(image.width, 1), height: max(image.height, 1)),
                    contentMode: .fit
                )
                .frame(maxHeight: 320)
                .clipShape(RoundedRectangle(cornerRadius: Radius.control))
                .overlay(
                    RoundedRectangle(cornerRadius: Radius.control)
                        .stroke(theme.line, lineWidth: Size.line)
                )
                .frame(maxWidth: .infinity, alignment: .leading)
                .accessibilityElement()
                .accessibilityLabel("Picture of what it would act on, marked")
        }
    }
}

/// Names in a conversation's scroll view, outside the generic view so the
/// layout code that runs off the main actor can read them.
private enum ConversationMarks {
    static let bottom = "bottom"
    nonisolated static let content = "content"
}

/// Where the end of a conversation is, in a list of this height.
private struct ConversationPosition: Equatable {
    let atBottom: Bool
    let viewport: CGFloat
    let extent: CGFloat
}
