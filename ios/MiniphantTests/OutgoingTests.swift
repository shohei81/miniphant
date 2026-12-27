import Foundation
import HubSession
import MphantFFI
import Testing

@testable import Miniphant

@MainActor
struct OutgoingTests {
    private func draft(sending texts: String...) -> Draft {
        let draft = Draft()
        for (key, text) in texts.enumerated() {
            draft.text = text
            draft.sent(as: UInt64(key))
        }
        return draft
    }

    private func prompt(_ key: UInt64, _ text: String, sent: Bool) -> WaitingPrompt {
        WaitingPrompt(key: key, text: text, sent: sent)
    }

    private func said(_ seq: UInt64, _ text: String) -> ChatMessage {
        ChatMessage(
            seq: seq, at: 0, role: .user, text: text, done: true, failed: false, step: nil)
    }

    private func missing(
        _ draft: Draft, in messages: [ChatMessage], working: Bool = false, after: TimeInterval = 0
    ) -> [String] {
        Outgoing.missing(
            draft.outgoing, in: messages, working: working, now: .now.addingTimeInterval(after)
        ).map(\.text)
    }

    @Test func whatComesBackStandsAboveWhatWasWrittenSince() {
        let draft = draft(sending: "one", "two", "three")
        draft.text = "four"
        draft.putBack([1, 2], why: .late)
        #expect(draft.text == "two\n\nthree\n\nfour")
        #expect(draft.problem != nil)
        #expect(draft.outgoing.map(\.text) == ["one"])

        // Taken back by the user, it needs no reason.
        let other = self.draft(sending: "one")
        other.putBack([0])
        #expect(other.text == "one" && other.problem == nil)
    }

    @Test func aFileComesBackWithItsMessage() async {
        let draft = Draft()
        let file = PickedFile(name: "a.txt", data: Data("a".utf8), picture: nil)
        draft.attach(file, to: UUID()) { name, _ in "/u/\(name)" }
        while !draft.isReady { await Task.yield() }
        draft.text = "look"
        draft.sent(as: 0)
        #expect(draft.attachments.isEmpty && !draft.isReady)
        #expect(draft.kept.waiting == ["/u/a.txt\nlook"])
        draft.putBack([0])
        #expect(draft.text == "look" && draft.paths == ["/u/a.txt"])
    }

