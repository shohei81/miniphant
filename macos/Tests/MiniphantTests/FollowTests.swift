import Foundation
import MphantFFI
import Testing

@testable import HubSession
@testable import Miniphant

/// A hub that has a conversation read the way the test says, by how often it
/// was asked before.
private final class ReadingHub: Hub, @unchecked Sendable {
    enum Call { case follow, leave }

    private let requests = Guarded<[String]>([])
    private let follows = Guarded<Set<String>>([])
    private let read = Guarded<@Sendable (Int) async throws -> [ChatMessage]>({ _ in [] })
    private let slow = Guarded<Call?>(nil)

    var asked: [String] { requests.withLock { $0 } }
    var followed: Set<String> { follows.withLock { $0 } }

    func reads(_ how: @escaping @Sendable (Int) async throws -> [ChatMessage]) {
        read.withLock { $0 = how }
    }

    /// Has these calls get to the hub later than they were made.
    func delays(_ call: Call) { slow.withLock { $0 = call } }

    private func arrives(_ call: Call) async throws {
        if slow.withLock({ $0 }) == call { try await Task.sleep(for: .milliseconds(50)) }
    }

    override func followSession(
        session: String, limit: UInt32, listener: SessionChatListener
    ) async throws -> [ChatMessage] {
        try await arrives(.follow)
        let before = requests.withLock { requests in
            requests.append(session)
            return requests.count - 1
        }
        let messages = try await read.withLock { $0 }(before)
        _ = follows.withLock { $0.insert(session) }
        return messages
    }

    override func leaveSession(session: String) async throws {
        try await arrives(.leave)
        _ = follows.withLock { $0.remove(session) }
    }

    override func route() -> Route? { nil }
    override func devices() async throws -> [DeviceInfo] { [] }
}

/// A machine and its connection, which the test makes and breaks.
@MainActor
private struct Link {
    let hub = ReadingHub(noHandle: .init())
    let machine: HubSession
    private let observer: any HubObserver

    init() throws {
        machine = HubSession(
            id: UUID(), customName: nil, login: nil, device: Device(noHandle: .init()),
            delegate: MacSession())
        let code = String(repeating: "00", count: 32)
        var observer: (any HubObserver)?
        try machine.connect(login: "mphant://127.0.0.1:1/mph1.\(code).\(code)", host: nil) {
            throw HubError.Closed(message: "Not checked here.")
        } dial: { [hub] in
            observer = $0
            return hub
        }
        self.observer = try #require(observer)
    }

    func connect() async throws {
        observer.statusChanged(status: .connected)
        try await wait { machine.state == .connected }
    }

    func lose() async throws {
        observer.statusChanged(status: .retrying(reason: "Lost.", trouble: .silent))
        try await wait { machine.state != .connected }
    }

    /// Follows a conversation until the hub answered.
    func follow(_ session: String) async throws -> ChatLog {
        let chat = machine.sessionChat(for: session)
        machine.follow(session: session)
        try await wait { chat.loaded || chat.failure != nil }
        return chat
    }
}

private func message(_ seq: UInt64, _ text: String) -> ChatMessage {
    ChatMessage(seq: seq, at: 0, role: .agent, text: text, done: true, failed: false, step: nil)
}

/// A session has another number here than at its hub.
@MainActor
@Test func whatTheUserSaidNamesSessionsAsTheyAreCalledHere() {
    let user = { (seq: UInt64) in
        ChatMessage(
            seq: seq, at: 0, role: .user, text: "Review @session:9", done: true, failed: false,
            step: nil)
    }
    let chat = ChatLog { $0.replacingOccurrences(of: ":9", with: ":4") }
    chat.finishLoading([user(1), message(2, "I read @session:9")])
    chat.apply(user(3))
    #expect(
        chat.messages.map(\.text)
            == ["Review @session:4", "I read @session:9", "Review @session:4"])
}

/// Returns once it is so, or gives up after a few seconds.
@MainActor
private func wait(until isSo: () -> Bool) async throws {
    for _ in 0..<200 where !isSo() { try await Task.sleep(for: .milliseconds(10)) }
}

