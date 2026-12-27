import HubSession
import MphantFFI
import SwiftUI
import UIKit

/// One thing in the column: a message, steps that run or are the latest one
/// per line, or steps that are done folded into one line (`chatBlocks`, the
/// rule every app shows a conversation by).
enum ChatEntry: Identifiable {
    case message(ChatMessage)
    case steps([ChatMessage])
    case folded([ChatMessage], summary: String)
    /// What the user answered here to something the agent asked.
    case answer(Answer)

    enum ID: Hashable {
        case message(UInt64)
        case answer(UUID)
    }

    var id: ID {
        switch self {
        case .answer(let answer): .answer(answer.id)
        default: .message(messages[0].seq)
        }
    }

    var messages: [ChatMessage] {
        switch self {
        case .message(let message): [message]
        case .steps(let steps), .folded(let steps, _): steps
        case .answer: []
        }
    }

    private var isSteps: Bool {
        switch self {
        case .steps, .folded: true
        case .message, .answer: false
        }
    }

    /// The steps right below other steps: they stand close to them.
    static func joined(_ entries: [ChatEntry]) -> Set<ID> {
        Set(zip(entries, entries.dropFirst()).filter { $0.isSteps && $1.isSteps }.map(\.1.id))
    }

    /// `running`: the conversation's last turn still runs.
    static func grouping(_ messages: [ChatMessage], running: Bool) -> [ChatEntry] {
        let lines = messages.map {
            StepLine(role: $0.role, done: $0.done, failed: $0.failed, at: $0.at)
        }
        return chatBlocks(lines: lines, running: running).map { block in
            switch block {
            case .message(let index):
                return .message(messages[Int(index)])
            case .steps(let start, let end):
                return .steps(Array(messages[Int(start)..<Int(end)]))
            case .folded(let start, let end, _, let seconds):
                let steps = Array(messages[Int(start)..<Int(end)])
                return .folded(
                    steps,
                    summary: stepsSummary(
                        steps: steps, tookMs: seconds * 1000, japanese: speaksJapanese))
            }
        }
    }

    /// Puts the answers given here where they belong in time: before what
    /// came after them.
    static func with(_ answers: [Answer], in entries: [ChatEntry]) -> [ChatEntry] {
        guard !answers.isEmpty else { return entries }
        var entries = entries
        for answer in answers {
            let at = Int64(answer.at.timeIntervalSince1970)
            let next =
                entries.firstIndex { ($0.messages.first?.at ?? .min) > at } ?? entries.endIndex
            entries.insert(.answer(answer), at: next)
        }
        return entries
    }
}

/// Groups a conversation as it goes on, anew only when that can come out
/// another way. An answer grows several times a second, and says nothing new
/// about the steps.
@MainActor
final class Grouping {
    private let group: ([ChatMessage], Bool) -> [ChatEntry]
    private var messages: [ChatMessage] = []
    private var running = false
    private var entries: [ChatEntry] = []

    init(by group: @escaping ([ChatMessage], Bool) -> [ChatEntry] = ChatEntry.grouping) {
        self.group = group
    }

    func entries(_ now: [ChatMessage], running: Bool) -> [ChatEntry] {
        if running == self.running, let grown = Self.grown(messages, now) {
            for message in grown {
                // Whatever is no step has an entry of its own.
                let at = entries.lastIndex { $0.id == .message(message.seq) }!
                entries[at] = .message(message)
            }
        } else {
            entries = group(now, running)
        }
        (messages, self.running) = (now, running)
        return entries
    }

    /// The messages of `now` that say something else than in `before`; `nil`
    /// when more than words changed, or a step, which its fold sums up.
    private static func grown(_ before: [ChatMessage], _ now: [ChatMessage]) -> [ChatMessage]? {
        guard before.count == now.count else { return nil }
        var grown: [ChatMessage] = []
        for (one, other) in zip(before, now) where one != other {
            guard one.role != .action, one.role == other.role, one.seq == other.seq,
                one.done == other.done, one.failed == other.failed, one.at == other.at
            else { return nil }
            grown.append(other)
        }
        return grown
    }
}

