import Foundation
import MphantFFI
import Observation

/// One paired machine: its hub connection and what the hub reports, as the
/// macOS and iOS apps both keep it. What differs between them is the
/// `HubSessionDelegate` each passes in, and how each shows a terminal
/// (`Terminals.swift`).
@MainActor
@Observable
public final class HubSession: Identifiable {
    public enum State: Equatable {
        case connecting
        case connected
        /// The connection failed and the client core is retrying; `trouble` is
        /// what kind of reason that has.
        case retrying(reason: String, trouble: Away)
        /// Miniphant on the machine is too old for this app: it has to be
        /// updated there. The client core looks again now and then.
        case outdated
        /// The hub no longer knows this device, e.g. after a revoke.
        case rejected
        /// The hub's certificate is not the one this device was paired with.
        case untrusted(reason: String)
        /// Over SSH: the machine was reached, but its hub does not run. The
        /// client core looks again; joining the machine again starts it.
        case hubStopped
        /// Over SSH: the machine shows another key than the one the user said
        /// yes to. Connect with `hostKey` only once the user checked the
        /// fingerprint.
        case hostKeyChanged(hostKey: String, fingerprint: String)
        /// Over SSH: the machine did not take the key or the password.
        case signInRefused
        /// Over the system's `ssh`: it has something to ask the user, such as
        /// a password. Run `command` in a terminal window, then
        /// `reconnect()`; nothing is tried before that.
        case needsPerson(command: [String])
        /// Over the system's `ssh`: it refuses the machine, which shows
        /// another host key than the one it is known by.
        case hostRefused
        /// The login is from before machines found each other by themselves,
        /// and leads nowhere now: the machine has to be paired again.
        case loginOutdated
        /// The app has no usable login for this machine.
        case loginMissing
    }

    public nonisolated let id: UUID
    /// The name the user gave this machine; the hub's own name otherwise.
    public var customName: String?
    public private(set) var state: State
    /// Tells the machine from every other, however it is reached: what
    /// `invitationMachineId`, `Enrolled.machineId` and `SshJoined.machineId`
    /// say of it too. A login takes the place of this entry's only when it has
    /// the same, never because of a name. Also known for a `loginOutdated`;
    /// `nil` without a login.
    public private(set) var machineId: String?
    /// True when the hub runs on this device.
    public private(set) var isLocal = false
    /// The host it is reached at over SSH, as the user knows it.
    public private(set) var host: String?
    /// Where the machine is looked for, as its login names it; empty over SSH
    /// and for the hub on this device.
    public private(set) var addresses: [String] = []
    /// How the machine is reached; `nil` while it is not connected.
    public private(set) var route: Route?
    /// What the machine calls itself, with a number behind it while another
    /// machine of the app has that name (`otherNames`).
    public private(set) var hubName: String?
    /// The same as the hub said it last.
    @ObservationIgnored private var reportedName: String?
    /// Whether this device may type and start sessions there.
    public private(set) var control = true
    /// The protocol the hub speaks, as it said last; 0 until then.
    public private(set) var hubProtocol: UInt32 = 0
    /// Whether the hub has listed its sessions since the machine was paired
    /// or the app started; until it has, one that is not listed has not
    /// ended.
    public private(set) var knowsSessions = false
    /// By number. What was last heard while the connection is down.
    public private(set) var sessions: [Session] = []
    /// What the machine last told of the limits of its agents' accounts and of
    /// what is paid by key, from `refreshUsage()`, for `usageOverview`. Kept
    /// while it is away.
    public private(set) var usageAnswer: MachineUsage?
    /// The devices paired with the machine; `nil` until they are known, and
    /// always where this one has no control.
    public private(set) var devices: [DeviceInfo]?
    /// When the machine is kept awake and what is done about it, from
    /// `refreshAwake()`; `nil` until it is known, and where the hub is too old.
    public private(set) var awake: Awake?
    /// Another machine that asks to be let in to this one now.
    public private(set) var wantsIn: WantsIn?
    /// The machine id the hub is announced with on the local network while
    /// this app has it visible.
    public private(set) var visibleAs: String?