    @Test func whatWaitsIsInTheComposerAfterTheEndOfTheApp() throws {
        let name = "OutgoingTests"
        let defaults = try #require(UserDefaults(suiteName: name))
        // One that did not come to its end may have left something.
        defaults.removePersistentDomain(forName: name)
        defer { defaults.removePersistentDomain(forName: name) }
        let ref = SessionRef(machine: UUID(), session: "3")
        func again(_ draft: Draft) throws -> Draft {
            Preferences(defaults).drafts = [ref: draft.kept]
            return Draft(try #require(Preferences(defaults).drafts[ref]))
        }

        let draft = draft(sending: "one", "two")
        draft.text = "three"
        draft.hear([prompt(0, "one", sent: false), prompt(1, "two", sent: false)], after: 0)
        var kept = try again(draft)
        #expect(kept.text == "one\n\ntwo\n\nthree" && kept.problem == nil)

        // On its way when the app ended, it may have arrived.
        draft.hear([prompt(0, "one", sent: true), prompt(1, "two", sent: false)], after: 0)
        kept = try again(draft)
        #expect(kept.text == "one\n\ntwo\n\nthree" && kept.problem != nil)

        // Answered, it is no draft any more.
        draft.hear([prompt(1, "two", sent: true)], after: 0)
        draft.hear([], after: 0)
        kept = try again(draft)
        #expect(kept.text == "three" && kept.problem == nil)
    }

    @Test func onlyWhatCameBackByItselfOutlivesItsSession() {
        let taken = draft(sending: "one")
        taken.putBack([0])
        #expect(!taken.isHomeless)

        let draft = draft(sending: "two")
        draft.putBack([0], why: .refused(reason: "gone"))
        // Also after the user has read why.
        draft.problem = nil
        #expect(draft.isHomeless && Draft(draft.kept).isHomeless)
        let other = Draft()
        other.text = "three"
        let machine = UUID()
        other.takeOver(draft, from: machine, to: machine) { _, _ in "" }
        #expect(other.text == "two\n\nthree")
        // Emptied, there is nothing to save.
        draft.text = ""
        #expect(!draft.isHomeless)
    }

    @Test func aMessageIsShownUntilTheConversationHasIt() {
        let draft = draft(sending: "one")
        draft.hear([prompt(0, "one", sent: true)], after: 6)
        draft.hear([], after: 6)
        draft.text = "two"
        draft.sent(as: 1)
        draft.hear([prompt(1, "two", sent: true)], after: 6)
        #expect(missing(draft, in: [said(6, "old")]) == ["one", "two"])
        #expect(missing(draft, in: [said(6, "old"), said(7, "one")]) == ["two"])

        draft.hear([], after: 7)
        draft.settle(in: [said(7, "one")], working: true)
        #expect(missing(draft, in: [said(7, "one")]) == ["two"])
        draft.settle(in: [said(7, "one"), said(9, "two")], working: true)
        #expect(draft.outgoing.isEmpty)
    }

    @Test func aMessageThatWaitedIsShownUntilItsAnswer() {
        let draft = draft(sending: "one")
        draft.hear([prompt(0, "one", sent: false)], after: 5)
        // Another device's message is not this one, which has not gone out.
        #expect(missing(draft, in: [said(5, "old"), said(6, "other")]) == ["one"])
        draft.hear([prompt(0, "one", sent: true)], after: 6)
        #expect(missing(draft, in: [said(1, "other")]) == ["one"])
        draft.hear([], after: 6)
        #expect(missing(draft, in: [said(1, "other")], working: true).isEmpty)
        draft.settle(in: [], working: true)
        #expect(draft.outgoing.isEmpty)
    }

    @Test func whatTheConversationNeverGetsGoesOnceTheAgentRests() {
        let draft = draft(sending: "one", "/clear")
        draft.hear([prompt(0, "one", sent: true)], after: 0)
        draft.hear([prompt(1, "/clear", sent: true)], after: 0)
        #expect(missing(draft, in: []) == ["one", "/clear"])
        draft.hear([], after: 0)
        // A command never shows up among the messages.
        #expect(missing(draft, in: []) == ["one"])
        #expect(missing(draft, in: [], after: 60) == [])
        #expect(missing(draft, in: [], working: true, after: 60) == ["one"])
    }

    @Test(.timeLimit(.minutes(1)))
    func aMachineThatIsAwayGivesBackWhatWaitsWhenItIsDisconnected() async throws {
        let machine = HubSession(
            id: UUID(), customName: nil, login: nil, device: try Device(key: generateDeviceKey()),
            delegate: PhoneSession(devices: .alone))
        #expect(throws: (any Error).self) { try machine.sendPrompt("go", session: "1") }

        let code = String(repeating: "00", count: 32)
        try machine.connect(login: "mphant://127.0.0.1:1/mph1.\(code).\(code)")
        let draft = Draft()
        machine.onPrompts = { _, prompts in draft.hear(prompts, after: 0) }
        machine.onReturned = { _, prompts, why in
            draft.putBack(Set(prompts.map(\.key)), why: why)
        }
        for text in ["one", "two", "three"] {
            draft.text = text
            draft.sent(as: try machine.sendPrompt(draft.message, session: "1"))
        }
        while draft.outgoing.last?.progress != .waits {
            try await Task.sleep(for: .milliseconds(5))
        }
        #expect(await machine.takeBack(prompt: draft.outgoing[1].id))
        while draft.kept.waiting != ["one", "three"] { try await Task.sleep(for: .milliseconds(5)) }
        draft.putBack([draft.outgoing[1].id])
        #expect(draft.text == "two")

        machine.disconnect()
        #expect(draft.text == "one\n\nthree\n\ntwo")
        #expect(draft.outgoing.isEmpty && draft.problem == nil)
    }
}