@MainActor
@Test(arguments: [true, false])
func aHistoryFromBeforeTheChatWasClearedIsNotShown(shown: Bool) async throws {
    let chat = ChatLog()
    chat.beginLoading()
    chat.clear()
    chat.apply(message(2, "new"))
    // It may come before what is new is on show, or after.
    if shown { try await wait { !chat.messages.isEmpty } }
    chat.finishLoading([message(1, "old")])
    try await wait { chat.loaded }
    #expect(chat.messages.map(\.text) == ["new"])
    #expect(chat.loaded)

    chat.beginLoading()
    chat.finishLoading([message(1, "old"), message(2, "new")])
    #expect(chat.messages.map(\.text) == ["old", "new"])
}

@MainActor
@Test func aConversationClosedWhileTheConnectionIsDownIsLeft() async throws {
    let link = try Link()
    try await link.connect()
    _ = try await link.follow("closed")
    _ = try await link.follow("kept")
    try await link.lose()
    link.machine.leave(session: "closed")
    try await wait { link.hub.followed == ["kept"] }
    #expect(link.hub.followed == ["kept"])
    try await link.connect()
    try await wait { link.hub.asked.count > 2 }
    #expect(link.hub.asked == ["closed", "kept", "kept"])
}

@MainActor
@Test(arguments: [ReadingHub.Call.follow, .leave])
private func whatWasSaidLastOfAConversationHolds(late: ReadingHub.Call) async throws {
    let link = try Link()
    try await link.connect()
    link.hub.delays(late)
    link.machine.follow(session: "closed")
    link.machine.follow(session: "open")
    try await Task.sleep(for: .milliseconds(10))
    link.machine.leave(session: "closed")
    link.machine.leave(session: "open")
    _ = try await link.follow("open")
    // Both calls are late by less.
    try await Task.sleep(for: .milliseconds(200))
    #expect(link.hub.followed == ["open"])
}

@MainActor
@Test(arguments: [true, false])
func aReconnectAsksForAConversationOnce(refused: Bool) async throws {
    let link = try Link()
    link.hub.reads { before in
        if refused, before == 0 { throw HubError.Refused(message: "Not now.") }
        return [message(1, "go")]
    }
    try await link.connect()
    let chat = try await link.follow("1")
    try await link.lose()
    try await link.connect()
    // The views ask as well.
    link.machine.follow(session: "1")
    link.machine.follow(session: "1")
    try await wait { link.hub.asked.count > 1 && chat.loaded }
    try await Task.sleep(for: .milliseconds(50))
    #expect(link.hub.asked == ["1", "1"])
    #expect(chat.messages.map(\.text) == ["go"])
    #expect(chat.failure == nil)
}

@MainActor
@Test func aRefusedConversationIsAskedForAgain() async throws {
    let link = try Link()
    link.hub.reads { before in
        if before == 0 { throw HubError.Refused(message: "Not now.") }
        return [message(1, "go")]
    }
    try await link.connect()
    let chat = try await link.follow("1")
    #expect(chat.failure != nil)
    _ = try await link.follow("1")
    #expect(chat.failure == nil)
    #expect(chat.messages.map(\.text) == ["go"])
}

@MainActor
@Test func aRequestThatWentWithTheConnectionLeavesNoError() async throws {
    let link = try Link()
    let lost = Guarded<CheckedContinuation<[ChatMessage], any Error>?>(nil)
    link.hub.reads { before in
        guard before == 0 else { return [message(1, "go")] }
        return try await withCheckedThrowingContinuation { answer in
            lost.withLock { $0 = answer }
        }
    }
    try await link.connect()
    let chat = link.machine.sessionChat(for: "1")
    link.machine.follow(session: "1")
    try await wait { lost.withLock { $0 != nil } }
    try await link.lose()
    try await link.connect()
    lost.withLock { $0 }?.resume(throwing: HubError.Closed(message: "Lost."))
    try await wait { chat.loaded }
    try await Task.sleep(for: .milliseconds(50))
    #expect(chat.failure == nil)
    #expect(chat.messages.map(\.text) == ["go"])
}