    /// The names of the app's other machines. A hub can call itself what it
    /// likes, also later: two machines must never look the same.
    @ObservationIgnored public var otherNames: (() -> [String])?
    /// Runs after every hub event.
    @ObservationIgnored public var onChange: (() -> Void)?
    /// Runs with the sessions of every hub update.
    @ObservationIgnored public var onSessions: (([Session]) -> Void)?
    /// Runs when what the hub reported is gone: the connection was replaced
    /// or ended for good.
    @ObservationIgnored public var onReset: (() -> Void)?
    @ObservationIgnored public var onNotice: ((Notice) -> Void)?
    /// Runs when notices, by id, were seen on any device.
    @ObservationIgnored public var onNoticesSeen: (([UInt64]) -> Void)?
    /// Runs when another device was paired with the machine.
    @ObservationIgnored public var onDeviceAdded: ((DeviceAdded) -> Void)?
    /// Runs when this device is given other machines of the user's, by the
    /// app whose code it came with, or because a machine that was let in here
    /// lets it in as well. Enroll without a question:
    /// `enrollWithAll(_:on:name:kind:known:)`.
    @ObservationIgnored public var onIntroduced: (([Introduced]) -> Void)?
    /// Runs with the prompts to a session, given to `sendPrompt`, that the hub
    /// has not answered yet, in order, whenever they change. One that is
    /// missing now was submitted, or came back.
    @ObservationIgnored public var onPrompts: ((_ session: String, [WaitingPrompt]) -> Void)?
    /// Runs with prompts that are not sent any more, before `onPrompts` goes
    /// without them: they belong into the composer again. The reason is about
    /// the first; there is none when the machine was only disconnected here.
    @ObservationIgnored public var onReturned:
        ((_ session: String, [WaitingPrompt], Unsent?) -> Void)?

    /// What to show for something the user said in a session; as it is without.
    @ObservationIgnored public var said: ((_ session: String, String) -> String)?

    /// Conversations of the sessions a view follows, by session id.
    @ObservationIgnored private var chats: [String: ChatLog] = [:]
    /// What the hub was last asked about each of them. Following and leaving
    /// one take turns, so that a late leave cannot undo a follow.
    @ObservationIgnored private var turns: [String: Task<Void, Never>] = [:]
    /// What `onPrompts` said last, by session. Gone with the hub object, and
    /// so given back before that is let go.
    @ObservationIgnored private var prompts: [String: [WaitingPrompt]] = [:]
    /// Sessions a notice came about that was not seen here since.
    @ObservationIgnored private var noticed: Set<String> = []
    @ObservationIgnored private var hub: Hub?
    /// The hub is to be visible on the local network.
    @ObservationIgnored private var visible = false
    @ObservationIgnored private(set) var device: Device
    /// Connects once more, the way the hub is reached.
    @ObservationIgnored private var checkOnce: (@Sendable () async throws -> ConnectionCheck)?
    /// Identifies the current hub so late events of a replaced one are dropped.
    @ObservationIgnored private var generation = 0
    /// Counts the times the hub was reached: each conversation is asked for
    /// once on every connection.
    @ObservationIgnored private var connection = 0
    @ObservationIgnored private let delegate: any HubSessionDelegate

    /// `login` is `nil` when the app has none for this machine; `device` is
    /// this device's own end, one for the whole app; `hubName` what the
    /// machine last called itself, until it says so again.
    public init(
        id: UUID, customName: String?, hubName: String? = nil, login: String?, device: Device,
        delegate: any HubSessionDelegate
    ) {
        self.id = id
        self.customName = customName
        self.hubName = hubName
        self.device = device
        self.delegate = delegate
        state = .loginMissing
        if let login { connectStored(login) { try connect(login: login) } }
    }

    /// Connects with what was stored, or says why that does not do.
    func connectStored(_ login: String, _ connect: () throws -> Void) {
        machineId = storedMachineId(login: login)
        do {
            try connect()
        } catch LinkError.Old {
            state = .loginOutdated
        } catch {
            // One that cannot be read is as good as none.
        }
    }

    public var name: String {
        customName ?? hubName ?? host ?? "Machine"
    }

