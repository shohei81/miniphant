import HubSession
import MphantFFI
import SwiftUI

/// A bot's conversation: folded steps, its approvals under the newest
/// message, and the two-row composer with its permission switch.
struct BotScreen: View {
    let model: AppModel
    let machine: HubSession
    let bot: Bot
    @ViewState private var draft = ""
    @ViewState private var failure: String?
    @ViewState private var confirmsNewChat = false
    @ViewState private var showsSkills = false

    private var ref: BotRef { BotRef(machine: machine.id, bot: bot.name) }

    var body: some View {
        let chat = machine.chat(for: bot.name)
        VStack(spacing: 0) {
            ChatColumn(
                chat: chat, running: bot.busy, empty: "Nothing said yet",
                retry: { problem in run { try await machine.retry(problem, bot: bot.name) } },
                detail: { problem in try await machine.problemDetail(problem, bot: bot.name) }
            ) {
                ForEach(machine.approvals.filter { $0.bot == bot.name }, id: \.id) { approval in
                    ApprovalCard(machine: machine, approval: approval)
                }
            }
            if let failure { ErrorLine(text: failure).padding(.horizontal, Space.x16) }
            Composer(
                placeholder: "Message \(bot.title)", text: $draft, running: bot.busy,
                enabled: machine.control && machine.state == .connected,
                onSend: send,
                onStop: { run { try await machine.stop(bot.name) } }
            ) {
                if !bot.modes.isEmpty {
                    ComposerMenu(
                        label: bot.modes.first { $0.id == bot.mode }?.name ?? bot.modes[0].name,
                        accessibility: "Permission mode"
                    ) {
                        ForEach(bot.modes, id: \.id) { mode in
                            Button(mode.name) {
                                run { try await machine.setMode(mode.id, of: bot.name) }
                            }
                        }
                    }
                }
            }
        }
        .task(id: machine.state == .connected) { await machine.loadHistory(for: bot.name) }
        // The end of the conversation on screen is seen here.
        .onChange(of: chat.messages.last?.seq) { model.chatSeen(ref) }
        .onAppear { model.chatSeen(ref) }
        .toolbar {
            ToolbarItem(placement: .principal) {
                TwoLineTitle(name: bot.title, detail: detail)
            }
            ToolbarItem(placement: .topBarTrailing) {
                Menu {
                    Button("New chat") { confirmsNewChat = true }
                        .disabled(!machine.control)
                    if machine.choosesSkills {
                        Button("Skills") { showsSkills = true }
                    }
                } label: {
                    Image(systemName: "ellipsis")
                }
                .accessibilityLabel("More")
            }
        }
        .sheet(isPresented: $showsSkills) {
            SkillsScreen(machine: machine, botName: bot.name)
        }
        .confirmationDialog(
            "Start a new chat with \(bot.title)?", isPresented: $confirmsNewChat,
            titleVisibility: .visible
        ) {
            Button("New chat", role: .destructive) {
                run { try await machine.newChat(with: bot.name) }
            }
        } message: {
            Text("The conversation so far is cleared on every device.")
        }
    }

    /// `engine · model · machine`.
    private var detail: String {
        ([bot.engine] + (bot.model.map { [$0] } ?? []) + [machine.name]).joined(separator: " · ")
    }

    private func send() {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return }
        draft = ""
        Task {
            do {
                try await machine.say(text, to: bot.name)
                failure = nil
            } catch {
                draft = text
                failure = error.userMessage
            }
        }
    }

    private func run(_ action: @escaping () async throws -> Void) {
        Task {
            do {
                try await action()
                failure = nil
            } catch {
                failure = error.userMessage
            }
        }
    }
}
