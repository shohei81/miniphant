import MphantFFI
import SwiftUI

/// Everything that waits for the user, across machines, as a column of
/// cards: approvals to give or deny, and sessions that need an answer.
struct InboxView: View {
    let model: AppModel

    var body: some View {
        let approvals = model.approvals
        let waiting = model.waiting
        VStack(spacing: 0) {
            PaneHeader(model: model, name: "Inbox")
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
                        .frame(maxWidth: Size.column)
                        .frame(maxWidth: .infinity)
                        .padding(.horizontal, Space.x24)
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

/// A session that waits for an answer: the end of its terminal, the way to
/// the session, and the keys that answer most questions.
private struct WaitingCard: View {
    let model: AppModel
    let entry: AppModel.WaitingSession

    @ViewState private var excerpt = ""
    @ViewState private var failure: String?
    @ViewState private var busy = false

    /// Read from the terminal, and how much of that the card shows.
    private static let linesRead: UInt32 = 40
    private static let linesShown = 12

    var body: some View {
        let machine = entry.machine
        let session = entry.session
        Card {
            CardTitle(
                title: session.name,
                detail: "\(session.agent) on \(machine.name) waits for an answer")
            if !excerpt.isEmpty {
                Well(text: excerpt, maxLines: Self.linesShown)
            }
            HStack(spacing: Space.x8) {
                Button("Open session") {
                    model.session = entry.ref
                    model.show(.sessions)
                }
                .buttonStyle(.pill(.plain))
                if !machine.control {
                    DetailText("This device is paired read-only")
                }
                Spacer(minLength: 0)
                ForEach(SessionKey.answers) { key in
                    Button(key.label) { press(key) }
                        .buttonStyle(.pill)
                        .help("Press \(key.name) in the session")
                        .accessibilityLabel(key.name)
                }
                .disabled(!machine.control || busy)
            }
            if let failure {
                ErrorLine(message: failure)
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("\(session.name) waits for an answer")
        // Reading restarts whenever the connection comes back.
        .task(id: machine.state == .connected) { await poll() }
    }

    private func poll() async {
        let machine = entry.machine
        guard machine.state == .connected else { return }
        while !Task.isCancelled {
            if let text = try? await machine.read(
                session: entry.session.id, lines: Self.linesRead)
            {
                // The question is at the end; blank lines after it say nothing.
                let lines = text.replacing(/\s+\z/, with: "").split(
                    separator: "\n", omittingEmptySubsequences: false)
                let end = lines.suffix(Self.linesShown).joined(separator: "\n")
                if end != excerpt { excerpt = end }
            }
            try? await Task.sleep(for: .seconds(2))
        }
    }

    private func press(_ key: SessionKey) {
        guard !busy else { return }
        busy = true
        Task {
            do {
                try await entry.machine.press([key.name], session: entry.session.id)
                failure = nil
            } catch {
                failure = error.userMessage
            }
            busy = false
        }
    }
}