    /// True in the states that end the connection for good: nothing more
    /// arrives until the machine is paired again.
    public var isStopped: Bool {
        switch state {
        case .rejected, .untrusted, .loginMissing, .loginOutdated, .hostKeyChanged,
            .signInRefused, .hostRefused:
            true
        case .connecting, .connected, .retrying, .outdated, .hubStopped, .needsPerson: false
        }
    }

    public func session(id: String) -> Session? {
        sessions.first { $0.id == id }
    }

    // MARK: - The connection

    /// Replaces the hub connection with one for `login`; with `device` when
    /// another one got it than the entry has had.
    public func connect(login: String, device: Device? = nil) throws {
        let device = device ?? self.device
        self.device = device
        try connect(login: login, host: nil) {
            try await checkConnection(login: login, device: device)
        } dial: {
            try Hub.connect(login: login, device: device, observer: $0)
        }
    }

    /// Replaces the hub connection with the one `dial` makes; `check` tries
    /// the same way once. `host` for one over SSH.
    func connect(
        login: String, host: String?,
        check: @escaping @Sendable () async throws -> ConnectionCheck,
        dial: (any HubObserver) throws -> Hub
    ) throws {
        let machineId = try loginMachineId(login: login)
        // What this machine last reported stays while a connection to the
        // same machine is made anew; only another machine clears it.
        let sameMachine = self.machineId == machineId
        generation += 1
        let generation = generation
        let observer = HubEvents { [weak self] event in
            guard let self, self.generation == generation else { return }
            self.handle(event)
        }
        let hub = try dial(observer)
        delegate.dialled(hub)
        returnPrompts()
        self.hub = hub
        self.machineId = machineId
        self.host = host
        isLocal = host == nil && loginIsLocal(login: login)
        addresses = host == nil ? linkAddresses(link: login) : []
        checkOnce = check
        if visible { hub.setVisible(on: true) }
        state = .connecting
        forget()
        if !sameMachine {
            usageAnswer = nil
            devices = nil
        }
        onReset?()
    }

    /// Drops the connection; the client core stops when its hub is released.
    public func disconnect() {
        generation += 1
        returnPrompts()
        hub = nil
        route = nil
        wantsIn = nil
        visibleAs = nil
    }

    /// Retries a failed connection now instead of after the backoff.
    public func reconnect() {
        hub?.reconnect()
    }

    /// Connects once more, apart from the live connection, from whatever
    /// network this device is on now: the route and access it got, or what
    /// to check. A success also retries the live connection at once. Over
    /// SSH what is in the way is thrown.
    public func check() async throws -> ConnectionCheck {
        guard let checkOnce else { throw HubError.Closed(message: delegate.noLogin) }
        let check = try await checkOnce()
        if case .reached = check { hub?.reconnect() }
        return check
    }

    /// The hub connection, for the commands: each fails at once while it is
    /// down.
    func liveHub() throws -> Hub {
        guard let hub else { throw HubError.Rejected(message: delegate.notPaired) }
        return hub
    }

    /// The same where this device has control, now.
    var controlledHub: Hub? { state == .connected && control ? hub : nil }

    // MARK: - Sessions

    /// What sessions can be started with on the machine: the harnesses, the
    /// installed ones first, and folders, the likeliest first.
    public func startOptions() async throws -> StartOptions {
        try await liveHub().startOptions()
    }

    /// The folders in `path`, an absolute folder of the machine or `~`.
    public func folders(in path: String) async throws -> Folders {
        try await liveHub().folders(path: path)
    }

    /// Folders below the home folder of the machine whose name has the last of
    /// `words`, as far as a moment goes: while there may be `more`, ask again.
    /// Only for a hub of protocol 23. A new search has the one before refused.
    public func findFolders(_ words: String, limit: UInt32 = 50) async throws -> FoundFolders {
        try await liveHub().findFolders(query: words, limit: limit)
    }

