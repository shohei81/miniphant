import AppKit
import MphantFFI
import Testing

@testable import HubSession
@testable import Miniphant

/// A hub on which a session starts once the test lets it.
private final class StartingHub: Hub, @unchecked Sendable {
    private let opening = Guarded<CheckedContinuation<OpenedSession, any Error>?>(nil)
    private let files = Guarded<[String]>([])
    private let said = Guarded<[String]>([])
    private let terminal = Guarded<(any TerminalPipeListener)?>(nil)

    var isAsked: Bool { opening.withLock { $0 != nil } }
    var uploaded: [String] { files.withLock { $0 } }
    var prompts: [String] { said.withLock { $0 } }
    var shown: (any TerminalPipeListener)? { terminal.withLock { $0 } }

    func open(_ session: String) {
        opening.withLock { $0 }?.resume(returning: OpenedSession(session: session, unsent: nil))
    }

    override func startOptions() async throws -> StartOptions {
        let claude = Harness(
            name: "claude", title: "Claude Code", installed: true, version: nil,
            account: .unknown, models: [], defaultModel: nil, defaultEffort: nil, detail: nil,
            steps: [], resumes: false, switches: false)
        return StartOptions(
            home: "/home/me", harnesses: [claude],
            folders: [KnownFolder(path: "/home/me/site", usedAt: 1)], more: false)
    }

    override func newSession(new: NewSession) async throws -> OpenedSession {
        try await withCheckedThrowingContinuation { answer in opening.withLock { $0 = answer } }
    }

    override func upload(
        name: String, data: Data, cancellation: Cancellation?
    ) async throws -> String {
        files.withLock { $0.append(name) }
        return "/home/me/.mphant/uploads/\(name)"
    }

    override func prompt(session: String, text: String) async throws {
        said.withLock { $0.append(text) }
    }

    override func terminalPipe(
        session: String, dark: Bool, listener: TerminalPipeListener
    ) throws -> TerminalPipe {
        terminal.withLock { $0 = listener }
        return TerminalPipe(noHandle: .init())
    }

    override func followSession(
        session: String, limit: UInt32, listener: SessionChatListener
    ) async throws -> [ChatMessage] { [] }

    override func agentCommands(session: String) async throws -> [AgentCommand] { [] }
    override func leaveSession(session: String) async throws {}
    override func seen(session: String) async throws {}
    override func route() -> Route? { nil }
    override func devices() async throws -> [DeviceInfo] { [] }
}

/// The app with one machine, in a home folder of its own.
@MainActor
private struct App {
    let model: AppModel
    let hub = StartingHub(noHandle: .init())
    private let observer: any HubObserver
    private let home = FileManager.default.temporaryDirectory
        .appending(path: "miniphant-\(UUID().uuidString)")

    var desk: DeskModel { model.desk }

    init() async throws {
        // The user's own logins and settings are not for a test.
        setenv("CFFIXED_USER_HOME", home.path, 1)
        setenv("XDG_CONFIG_HOME", home.appending(path: ".config").path, 1)
        for key in ["desk", "machines"] { UserDefaults.standard.removeObject(forKey: key) }
        _ = NSApplication.shared
        model = AppModel()
        let code = String(repeating: "00", count: 32)
        let login = "mphant://127.0.0.1:1/mph1.\(code).\(code)"
        let machine = try model.connect(login: login)
        var observer: (any HubObserver)?
        try machine.connect(login: login, host: nil) {
            throw HubError.Closed(message: "Not checked here.")
        } dial: { [hub] in
            observer = $0
            return hub
        }
        self.observer = try #require(observer)
        self.observer.statusChanged(status: .connected)
        tell(sessions: [])
        try await wait { model.agents.options[machine.id] != nil && machine.knowsSessions }
        desk.setArea(CGSize(width: 1200, height: 800))
    }

    func tell(sessions: [Session]) {
        observer.machineChanged(
            machine: Machine(
                name: "box", protocol: 1, version: nil, control: true, sessions: sessions))
    }

    func close() {
        for key in ["desk", "machines"] { UserDefaults.standard.removeObject(forKey: key) }
        try? FileManager.default.removeItem(at: home)
    }
}

/// Returns once it is so, or gives up after a few seconds.
@MainActor
private func wait(until isSo: () -> Bool) async throws {
    for _ in 0..<300 where !isSo() { try await Task.sleep(for: .milliseconds(10)) }
}

private func agent(_ id: String) -> Session {
    Session(
        id: id, agent: "claude", name: "site", status: .idle, title: nil, cwd: "/home/me/site",
        chat: true, repo: nil, branch: nil, activeAt: nil, changes: nil, conversation: nil,
        model: nil, effort: nil, pinned: false)
}

@MainActor
@Test func aFileForAnAgentOnItsWayGoesWithTheMessage() async throws {
    let app = try await App()
    defer { app.close() }
    let desk = app.desk
    desk.run("agent.new")
    try await wait { desk.shown.picker?.rows.isEmpty == false }
    desk.click(.pick(index: 0))
    try await wait { app.hub.isAsked }
    let window = try #require(desk.shown.windows.first)
    #expect(window.starting && window.composer != nil)

    desk.attach([.data(Data([1]), name: "a.png")], to: window.id)
    try await wait { desk.shown.windows[0].composer?.attachments.isEmpty == false }
    #expect(app.hub.uploaded == ["a.png"])
    #expect(desk.shown.windows[0].composer?.attachments.map(\.name) == ["a.png"])
    desk.written(window.id, "look", cursor: 4)

    app.hub.open("7")
    app.tell(sessions: [agent("7")])
    try await wait { app.hub.shown != nil }
    app.hub.shown?.state(
        state: TerminalState(
            cols: 80, rows: 24, typing: .insert, input: nil, agent: nil, starting: false))
    try await wait { desk.shown.windows[0].starting == false }
    desk.click(.send(window: desk.shown.windows[0].id))
    try await wait { !app.hub.prompts.isEmpty }
    #expect(app.hub.prompts == ["/home/me/.mphant/uploads/a.png\nlook"])
}
