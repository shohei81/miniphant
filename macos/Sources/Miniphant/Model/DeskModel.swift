import AppKit
import HubSession
import LayoutRules
import MphantFFI
import Observation

/// How the window is worked: hands every key to the desk, keeps what the
/// desk says is on show, and carries out what it asks for, on the hubs, in
/// the terminals and on this Mac.
@MainActor
@Observable
final class DeskModel {
    private(set) var shown: DeskShown
    /// Counts up whenever the lines of a text may read differently.
    private(set) var revision = 0
    private(set) var commands: [DeskCommand]
    private(set) var options: DeskOptions
    /// What is wrong with the configuration file, a sentence each.
    private(set) var configProblems: [String] = []
    /// The latest place each conversation was asked to go to.
    private(set) var moves: [UInt32: ConversationMove] = [:]

    /// Messages that were sent and are not in the conversation yet: an agent
    /// writes its transcript when it gets to it, some only once they answer.
    private(set) var sent: [SessionRef: [SentMessage]] = [:]

    struct SentMessage: Equatable {
        let text: String
        /// The user's last message before it.
        let after: UInt64
        var at = Date()

        /// Those of them the conversation does not have: each message of the
        /// user in it stands for the first one sent before it. One the agent
        /// took nowhere goes once it is at rest.
        static func missing(
            _ sent: [SentMessage], in messages: [ChatMessage], working: Bool
        ) -> [SentMessage] {
            guard let first = sent.first else { return [] }
            let arrived = messages.filter { $0.role == .user && $0.seq > first.after }.count
            return sent.dropFirst(arrived).filter { working || $0.at.timeIntervalSinceNow > -3 }
        }
    }

    struct ConversationMove: Equatable {
        enum Goal: Equatable {
            case by(DeskScroll)
            case reveal(UInt64)
        }
        var goal: Goal
        var count: Int
    }

    let config = ConfigFile()

    @ObservationIgnored private let desk: Desk
    @ObservationIgnored private unowned let app: AppModel
    /// The live terminals, by the window that shows them. Observed, as a
    /// window draws the one it finds here.
    private var terminals: [TerminalKey: SessionTerminal] = [:]
    @ObservationIgnored private var followed: Set<SessionRef> = []
    @ObservationIgnored private var machines: [DeskMachine] = []
    @ObservationIgnored private var connected: Set<UUID> = []
    @ObservationIgnored private var saved = ""
    @ObservationIgnored private var area = CGSize.zero
    @ObservationIgnored private var cell = CGSize(width: 8, height: 17)

    // The keyboard.
    @ObservationIgnored private var monitor: Any?
    @ObservationIgnored private var events: [(number: UInt64, event: NSEvent)] = []
    @ObservationIgnored private var lastEvent: UInt64 = 0
    /// Key presses to be taken as if they came now.
    @ObservationIgnored private var retyped: [NSEvent] = []
    /// Keys whose press stayed here, so their release does too.
    @ObservationIgnored private var keptDown: Set<UInt16> = []
    @ObservationIgnored private var wait: Task<Void, Never>?
    /// Holds the keyboard while neither a terminal nor a field does.
    @ObservationIgnored let keyboard = KeyboardHolder()

    private struct TerminalKey: Hashable {
        let window: UInt32
        let session: SessionRef
    }

    private static let layoutKey = "desk"

    init(app: AppModel) {
        self.app = app
        saved = UserDefaults.standard.string(forKey: Self.layoutKey) ?? ""
        desk = Desk(saved: saved.isEmpty ? nil : saved)
        desk.setSymbols(mac: true)
        shown = desk.shown()
        commands = desk.commands()
        options = desk.options()
    }

    @ObservationIgnored private lazy var connector = Connector(app: app, desk: desk) {
        [weak self] response in
        if let response { self?.carryOut(response) } else { self?.refresh() }
    }