    /// Opens a session in `folder`, running `harness` or, without one, a
    /// shell, sends `text` to it first, and returns it with why `text` was
    /// not sent when it was not. Without `model` and `effort` the harness
    /// decides. With `vim`, its text field starts in its Vim mode, this once.
    /// With `resume`, the harness goes on with that conversation of its own,
    /// in the folder it has. With `worktree`, it works in a working tree of
    /// its own of the repository `folder` is in.
    public func newSession(
        in folder: String, harness: String?, model: String? = nil, effort: String? = nil,
        text: String?, viewport: Viewport? = nil, vim: Bool, resume: String? = nil,
        worktree: NewWorktree? = nil, was: String? = nil
    ) async throws -> OpenedSession {
        try await liveHub().newSession(
            new: NewSession(
                cwd: folder, harness: harness, model: model, effort: effort, text: text,
                viewport: viewport, vim: vim, resume: resume, worktree: worktree, was: was))
    }

    /// What the harnesses of the machine kept of earlier conversations and
    /// can go on with, the one used last first.
    public func conversations(limit: UInt32 = 300) async throws -> [Conversation] {
        try await liveHub().conversations(limit: limit)
    }

    /// Those of them in which the user or the agent said `words`, the one used
    /// last first, as far as two seconds go. Only for a hub of protocol 21. A
    /// new search has the one before refused.
    public func findConversations(_ words: String, limit: UInt32 = 50) async throws
        -> FoundConversations
    {
        try await liveHub().findConversations(query: words, limit: limit)
    }

    /// Has the session's agent go on with another model or effort; what is
    /// `nil` stays.
    public func setModel(session: String, model: String?, effort: String?) async throws {
        try await liveHub().setModel(session: session, model: model, effort: effort)
    }

    /// Writes the session's conversation into a file on its machine, for
    /// another agent to read, and returns its absolute path there.
    public func writeConversation(session: String) async throws -> String {
        try await liveHub().writeConversation(session: session)
    }

    /// Opens a session in which the harness's own command installs it or
    /// signs the user in, and which ends with that command.
    public func setUpAgent(
        _ harness: String, step: SetUpStep, viewport: Viewport? = nil
    ) async throws -> OpenedSession {
        try await liveHub().setUpAgent(harness: harness, step: step, viewport: viewport)
    }

    /// Ends the session: its terminal and every program in it. With
    /// `removingWorktree` the working tree the hub made for it goes too, or
    /// the hub says why not, and the session goes on.
    public func close(session: String, removingWorktree: Bool = false) async throws {
        try await liveHub().closeSession(session: session, removeWorktree: removingWorktree)
    }

    /// Gives the session a name; `nil` or an empty one takes it back.
    public func rename(session: String, to name: String?) async throws {
        let name = name?.trimmingCharacters(in: .whitespacesAndNewlines)
        try await liveHub().renameSession(
            session: session, name: name?.isEmpty == false ? name : nil)
    }

    /// Keeps the session before the others of its machine, on every device,
    /// or lets it go again.
    public func pin(session: String, _ on: Bool) async throws {
        try await liveHub().pinSession(session: session, on: on)
    }

    /// Says the session is on screen here, with the app in front. Call it
    /// whenever that is so and something about the session changed; the hub
    /// hears it when that is news there: the session is done, or a notice
    /// came about it.
    public func seen(session: String) {
        guard state == .connected, let hub,
            self.session(id: session)?.status == .done || noticed.contains(session)
        else { return }
        noticed.remove(session)
        Task { try? await hub.seen(session: session) }
    }

    /// The slash commands the session's agent knows, as its own menu lists
    /// them. Empty when there is nothing to read now: ask again later.
    public func agentCommands(session: String) async throws -> [AgentCommand] {
        try await liveHub().agentCommands(session: session)
    }

    /// Stops what the session's agent does now.
    public func stop(session: String) async throws {
        try await liveHub().stop(session: session)
    }

    /// Submits a prompt to the session's agent, in place of what stands in
    /// its own field, or a command line to a shell.
    public func prompt(_ text: String, session: String) async throws {
        try await liveHub().prompt(session: session, text: text)
    }

    /// Submits a prompt as `prompt(_:session:)` does, now or once the machine
    /// is there again, and returns the key that names it. `onPrompts` and
    /// `onReturned` say what becomes of it.
    public func sendPrompt(_ text: String, session: String) throws -> UInt64 {
        let generation = generation
        let listener = PromptEvents { [weak self] event in
            guard let self, self.generation == generation else { return }
            switch event {
            case .waiting(let prompts):
                self.prompts[session] = prompts.isEmpty ? nil : prompts
                self.onPrompts?(session, prompts)
            case .returned(let prompts, let why):
                self.onReturned?(session, prompts, why)
            }
        }
        return try liveHub().sendPrompt(session: session, text: text, listener: listener)
    }

