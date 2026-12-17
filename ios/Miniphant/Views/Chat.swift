import HubSession
import MphantFFI
import SwiftUI
import UIKit

/// One thing in the column: a message, the steps of a turn that runs one per
/// line, or the steps of a turn that is over folded into one line
/// (`chatBlocks`, the rule every app shows a conversation by).
enum ChatEntry: Identifiable {
    case message(ChatMessage)
    case steps([ChatMessage])
    case folded([ChatMessage], summary: String, failed: Bool)

    var id: UInt64 {
        switch self {
        case .message(let message): message.seq
        case .steps(let steps), .folded(let steps, _, _): steps[0].seq
        }
    }

    /// `running`: the conversation's last turn still runs.
    static func grouping(_ messages: [ChatMessage], running: Bool) -> [ChatEntry] {
        let lines = messages.map { message in
            StepLine(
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

/// A conversation, newest at the bottom, with whatever waits under it
/// (approvals, a question) above the composer.
struct ChatColumn<Below: View>: View {
    let chat: ChatLog
    let running: Bool
    /// What an empty conversation says.
    let empty: String
    /// Has the bot answer again a message that ended in a problem; `nil` in
    /// a session, whose problems are its harness's own words.
    var retry: ((UInt64) -> Void)?
    /// Reads the detail the hub kept for a problem message; `nil` in a
    /// session, whose problems keep none.
    var detail: ((UInt64) async throws -> String)?
    @ViewBuilder let below: Below
    @ViewState private var opened: Set<UInt64> = []

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: Space.x16) {
                if !chat.loaded {
                    if let failure = chat.failure {
                        ErrorLine(text: failure)
                    } else {
                        HStack(spacing: Space.x8) {
                            Spinner()
                            Text("Reading the conversation…")
                                .font(.control).foregroundStyle(Theme.secondary)
                        }
                    }
                } else if chat.messages.isEmpty {
                    Text(empty).font(.control).foregroundStyle(Theme.secondary)
                }
                ForEach(ChatEntry.grouping(chat.messages, running: running)) { entry in
                    EntryView(
                        entry: entry, opened: $opened, retry: retry, detail: detail,
                        fixed: chat.fixed)
                }
                below
            }
            .padding(.horizontal, Space.x16)
            .padding(.vertical, Space.x12)
        }
        .defaultScrollAnchor(.bottom)
        .scrollDismissesKeyboard(.interactively)
    }
}

private struct EntryView: View {
    let entry: ChatEntry
    @Binding var opened: Set<UInt64>
    let retry: ((UInt64) -> Void)?
    let detail: ((UInt64) async throws -> String)?
    let fixed: Set<UInt64>
    @ViewState private var showsDetail = false

    var body: some View {
        switch entry {
        case .steps(let steps):
            StepLines(steps: steps)
        case .folded(let steps, let summary, let failed):
            let open = opened.contains(entry.id)
            VStack(alignment: .leading, spacing: Space.x4) {
                Button {
                    if open { opened.remove(entry.id) } else { opened.insert(entry.id) }
                } label: {
                    HStack(spacing: Space.x4) {
                        Text(summary)
                        Image(systemName: open ? "chevron.down" : "chevron.right")
                            .font(.system(size: 10, weight: .semibold))
                    }
                    .font(.control)
                    .foregroundStyle(failed ? Theme.danger : Theme.secondary)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityValue(open ? "open" : "folded")
                if open { StepLines(steps: steps) }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.bottom, Space.x8)
            .overlay(alignment: .bottom) { Hairline() }
        case .message(let message):
            content(message)
        }
    }

    @ViewBuilder
    private func content(_ message: ChatMessage) -> some View {
        switch message.role {
        case .user:
            Bubble(text: message.text)
        case .routine:
            VStack(alignment: .trailing, spacing: Space.x4) {
                Text("From a routine").font(.caption13).foregroundStyle(Theme.secondary)
                Bubble(text: message.text)
            }
            .frame(maxWidth: .infinity, alignment: .trailing)
        case .bot:
            if message.text.isEmpty, !message.done {
                Spinner()
            } else {
                // No hover on a phone: a long press offers Copy.
                MarkdownView(source: message.text)
                    .contextMenu {
                        Button("Copy") { UIPasteboard.general.string = message.text }
                    }
            }
        case .action:
            if message.engineChanged {
                Text(message.text).font(.control).foregroundStyle(Theme.tertiary)
            } else {
                StepLines(steps: [message])
            }
        case .problem:
            // A hub that only sends words kept no detail to ask for.
            let detail = message.problem == nil ? nil : detail
            VStack(alignment: .leading, spacing: Space.x8) {
                ErrorLine(text: message.text)
                HStack(spacing: Space.x8) {
                    if let retry, message.problem?.retry == true || fixed.contains(message.seq) {
                        Button("Try again") { retry(message.seq) }.buttonStyle(.pill)
                    }
                    if detail != nil {
                        Button("Details") { showsDetail = true }.buttonStyle(.pill(.plain))
                    }
                }
            }
            .sheet(isPresented: $showsDetail) {
                if let detail {
                    ProblemDetailSheet { try await detail(message.seq) }
                }
            }
        }
    }
}

/// The error behind a problem message as the hub kept it, keys and tokens
/// already removed there: asked for, shown as the machine text it is,
/// selectable and copied in one tap.
private struct ProblemDetailSheet: View {
    let load: () async throws -> String
    @Environment(\.dismiss) private var dismiss
    @ViewState private var detail: String?
    @ViewState private var failure: String?

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: Space.x12) {
                    Text("The error as the hub recorded it, with keys and tokens removed.")
                        .font(.caption13).foregroundStyle(Theme.secondary)
                    if let failure {
                        ErrorLine(text: failure)
                    } else if let detail, detail.isEmpty {
                        Text("The machine kept no details for this.")
                            .font(.control).foregroundStyle(Theme.secondary)
                    } else if let detail {
                        Well(text: detail, wraps: true)
                    } else {
                        HStack(spacing: Space.x8) {
                            Spinner()
                            Text("Asking the machine…")
                                .font(.control).foregroundStyle(Theme.secondary)
                        }
                    }
                }
                .padding(Space.x16)
            }
            .navigationTitle("Details")
            .navigationBarTitleDisplayMode(.inline)
            .screen()
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Copy") { UIPasteboard.general.string = detail }
                        .disabled(detail?.isEmpty ?? true)
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                }
            }
            .task { await read() }
        }
        .tint(Theme.ink)
        .presentationDetents([.medium, .large])
    }

    private func read() async {
        do {
            detail = try await load()
        } catch {
            failure = error.userMessage
        }
    }
}