/// Looking for words in a conversation: which messages have them, and which
/// of those is shown now.
@MainActor
@Observable
final class ConversationSearch {
    var isOpen = false {
        didSet { if !isOpen { query = "" } }
    }
    var query = "" {
        didSet { if query != oldValue { back = 0 } }
    }
    /// How many matches back from the newest.
    private(set) var back = 0

    /// The messages with the words looked for, oldest first.
    func matches(in messages: [ChatMessage]) -> [UInt64] {
        let words = query.trimmingCharacters(in: .whitespaces)
        guard isOpen, !words.isEmpty else { return [] }
        return messages.filter { $0.text.localizedStandardContains(words) }.map(\.seq)
    }

    func current(among matches: [UInt64]) -> UInt64? {
        matches.isEmpty ? nil : matches[matches.count - 1 - min(back, matches.count - 1)]
    }

    /// To the match before (`-1`) or after (`1`), around the ends.
    func step(_ way: Int, among matches: [UInt64]) {
        guard !matches.isEmpty else { return }
        back = (min(back, matches.count - 1) - way + matches.count) % matches.count
    }
}

/// A session's conversation, newest at the bottom.
struct ConversationView: View {
    /// Who works, as people call it, where that is not plain from the page.
    let runs: String?
    let working: Bool
    let chat: ChatLog
    @Bindable var search: ConversationSearch
    /// What the agent says it does while it works, in its words.
    var activity: String?
    /// Finished steps are shown as a list from the start.
    var opensSteps = false
    /// What was answered here.
    var answers: [Answer] = []
    /// What is on its way into the conversation.
    var draft: Draft?
    /// The user can write into it from here.
    var writes = false
    /// Puts one that waits for the connection back into the composer; `nil`
    /// while there is one.
    var takeBack: ((Outgoing) -> Void)?
    /// How many subagents are at work, and the way to them.
    var subagents: (count: UInt32, open: () -> Void)?
    let openStep: (ChatMessage) -> Void
    /// The folded steps that are not as `opensSteps` has them.
    @ViewState private var turned: Set<ChatEntry.ID> = []
    @ViewState private var grouping = Grouping()

    /// What may take messages that were sent out of sight.
    private struct Settling: Equatable {
        let messages: Int
        let working: Bool
        let progress: [Outgoing.Progress]
    }