    /// Takes a prompt back that waits, and returns whether it did: not once
    /// it went out.
    public func takeBack(prompt key: UInt64) async -> Bool {
        guard let hub else { return false }
        return await hub.cancelPrompt(key: key)
    }

    private func returnPrompts() {
        let returned = prompts
        prompts = [:]
        for (session, prompts) in returned {
            onReturned?(session, prompts, prompts[0].sent ? .unknown : nil)
        }
    }

    public func press(_ keys: [String], session: String) async throws {
        try await liveHub().keys(session: session, keys: keys)
    }

    /// What a blocked session asks now, read from its terminal.
    public func question(session: String) async throws -> Question? {
        try await liveHub().question(session: session)
    }

    /// Presses `keys` if the session still asks the question `seen`, then
    /// types `text`, for a choice that takes own words.
    public func answer(
        session: String, seen: String, keys: [String], text: String? = nil
    ) async throws -> Answered {
        try await liveHub().answer(session: session, seen: seen, keys: keys, text: text)
    }

    /// The end of the session's terminal, scrollback included, as text.
    public func read(session: String, lines: UInt32) async throws -> String {
        try await liveHub().read(session: session, lines: lines)
    }

    // MARK: - Conversations

    /// The conversation of a session this device follows; empty until
    /// `follow(session:)` has loaded it.
    public func sessionChat(for session: String) -> ChatLog {
        if let chat = chats[session] { return chat }
        let chat = ChatLog { [weak self] in self?.said?(session, $0) ?? $0 }
        chats[session] = chat
        return chat
    }

    /// Has the hub send a session's conversation, now and after every
    /// reconnect until `leave(session:)`: the end of it, then each change.
    /// Called again, it asks only if that failed.
    public func follow(session: String) {
        let chat = sessionChat(for: session)
        let connection = connection
        guard chat.askedOn != connection || chat.failure != nil else { return }
        chat.askedOn = connection
        guard state == .connected, let hub else { return }
        let generation = generation
        let listener = SessionChatEvents { [weak self, weak chat] event in
            guard let self, let chat, self.generation == generation,
                self.chats[session] === chat
            else { return }
            switch event {
            case .message(let message): chat.apply(message)
            case .cleared: chat.clear()
            }
        }
        chat.beginLoading()
        takeTurn(session) { [self] in
            // Not once it was left, or asked for on a new connection.
            let isAwaited = { self.chats[session] === chat && chat.askedOn == connection }
            guard isAwaited() else { return }
            do {
                let history = try await hub.followSession(
                    session: session, limit: 1000, listener: listener)
                if isAwaited() { chat.finishLoading(history) }
            } catch {
                if isAwaited() { chat.failLoading(error.userMessage) }
            }
        }
    }

    /// Stops following a session's conversation and forgets it: the hub
    /// numbers its messages anew each time it is followed. Also while the
    /// connection is down, or the client core would follow it on the next.
    public func leave(session: String) {
        guard chats.removeValue(forKey: session) != nil, let hub else { return }
        takeTurn(session) { try? await hub.leaveSession(session: session) }
    }

    private func takeTurn(_ session: String, _ ask: @escaping @MainActor () async -> Void) {
        let before = turns[session]
        turns[session] = Task {
            await before?.value
            await ask()
        }
    }

    /// The agents that the session's agent started, the latest first. Each
    /// one's conversation is followed, read and left as that of the session
    /// `<session>/<id>`. Only for a hub of protocol 21.
    public func subagents(of session: String) async throws -> [Subagent] {
        try await liveHub().subagents(session: session)
    }

    /// The whole of a step in the session's conversation: what went into it,
    /// and what came out.
    public func stepDetail(session: String, seq: UInt64) async throws -> StepDetail {
        try await liveHub().stepDetail(session: session, seq: seq)
    }

    // MARK: - Files

