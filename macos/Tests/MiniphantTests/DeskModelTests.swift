import AppKit
import ConnectionRules
import MphantFFI
import Network
import Testing
import WebKit

@testable import HubSession
@testable import Miniphant

/// A hub on which a session starts once the test lets it.
private final class StartingHub: Hub, @unchecked Sendable {
    private let opening = Guarded<CheckedContinuation<OpenedSession, any Error>?>(nil)
    private let files = Guarded<[String]>([])
    private let said = Guarded<[(prompt: WaitingPrompt, to: any PromptListener)]>([])
    private let steps = Guarded(0)
    private let terminal = Guarded<(any TerminalPipeListener)?>(nil)

    var isAsked: Bool { opening.withLock { $0 != nil } }
    var uploaded: [String] { files.withLock { $0 } }
    var prompts: [String] { said.withLock { $0.map(\.prompt.text) } }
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

    override func sendPrompt(
        session: String, text: String, listener: any PromptListener
    ) -> UInt64 {
        said.withLock {
            let key = UInt64($0.count + 1)
            $0.append((WaitingPrompt(key: key, text: text, sent: false), listener))
            listener.waiting(prompts: $0.map(\.prompt))
            return key
        }
    }

    override func cancelPrompt(key: UInt64) async -> Bool {
        said.withLock {
            guard let at = $0.firstIndex(where: { $0.prompt.key == key }) else { return false }
            let listener = $0.remove(at: at).to
            listener.waiting(prompts: $0.map(\.prompt))
            return true
        }
    }

    override func terminalPipe(
        session: String, dark: Bool, follows: Bool, listener: TerminalPipeListener
    ) throws -> TerminalPipe {
        terminal.withLock { $0 = listener }
        return AskedPipe()
    }

    override func followSession(
        session: String, limit: UInt32, listener: SessionChatListener
    ) async throws -> [ChatMessage] {
        followed.withLock { $0.append(session) }
        return said(in: session)
    }

    let followed = Guarded<[String]>([])
    let left = Guarded<[String]>([])
    let crew = Guarded<[Subagent]>([])

    override func subagents(session: String) async throws -> [Subagent] { crew.withLock { $0 } }

    /// Session `8` has started the subagent `a`, which says what it found.
    private func said(in session: String) -> [ChatMessage] {
        func says(_ seq: UInt64, _ role: ChatRole, _ text: String, _ step: Step? = nil)
            -> ChatMessage
        {
            ChatMessage(
                seq: seq, at: 1, role: role, text: text, done: true, failed: false, step: step)
        }
        let start = Step(
            kind: .agent, title: "Agent", target: "Find the cause", added: nil, removed: nil,
            tookMs: nil, subagents: ["a"])
        return switch session {
        case "8":
            [says(1, .user, "Why?"), says(2, .action, "", start), says(3, .agent, "It looks.")]
        case "8/a": [says(1, .user, "Find the cause."), says(2, .agent, "It is the cache.")]
        default: []
        }
    }

    override func stepDetail(session: String, seq: UInt64) async throws -> StepDetail {
        let read = steps.withLock {
            $0 += 1
            return $0
        }
        return StepDetail(input: "ls", output: "read \(read)", cut: false)
    }

    /// The working trees that were to go with their sessions; none does.
    let removed = Guarded<[String]>([])
    static let refusal = "Not everything is committed in this working tree: a.swift."

    override func closeSession(session: String, removeWorktree: Bool = false) async throws {
        guard removeWorktree else { return }
        removed.withLock { $0.append(session) }
        throw HubError.Rejected(message: Self.refusal)
    }

    override func conversations(limit: UInt32) async throws -> [Conversation] { [] }

    override func findConversations(
        query: String, limit: UInt32
    ) async throws -> FoundConversations {
        let one = Conversation(
            agent: "claude", id: "c", title: "Tidy up", cwd: "/home/me/site", usedAt: 1,
            session: nil)
        let found = FoundConversation(
            conversation: one, text: "Why the \(query)?", role: .user, messages: 1)
        return FoundConversations(found: [found], truncated: true)
    }

