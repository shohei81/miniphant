import MphantFFI
import SwiftUI

/// A bot's conversation: what was said, what the bot did, what waits for the
/// user's decision, and a field to say more.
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

    private static let bottom = "bottom"

    private var ref: BotRef { BotRef(machine: machine.id, bot: bot.name) }

    var body: some View {
        let chat = machine.chat(for: bot.name)
        let approvals = machine.approvals.filter { $0.bot == bot.name }
        VStack(spacing: 0) {
            messageList(chat)
            if let call = model.call, call.ref == ref {
                // On a call the panel takes the place of everything typed.
                Divider()
                CallPanel(model: model, call: call, bot: bot)
            } else {
                if !approvals.isEmpty {
                    Divider()
                    VStack(spacing: 8) {
                        ForEach(approvals, id: \.id) { approval in
                            ApprovalCard(
                                model: model,
                                pending: AppModel.PendingApproval(
                                    machine: machine, approval: approval))
                        }
                    }
                    .padding(12)
                }
                if bot.busy {
                    Divider()
                    workingBar
                }
                Divider()
                composer
            }
        }
        // Again whenever the bot behind this view changes; reconnects reload
        // through the machine.
        .task(id: ref) { await machine.loadHistory(for: bot.name) }
    }

    private func messageList(_ chat: ChatLog) -> some View {
        ScrollViewReader { proxy in
            ScrollView {
                VStack(spacing: 0) {
                    if let failure = chat.failure {
                        Label(failure, systemImage: "exclamationmark.triangle")
                            .font(.callout)
                            .foregroundStyle(.secondary)
                            .padding(.top, 12)
                    }
                    if chat.loaded, chat.messages.isEmpty {
                        Text("Say something to \(bot.title).")
                            .foregroundStyle(.secondary)
                            .padding(.top, 40)
                    }
                    LazyVStack(alignment: .leading, spacing: 12) {
                        ForEach(chat.messages, id: \.seq) { message in
                            MessageView(message: message)
                        }
                    }
                    .padding(16)
                    Color.clear
                        .frame(height: 1)
                        .id(Self.bottom)
                        .onGeometryChange(for: Position.self) { marker in
                            // Within a line or two of the end counts as at the end.
                            let viewport = marker.bounds(of: .scrollView)?.height ?? 0
                            return Position(
                                atBottom: marker.frame(in: .scrollView).maxY <= viewport + 40,
                                viewport: viewport)
                        } action: { position in
                            let resized = position.viewport != viewport
                            viewport = position.viewport
                            if atBottom, !position.atBottom, resized {
                                // What sits below the list grew over its end;
                                // nobody scrolled away.
                                proxy.scrollTo(Self.bottom, anchor: .bottom)
                            } else {
                                atBottom = position.atBottom
                            }
                        }
                }
                .frame(maxWidth: .infinity)
            }
            .background(Color(nsColor: .textBackgroundColor))
            .onChange(of: Progress(chat)) {
                if atBottom { proxy.scrollTo(Self.bottom, anchor: .bottom) }
            }
            .onChange(of: chat.loaded) {
                proxy.scrollTo(Self.bottom, anchor: .bottom)
            }
            .onAppear {
                proxy.scrollTo(Self.bottom, anchor: .bottom)
            }
        }
    }

    /// Where the end of the conversation is, in a list of this height.
    private struct Position: Equatable {
        let atBottom: Bool
        let viewport: CGFloat
    }

    /// What grows as a conversation moves on; a change means "follow it".
    private struct Progress: Equatable {
        let count: Int
        let lastLength: Int

        @MainActor
        init(_ chat: ChatLog) {
            count = chat.messages.count
            lastLength = chat.messages.last?.text.utf8.count ?? 0
        }
    }

    private var workingBar: some View {
        HStack(spacing: 8) {
            ProgressView()
                .controlSize(.small)
            Text("\(bot.title) is working…")
                .font(.callout)
                .foregroundStyle(.secondary)
            Spacer()
            Button("Stop") { model.stopBot(ref) }
                .controlSize(.small)
                .disabled(!machine.control)
                .help("Interrupt what the bot is doing")
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 6)
        .background(.bar)
    }

    private var composer: some View {
        VStack(alignment: .leading, spacing: 8) {
            if !machine.control {
                ReadOnlyLine()
            }
            if let sendError {
                Label(sendError, systemImage: "exclamationmark.octagon.fill")
                    .font(.callout)
                    .foregroundStyle(.red)
                    .textSelection(.enabled)
            }
            HStack(alignment: .bottom, spacing: 8) {
                ComposerField(
                    text: $draft, isEnabled: machine.control,
                    focusRequests: model.promptFocusRequests, onSend: send
                )
                .overlay(alignment: .topLeading) {
                    if draft.isEmpty {
                        Text("Message \(bot.title)")
                            .foregroundStyle(.tertiary)
                            .padding(.leading, 9)
                            .padding(.top, 6)
                            .allowsHitTesting(false)
                    }
                }
                .background(
                    Color(nsColor: .textBackgroundColor), in: RoundedRectangle(cornerRadius: 6)
                )
                .overlay(RoundedRectangle(cornerRadius: 6).stroke(.separator))
                Button {
                    model.startCall(ref)
                } label: {
                    Label("Call", systemImage: "phone")
                }
                .labelStyle(.iconOnly)
                .disabled(!machine.control)
                .help(
                    machine.control
                        ? "Talk with \(bot.title)" : "This device is paired read-only and cannot call")
                Button("Send", action: send)
                    .disabled(
                        !machine.control
                            || draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
        }
        .padding(12)
        .background(.bar)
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
}

/// One entry of a conversation, drawn by who it is from.
private struct MessageView: View {
    let message: ChatMessage

    var body: some View {
        content
            .help(
                Date(timeIntervalSince1970: TimeInterval(message.at))
                    .formatted(date: .abbreviated, time: .shortened))
    }

    @ViewBuilder
    private var content: some View {
        switch message.role {
        case .user:
            bubble(tint: Color.accentColor.opacity(0.18))
        case .routine:
            VStack(alignment: .trailing, spacing: 3) {
                Label("From a routine", systemImage: "calendar.badge.clock")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                bubble(tint: Color.secondary.opacity(0.15))
            }
            .frame(maxWidth: .infinity, alignment: .trailing)
        case .bot:
            VStack(alignment: .leading, spacing: 6) {
                MarkdownView(source: message.text)
                if !message.done {
                    ProgressView()
                        .controlSize(.small)
                        .accessibilityLabel("Still writing")
                }
            }
            .frame(maxWidth: 680, alignment: .leading)
        case .action:
            ActionLine(message: message)
        case .problem:
            Label(message.text, systemImage: "exclamationmark.octagon.fill")
                .foregroundStyle(.red)
                .textSelection(.enabled)
                .padding(10)
                .frame(maxWidth: 680, alignment: .leading)
                .background(.red.opacity(0.08), in: RoundedRectangle(cornerRadius: 8))
        }
    }

    private func bubble(tint: Color) -> some View {
        Text(message.text)
            .textSelection(.enabled)
            .padding(.horizontal, 12)
            .padding(.vertical, 7)
            .background(tint, in: RoundedRectangle(cornerRadius: 12))
            .frame(maxWidth: 520, alignment: .trailing)
            .frame(maxWidth: .infinity, alignment: .trailing)
    }
}

/// Something the bot did, on one line: running, done, or failed.
private struct ActionLine: View {
    let message: ChatMessage

    private var failed: Bool { message.failed }

    var body: some View {
        HStack(spacing: 6) {
            Group {
                if !message.done {
                    ProgressView()
                        .controlSize(.mini)
                } else if failed {
                    Image(systemName: "xmark.circle.fill")
                        .foregroundStyle(.red)
                } else {
                    Image(systemName: "checkmark.circle")
                        .foregroundStyle(.secondary)
                }
            }
            .frame(width: 16)
            Text(message.text)
                .font(.system(.callout, design: .monospaced))
                .foregroundStyle(failed ? .red : .secondary)
                .lineLimit(1)
                .truncationMode(.tail)
                .help(message.text)
        }
        .accessibilityElement(children: .combine)
        .accessibilityValue(!message.done ? "Running" : failed ? "Failed" : "Done")
    }
}

/// Something that waits for the user's decision, with exactly what would be
/// done and the two answers.
struct ApprovalCard: View {
    let model: AppModel
    let pending: AppModel.PendingApproval

    var body: some View {
        let machine = pending.machine
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 6) {
                Image(systemName: "hand.raised.fill")
                    .foregroundStyle(.orange)
                Text("\(pending.asker) asks to")
                    .foregroundStyle(.secondary)
                Spacer()
                Text(machine.name)
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            Text(pending.approval.title)
                .font(.system(.body, design: .monospaced).weight(.medium))
                .textSelection(.enabled)
            if !pending.approval.detail.isEmpty {
                ScrollView([.vertical, .horizontal]) {
                    Text(pending.approval.detail)
                        .font(.system(.callout, design: .monospaced))
                        .textSelection(.enabled)
                        .fixedSize()
                        .padding(8)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .frame(maxHeight: 120)
                .fixedSize(horizontal: false, vertical: true)
                .background(.quaternary.opacity(0.5), in: RoundedRectangle(cornerRadius: 6))
            }
            HStack {
                if !machine.control {
                    ReadOnlyLine()
                }
                Spacer()
                Group {
                    Button("Deny") { model.decide(pending.ref, allow: false) }
                    Button("Allow") { model.decide(pending.ref, allow: true) }
                        .buttonStyle(.borderedProminent)
                }
                .disabled(!machine.control || model.deciding.contains(pending.ref))
            }
        }
        .padding(12)
        .background(.orange.opacity(0.08), in: RoundedRectangle(cornerRadius: 8))
        .overlay(RoundedRectangle(cornerRadius: 8).stroke(.orange.opacity(0.35)))
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Approval: \(pending.approval.title)")
    }
}