    var body: some View {
        let outgoing = Outgoing.missing(draft?.outgoing ?? [], in: chat.messages, working: working)
        let entries = ChatEntry.with(
            answers, in: grouping.entries(chat.messages, running: working))
        let joined = ChatEntry.joined(entries)
        let matches = search.matches(in: chat.messages)
        let current = search.current(among: matches)
        VStack(spacing: 0) {
            if search.isOpen { searchBar(matches, current) }
            ScrollViewReader { reader in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: Space.x14) {
                        if !chat.loaded {
                            if let failure = chat.failure {
                                ErrorLine(text: failure)
                            } else {
                                LoadingLine(text: "Reading the conversation…")
                            }
                        } else if chat.messages.isEmpty, outgoing.isEmpty {
                            Text(writes ? "Write the first message" : "No messages")
                                .type(.control).foregroundStyle(Theme.secondary)
                        }
                        ForEach(entries) { entry in
                            let found = entry.messages.contains { $0.seq == current }
                            EntryView(
                                entry: entry, open: open(entry), found: found, openStep: openStep
                            )
                            .padding(.top, joined.contains(entry.id) ? -Space.x14 : 0)
                        }
                        if working {
                            if let activity {
                                LoadingLine(verbatim: activity)
                            } else if subagents == nil, !Self.showsWork(chat.messages) {
                                LoadingLine(text: runs.map { "\($0) is working" } ?? "Working")
                            }
                        }
                        if let subagents {
                            SubagentsAtWork(count: subagents.count, open: subagents.open)
                        }
                        ForEach(outgoing) { OutgoingView(message: $0, takeBack: takeBack) }
                    }
                    .padding(.horizontal, Space.x16)
                    .padding(.vertical, Space.x12)
                    .background { StaysAtEnd().accessibilityHidden(true) }
                }
                .defaultScrollAnchor(.bottom)
                .scrollDismissesKeyboard(.interactively)
                .onChange(of: current) { _, current in
                    guard let current,
                        let entry = entries.first(where: {
                            $0.messages.contains { $0.seq == current }
                        })
                    else { return }
                    if case .folded = entry { open(entry).wrappedValue = true }
                    withAnimation { reader.scrollTo(entry.id, anchor: .center) }
                }
            }
        }
        .task(
            id: Settling(
                messages: outgoing.isEmpty ? 0 : chat.messages.count, working: working,
                progress: draft?.outgoing.map(\.progress) ?? [])
        ) {
            draft?.settle(in: chat.messages, working: working)
            try? await Task.sleep(for: .seconds(Outgoing.patience))
            if !Task.isCancelled { draft?.settle(in: chat.messages, working: working) }
        }
    }

    private func open(_ entry: ChatEntry) -> Binding<Bool> {
        Binding(
            get: { turned.contains(entry.id) != opensSteps },
            set: {
                if $0 != opensSteps { turned.insert(entry.id) } else { turned.remove(entry.id) }
            })
    }

    /// Whether the last message is a step still going on, with a spinner.
    private static func showsWork(_ messages: [ChatMessage]) -> Bool {
        messages.last.map { !$0.done && $0.role == .action } ?? false
    }

    private func searchBar(_ matches: [UInt64], _ current: UInt64?) -> some View {
        HStack(spacing: Space.x4) {
            FieldBox(
                placeholder: "Search this conversation", text: $search.query, searches: true,
                takesKeyboard: true)
            if !search.query.isEmpty {
                Group {
                    if let current, let at = matches.firstIndex(of: current) {
                        Text("\(at + 1) of \(matches.count)")
                    } else {
                        Text("No matches")
                    }
                }
                .type(.caption).foregroundStyle(Theme.secondary).fixedSize()
            }
            IconButton(.chevronUp, "Previous match") { search.step(-1, among: matches) }
                .disabled(matches.isEmpty)
            IconButton(.chevronDown, "Next match") { search.step(1, among: matches) }
                .disabled(matches.isEmpty)
            IconButton(.x, "Close search") { search.isOpen = false }
        }
        .padding(.leading, Space.x16)
        .padding(.trailing, Space.x4)
        .padding(.vertical, Space.x6)
    }
}

/// Keeps the scroll view it is in at its end while what is in it grows,
/// shrinks or gets less room, as long as the user has it there: the anchor
/// SwiftUI has for that only counts for where a page begins. It moves within
/// the same layout, so nothing is drawn in between.
private struct StaysAtEnd: UIViewRepresentable {
    func makeUIView(context: Context) -> Watcher { Watcher() }
    func updateUIView(_ watcher: Watcher, context: Context) {}

    final class Watcher: UIView {
        private var watched: [NSKeyValueObservation] = []
        private var isAtEnd = true
        /// The heights of the content and of the room for it.
        private var heights = CGSize.zero
        /// As near as counts as the end.
        private static let near: CGFloat = 24

        override func didMoveToWindow() {
            super.didMoveToWindow()
            watched = []
            guard window != nil else { return }
            var above = superview
            while let view = above, !(view is UIScrollView) { above = view.superview }
            guard let scroll = above as? UIScrollView else { return }
            // An offset is a change of the bounds, too.
            let changed: @Sendable (UIScrollView) -> Void = { [weak self] scroll in
                MainActor.assumeIsolated { self?.changed(scroll) }
            }
            watched = [
                scroll.observe(\.contentSize) { scroll, _ in changed(scroll) },
                scroll.observe(\.bounds) { scroll, _ in changed(scroll) },
            ]
        }

        private func changed(_ scroll: UIScrollView) {
            let room = scroll.bounds.inset(by: scroll.adjustedContentInset).height
            let end = max(scroll.contentSize.height - room, 0) - scroll.adjustedContentInset.top
            let now = CGSize(width: scroll.contentSize.height, height: room)
            guard now != heights else {
                isAtEnd = end - scroll.contentOffset.y <= Self.near
                return
            }
            heights = now
            // Under a finger it stays where that is.
            if isAtEnd, !scroll.isTracking { scroll.contentOffset.y = end }
        }
    }
}

