import Foundation
import MphantFFI
import Testing

@testable import Miniphant

struct EarlierConversationTests {
    private let mac = UUID()

    private func earlier(_ id: String, _ title: String, usedAt: UInt64 = 0) -> EarlierConversation {
        EarlierConversation(
            machine: mac,
            conversation: Conversation(
                agent: "claude", id: id, title: title, cwd: "/Users/a/src/web", usedAt: usedAt,
                session: nil))
    }

    @Test func oneIsFoundByItsTitleItsFolderAndItsAgent() {
        let one = earlier("a", "Fix the login")
        #expect(one.matches("") && one.matches("LOGIN web claude") && one.matches("claude code"))
        #expect(!one.matches("login shop"))
    }

    @Test func whatWasSaidIsLookedThroughFromThreeLettersOn() {
        #expect(EarlierConversation.sought(in: " ab ") == nil)
        #expect(EarlierConversation.sought(in: " a b ") == "a b")
    }

    @Test func aConversationIsNotListedTwice() {
        let (a, b, c) = (earlier("a", "x"), earlier("b", "x", usedAt: 1), earlier("c", "x", usedAt: 2))
        let found = [a, b, c].map { SaidInConversation(earlier: $0, text: "") }
        #expect(SaidInConversation.beside([a], among: found).map(\.id) == [c.id, b.id])
    }

    @Test func aLongLineBeginsShortlyBeforeTheWords() {
        func text(_ line: String) -> String {
            SaidInConversation(earlier: earlier("a", ""), text: line).text(around: "token")
        }
        #expect(text("the Token expired") == "the Token expired")
        let long = String(repeating: "word ", count: 40) + "the Token expired"
        #expect(text(long) == "…word word word word the Token expired")
        // Its Markdown may stand between the words.
        #expect(text("to**ken**") == "to**ken**")
    }
}
