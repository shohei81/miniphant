import HubSession
import MphantFFI
import SessionRules
import SwiftUI

/// Everything that waits for the user, across machines, as a column of
/// cards: approvals to give or deny, and sessions that need an answer.
struct InboxView: View {
    @Environment(\.appLanguage) private var lang
    let model: AppModel

    var body: some View {
        let approvals = model.approvals
        let waiting = model.waiting
        VStack(spacing: 0) {
            PaneHeader(name: lang.localized("Notifications")) {
                IconButton(symbol: "xmark", label: lang.localized("Close")) { model.closeInbox() }
            }
            if approvals.isEmpty, waiting.isEmpty {
                EmptyNote(lang.localized("Nothing waits for you"))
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
        .onExitCommand { model.closeInbox() }
    }
}

/// A session that waits for an answer: on which machine, what it asks
/// and the answers its screen offers, read again on the hub before a key
/// is pressed, and the way to its changes or its terminal.
private struct WaitingCard: View {
    @Environment(\.appLanguage) private var lang
    let model: AppModel
    let entry: AppModel.WaitingSession

    var body: some View {
        let machine = entry.machine
        let session = entry.session
        InteractiveQuestionView(
            machine: machine, session: session, title: session.name,
            detail: lang.t(
                "\(session.agent) on \(machine.name) waits for an answer",
                "\(machine.name) の \(session.agent) が応答を待っています"),
            pollInterval: .seconds(2)
        ) {
            Button(
                opensDiff ? lang.localized("Open diff") : lang.localized("Open terminal"),
                action: open
            )
            .buttonStyle(.pill(.plain))
        }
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
}