    override func agentCommands(session: String) async throws -> [AgentCommand] { [] }
    override func leaveSession(session: String) async throws {
        left.withLock { $0.append(session) }
    }
    override func seen(session: String) async throws {}
    override func route() -> Route? { nil }
    override func reconnect() { reconnects.withLock { $0 += 1 } }
    let door = Guarded<Door?>(nil)
    override func pageDoor(way: DoorWay) -> PageDoor { door.withLock { $0! } }
    override func pages(session: String?) async throws -> [Page] {
        [Page(port: 5173, https: false, title: "Shop", program: "vite", session: "7")]
    }
    let reconnects = Guarded(0)
    override func devices() async throws -> [DeviceInfo] { [] }
}

/// Leads every link to a server of the test, or nowhere.
private final class Door: PageDoor, @unchecked Sendable {
    let port = Guarded<UInt16?>(nil)
    let asked = Guarded<[String]>([])

    override func address(link: String) async throws -> String {
        asked.withLock { $0.append(link) }
        guard let port = port.withLock({ $0 }), var url = URLComponents(string: link) else {
            throw HubError.Refused(message: "Nobody answers.")
        }
        url.port = Int(port)
        return url.string!
    }
}

/// Answers every request on loopback with one page.
private final class Server: Sendable {
    private let listener: NWListener

    init(_ page: String) throws {
        let options = NWParameters.tcp
        options.requiredLocalEndpoint = .hostPort(host: "127.0.0.1", port: .any)
        listener = try NWListener(using: options)
        let answer =
            "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: \(page.utf8.count)\r\n"
            + "Connection: close\r\n\r\n" + page
        listener.newConnectionHandler = { connection in
            connection.start(queue: .global())
            connection.receive(minimumIncompleteLength: 1, maximumLength: 65536) { _, _, _, _ in
                connection.send(
                    content: Data(answer.utf8), isComplete: true,
                    completion: .contentProcessed { _ in connection.cancel() })
            }
        }
        listener.start(queue: .global())
    }

    var port: UInt16? { listener.port?.rawValue }
    func stop() { listener.cancel() }
}

/// The app with one machine, in a home folder of its own.
@MainActor
private struct App {
    let model: AppModel
    let hub = StartingHub(noHandle: .init())
    private let observer: any HubObserver
    private let home = FileManager.default.temporaryDirectory
        .appending(path: "miniphant-\(UUID().uuidString)")

    /// What a test has asked of the hub may be answered after its end.
    private static var kept: [AppModel] = []

    var desk: DeskModel { model.desk }
    var machine: HubSession { model.machines[0] }