    /// One folder of the session's working folder, `path` relative to it.
    public func folder(_ path: String, session: String) async throws -> Folder {
        try await liveHub().files(session: session, path: path)
    }

    public func file(_ path: String, session: String) async throws -> FileText {
        try await liveHub().readFile(session: session, path: path)
    }

    /// The files whose path matches `query` loosely, the best first.
    public func findFiles(_ query: String, session: String, limit: UInt32 = 200) async throws
        -> FoundFiles
    {
        try await liveHub().findFiles(session: session, query: query, limit: limit)
    }

    /// The lines of the files there that contain `query`.
    public func findText(_ query: String, session: String, limit: UInt32 = 200) async throws
        -> FoundText
    {
        try await liveHub().findText(session: session, query: query, limit: limit)
    }

    /// What changed in the session's folder: its working tree, or a turn.
    public func changes(session: String, turn: UInt32?) async throws -> Changes {
        try await liveHub().diff(session: session, turn: turn)
    }

    /// A file as it is, e.g. a picture a message names: `path` relative to
    /// the session's working folder or, with control access, absolute.
    public func download(session: String, path: String) async throws -> Data {
        try await liveHub().download(session: session, path: path)
    }

    /// Puts a file of this device on the machine for an agent to read, and
    /// returns its absolute path there, to name in a prompt. Cancelling the
    /// task takes the file back.
    public func upload(name: String, data: Data) async throws -> String {
        let hub = try liveHub()
        let cancellation = Cancellation()
        return try await withTaskCancellationHandler {
            try await hub.upload(name: name, data: data, cancellation: cancellation)
        } onCancel: {
            cancellation.cancel()
        }
    }

    // MARK: - Pages

    /// What programs of the machine serve as web pages: for a session, or all of them.
    /// Only for a hub of protocol 24, and with control access.
    public func pages(session: String?) async throws -> [Page] {
        try await liveHub().pages(session: session)
    }

    /// Leads a web view of this device to the machine's pages, by the same ports. It is
    /// open as long as somebody has it.
    public func pageDoor() throws -> PageDoor { try liveHub().pageDoor(way: .ports) }

    // MARK: - The machine

    /// What this device and the hub know of what may be wrong, also while
    /// there is no connection: `diagnosisText` makes a text of it. `nil` once
    /// nothing more is tried. It pings the hub, so ask for it only while it is
    /// on show.
    public func diagnose() async -> Diagnosis? { await hub?.diagnose() }

    /// Asks the hub again what is left of the limits and what was paid. Keeps
    /// what it said last when it cannot answer now.
    public func refreshUsage() async {
        guard state == .connected, let hub else { return }
        guard let answer = try? await hub.usageAnswer(zone: TimeZone.current.identifier),
            !Task.isCancelled, self.hub === hub
        else { return }
        usageAnswer = MachineUsage(
            machine: id.uuidString, answer: answer,
            receivedAt: UInt64(Date().timeIntervalSince1970))
    }

    /// Says a notice was seen here: its notification was opened, or shown
    /// while the app was in front.
    public func seenNotice(_ id: UInt64) {
        guard state == .connected, let hub else { return }
        Task { try? await hub.seenNotice(notice: id) }
    }

    // MARK: - Devices

    /// Has the machine let one more device in, for ten minutes: show the link
    /// as a code. `onDeviceAdded` says when it was used. Without `control` the
    /// device may only watch and read.
    public func invite(control: Bool) async throws -> DeviceInvited {
        try await liveHub().invite(control: control)
    }

    /// Takes an invitation back, whose code is not on show any more.
    public func closeInvite(_ ticket: UInt64) {
        guard let hub else { return }
        Task { try? await hub.closeInvite(ticket: ticket) }
    }

    /// Hands the device that came with the code `ticket` (`DeviceAdded.ticket`)
    /// the machines `others`, with the same access as here, and returns those
    /// it has now. Only once the user saw which device came and said so.
    /// Takes up to half a minute or so.
    public func introduce(ticket: UInt64, control: Bool, to others: [HubSession]) async throws
        -> [HubSession]
    {
        let reached = others.compactMap { other in other.hub.map { (other, $0) } }
        let has = try await liveHub().introduce(
            ticket: ticket, control: control, others: reached.map(\.1))
        return zip(reached, has).filter(\.1).map(\.0.0)
    }

