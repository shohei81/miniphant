import MphantFFI
import SwiftUI

/// A session: its conversation where the hub follows one, else its terminal
/// as text, and in both a way to answer what it asks. The pane icon in the
/// top bar pushes the right pane's screen.
struct SessionScreen: View {
    let model: AppModel
    let machine: MachineConnection
    let session: Session
    @ViewState private var draft = ""
    @ViewState private var failure: String?

    var body: some View {
        VStack(spacing: 0) {
            if session.chat {
                ChatColumn(
                    chat: machine.sessionChat(for: session.id),
                    running: session.state == .working,
                    empty: "Nothing said in this session yet"
                ) {
                    waiting
                }
                .task(id: machine.state == .connected) { await machine.follow(session: session.id) }
                .onDisappear { machine.leave(session: session.id) }
            } else {
                TerminalText(machine: machine, session: session)
                waiting.padding(.horizontal, Space.x16)
                KeyRow(machine: machine, session: session)
            }
            if let failure { ErrorLine(text: failure).padding(.horizontal, Space.x16) }
            Composer(
                placeholder: "Message \(session.agent)", text: $draft,
                running: session.state == .working,
                enabled: machine.control && machine.state == .connected,
                onSend: send,
                onStop: { press(["esc"]) }
            ) {
                TurnControls(machine: machine, session: session, failure: $failure)
            }
        }
        .toolbar {
            ToolbarItem(placement: .principal) {
                TwoLineTitle(name: session.name, detail: session.headerDetail(machine: machine.name))
            }
            if machine.showsFiles || session.chat {
                ToolbarItem(placement: .topBarTrailing) {
                    NavigationLink(value: Screen.pane(SessionRef(machine: machine.id, session: session.id))) {
                        Image(systemName: "sidebar.right")
                    }
                    .accessibilityLabel("Terminal, files and changes")
                }
            }
        }
    }

    /// The question the session waits on, while it does.
    @ViewBuilder
    private var waiting: some View {
        if session.state == .blocked {
            QuestionCard(machine: machine, session: session)
        }
    }

    /// Submits the field to the agent; the text stays when it did not go.
    private func send() {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return }
        if session.state == .blocked {
            failure = "It is asking something first. Answer it, then send."
            return
        }
        draft = ""
        Task {
            do {
                try await machine.prompt(text, session: session.id)
                failure = nil
            } catch {
                draft = text
                failure = error.userMessage
            }
        }
    }

    private func press(_ keys: [String]) {
        Task {
            do {
                try await machine.press(keys, session: session.id)
                failure = nil
            } catch {
                failure = error.userMessage
            }
        }
    }
}

/// Model and Effort for the session's next turn, where its harness lets the
/// app set them: each sends the harness's own command as a prompt.
private struct TurnControls: View {
    let machine: MachineConnection
    let session: Session
    @Binding var failure: String?

    var body: some View {
        let choices = turnChoices(harness: session.agent)
        if !choices.models.isEmpty {
            ComposerMenu(label: "Model", accessibility: "Model") {
                ForEach(choices.models, id: \.value) { choice in
                    Button(choice.label) {
                        send(modelCommand(harness: session.agent, model: choice.value))
                    }
                }
            }
        }
        if !choices.efforts.isEmpty {
            ComposerMenu(label: "Effort", accessibility: "Effort") {
                ForEach(choices.efforts, id: \.value) { choice in
                    Button(choice.label) {
                        send(effortCommand(harness: session.agent, effort: choice.value))
                    }
                }
            }
        }
    }

    private func send(_ command: String?) {
        guard let command else { return }
        Task {
            do {
                try await machine.prompt(command, session: session.id)
                failure = nil
            } catch {
                failure = error.userMessage
            }
        }
    }
}

/// The end of the session's terminal as text, read again every second and a
/// half while it is on screen. The terminal keeps its own colours on the
/// machine; here it is monospace text on the background.
struct TerminalText: View {
    let machine: MachineConnection
    let session: Session
    var lines: UInt32 = 200
    @ViewState private var text = ""
    @ViewState private var failure: String?

    var body: some View {
        ScrollView([.vertical, .horizontal]) {
            Text(text.isEmpty ? " " : text)
                .font(.code)
                .foregroundStyle(Theme.ink)
                .textSelection(.enabled)
                .fixedSize()
                .padding(Space.x12)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .defaultScrollAnchor(.bottomLeading)
        .overlay(alignment: .top) {
            if let failure { ErrorLine(text: failure).padding(Space.x12).background(Theme.background) }
        }
        .task(id: machine.state == .connected) { await poll() }
        .accessibilityLabel("Terminal")
    }

    private func poll() async {
        guard machine.state == .connected else { return }
        while !Task.isCancelled {
            do {
                let now = try await machine.read(session: session.id, lines: lines)
                let trimmed = String(now.reversed().drop(while: \.isWhitespace).reversed())
                if trimmed != text { text = trimmed }
                failure = nil
            } catch {
                failure = error.userMessage
            }
            try? await Task.sleep(for: .milliseconds(1500))
        }
    }
}

/// The keys a terminal on a phone keyboard lacks.
struct KeyRow: View {
    let machine: MachineConnection
    let session: Session
    private static let keys: [(key: String, cap: String, spoken: String)] = [
        ("enter", "Enter", "Enter"), ("esc", "Esc", "Escape"), ("tab", "Tab", "Tab"),
        ("up", "↑", "Up arrow"), ("down", "↓", "Down arrow"), ("1", "1", "1"), ("2", "2", "2"),
        ("3", "3", "3"), ("y", "y", "y"), ("n", "n", "n"),
    ]

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: Space.x8) {
                ForEach(Self.keys, id: \.key) { key in
                    Button(key.cap) {
                        Task { try? await machine.press([key.key], session: session.id) }
                    }
                    .buttonStyle(.pill)
                    .accessibilityLabel(key.spoken)
                }
            }
            .padding(.horizontal, Space.x16)
            .padding(.vertical, Space.x8)
        }
        .disabled(!machine.control || machine.state != .connected)
    }
}
