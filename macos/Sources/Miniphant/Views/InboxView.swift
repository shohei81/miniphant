import HubSession
import MphantFFI
import SessionRules
import SwiftUI

/// Everything that waits for the user, across machines, as a column of
/// cards: approvals to give or deny, and sessions that need an answer.
struct InboxView: View {
    let model: AppModel

    var body: some View {
        let approvals = model.approvals
        let waiting = model.waiting
        VStack(spacing: 0) {
            PaneHeader(name: "Inbox")
            if approvals.isEmpty, waiting.isEmpty {
                EmptyNote("Nothing waits for you")
            } else {
                ScrollViewReader { proxy in
                    ScrollView {
                        VStack(spacing: Space.x12) {
                            ForEach(Array(approvals.enumerated()), id: \.element.id) {
                                index, pending in
                                ApprovalCard(
                                    model: model, pending: pending, primary: index == 0,
                                    opensChat: true
                                )
                                .id(InboxItem.approval(pending.ref))
                            }
                            ForEach(waiting) { entry in
                                WaitingCard(model: model, entry: entry)
                                    .id(InboxItem.session(entry.ref))
                            }
                        }
                        .readingColumn()
                        .padding(.bottom, Space.x14)
                        .overlayScrollers()
                    }
                    // Nothing of the cards shows through the header above them.
                    .clipped()
                    // The list beside the pane points at a card.
                    .onChange(of: model.inboxFocus) { _, item in
                        if let item { proxy.scrollTo(item, anchor: .top) }
                    }
                    .onAppear {
                        if let item = model.inboxFocus { proxy.scrollTo(item, anchor: .top) }
                    }
                }
            }
        }
    }
}

/// A session that waits for an answer: on which machine, what it asks
/// and the answers its screen offers, read again on the hub before a key
/// is pressed, and the way to its changes or its terminal.
private struct WaitingCard: View {
    let model: AppModel
    let entry: AppModel.WaitingSession

    @ViewState private var question: Question?
    /// Why the last answer was not pressed.
    @ViewState private var note: String?
    @ViewState private var failure: String?
    @ViewState private var busy = false

    private struct Answer: Identifiable {
        let key: String
        let title: String
        let help: String
        var id: String { key }
    }

    var body: some View {
        let machine = entry.machine
        let session = entry.session
        Card {
            CardTitle(
                title: session.name,
                detail: "\(session.agent) on \(machine.name) waits for an answer")
            if let question {
                Well(text: Self.shown(question))
            }
            HStack(spacing: Space.x8) {
                Button(opensDiff ? "Open diff" : "Open terminal", action: open)
                    .buttonStyle(.pill(.plain))
                if !machine.control {
                    DetailText("This device is paired read-only")
                }
                Spacer(minLength: 0)
                ForEach(answers) { answer in
                    Button(answer.title) { press(answer.key) }
                        .buttonStyle(.pill)
                        .help(answer.help)
                        .accessibilityLabel(answer.help)
                }
                // Keys go only to a question read on the hub.
                .disabled(!machine.control || busy || question == nil)
            }
            if let failure {
                ErrorLine(message: failure)
            } else if let note {
                DetailText(note)
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("\(session.name) waits for an answer")
        // Reading restarts whenever the connection comes back.
        .task(id: machine.state == .connected) { await poll() }
    }

    /// The question, then its choices a line each, as the screen words them.
    private static func shown(_ question: Question) -> String {
        let choices = question.choices.map { "\($0.key). \($0.label)" }
        return ([question.text] + (choices.isEmpty ? [] : [""] + choices))
            .joined(separator: "\n")
    }

    /// A key for each choice, then Esc; Enter as well where the screen
    /// offers no choices to tell apart.
    private var answers: [Answer] {
        let choices = question?.choices ?? []
        let keys =
            choices.isEmpty
            ? [Answer(key: "enter", title: "Enter", help: "Press Enter in the session")]
            : choices.map { Answer(key: $0.key, title: $0.key, help: $0.label) }
        return keys + [Answer(key: "esc", title: "Esc", help: "Press Esc in the session")]
    }

    /// The diff where the session works in a repository, else its terminal.
    private var opensDiff: Bool {
        entry.session.repo != nil && entry.machine.showsFiles
    }

    private func open() {
        let ref = entry.ref
        model.session = ref
        if opensDiff {
            model.updatePane(of: ref) {
                $0.open = true
                $0.tab = .diff
            }
        } else if entry.session.chat {
            // Without a conversation the session shows its terminal itself.
            model.updatePane(of: ref) {
                $0.open = true
                $0.tab = .terminal
            }
        }
        model.show(.sessions)
    }

    private func poll() async {
        let machine = entry.machine
        guard machine.state == .connected else { return }
        while !Task.isCancelled {
            do {
                let now = try await machine.question(session: entry.session.id)
                if now != question { question = now }
                failure = nil
            } catch {
                failure = error.userMessage
            }
            try? await Task.sleep(for: .seconds(2))
        }
    }

    private func press(_ key: String) {
        guard !busy, let question else { return }
        busy = true
        Task {
            do {
                switch try await entry.machine.answer(
                    session: entry.session.id, seen: question.seen, keys: [key])
                {
                case .pressed:
                    note = nil
                case .changed(let now):
                    self.question = now
                    note =
                        now == nil
                        ? "It no longer asks that; nothing was pressed"
                        : "It asks something else now; nothing was pressed"
                }
                failure = nil
            } catch {
                failure = error.userMessage
            }
            busy = false
        }
    }
}