    /// Once the window is up: the configuration, the terminal's own keys,
    /// and from here on every key.
    func start() {
        guard monitor == nil else { return }
        setLanguage()
        takeSplitKeys()
        NotificationCenter.default.addObserver(
            forName: GhosttyRuntime.configDidChange, object: nil, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.takeSplitKeys() }
        }
        NotificationCenter.default.addObserver(
            forName: GhosttyRuntime.appearanceDidChange, object: nil, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated {
                self?.terminals.values.forEach { $0.setDark(Self.dark) }
            }
        }
        config.onChange = { [weak self] text in
            guard let self else { return }
            self.configProblems = self.desk.configure(toml: text)
            if let first = self.configProblems.first {
                self.desk.say(text: "\(self.config.name): \(first)", error: true)
            }
            self.options = self.desk.options()
            self.app.applyTheme()
            GhosttyRuntime.shared?.takesTheme = self.options.terminalColors
            self.commands = self.desk.commands()
            self.refresh()
        }
        config.start()
        monitor = NSEvent.addLocalMonitorForEvents(matching: [.keyDown, .keyUp]) {
            [weak self] event in
            nonisolated(unsafe) let event = event
            let kept = MainActor.assumeIsolated { self?.keeps(event) ?? false }
            return kept ? nil : event
        }
        machinesChanged()
        refresh()
    }

    func setLanguage() {
        desk.setJapanese(japanese: app.language.resolved == .ja)
        commands = desk.commands()
        refresh()
    }

    private func takeSplitKeys() {
        desk.setAlways(keys: GhosttyRuntime.shared?.splitKeys ?? [])
        commands = desk.commands()
    }

    static var dark: Bool {
        NSApp.effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
    }

    // MARK: - What the app knows

    /// The machines, their sessions or how they are reached changed.
    func machinesChanged() {
        let asked = connector.machinesChanged()
        let now = app.machines.map(machine)
        if now != machines {
            machines = now
            carryOut(desk.setMachines(machines: now))
        } else if asked {
            refresh()
        }
        let reached = Set(app.machines.filter { $0.state == .connected }.map(\.id))
        for id in reached.subtracting(connected) { loadStartOptions(of: id) }
        connected = reached
    }

    /// What was attached over a machine's connection is gone with it.
    func machineReset(_ id: UUID) {
        for key in terminals.keys where key.session.machine == id {
            terminals.removeValue(forKey: key)?.close()
        }
        followed = followed.filter { $0.machine != id }
        connected.remove(id)
        refresh()
    }

    private func machine(_ machine: HubSession) -> DeskMachine {
        DeskMachine(
            id: machine.id.uuidString, name: machine.name,
            // Its sessions come a moment after the connection; before that
            // it would look as if all of them had ended.
            connected: machine.state == .connected && machine.knowsSessions,
            control: machine.control, here: app.isThisMac(machine),
            hasPhone: machine.devices.map { $0.contains { $0.kind != .computer } },
            sessions: machine.sessions.map { session in
                DeskSession(
                    id: session.id, agent: session.agent, name: session.name,
                    title: session.title, cwd: session.cwd, branch: session.branch,
                    status: session.status, chat: session.chat, changes: session.changes)
            })
    }

    private func loadStartOptions(of id: UUID) {
        guard let machine = app.machine(id: id), machine.state == .connected else { return }
        Task {
            guard let options = try? await machine.startOptions() else { return }
            desk.setStartOptions(
                machine: id.uuidString,
                options: DeskStartOptions(
                    home: options.home,
                    harnesses: options.harnesses.filter(\.installed).map {
                        DeskHarness(name: $0.name, title: $0.title)
                    },
                    folders: options.folders.map {
                        DeskFolder(path: $0.path, usedAt: $0.usedAt)
                    }))
            refresh()
        }
    }

    /// The conversation of a session as its window shows it.
    func setBlocks(_ blocks: [DeskBlock], of ref: SessionRef) {
        carryOut(desk.setBlocks(session: ref.desk, blocks: blocks))
    }

    /// What went into a step and what came out, once it was read.
    func detail(of step: UInt64, in ref: SessionRef) -> StepDetail? {
        // It comes with a change of the desk.
        _ = revision
        return desk.stepDetail(session: ref.desk, seq: step)
    }

    func scrolled(_ window: UInt32, to seq: UInt64) {
        desk.scrolled(window: window, seq: seq)
        refresh()
    }

    func setArea(_ size: CGSize) {
        guard size != area, size.width > 0, size.height > 0 else { return }
        area = size
        layOut()
    }

    private func setCell(_ size: CGSize) {
        guard size != cell, size.width > 0, size.height > 0 else { return }
        cell = size
        layOut()
    }

    private func layOut() {
        guard area.width > 0 else { return }
        desk.setArea(
            width: area.width, height: area.height, cellWidth: cell.width, cellHeight: cell.height)
        refresh()
    }

    /// How many lines of a text its window has room for, and its first one.
    func setView(_ window: UInt32, top: Int, rows: Int) {
        desk.setView(window: window, top: UInt32(clamping: top), rows: UInt32(clamping: rows))
        refresh()
    }

    func lines(_ window: UInt32, _ range: Range<Int>) -> [DeskLine] {
        desk.lines(
            window: window, first: UInt32(clamping: range.lowerBound),
            count: UInt32(clamping: range.count))
    }

    func say(_ text: String, error: Bool = false) {
        desk.say(text: text, error: error)
        refresh()
    }

    /// The space a window gives the characters of its terminal: all of it
    /// or, of a conversation, what the agent's popup has room for, a whole
    /// number of rows.
    func room(in frame: CGSize, chat: Bool) -> CGSize {
        guard chat else {
            return CGSize(
                width: max(0, frame.width - 2 * SessionTerminal.margin),
                height: max(0, frame.height - 2 * SessionTerminal.margin))
        }
        let column = CGFloat(Layout.column(centre: Double(frame.width)))
        let rows = max(1, (frame.height * 0.75 / cell.height).rounded(.down))
        return CGSize(width: max(0, column - 2 * Space.x12), height: rows * cell.height)
    }

    // MARK: - What the user does

    /// The text or the cursor of a composer changed in its native field.
    func written(_ window: UInt32, _ text: String, cursor: Int) {
        carryOut(desk.written(window: window, text: text, cursor: UInt32(clamping: cursor)))
    }

    func run(_ command: String) { carryOut(desk.run(command: command)) }
    func click(_ click: DeskClick) { carryOut(desk.click(click: click)) }
    func typed(_ text: String) { carryOut(desk.typed(text: text)) }
    func open(_ ref: SessionRef) { carryOut(desk.open(session: ref.desk)) }

    /// Opens the picker with a link to a machine in it; the user takes it.
    func addMachine(link: String) {
        carryOut(desk.offerLink(link: link))
    }

    func deviceAdded(_ device: DeviceAdded, to machine: HubSession) {
        connector.added(device, to: machine)
    }

    /// Has a machine reached over `ssh` start its hub.
    func start(_ machine: HubSession) { connector.start(machine) }

    /// Asks in a terminal for what `ssh` wants to know about a machine.
    func signIn(to machine: HubSession, with command: [String]) {
        connector.signIn(to: machine, with: command)
    }

    /// Takes a key press before anything else sees it. True when it goes no
    /// further.
    private func keeps(_ event: NSEvent) -> Bool {
        guard let window = MiniphantApp.window, event.window === window,
            window.attachedSheet == nil,
            // Another machine that asks stands over the settings, too.
            app.settings == nil || shown.request != nil
        else { return false }
        // Before the first machine there are only buttons to reach.
        guard !app.machines.isEmpty || shown.picker != nil else { return false }
        if event.type == .keyUp { return keptDown.remove(event.keyCode) != nil }
        // The keys of a word that is being composed are the input method's.
        if DeskField.isComposing(in: window) { return false }
        guard let key = LatinKeys.shared.key(event) else { return false }

        lastEvent += 1
        events.append((lastEvent, event))
        if events.count > 64 { events.removeFirst(events.count - 64) }
        let response = desk.key(key: key, event: lastEvent)
        carryOut(response)
        focusedWindowsTerminal?.takeBack()
        if response.consumed {
            keptDown.insert(event.keyCode)
            return true
        }
        events.removeAll { $0.number == lastEvent }
        keptDown.remove(event.keyCode)
        // Menus and the terminal's own shortcuts.
        if key.cmd { return false }
        switch shown.mode {
        case .prompt, .pick:
            return false
        case .normal, .insert, .program, .visual, .visualLine:
            guard let terminal = focusedTerminal else {
                // Where nothing takes text the key would only beep.
                return !writing
            }
            terminal.focus()
            if terminal.state?.typing == .normal {
                terminal.press(event)
                return true
            }
            return false
        }
    }

    /// The focused window, while it has the keyboard.
    private var focusedWindow: DeskWindow? {
        guard !shown.sidebar.focused, shown.mode != .prompt, shown.mode != .pick else {
            return nil
        }
        return shown.windows.first(where: \.focused)
    }

    /// The focused window's composer has the keyboard; its native field
    /// takes what is typed in Insert mode.
    private var composing: Bool { focusedWindow?.part == .composer }
    private var writing: Bool { composing && focusedWindow?.composer?.insert == true }

    /// The terminal with the keyboard, if one has it.
    private var focusedTerminal: SessionTerminal? {
        guard let window = focusedWindow, window.part == .terminal, !window.frozen else {
            return nil
        }
        return focusedWindowsTerminal
    }

    private var focusedWindowsTerminal: SessionTerminal? {
        guard let window = focusedWindow, case .session(let session, _) = window.view,
            let ref = SessionRef(session)
        else { return nil }
        return terminals[TerminalKey(window: window.id, session: ref)]
    }

    private func take(_ numbers: [UInt64]) -> [NSEvent] {
        let taken = numbers.compactMap { number in
            events.first { $0.number == number }?.event
        }
        events.removeAll { numbers.contains($0.number) }
        return taken
    }

    // MARK: - What the desk asks for

    private func carryOut(_ response: DeskResponse) {
        wait?.cancel()
        wait = nil
        for effect in response.effects { carryOut(effect) }
        if let ms = response.waitMs {
            wait = Task { [weak self] in
                try? await Task.sleep(for: .milliseconds(ms))
                guard !Task.isCancelled, let self else { return }
                self.wait = nil
                self.carryOut(self.desk.timeout())
            }
        }
        refresh()
        retype()
    }

    /// Presses again what was held while it was open who reads it: at the
    /// front of the queue, so that nothing typed since gets ahead, and once
    /// the field that has the keyboard now is there to take it.
    private func retype() {
        guard !retyped.isEmpty else { return }
        if composing, let window = MiniphantApp.window {
            window.layoutIfNeeded()
            if let field = window.contentView?.composer { window.makeFirstResponder(field) }
        }
        for event in retyped.reversed() { NSApp.postEvent(event, atStart: true) }
        retyped = []
    }

    private func carryOut(_ effect: DeskEffect) {
        switch effect {
        case .pass(let window, let numbers):
            let events = take(numbers)
            guard let terminal = terminals.first(where: { $0.key.window == window })?.value
            else { return }
            for event in events {
                terminal.press(event)
                if keptDown.remove(event.keyCode) == nil { terminal.release(event) }
            }
        case .retype(let numbers):
            retyped += take(numbers)
        case .drop(let numbers):
            _ = take(numbers)
        case .start(let window, let machine, let cwd, let harness, let vim):
            start(window: window, machine: machine, cwd: cwd, harness: harness, vim: vim)
        case .close(let session):
            command(on: session) { try await $0.close(session: session.session) }
        case .rename(let session, let name):
            command(on: session) { try await $0.rename(session: session.session, to: name) }
        case .load(let window, let view):
            load(view, into: window)
        case .freeze(let window):
            freeze(window)
        case .scroll(let window, let by):
            move(window, .by(by))
        case .reveal(let window, let seq):
            move(window, .reveal(seq))
        case .listFolders(let machine, let path):
            listFolders(of: machine, in: path)
        case .find(let ask, let session, let text, let query):
            find(query, text: text, in: session, ask: ask)
        case .send(let session, let text):
            send(text, to: session)
        case .stop(let session):
            command(on: session) { try await $0.stop(session: session.session) }
        case .press(let session, let keys):
            command(on: session) { try await $0.press(keys, session: session.session) }
        case .answer(let session, let seen, let keys, let text):
            command(on: session) { [weak self] machine in
                let answered = try await machine.answer(
                    session: session.session, seen: seen, keys: keys, text: text)
                // It asks something else by now.
                if case .changed(let question) = answered { self?.asks(question, in: session) }
            }
        case .loadStep(let session, let seq):
            loadStep(seq, of: session)
        case .askCommands(let session):
            askCommands(of: session)
        case .askQuestion(let session):
            askQuestion(of: session)
        case .attach(let window):
            chooseFiles(for: window)
        case .copy(let text):
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(text, forType: .string)
        case .openConfig:
            openConfig()
        case .settings:
            // From the sheet with the code, for how it is reached from afar.
            app.settings = shown.sheet == nil ? app.lastSettingsPage : .relay
        case .invite(let ask, let machine, let control):
            connector.invite(ask, to: machine, control: control)
        case .closeInvite(let machine, let ticket):
            connector.closeInvite(ticket, of: machine)
        case .introduce(let machine, let ticket, let control, let machines):
            connector.introduce(ticket, of: machine, control: control, to: machines)
        case .findMachines:
            connector.findMachines()
        case .ask(let ask, let peer):
            connector.ask(ask, peer: peer)
        case .sshAdd(let ask, let host):
            connector.addHost(ask, host)
        case .paste(let ask, let link):
            connector.paste(ask, link: link)
        case .acceptAsk(let ask, let both):
            connector.accept(ask, both: both)
        case .cancelAdd(let ask):
            connector.cancel(ask)
        case .runInTerminal(let ask, let window, let machine, let host, _):
            connector.addInTerminal(ask, window: window, machine: machine, host: host)
        case .answerAsk(let machine, let id, let answer):
            connector.answer(id, on: machine, answer)
        case .quit:
            // After the key that asked for it is done with.
            DispatchQueue.main.async { NSApp.terminate(nil) }
        }
    }

    func openConfig() {
        do {
            try config.open()
        } catch {
            say(error.userMessage, error: true)
        }
    }

    private func move(_ window: UInt32, _ goal: ConversationMove.Goal) {
        moves[window] = ConversationMove(goal: goal, count: (moves[window]?.count ?? 0) + 1)
    }

    private func start(
        window: UInt32, machine id: String, cwd: String, harness: String?, vim: Bool
    ) {
        guard let machine = app.machine(id: id) else {
            desk.failed(window: window, problem: notReached)
            return
        }
        Task {
            do {
                let opened = try await machine.newSession(
                    in: cwd, harness: harness, text: nil,
                    viewport: viewport(of: window, chat: harness != nil && options.chat), vim: vim)
                desk.opened(
                    window: window, session: DeskSessionRef(machine: id, session: opened.session))
                machinesChanged()
                loadStartOptions(of: machine.id)
            } catch {
                desk.failed(window: window, problem: error.userMessage)
            }
            refresh()
        }
    }

    /// The size a new terminal will have in its window.
    private func viewport(of window: UInt32, chat: Bool) -> Viewport? {
        guard let frame = shown.windows.first(where: { $0.id == window })?.frame else { return nil }
        let room = room(in: CGSize(width: frame.width, height: frame.height), chat: chat)
        return Viewport(
            cols: UInt16(clamping: max(2, Int(room.width / cell.width))),
            rows: UInt16(clamping: max(2, Int(room.height / cell.height))), dark: Self.dark)
    }

    private var notReached: String {
        L10n.now.t("This machine is not connected", "このマシンは接続されていません")
    }

    /// Has the session's hub do something; a refusal goes to the status line.
    private func command(
        on session: DeskSessionRef, _ run: @escaping (HubSession) async throws -> Void
    ) {
        guard let machine = app.machine(id: session.machine) else { return }
        Task {
            do {
                try await run(machine)
            } catch {
                say(error.userMessage, error: true)
            }
        }
    }

    // MARK: - Messages to agents

    private func send(_ text: String, to session: DeskSessionRef) {
        guard let machine = app.machine(id: session.machine) else {
            desk.unsent(session: session, text: text, problem: notReached)
            return
        }
        let ref = SessionRef(machine: machine.id, session: session.session)
        // Commands never show up among the messages.
        let before = machine.sessionChat(for: ref.session).messages.last { $0.role == .user }
        let message = SentMessage(
            text: text, after: max(before?.seq ?? 0, sent[ref]?.last?.after ?? 0))
        if !text.hasPrefix("/"), !text.hasPrefix("!") {
            sent[ref, default: []].append(message)
        }
        Task {
            do {
                try await machine.prompt(text, session: session.session)
            } catch {
                sent[ref]?.removeAll { $0 == message }
                desk.unsent(session: session, text: text, problem: error.userMessage)
                refresh()
            }
        }
    }

    /// Forgets what was sent to a session once its conversation has it all.
    func settleSent(of ref: SessionRef, in messages: [ChatMessage], working: Bool) {
        guard let sent = sent[ref] else { return }
        if SentMessage.missing(sent, in: messages, working: working).isEmpty {
            self.sent[ref] = nil
        }
    }

    private func askCommands(of session: DeskSessionRef) {
        guard let machine = app.machine(id: session.machine) else { return }
        Task {
            let commands = try? await machine.agentCommands(session: session.session)
            desk.setAgentCommands(session: session, commands: commands ?? [])
            refresh()
        }
    }

    private func askQuestion(of session: DeskSessionRef) {
        guard let machine = app.machine(id: session.machine) else {
            return asks(nil, in: session)
        }
        Task { asks(try? await machine.question(session: session.session), in: session) }
    }

    private func asks(_ question: DeskQuestion?, in session: DeskSessionRef) {
        desk.setQuestion(session: session, question: question)
        refresh()
    }

    private func chooseFiles(for window: UInt32) {
        guard let main = MiniphantApp.window else { return }
        let panel = NSOpenPanel()
        panel.allowsMultipleSelection = true
        panel.canChooseDirectories = false
        panel.prompt = L10n.now.t("Attach", "添付")
        panel.beginSheetModal(for: main) { [weak self] response in
            guard response == .OK else { return }
            self?.attach(panel.urls.map(ComposerDrop.file), to: window)
        }
    }

    /// Brings files to the machine of the window's session, for the message
    /// that is being written.
    func attach(_ files: [ComposerDrop], to window: UInt32) {
        guard case .session(let session, _) = shown.windows.first(where: { $0.id == window })?.view,
            let machine = app.machine(id: session.machine)
        else { return }
        Task {
            for file in files {
                let name = file.name
                // Only one that takes a while is worth a word.
                let slow = Task {
                    try await Task.sleep(for: .seconds(1))
                    say(L10n.now.t("Uploading “\(name)”…", "「\(name)」をアップロード中…"))
                }
                do {
                    let path = try await machine.upload(name: name, data: try await file.data())
                    desk.attached(window: window, name: name, path: path)
                } catch {
                    desk.say(text: "\(name): \(error.userMessage)", error: true)
                }
                slow.cancel()
                refresh()
            }
        }
    }

    // MARK: - Texts

    private func load(_ view: DeskView, into window: UInt32) {
        let lang = app.language.resolved
        Task {
            let text: DeskText
            do {
                switch view {
                case .files(let session, let path):
                    guard let machine = app.machine(id: session.machine) else { return }
                    text = DeskTexts.folder(
                        try await machine.folder(path, session: session.session), in: lang)
                case .file(let session, let path):
                    guard let machine = app.machine(id: session.machine) else { return }
                    text = DeskTexts.file(
                        try await machine.file(path, session: session.session), in: lang)
                case .diff(let session, let turn):
                    guard let machine = app.machine(id: session.machine) else { return }
                    text = DeskTexts.changes(
                        try await machine.changes(session: session.session, turn: turn),
                        turn: turn, in: lang)
                case .empty, .session, .execution, .help:
                    return
                }
            } catch {
                desk.failed(window: window, problem: error.userMessage)
                refresh()
                return
            }
            desk.setText(window: window, text: text)
            refresh()
        }
    }

    private func loadStep(_ seq: UInt64, of session: DeskSessionRef) {
        guard let machine = app.machine(id: session.machine) else {
            desk.setStepDetail(session: session, seq: seq, detail: nil)
            return
        }
        Task {
            var detail: StepDetail?
            do {
                detail = try await machine.stepDetail(session: session.session, seq: seq)
            } catch {
                desk.say(text: error.userMessage, error: true)
            }
            desk.setStepDetail(session: session, seq: seq, detail: detail)
            refresh()
        }
    }

    private func freeze(_ window: UInt32) {
        guard let terminal = terminals.first(where: { $0.key.window == window })?.value else {
            return
        }
        let (rows, cursor) = terminal.lines
        desk.setText(window: window, text: DeskTexts.plain(rows, line: cursor))
    }

    private func listFolders(of machine: String, in path: String) {
        guard let hub = app.machine(id: machine) else { return }
        Task {
            // One that cannot be read has none to offer.
            let folders = (try? await hub.folders(in: path))?.folders.map(\.name) ?? []
            desk.setFolders(machine: machine, path: path, folders: folders)
            refresh()
        }
    }

    private func find(_ query: String, text: Bool, in session: DeskSessionRef, ask: UInt32) {
        guard let machine = app.machine(id: session.machine) else { return }
        Task {
            do {
                let found: [DeskFound] =
                    text
                    ? try await machine.findText(query, session: session.session).matches.map {
                        DeskFound(path: $0.path, line: $0.line, text: $0.text)
                    }
                    : try await machine.findFiles(query, session: session.session).files.map {
                        DeskFound(path: $0, line: nil, text: "")
                    }
                desk.setFound(ask: ask, found: found)
            } catch {
                desk.setFound(ask: ask, found: [])
                desk.say(text: error.userMessage, error: true)
            }
            refresh()
        }
    }

    // MARK: - What is on show

    private func refresh() {
        let before = shown
        let now = desk.shown()
        if now != before { shown = now }
        revision += 1
        if before.picker == nil, now.picker != nil {
            // Folders are proposed as the hub knows them now.
            app.machines.forEach { loadStartOptions(of: $0.id) }
        } else if before.picker != nil, now.picker == nil {
            connector.stopLooking()
        }
        keepTerminals()
        followConversations()
        let held = Set(now.tabs.flatMap(\.held).map(\.window))
        for window in moves.keys where !held.contains(window) { moves[window] = nil }
        app.frontChanged()
        placeKeyboard()
        save()
    }

    /// A terminal for each window on show with a session; those of windows
    /// in other tabs go on, all others end.
    private func keepTerminals() {
        let held = Set(
            shown.tabs.flatMap(\.held).compactMap { held in
                SessionRef(held.session).map { TerminalKey(window: held.window, session: $0) }
            })
        for key in terminals.keys where !held.contains(key) {
            terminals.removeValue(forKey: key)?.close()
        }
        for window in shown.windows {
            guard case .session(let session, _) = window.view, let ref = SessionRef(session),
                let machine = app.machine(id: ref.machine), machine.state == .connected,
                machine.session(id: ref.session) != nil
            else { continue }
            let key = TerminalKey(window: window.id, session: ref)
            if terminals[key] == nil { terminals[key] = attach(key, on: machine) }
        }
    }

    private func attach(_ key: TerminalKey, on machine: HubSession) -> SessionTerminal {
        let terminal = SessionTerminal(control: machine.control) { listener in
            try machine.terminalPipe(
                session: key.session.session, dark: Self.dark, listener: listener)
        }
        terminal.onState = { [weak self] state in
            guard let self else { return }
            self.carryOut(self.desk.setTerminal(session: key.session.desk, info: state))
        }
        terminal.onCell = { [weak self] cell in
            // Out of the layout it is found in, which it changes.
            DispatchQueue.main.async { self?.setCell(cell) }
        }
        terminal.onClick = { [weak self] in
            self?.click(.window(window: key.window, part: .terminal))
        }
        terminal.stage.onWindow = { [weak self] in self?.placeKeyboard() }
        return terminal
    }

    func terminal(of window: UInt32, session: SessionRef) -> SessionTerminal? {
        terminals[TerminalKey(window: window, session: session)]
    }

    private func followConversations() {
        let wanted = Set(
            shown.windows.compactMap { window -> SessionRef? in
                guard let session = window.view.conversation,
                    let ref = SessionRef(session), let machine = app.machine(id: ref.machine),
                    machine.state == .connected, machine.session(id: ref.session)?.chat == true
                else { return nil }
                return ref
            })
        guard wanted != followed else { return }
        for ref in followed.subtracting(wanted) {
            // Kept while the connection is away: it is followed again then.
            guard let machine = app.machine(id: ref.machine), machine.state == .connected else {
                continue
            }
            machine.leave(session: ref.session)
        }
        for ref in wanted.subtracting(followed) {
            guard let machine = app.machine(id: ref.machine) else { continue }
            Task { await machine.follow(session: ref.session) }
        }
        followed = wanted
    }

    /// The machine of the focused window's session.
    var focusedMachine: HubSession? {
        shown.windows.first(where: \.focused)?.view.session.flatMap { app.machine(id: $0.machine) }
    }

    /// The sessions the user has in front of them while the app is.
    var sessionsOnShow: Set<SessionRef> {
        Set(
            shown.windows.compactMap { window in
                if case .session(let session, _) = window.view { SessionRef(session) } else { nil }
            })
    }

    /// Gives the keyboard to what the desk says has it. The picker, the
    /// prompt and the composer take it themselves.
    func placeKeyboard() {
        guard let window = MiniphantApp.window, app.settings == nil,
            window.attachedSheet == nil, shown.mode != .prompt, shown.mode != .pick, !composing
        else { return }
        if let terminal = focusedTerminal {
            terminal.focus()
        } else if keyboard.window === window, !app.machines.isEmpty,
            // A selection in a conversation keeps it, to be copied.
            window.firstResponder is GhosttySurfaceView || window.firstResponder is NSWindow
        {
            window.makeFirstResponder(keyboard)
        }
    }

    private func save() {
        let now = desk.save()
        guard now != saved else { return }
        saved = now
        UserDefaults.standard.set(now, forKey: Self.layoutKey)
    }
}