private struct StepLines: View {
    let steps: [ChatMessage]

    var body: some View {
        VStack(alignment: .leading, spacing: Space.x4) {
            ForEach(steps, id: \.seq) { step in
                HStack(spacing: Space.x8) {
                    if !step.done { Spinner() }
                    Text(Markdown.inline(step.text))
                        .font(.control)
                        .foregroundStyle(step.failed ? Theme.danger : Theme.secondary)
                        .lineLimit(1)
                        .truncationMode(.tail)
                }
                .accessibilityElement(children: .combine)
            }
        }
    }
}

/// Your message: a fill bubble at the right.
private struct Bubble: View {
    let text: String

    var body: some View {
        Text(text)
            .font(.content)
            .foregroundStyle(Theme.ink)
            .textSelection(.enabled)
            .padding(.horizontal, Space.x16)
            .padding(.vertical, Space.x10)
            .background(Theme.fill, in: RoundedRectangle(cornerRadius: Radius.card))
            .containerRelativeFrame(.horizontal, alignment: .trailing) { width, _ in
                width * Size.bubbleShare
            }
            .frame(maxWidth: .infinity, alignment: .trailing)
    }
}

/// The two-row composer: the field, then the control row with the send
/// button at its right. A square stops a running turn in the same place.
struct Composer<Controls: View>: View {
    let placeholder: String
    @Binding var text: String
    /// A turn runs: the send button stops it, when `onStop` is given.
    var running = false
    /// False on a read-only pairing or while the machine is not connected.
    var enabled = true
    let onSend: () -> Void
    var onStop: (() -> Void)?
    @ViewBuilder let controls: Controls
    @FocusState private var focused: Bool

    var body: some View {
        VStack(spacing: 0) {
            TextField(placeholder, text: $text, axis: .vertical)
                .font(.content)
                .foregroundStyle(Theme.ink)
                .lineLimit(1...10)
                .focused($focused)
                .padding(.horizontal, Space.x16)
                .padding(.top, Space.x14)
                .padding(.bottom, Space.x6)
                .disabled(!enabled)
            HStack(spacing: Space.x8) {
                controls
                Spacer(minLength: 0)
                sendButton
            }
            .padding(.horizontal, Space.x10)
            .padding(.bottom, Space.x10)
        }
        .background(Theme.raised, in: RoundedRectangle(cornerRadius: Radius.composer))
        .shadow(color: Theme.shadow, radius: 12, y: 4)
        .overlay(
            RoundedRectangle(cornerRadius: Radius.composer).stroke(
                Theme.line, lineWidth: Size.hairline)
        )
        .padding(.horizontal, Space.x12)
        .padding(.bottom, Space.x8)
    }

    private var empty: Bool {
        text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    @ViewBuilder
    private var sendButton: some View {
        if running, empty, let onStop {
            Button(action: onStop) {
                Image(systemName: "stop.fill")
                    .font(.system(size: 12, weight: .bold))
                    .foregroundStyle(Theme.onInk)
                    .frame(width: Size.send, height: Size.send)
                    .background(Theme.ink, in: Circle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Stop")
            .disabled(!enabled)
        } else {
            Button(action: onSend) {
                Image(systemName: "arrow.up")
                    .font(.system(size: 15, weight: .semibold))
                    .foregroundStyle(empty ? Theme.tertiary : Theme.onInk)
                    .frame(width: Size.send, height: Size.send)
                    .background(empty ? Theme.fill : Theme.ink, in: Circle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Send")
            .disabled(empty || !enabled)
        }
    }
}

/// A control of the composer's second row: its value and a `⌄`, 32 tall.
struct ComposerMenu<Items: View>: View {
    let label: String
    var accessibility: String
    @ViewBuilder let items: Items

    var body: some View {
        Menu {
            items
        } label: {
            HStack(spacing: Space.x4) {
                Text(label).lineLimit(1)
                Image(systemName: "chevron.down").font(.system(size: 10, weight: .semibold))
            }
            .font(.control)
            .foregroundStyle(Theme.secondary)
            .padding(.horizontal, Space.x10)
            .frame(height: Size.control)
            .contentShape(RoundedRectangle(cornerRadius: Radius.control))
        }
        .accessibilityLabel(accessibility)
        .accessibilityValue(label)
    }
}