    /// `ghostty` is what that is set to where the app was used before.
    init(localNetwork: LocalNetworkPermission = .system, ghostty: String? = nil) async throws {
        // The user's own logins and settings are not for a test.
        setenv("CFFIXED_USER_HOME", home.path, 1)
        setenv("XDG_CONFIG_HOME", home.appending(path: ".config").path, 1)
        for key in ["desk", "machines", "ownLook"] {
            UserDefaults.standard.removeObject(forKey: key)
        }
        if let ghostty {
            let folder = home.appending(path: ".config/ghostty")
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            try ghostty.write(
                to: folder.appending(path: "config"), atomically: true, encoding: .utf8)
            UserDefaults.standard.set("{}", forKey: "desk")
        }
        _ = NSApplication.shared
        model = AppModel(
            localNetwork: localNetwork,
            secrets: SecretStore(folder: home.appending(path: "access")),
            circle: MadeUpCircle.init)
        Self.kept.append(model)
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

    func tell(sessions: [Session], protocol version: UInt32 = 1) {
        observer.machineChanged(
            machine: Machine(
                name: "box", protocol: version, version: nil, control: true, sessions: sessions))
    }

    func loseConnection() {
        observer.statusChanged(status: .retrying(reason: "gone", trouble: .silent))
    }

    func connect() {
        observer.statusChanged(status: .connected)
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
@Test func whatWaitsForTheMachineIsTakenBackAndSurvivesANewConnection() async throws {
    let app = try await App()
    defer { app.close() }
    let desk = app.desk
    app.tell(sessions: [agent("7")])
    try await wait { app.machine.session(id: "7") != nil }
    let session = DeskSessionRef(machine: app.machine.id.uuidString, session: "7")
    desk.open(try #require(SessionRef(session)))
    func window() throws -> DeskWindow { try #require(desk.shown.windows.first) }
    app.loseConnection()
    try await wait { app.machine.state != .connected }
    for text in ["one", "two"] {
        desk.written(try window().id, text, cursor: 3)
        desk.click(.send(window: try window().id))
    }
    try await wait { (try? window().outgoing.map(\.waits)) == [true, true] }
    #expect(try window().outgoing.map(\.text) == ["one", "two"])
    #expect(app.hub.prompts == ["one", "two"])

    let first = try #require(try window().outgoing.first)
    desk.click(.takeBack(window: try window().id, key: first.key))
    try await wait { (try? window().composer?.text) == "one" }
    #expect(try window().outgoing.map(\.text) == ["two"])

    app.machine.disconnect()
    #expect(try window().outgoing == [])
    #expect(try window().composer?.text == "two\n\none")
}

@MainActor
@Test func aWorkingTreeTheHubKeepsSaysWhyAndItsSessionGoesOn() async throws {
    let app = try await App()
    defer { app.close() }
    let desk = app.desk
    var session = agent("7")
    session.worktree = true
    app.tell(sessions: [session])
    try await wait { app.machine.session(id: "7") != nil }
    desk.open(SessionRef(machine: app.machine.id, session: "7"))
    desk.run("session.close")
    guard case .end = desk.shown.sheet else {
        Issue.record("nothing is asked")
        return
    }
    desk.click(.sheet(action: .answer(index: 1)))
    #expect(desk.shown.sheet == nil)
    try await wait { desk.shown.status.message != nil }
    #expect(desk.shown.status.message?.text == StartingHub.refusal)
    #expect(app.hub.removed.withLock { $0 } == ["7"])
    #expect(desk.shown.windows.first?.view.session?.session == "7")
}

/// It wore what Ghostty was set to of itself, and goes on looking so.
@MainActor
@Test func oneWhoHadTheAppKeepsTheLookOfHisGhostty() async throws {
    let app = try await App(ghostty: "background = #123456\nforeground = #ffffff\nfont-size = 15\n")
    defer { app.close() }
    let desk = app.desk
    #expect(desk.options.colors == .family("Ghostty"))
    #expect(desk.options.fontSize == 15)
    let written = desk.config.read()
    #expect(written.contains("font_size = 15  # from Ghostty"))
    #expect(desk.config.themes.map(\.name) == ["Ghostty"])
    #expect(UserDefaults.standard.bool(forKey: "ownLook"))
    #expect(desk.shown.status.message != nil)
}

@MainActor
@Test func aNewOneTakesNothingOfItself() async throws {
    let app = try await App()
    defer { app.close() }
    #expect(app.desk.options.colors == .own)
    #expect(!app.desk.config.read().contains("Ghostty,"))
    #expect(app.desk.options.keyboard == .standard)
    #expect(UserDefaults.standard.bool(forKey: "ownLook"))
}

@MainActor
@Test func aMouseLeadsBackInTheWindowItIsOver() async throws {
    let app = try await App()
    defer { app.close() }
    let desk = app.desk
    app.tell(sessions: [agent("7"), agent("8")])
    try await wait { app.machine.session(id: "8") != nil }
    desk.open(SessionRef(machine: app.machine.id, session: "7"))
    desk.run("session.overview")
    let left = try #require(desk.shown.windows.first).id
    #expect(desk.shown.windows[0].view == .overview)
    desk.click(
        .session(
            session: DeskSessionRef(machine: app.machine.id.uuidString, session: "8"),
            split: true))
    #expect(desk.shown.windows.map(\.focused) == [false, true])

    desk.jump(back: true, at: CGPoint(x: 10, y: 10))
    #expect(desk.shown.windows[0].id == left && desk.shown.windows[0].focused)
    #expect(desk.shown.windows[0].view.session?.session == "7")
    desk.jump(back: false, at: CGPoint(x: 10, y: 400))
    #expect(desk.shown.windows[0].view == .overview)
}

@MainActor
@Test func whatWasSaidIsFoundOnTheMachine() async throws {
    let app = try await App()
    defer { app.close() }
    let desk = app.desk
    app.tell(sessions: [], protocol: 21)
    try await wait { app.machine.hubProtocol == 21 }
    desk.run("session.resume")
    desk.typed("popup")
    try await wait { desk.shown.picker?.rows.isEmpty == false }
    let picker = try #require(desk.shown.picker)
    #expect(picker.rows.map(\.text) == ["Why the popup?"])
    #expect(picker.rows.first?.detail.hasPrefix("You · Tidy up") == true)
    #expect(picker.footnote == "Type more to narrow it down")
}

@MainActor
@Test func aSubagentsConversationIsReadAndLeftAgain() async throws {
    let app = try await App()
    defer { app.close() }
    let desk = app.desk
    var session = agent("8")
    session.subagents = 1
    app.hub.crew.withLock {
        $0 = [
            Subagent(
                id: "a", title: "Find the cause", role: "Explore", status: .working, step: nil,
                startedAt: 1, endedAt: nil, parent: nil, chat: true)
        ]
    }
    app.tell(sessions: [session], protocol: 21)
    try await wait { app.machine.session(id: "8") != nil && app.machine.hubProtocol == 21 }
    desk.open(SessionRef(machine: app.machine.id, session: "8"))
    func window() throws -> DeskWindow { try #require(desk.shown.windows.first) }
    #expect(try window().subagents == "1 subagent at work")
    try await wait { app.machine.sessionChat(for: "8").loaded }

    desk.click(.subagents(window: try window().id))
    try await wait { (try? window().cursor) != nil }
    desk.run("read.open")
    let main = DeskSessionRef(machine: app.machine.id.uuidString, session: "8")
    #expect(try window().view == .subagent(session: main, id: "a"))
    #expect(try window().works)
    let chat = app.machine.sessionChat(for: "8/a")
    try await wait { chat.messages.count == 2 }
    #expect(app.hub.followed.withLock { $0 } == ["8", "8/a"])

    #expect(chat.messages.count == 2)
    desk.run("read.close")
    desk.run("read.close")
    #expect(try window().view == .session(session: main, chat: true))
    try await wait { app.hub.left.withLock { $0.count } == 2 }
    #expect(app.hub.left.withLock { $0 } == ["8", "8/a"])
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

/// Whether what is read in `read` is told to have changed by `change`.
@MainActor
private func changes(_ read: () -> Void, by change: () async throws -> Void) async rethrows -> Bool
{
    let told = Guarded(false)
    withObservationTracking(read) { told.withLock { $0 = true } }
    try await change()
    return told.withLock { $0 }
}

@MainActor
@Test func anOpenStepIsReadAgainOnlyWhenTheHubSaidMoreOfIt() async throws {
    let app = try await App()
    defer { app.close() }
    let desk = app.desk
    app.tell(sessions: [agent("7")])
    try await wait { app.machine.session(id: "7") != nil }
    let ref = SessionRef(machine: app.machine.id, session: "7")
    desk.open(ref)
    func says(running: Bool) {
        let step = DeskStep(
            seq: 3, kind: .run, title: "ls", target: nil, added: nil, removed: nil, tookMs: nil,
            failed: false, running: running)
        desk.setBlocks(
            [
                DeskBlock(
                    seq: 3, user: false, text: "", steps: [step], folds: false, tookMs: nil,
                    code: [], files: [])
            ], of: ref)
    }
    says(running: true)
    let window = desk.shown.windows[0].id
    let read = { _ = desk.detail(of: 3, in: ref) }
    let opened = try await changes(read) {
        desk.click(.step(window: window, seq: 3, open: true))
        try await wait { desk.detail(of: 3, in: ref) != nil }
    }
    #expect(opened && desk.detail(of: 3, in: ref)?.output == "read 1")

    let typed = await changes(read) {
        desk.written(window, "look", cursor: 4)
        desk.say("Something else")
    }
    #expect(!typed)

    let ended = try await changes(read) {
        says(running: false)
        try await wait { desk.detail(of: 3, in: ref)?.output == "read 2" }
    }
    #expect(ended && desk.detail(of: 3, in: ref)?.output == "read 2")
}

/// What macOS says about the local network, by hand.
@MainActor
private final class Permission {
    private var says: [AsyncStream<LocalNetworkAccess>.Continuation] = []

    var access: LocalNetworkPermission {
        LocalNetworkPermission { _ in AsyncStream { self.says.append($0) } }
    }

    var asked: Int { says.count }

    func say(_ access: LocalNetworkAccess) {
        for one in says {
            one.yield(access)
            if access == .free { one.finish() }
        }
    }
}

@MainActor
@Test func addingAMachineWaitsForMacOSToLetTheAppThrough() async throws {
    let macOS = Permission()
    let app = try await App(localNetwork: macOS.access)
    defer { app.close() }
    let desk = app.desk
    var state: DeskConnectState? { desk.shown.picker?.connect?.state }
    desk.run("machine.add")
    // Of a machine at 127.0.0.1, on a port nobody has.
    desk.typed(
        "mphant://pair/AgcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHAwMDAwMDAwMDAwMDAwMDAwABAAEEfwAAAQ"
    )
    desk.click(.pick(index: 0))
    #expect(state == .connecting)
    try await wait { macOS.asked == 1 }
    macOS.say(.asked)
    try await wait { state == .networkAsked }
    #expect(state == .networkAsked)
    macOS.say(.denied)
    try await wait { state == .networkDenied }
    #expect(state == .networkDenied)
    macOS.say(.free)
    try await wait { state == .connecting }
    #expect(state == .connecting)
    desk.click(.connect(answer: .stop))
    #expect(desk.shown.picker != nil && state == nil)
}

@MainActor
@Test func aMachineOutOfReachSaysWhetherMacOSIsWhy() async throws {
    let macOS = Permission()
    let app = try await App(localNetwork: macOS.access)
    defer { app.close() }
    var trouble: String? { app.model.trouble(of: app.machine, in: .en) }
    app.loseConnection()
    try await wait { macOS.asked == 1 }
    #expect(app.model.isSilent(app.machine))
    macOS.say(.denied)
    let denied = LocalNetworkAccess.denied.sentence(japanese: false)
    try await wait { trouble == denied }
    #expect(trouble == denied)
    #expect(!app.model.isSilent(app.machine))
    macOS.say(.free)
    try await wait { app.model.isSilent(app.machine) }
    #expect(trouble != denied)
    #expect(app.hub.reconnects.withLock { $0 } == 1)
    // It is asked about anew with every try, and forgotten once it is there.
    app.loseConnection()
    try await wait { macOS.asked == 2 }
    macOS.say(.asked)
    try await wait { trouble != nil && !app.model.isSilent(app.machine) }
    app.connect()
    try await wait { trouble == nil }
    #expect(trouble == nil)
}

/// The conversation of session `7`, on a machine that leads to pages.
@MainActor
private func browsing() async throws -> App {
    let app = try await App()
    app.hub.door.withLock { $0 = Door(noHandle: .init()) }
    app.tell(sessions: [agent("7")], protocol: 24)
    try await wait { app.machine.session(id: "7") != nil }
    app.desk.open(SessionRef(machine: app.machine.id, session: "7"))
    return app
}

@MainActor
@Test func aPageOpensFromAMessageAndGoesBackToTheAgentAsAPicture() async throws {
    let server = try Server(
        "<title>Shop</title><body style='background:#c00'><p>Total</p>"
            + "<script>getSelection().selectAllChildren(document.querySelector('p'))</script>")
    defer { server.stop() }
    try await wait { server.port != nil }
    let app = try await browsing()
    defer { app.close() }
    let desk = app.desk
    app.hub.door.withLock { $0?.port.withLock { $0 = server.port } }
    // It says itself that something is served.
    try await wait { desk.shown.windows[0].served != nil }
    #expect(desk.shown.windows[0].served == "Shop")

    desk.click(.link(window: desk.shown.windows[0].id, link: "http://localhost:5173/cart"))
    #expect(desk.shown.windows.count == 2)
    let web = try #require(desk.pages.values.first)
    web.view.frame = CGRect(x: 0, y: 0, width: 400, height: 300)
    try await wait { desk.shown.windows[1].page?.title == "Shop" }
    let page = try #require(desk.shown.windows[1].page)
    #expect(page.here && page.address == "localhost:5173/cart")

    desk.run("read.quote")
    try await wait { desk.shown.windows[0].composer?.attachments.isEmpty == false }
    let composer = try #require(desk.shown.windows[0].composer)
    #expect(desk.shown.windows[0].focused && composer.insert)
    #expect(composer.text == "http://localhost:5173/cart\n> Total\n\n")
    #expect(composer.attachments.map(\.name) == ["page.png"])

    // A script alone leads nowhere else, and another port of the machine by the door.
    let door = try #require(app.hub.door.withLock { $0 })
    _ = try? await web.view.evaluateJavaScript("location.href = 'https://a.invalid/'; 1")
    _ = try? await web.view.evaluateJavaScript("location.href = 'http://localhost:3000/x'; 1")
    try await wait { door.asked.withLock { $0.last } == "http://localhost:3000/x" }
    #expect(door.asked.withLock { $0 } == ["http://localhost:5173/cart", "http://localhost:3000/x"])
}

@MainActor
@Test func aPageThatClosesLeavesNothingBehind() async throws {
    let server = try Server("<title>Shop</title>")
    defer { server.stop() }
    try await wait { server.port != nil }
    let app = try await browsing()
    defer { app.close() }
    let desk = app.desk
    app.hub.door.withLock { $0?.port.withLock { $0 = server.port } }
    desk.click(.link(window: desk.shown.windows[0].id, link: "http://localhost:5173/"))
    try await wait { desk.shown.windows[1].page?.here == true }
    weak let web = desk.pages.values.first
    weak let view = web?.view
    weak let door = app.hub.door.withLock { $0 }
    #expect(web != nil && view != nil && door != nil)
    // In another tab it goes on.
    desk.run("tab.new")
    #expect(desk.pages.count == 1)
    desk.run("tab.previous")
    app.hub.door.withLock { $0 = nil }
    desk.run("window.close")
    #expect(desk.pages.isEmpty)
    try await wait { web == nil && view == nil && door == nil }
    #expect(web == nil && view == nil && door == nil)
}

@MainActor
@Test func whereNothingAnswersTheAgentIsAskedToStartIt() async throws {
    let app = try await browsing()
    defer { app.close() }
    let desk = app.desk
    desk.click(.link(window: desk.shown.windows[0].id, link: "http://localhost:5173/"))
    try await wait { desk.shown.windows[1].page?.trouble != nil }
    let trouble = try #require(desk.shown.windows[1].page?.trouble)
    #expect(trouble.text == "Nothing answers at localhost:5173.")
    // The server is there after all, and the page comes by itself.
    let server = try Server("<title>Shop</title>")
    defer { server.stop() }
    try await wait { server.port != nil }
    app.hub.door.withLock { $0?.port.withLock { $0 = server.port } }
    try await wait { desk.shown.windows[1].page?.here == true }
    #expect(desk.shown.windows[1].page?.trouble == nil)
}

@Test func thePictureOfAPageIsAsLargeAsAnAgentCanUse() throws {
    func image(_ width: Int, _ height: Int, noise: Bool = false) throws -> CGImage {
        let context = try #require(
            CGContext(
                data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
                space: CGColorSpaceCreateDeviceRGB(),
                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        if noise, let data = context.data {
            arc4random_buf(data, context.bytesPerRow * height)
        }
        return try #require(context.makeImage())
    }
    let wide = try #require(PagePicture.fitted(try image(3000, 1500)))
    #expect(wide.width == 2000 && wide.height == 1000)
    #expect(PagePicture.fitted(try image(780, 1600))?.height == 1600)
    #expect(PagePicture.file(of: try image(780, 1600))?.name == "page.png")
    #expect(PagePicture.file(of: try image(1200, 1200, noise: true))?.name == "page.jpg")
}