    /// Asks again for the devices paired with the machine. Keeps what is
    /// known when the hub cannot answer now.
    public func refreshDevices() async {
        guard state == .connected, control, let hub else { return }
        guard let devices = try? await hub.devices(), self.hub === hub else { return }
        if self.devices != devices { self.devices = devices }
        onChange?()
    }

    /// Until it is asked for again: it is out of date by then.
    public func forgetAwake() {
        if awake != nil { awake = nil }
    }

    /// Asks what is done about keeping the machine awake now, from now on as
    /// `when` has it.
    public func refreshAwake(when: AwakeWhen? = nil) async {
        guard state == .connected, control, let hub else { return }
        let awake = try? await hub.awake(when: when)
        guard self.hub === hub, self.awake != awake else { return }
        self.awake = awake
    }

    public func rename(device: String, to name: String) async throws {
        devices = try await liveHub().renameDevice(from: device, to: name)
    }

    /// Ends a device's pairing with this machine and its connections, which
    /// may be this one.
    public func revoke(device: String) async throws {
        devices = try await liveHub().revokeDevice(name: device)
    }

    /// Answers the machine that wants in (`wantsIn`).
    public func answer(ask: UInt64, _ answer: AskAnswer) async throws {
        try await liveHub().answerAsk(ask: ask, answer: answer)
    }

    /// Lets other machines on the local network see this one, or no longer,
    /// also after the connection was made anew. For the hub on this device.
    public func setVisible(_ on: Bool) {
        guard visible != on else { return }
        visible = on
        hub?.setVisible(on: on)
    }

    // MARK: - Hub events

    private func handle(_ event: HubEvents.Event) {
        if case .status = event {
            let route = hub?.route()
            if self.route != route { self.route = route }
        }
        switch event {
        case .status(.connecting):
            state = .connecting
        case .status(.connected):
            state = .connected
            connection += 1
            Task { await refreshDevices() }
            // What was said while the connection was down is only in the
            // history; the hub follows a session for a connection's length.
            for (session, chat) in chats where chat.askedOn != nil { follow(session: session) }
        case .status(.retrying(let reason, let trouble)):
            state = .retrying(reason: reason, trouble: trouble)
        case .status(.outdated):
            state = .outdated
        case .status(.hubStopped):
            state = .hubStopped
        case .status(.hostKeyChanged(let hostKey, let fingerprint)):
            stop(.hostKeyChanged(hostKey: hostKey, fingerprint: fingerprint))
        case .status(.signInRefused):
            stop(.signInRefused)
        case .status(.needsPerson(let command)):
            state = .needsPerson(command: command)
        case .status(.hostRefused):
            stop(.hostRefused)
        case .status(.rejected):
            stop(.rejected)
        case .status(.untrusted(let reason)):
            stop(.untrusted(reason: reason))
        case .machine(let machine):
            apply(machine)
        case .notice(let notice):
            if let session = notice.session { noticed.insert(session) }
            onNotice?(notice)
        case .noticesSeen(let ids):
            onNoticesSeen?(ids)
        case .route(let route):
            if self.route != route { self.route = route }
        case .login(let login):
            // Kept in place of the old one, so the next start goes there.
            delegate.keep(login, for: id)
            if host == nil { addresses = linkAddresses(link: login) }
            let device = device
            checkOnce = { try await checkConnection(login: login, device: device) }
        case .deviceAdded(let device):
            onDeviceAdded?(device)
            Task { await refreshDevices() }
        case .introduced(let machines):
            onIntroduced?(machines)
        case .letBack(let back):
            onIntroduced?([back])
        case .asked(let ask):
            wantsIn = ask
        case .visible(let peer):
            visibleAs = peer
        }
        onChange?()
    }

    /// The client core has given up for good, so what it reported is gone.
    private func stop(_ state: State) {
        self.state = state
        hub = nil
        forget()
        usageAnswer = nil
        devices = nil
        awake = nil
        onReset?()
    }

    private func forget() {
        route = nil
        wantsIn = nil
        visibleAs = nil
        sessions = []
        knowsSessions = false
        chats = [:]
        turns = [:]
        noticed = []
    }

