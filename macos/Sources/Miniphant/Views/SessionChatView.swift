import HubSession
import MphantFFI
import SwiftUI

/// A session's conversation as messages: what the hub reads from its
/// harness's transcript, in the bot chat's column, with a composer that
/// types into the session. While the session waits for the user, the step
/// it waits on comes last, with the end of its screen and the keys that
/// answer it.
struct SessionChatView: View {
    let model: AppModel
    let machine: HubSession
    let session: Session

    @ViewState private var draft = ""
    @ViewState private var actionError: String?
    @ViewState private var sending = false
    @ViewState private var atBottom = true
    /// Bumped when the keyboard is asked into this pane, for the composer.
    @ViewState private var composerFocusRequests = 0
    /// What the next turn was last set to from here, by its label.
    @ViewState private var chosenModel: String?
    @ViewState private var chosenEffort: String?

    var body: some View {
        let chat = machine.sessionChat(for: session.id)
        let blocked = session.state == .blocked
        // The step it waits on is shown in the card, not twice.
        let step = blocked ? chat.messages.last { $0.role == .action && !$0.done } : nil
        VStack(spacing: 0) {
            Conversation(
                model: model, machine: machine, chat: chat, bot: nil,
                // Most harnesses write a reply whole once it is done; until
                // then the session's status is what shows it is at it.
                busy: session.state == .working,
                empty: "Nothing was said in this session yet", waits: blocked,
                shownBelow: step?.seq, atBottom: $atBottom
            ) {
                if blocked {
                    BlockedStepCard(model: model, machine: machine, session: session, step: step)
                }
            }
            dock
        }
        .onAppear(perform: takeUnsent)
        // The machine follows the session again after every reconnect.
        .task { await machine.follow(session: session.id) }
        .onDisappear { machine.leave(session: session.id) }
        .onExitCommand(perform: stop)
        .onKeyboardRequest(model) { composerFocusRequests += 1 }
    }

    private var dock: some View {
        VStack(alignment: .leading, spacing: Space.x8) {
            Composer(
                text: $draft,
                placeholder: machine.control
                    ? "Message \(session.agent)" : "This device is paired read-only",
                isEnabled: machine.control, canStop: session.state == .working,
                focusRequests: composerFocusRequests, more: more, onSend: send, onStop: stop
            ) {
                if machine.control {
                    turnControls
                }
            }
            if let actionError {
                ErrorLine(message: actionError)
            } else if let note = model.unsent[ref]?.note {
                DetailText(note)
            }
        }
        .dock()
    }

    private var ref: SessionRef { SessionRef(machine: machine.id, session: session.id) }

    /// A first message the session did not take when it opened.
    private func takeUnsent() {
        if draft.isEmpty, let held = model.unsent[ref] { draft = held.text }
    }

    /// What `+` offers in a session: its harness's own commands, typed.
    private var more: [MenuEntry] {
        guard machine.control else { return [] }
        return [
            .item("Command") {
                if draft.isEmpty { draft = "/" }
                composerFocusRequests += 1
            }
        ]
    }

    /// The model and effort of the next turn, where the harness takes them
    /// as slash commands; what can only change in a new session is said in
    /// the model's menu. No permission switch: a harness in a terminal
    /// changes its mode only in ways the app cannot aim (docs/engines.md).
    private var turnControls: some View {
        let choices = turnChoices(harness: session.agent)
        return HStack(spacing: Space.x4) {
            ComposerMenu(title: chosenModel ?? "Model", label: "Model of the next turn") {
                var entries: [MenuEntry] = choices.models.map { choice in
                    .item(choice.label, on: chosenModel == choice.label) {
                        set(modelCommand(harness: session.agent, model: choice.value)) {
                            chosenModel = choice.label
                        }
                    }
                }
                if choices.models.isEmpty {
                    entries.append(.header("\(session.agent) picks its model in its terminal"))
                }
                entries += [
                    .separator,
                    .header("Provider and harness stay for this session"),
                    .item("New session…", enabled: !model.machinesForNewSession.isEmpty) {
                        model.newSession = true
                    },
                ]
                return entries
            }
            if !choices.efforts.isEmpty {
                ComposerMenu(title: chosenEffort ?? "Effort", label: "Effort of the next turn") {
                    choices.efforts.map { choice in
                        .item(choice.label, on: chosenEffort == choice.label) {
                            set(effortCommand(harness: session.agent, effort: choice.value)) {
                                chosenEffort = choice.label
                            }
                        }
                    }
                }
            }
        }
    }

    /// Sends the slash command that changes the next turn.
    private func set(_ command: String?, then done: @escaping () -> Void) {
        guard let command else { return }
        Task {
            do {
                try await machine.prompt(command, session: session.id)
                done()
                actionError = nil
            } catch {
                actionError = error.userMessage
            }
        }
    }

    private func send() {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard machine.control, !text.isEmpty, !sending else { return }
        sending = true
        atBottom = true
        Task {
            do {
                try await machine.prompt(text, session: session.id)
                if draft.trimmingCharacters(in: .whitespacesAndNewlines) == text { draft = "" }
                model.unsent[ref] = nil
                actionError = nil
            } catch {
                actionError = error.userMessage
            }
            sending = false
        }
    }

    /// Interrupts the agent the way its terminal does: with esc.
    private func stop() {
        guard machine.control, session.state == .working else { return }
        Task {
            do {
                try await machine.press(["esc"], session: session.id)
                actionError = nil
            } catch {
                actionError = error.userMessage
            }
        }
    }
}

/// The step a session waits on. Its choices are only on the session's
/// screen, so the card shows the end of the screen, refreshed while it
/// waits, and the keys that answer.
private struct BlockedStepCard: View {
    let model: AppModel
    let machine: HubSession
    let session: Session
    /// The step that has not finished; a question asked in the terminal
    /// itself may have none.
    let step: ChatMessage?

    @ViewState private var screen = ""
    @ViewState private var failure: String?
    @ViewState private var pressing = false

    private static let lines: UInt32 = 14

    var body: some View {
        Card {
            CardTitle(
                title: step?.text ?? "\(session.agent) is waiting for you",
                detail: "\(session.agent) asks before it goes on")
            if !screen.isEmpty {
                Well(text: screen)
            }
            HStack(spacing: Space.x6) {
                if !machine.control {
                    DetailText("This device is paired read-only")
                }
                Spacer(minLength: 0)
                ForEach(SessionKey.all) { key in
                    Button(key.label) { press(key) }
                        .buttonStyle(.pill(height: Size.smallButton))
                        .help("Press \(key.name) in the session")
                        .accessibilityLabel(key.name)
                }
            }
            .disabled(!machine.control || pressing || machine.state != .connected)
            if let failure {
                ErrorLine(message: failure)
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Waiting for you: \(step?.text ?? session.agent)")
        .task(id: machine.state == .connected) { await poll() }
    }

    private func poll() async {
        guard machine.state == .connected else { return }
        while !Task.isCancelled {
            do {
                let text = try await machine.read(session: session.id, lines: Self.lines)
                // Blank lines around the question say nothing.
                let trimmed = text.replacing(/\A\s*\n|\s+\z/, with: "")
                if trimmed != screen { screen = trimmed }
            } catch {
                failure = error.userMessage
            }
            try? await Task.sleep(for: .seconds(1))
        }
    }

    private func press(_ key: SessionKey) {
        pressing = true
        Task {
            do {
                try await machine.press([key.name], session: session.id)
                failure = nil
            } catch {
                failure = error.userMessage
            }
            pressing = false
        }
    }
}
