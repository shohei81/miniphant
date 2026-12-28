import Foundation
import MphantFFI
import Testing

@testable import HubSession
@testable import Miniphant

/// An answer given in a notification after iOS had the connections closed.
@MainActor
struct LateAnswerTests {
    /// A hub that asks `now`, and takes an answer only while it is connected,
    /// as the real one does.
    private final class StandIn: Hub, @unchecked Sendable {
        var isConnected = false
        var now = ""
        var pressed: [[String]] = []

        override func answer(session: String, seen: String, keys: [String], text: String?)
            async throws -> Answered
        {
            guard isConnected else { throw HubError.Closed(message: "away") }
            guard seen == now else { return .changed(question: nil) }
            pressed.append(keys)
            return .pressed
        }
        override func route() -> MphantFFI.Route? { nil }
        override func devices() async throws -> [DeviceInfo] { [] }
    }

    private let hub = StandIn(noHandle: .init())
    private let machine: HubSession
    private let observer: any HubObserver
    private let question = Question(
        kind: .question, title: nil, text: "Where?", code: nil,
        choices: [
            Choice(label: "SQLite", detail: nil, kind: .pick, keys: ["2"], writes: false)
        ], seen: "where")

    init() throws {
        machine = HubSession(
            id: UUID(), customName: nil, login: nil, device: try Device(key: generateDeviceKey()),
            delegate: PhoneSession(devices: .alone))
        let code = String(repeating: "00", count: 32)
        let hub = hub
        var heard: (any HubObserver)?
        try machine.connect(
            login: "mphant://127.0.0.1:1/mph1.\(code).\(code)", host: nil,
            check: { throw HubError.Closed(message: "away") },
            dial: {
                heard = $0
                return hub
            })
        observer = try #require(heard)
        observer.statusChanged(status: .retrying(reason: "asleep", trouble: .silent))
    }

    private func comesBack(asking now: String) {
        hub.now = now
        hub.isConnected = true
        observer.statusChanged(status: .connected)
    }

    private func answer(within patience: Duration = .seconds(15)) async -> String? {
        await machine.answered(
            "1", question, with: question.choices[0], words: nil, within: patience)
    }

    @Test(.timeLimit(.minutes(1)))
    func itArrivesOnceTheConnectionIsBack() async throws {
        async let problem = answer()
        try await Task.sleep(for: .milliseconds(120))
        #expect(hub.pressed.isEmpty)
        comesBack(asking: "where")
        #expect(await problem == nil)
        #expect(hub.pressed == [["2"]])
    }

    @Test(.timeLimit(.minutes(1)))
    func toAnotherQuestionNothingIsPressed() async throws {
        async let problem = answer()
        try await Task.sleep(for: .milliseconds(120))
        comesBack(asking: "how")
        #expect(
            await problem
                == String(
                    localized:
                        "Answer what it asks now. The question had changed, and nothing was pressed."
                ))
        #expect(hub.pressed.isEmpty)
    }

    @Test(.timeLimit(.minutes(1)))
    func withoutAConnectionItIsAskedForAgain() async {
        let problem = await answer(within: .milliseconds(100))
        #expect(
            problem
                == String(localized: "Answer again: the connection broke off before it arrived."))
        #expect(hub.pressed.isEmpty)
    }
}