private struct EntryView: View {
    let entry: ChatEntry
    @Binding var open: Bool
    /// The search stands on a message in here.
    let found: Bool
    let openStep: (ChatMessage) -> Void

    var body: some View {
        content
            .padding(found ? Space.x8 : 0)
            .background(
                found ? Theme.fillPressed : Theme.clear,
                in: RoundedRectangle(cornerRadius: Radius.control))
    }

    @ViewBuilder
    private var content: some View {
        switch entry {
        case .steps(let steps):
            Timeline(steps: steps, open: openStep)
        case .folded(let steps, let summary):
            VStack(alignment: .leading, spacing: Space.x4) {
                Button {
                    open.toggle()
                } label: {
                    HStack(spacing: Space.x4) {
                        Text(verbatim: summary).lineLimit(1)
                        Icon(open ? .chevronDown : .chevronRight, size: 16)
                    }
                    .type(.control)
                    .foregroundStyle(Theme.secondary)
                    .frame(minHeight: Size.control)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityHint(open ? "Fold the steps" : "Show the steps")
                if open { Timeline(steps: steps, open: openStep) }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        case .message(let message):
            MessageView(message: message, openStep: openStep)
        case .answer(let answer):
            AnswerLine(answer: answer)
        }
    }
}

private struct MessageView: View {
    let message: ChatMessage
    let openStep: (ChatMessage) -> Void

    var body: some View {
        switch message.role {
        case .user:
            VStack(alignment: .trailing, spacing: Space.x6) {
                if !message.files.isEmpty { MessageFiles(files: message.files) }
                if !message.text.isEmpty { Bubble(text: message.text).contextMenu { copy } }
            }
        case .agent:
            if message.text.isEmpty, !message.done {
                Spinner()
            } else {
                MarkdownView(source: message.text, grows: !message.done)
                    .transformEnvironment(\.sessionFiles) { $0?.message = message.at }
                    .contextMenu { copy }
            }
        case .action:
            Timeline(steps: [message], open: openStep)
        case .problem:
            HStack(alignment: .firstTextBaseline, spacing: Space.x8) {
                Icon(.circleAlert, size: 16).foregroundStyle(Theme.danger)
                    .alignmentGuide(.firstTextBaseline) { $0.height * 0.8 }
                ErrorLine(text: message.text)
            }
        case .stopped:
            Text("Stopped").type(.control).foregroundStyle(Theme.tertiary)
        }
    }

    private var copy: some View {
        Button("Copy", symbol: .copy) { UIPasteboard.general.string = message.text }
    }
}

/// A message on its way. While it waits for the connection it says so, and can
/// be taken back.
private struct OutgoingView: View {
    let message: Outgoing
    let takeBack: ((Outgoing) -> Void)?

    var body: some View {
        VStack(alignment: .trailing, spacing: Space.x6) {
            if !message.files.isEmpty { MessageFiles(files: message.files.compactMap(file)) }
            if !message.text.isEmpty { Bubble(text: message.text) }
            if message.progress == .waits, let takeBack {
                HStack(spacing: 0) {
                    Text("Sends once connected").type(.caption).foregroundStyle(Theme.secondary)
                    IconButton(.undo, "Put back into the message", size: 18) { takeBack(message) }
                }
                .padding(.vertical, -Space.x6)
                .padding(.trailing, -Space.x12)
            }
        }
        .frame(maxWidth: .infinity, alignment: .trailing)
    }

    private func file(_ attachment: Attachment) -> MessageFile? {
        attachment.path.map {
            MessageFile(
                name: attachment.name, path: $0, picture: attachment.picture != nil,
                size: attachment.size)
        }
    }
}

/// Your message: a fill bubble at the right.
private struct Bubble: View {
    let text: String

    var body: some View {
        Text(verbatim: text)
            .type(.content)
            .foregroundStyle(Theme.ink)
            .padding(.horizontal, Space.x14)
            .padding(.vertical, 9)
            .background(Theme.bubble, in: RoundedRectangle(cornerRadius: Radius.panel))
            .padding(.leading, Size.bubbleIndent)
            .frame(maxWidth: .infinity, alignment: .trailing)
    }
}
