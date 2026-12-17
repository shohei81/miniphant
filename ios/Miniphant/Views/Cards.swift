import BotRules
import HubSession
import MphantFFI
import SwiftUI

/// Something that waits for the user's decision: what would be done, who
/// asks, the exact input, and Deny / Allow in equal halves.
struct ApprovalCard: View {
    let machine: HubSession
    let approval: Approval
    @ViewState private var busy = false
    @ViewState private var failure: String?

    var body: some View {
        Card {
            CardTitle(title: approval.title, detail: asking)
            if let picture = approval.picture { ApprovalPictureView(picture: picture) }
            if !approval.detail.isEmpty { Well(text: approval.detail) }
            if machine.control {
                HStack(spacing: Space.x8) {
                    Button("Deny") { decide(false) }.buttonStyle(.pill(.standard, fullWidth: true))
                    Button("Allow") { decide(true) }.buttonStyle(.pill(.primary, fullWidth: true))
                }
                .disabled(busy || machine.state != .connected)
            } else {
                Text("This phone is paired read-only").font(.caption13)
                    .foregroundStyle(Theme.secondary)
            }
            if let failure { ErrorLine(text: failure) }
        }
        .accessibilityElement(children: .contain)
    }

    private var asking: String {
        let who = "\(machine.asker(of: approval)) asks before it does this"
        return approval.destination.map { "\(who) · \($0)" } ?? "\(who) · \(machine.name)"
    }

    private func decide(_ allow: Bool) {
        busy = true
        Task {
            do {
                try await machine.decide(approval.id, allow: allow)
                failure = nil
            } catch {
                failure = error.userMessage
            }
            busy = false
        }
    }
}

/// What an approval would act on, with that marked in it; nothing when the
/// JPEG cannot be read.
struct ApprovalPictureView: View {
    let picture: ApprovalPicture

    var body: some View {
        if let image = approvalImage(jpeg: picture.jpeg) {
            Image(decorative: image, scale: 1)
                .resizable()
                .aspectRatio(
                    CGSize(width: max(image.width, 1), height: max(image.height, 1)),
                    contentMode: .fit
                )
                .frame(maxHeight: 360)
                .clipShape(RoundedRectangle(cornerRadius: Radius.control))
                .overlay(
                    RoundedRectangle(cornerRadius: Radius.control)
                        .stroke(Theme.line, lineWidth: Size.hairline)
                )
                .frame(maxWidth: .infinity)
                .accessibilityElement()
                .accessibilityLabel("Picture of what it would act on, marked")
        }
    }
}

/// A session that waits for an answer: what it asks and the answers its
/// screen offers, read again on the hub before a key is pressed.
struct QuestionCard: View {
    let machine: HubSession
    let session: Session
    /// Leads to the session, from the inbox.
    var onOpen: (() -> Void)?
    @ViewState private var question: Question?
    @ViewState private var note: String?
    @ViewState private var failure: String?
    @ViewState private var busy = false

    private struct Answer: Identifiable {
        let key: String
        let title: String
        var id: String { key }
    }

    var body: some View {
        Card {
            CardTitle(
                title: session.name,
                detail: "\(session.agent) on \(machine.name) waits for an answer")
            if let question { Well(text: Self.shown(question)) }
            if machine.control {
                // Equal shares of the width, as many as the screen offers.
                HStack(spacing: Space.x8) {
                    ForEach(answers) { answer in
                        Button(answer.title) { press(answer.key) }
                            .buttonStyle(.pill(.standard, fullWidth: true))
                    }
                }
                // Keys go only to a question read on the hub.
                .disabled(busy || question == nil)
            } else {
                Text("This phone is paired read-only").font(.caption13)
                    .foregroundStyle(Theme.secondary)
            }
            if let onOpen {
                Button("Open session", action: onOpen).buttonStyle(.pill(.plain))
            }
            if let failure {
                ErrorLine(text: failure)
            } else if let note {
                Text(note).font(.caption13).foregroundStyle(Theme.secondary)
            }
        }
        // Reading restarts whenever the connection comes back.
        .task(id: machine.state == .connected) { await poll() }
    }

    private static func shown(_ question: Question) -> String {
        let choices = question.choices.map { "\($0.key). \($0.label)" }
        return ([question.text] + (choices.isEmpty ? [] : [""] + choices))
            .joined(separator: "\n")
    }

    /// A key for each choice, then Esc; Enter where the screen offers no
    /// choices to tell apart.
    private var answers: [Answer] {
        let choices = question?.choices ?? []
        let keys =
            choices.isEmpty
            ? [Answer(key: "enter", title: "Enter")]
            : choices.map { Answer(key: $0.key, title: $0.key) }
        return keys + [Answer(key: "esc", title: "Esc")]
    }

    private func poll() async {
        guard machine.state == .connected else { return }
        while !Task.isCancelled {
            do {
                let now = try await machine.question(session: session.id)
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
                switch try await machine.answer(
                    session: session.id, seen: question.seen, keys: [key])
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
