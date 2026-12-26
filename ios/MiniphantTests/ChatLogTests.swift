import Foundation
import HubSession
import MphantFFI
import Testing

@testable import Miniphant

@MainActor
struct ChatLogTests {
    private func message(
        _ seq: UInt64, _ text: String, by role: ChatRole = .agent, done: Bool = true
    ) -> ChatMessage {
        ChatMessage(
            seq: seq, at: 0, role: role, text: text, done: done, failed: false, step: nil)
    }

    private func shown(_ chat: ChatLog, running: Bool) -> [ChatEntry] {
        ChatEntry.grouping(chat.messages, running: running)
    }

    /// The list keeps its rows by their ids: one that changed would be taken
    /// out and put in again.
    @Test func anAnswerGrowsAndIsReplacedInItsPlace() {
        let chat = ChatLog()
        chat.finishLoading([message(1, "go", by: .user)])
        for text in ["", "Not", "Not quite. The `trace`"] {
            chat.apply(message(2, text, done: false))
            #expect(shown(chat, running: true).map(\.id) == [.message(1), .message(2)])
            #expect(chat.messages.last?.text == text)
        }
        // The transcript's own may be shorter than what the screen gave.
        chat.apply(message(2, "Not quite."))
        #expect(shown(chat, running: false).map(\.id) == [.message(1), .message(2)])
        #expect(chat.messages.last == message(2, "Not quite."))
    }

    @Test func aHistoryThatCrossedTheAnswerTakesNothingBack() {
        let chat = ChatLog()
        chat.beginLoading()
        chat.apply(message(2, "Not", done: false))
        chat.apply(message(3, "Done."))
        chat.finishLoading([message(2, "Not quite."), message(3, "Done. All of it", done: false)])
        #expect(chat.messages == [message(2, "Not quite."), message(3, "Done.")])
    }

    @Test func aWithdrawnAnswerLeavesTheRestOnScreen() async throws {
        let chat = ChatLog()
        let kept = [message(1, "go", by: .user), message(2, "Reading", by: .action)]
        chat.finishLoading(kept + [message(3, "Half an ans", done: false)])
        chat.clear()
        #expect(chat.messages.count == 3)
        for message in kept {
            chat.apply(message)
            #expect(chat.messages.count == 3)
        }
        try await until { chat.messages == kept }

        // A new conversation: nothing comes again.
        chat.clear()
        #expect(chat.messages == kept)
        try await until { chat.messages.isEmpty }
        chat.apply(message(4, "hello", by: .user))
        #expect(chat.messages.map(\.seq) == [4])
    }

    private func until(_ holds: () -> Bool) async throws {
        let end = ContinuousClock.now + .seconds(5)
        while !holds() {
            try #require(ContinuousClock.now < end)
            try await Task.sleep(for: .milliseconds(10))
        }
    }
}

@MainActor
struct SentFilesTests {
    private func files() -> SentFiles {
        SentFiles(in: URL.temporaryDirectory.appending(path: UUID().uuidString))
    }

    private struct Gone: Error {}

    @Test func aFileIsFetchedOnceAndOneAtATime() async throws {
        let files = files()
        let machine = UUID()
        var (running, most, fetched) = (0, 0, 0)
        let download: @MainActor () async throws -> Data = {
            running += 1
            (most, fetched) = (max(most, running), fetched + 1)
            try await Task.sleep(for: .milliseconds(20))
            running -= 1
            return Data("report".utf8)
        }
        func key(_ path: String, _ size: UInt64 = 6) -> SentFiles.Key {
            SentFiles.Key(machine: machine, path: path, size: size)
        }
        async let one = files.file(key("/u/a.txt"), download: download)
        async let same = files.file(key("/u/a.txt"), download: download)
        async let two = files.file(key("/u/b.txt"), download: download)
        let urls = try await [one, same, two]
        #expect(urls[0] == urls[1] && urls[0] != urls[2])
        #expect(urls[0].lastPathComponent == "a.txt")
        #expect(try Data(contentsOf: urls[2]) == Data("report".utf8))
        #expect(fetched == 2 && most == 1)

        _ = try await files.file(key("/u/a.txt")) { throw Gone() }
        // Written anew on the machine, it is another file.
        await #expect(throws: Gone.self) {
            try await files.file(key("/u/a.txt", 7)) { throw Gone() }
        }
    }
}