    private func apply(_ machine: Machine) {
        // Assigning notifies observers even when nothing changed, and hubs
        // repeat snapshots; only real changes should redraw the sidebar.
        if reportedName != machine.name {
            reportedName = machine.name
            let free = freeMachineName(name: machine.name, taken: otherNames?() ?? [])
            if hubName != free { hubName = free }
        }
        if hubProtocol != machine.protocol { hubProtocol = machine.protocol }
        if control != machine.control { control = machine.control }
        if !control, devices != nil { devices = nil }
        if sessions != machine.sessions { sessions = machine.sessions }
        if !knowsSessions { knowsSessions = true }
        noticed.formIntersection(machine.sessions.map(\.id))
        onSessions?(machine.sessions)
    }
}

/// Receives hub callbacks on the client core's threads and replays them, in
/// order, on the main actor.
private final class HubEvents: HubObserver {
    enum Event: Sendable {
        case status(Status)
        case machine(Machine)
        case notice(Notice)
        case noticesSeen([UInt64])
        case route(Route)
        /// The hub is reached with this login from now on.
        case login(String)
        case deviceAdded(DeviceAdded)
        case introduced([Introduced])
        case letBack(Introduced)
        case asked(WantsIn?)
        case visible(String?)
    }

    private let deliver: @MainActor @Sendable (Event) -> Void

    init(deliver: @escaping @MainActor @Sendable (Event) -> Void) {
        self.deliver = deliver
    }

    func statusChanged(status: Status) {
        post(.status(status))
    }

    func machineChanged(machine: Machine) {
        post(.machine(machine))
    }

    func notice(notice: Notice) {
        post(.notice(notice))
    }

    func noticesSeen(notices: [UInt64]) {
        post(.noticesSeen(notices))
    }

    func routeChanged(route: Route) {
        post(.route(route))
    }

    func loginChanged(login: String) {
        post(.login(login))
    }

    func deviceAdded(device: DeviceAdded) {
        post(.deviceAdded(device))
    }

    func introduced(machines: [Introduced]) {
        post(.introduced(machines))
    }

    func letBack(back: Introduced) {
        post(.letBack(back))
    }

    func asked(ask: WantsIn?) {
        post(.asked(ask))
    }

    func visible(peer: String?) {
        post(.visible(peer))
    }

    private func post(_ event: Event) {
        // The main queue is serial, which keeps events in the hub's order.
        DispatchQueue.main.async { [deliver] in
            MainActor.assumeIsolated { deliver(event) }
        }
    }
}

/// Hears what becomes of the prompts to one session on the client core's
/// threads and replays it, in order, on the main actor.
private final class PromptEvents: PromptListener {
    enum Event: Sendable {
        case waiting([WaitingPrompt])
        case returned([WaitingPrompt], Unsent)
    }

    private let deliver: @MainActor @Sendable (Event) -> Void

    init(deliver: @escaping @MainActor @Sendable (Event) -> Void) {
        self.deliver = deliver
    }

    func waiting(prompts: [WaitingPrompt]) {
        post(.waiting(prompts))
    }

    func returned(prompts: [WaitingPrompt], why: Unsent) {
        post(.returned(prompts, why))
    }

    private func post(_ event: Event) {
        DispatchQueue.main.async { [deliver] in
            MainActor.assumeIsolated { deliver(event) }
        }
    }
}

/// Hears one followed session's conversation on the client core's threads
/// and replays it, in order, on the main actor.
private final class SessionChatEvents: SessionChatListener {
    enum Event: Sendable {
        case message(ChatMessage)
        case cleared
    }

    private let deliver: @MainActor @Sendable (Event) -> Void

    init(deliver: @escaping @MainActor @Sendable (Event) -> Void) {
        self.deliver = deliver
    }

    func message(message: ChatMessage) {
        post(.message(message))
    }

    func cleared() {
        post(.cleared)
    }

    private func post(_ event: Event) {
        // The same serial queue as the hub's other events, so a message
        // never overtakes the history it follows.
        DispatchQueue.main.async { [deliver] in
            MainActor.assumeIsolated { deliver(event) }
        }
    }
}