extension NSView {
    /// The composer in this view that has the keyboard, or is to have it.
    fileprivate var composer: ComposerText? {
        if let field = self as? ComposerText, field.focused { return field }
        return subviews.lazy.compactMap(\.composer).first
    }
}

/// Has the keyboard while no terminal and no field does. The keys go to the
/// desk before they get here, so what arrives is dropped without a beep.
final class KeyboardHolder: NSView {
    override var acceptsFirstResponder: Bool { true }
    override func keyDown(with event: NSEvent) {}
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
}

extension DeskView {
    /// The session it is of.
    var session: DeskSessionRef? {
        switch self {
        case .session(let session, _), .files(let session, _), .file(let session, _),
            .diff(let session, _), .execution(let session):
            session
        case .empty, .help: nil
        }
    }

    /// Of what it shows beside the session's own screen.
    var icon: String? {
        switch self {
        case .files: "folder"
        case .file(_, let path): fileIcon(path: path)
        case .diff: Glyph.fileDiff.rawValue
        case .execution: Glyph.activity.rawValue
        case .help: Glyph.keyboard.rawValue
        case .session, .empty: nil
        }
    }

    /// The session whose messages, or steps, it shows.
    var conversation: DeskSessionRef? {
        switch self {
        case .session(let session, true), .execution(let session): session
        case .session, .files, .file, .diff, .empty, .help: nil
        }
    }
}

/// A session on one of the machines.
struct SessionRef: Hashable, Codable {
    let machine: UUID
    let session: String

    init(machine: UUID, session: String) {
        self.machine = machine
        self.session = session
    }

    init?(_ ref: DeskSessionRef) {
        guard let machine = UUID(uuidString: ref.machine) else { return nil }
        self.init(machine: machine, session: ref.session)
    }

    var desk: DeskSessionRef { DeskSessionRef(machine: machine.uuidString, session: session) }
}
