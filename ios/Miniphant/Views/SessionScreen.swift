import HubSession
import MphantFFI
import SwiftUI

/// One of a session's screens: its conversation or, for a shell, its
/// terminal; and what is pushed over it.
struct SessionPage: View {
    let model: AppModel
    let machine: HubSession
    let session: Session
    let screen: Screen
    /// Kept from when the page came up: on its way out it must not open the
    /// session once more.
    @ViewState private var open: OpenSession?

    private struct InSight: Equatable {
        let session: Session
        let active: Bool
        let connected: Bool
    }

    private var ref: SessionRef { SessionRef(machine: machine.id, session: session.id) }
    private var connected: Bool { machine.state == .connected }

    var body: some View {
        Group {
            if let open {
                switch screen {
                case .session where session.chat:
                    ConversationPage(model: model, machine: machine, session: session, open: open)
                case .execution:
                    ExecutionPage(
                        model: model, session: session, open: open,
                        chat: machine.sessionChat(for: session.id),
                        state: open.state(of: screen) { ExecutionState() }
                    )
                case .subagents:
                    SubagentsPage(
                        model: model, session: session, open: open,
                        place: open.state(of: screen) { RowPlace() })
                case .subagent(_, let id):
                    SubagentPage(
                        model: model, machine: machine, session: session, open: open, id: id,
                        state: open.state(of: screen) { SubagentState() })
                case .files:
                    FilesView(
                        machine: machine, session: session,
                        state: open.state(of: screen) { FilesState() })
                case .changes:
                    DiffView(
                        machine: machine, session: session,
                        state: open.state(of: screen) { ChangesState() })
                case .page:
                    PageScreen(model: model, machine: machine, session: session)
                default:
                    SessionTerminalPage(
                        model: model, machine: machine, session: session, open: open,
                        screen: screen)
                }
            } else {
                Color.clear
            }
        }
        .opensPages(model.links(on: screen, of: session, on: machine))
        .environment(\.sessionFiles, SessionFiles(machine: machine, session: session.id))
        .environment(\.agentWaits, session.status == .blocked)
        .onAppear { if open == nil { open = model.open(ref, on: machine) } }
        .task(id: connected) { if session.chat { machine.follow(session: session.id) } }
        .task(id: InSight(session: session, active: model.active, connected: connected)) {
            if model.active { machine.seen(session: session.id) }
        }
    }
}

/// Everything that can be done with a session, behind the dots of its header.
struct SessionMenu: View {
    let model: AppModel
    let machine: HubSession
    let session: Session
    let dialogs: SessionDialogs
    /// What its terminal shows.
    let state: TerminalState?
    /// Looks for words in the conversation, where it is in front.
    var search: (@MainActor @Sendable () -> Void)?

    var body: some View {
        let ref = SessionRef(machine: machine.id, session: session.id)
        let controls = machine.control && machine.state == .connected
        Menu {
            if session.chat {
                Button("Terminal", symbol: .squareTerminal) {
                    dialogs.run { try await model.openShell(beside: session, on: machine) }
                }
                .disabled(!controls)
                Button("Agent’s screen", symbol: .appWindow) {
                    model.open(.terminal(ref), from: .session(ref))
                }
                let messages = machine.sessionChat(for: session.id).messages
                Button {
                    model.open(.execution(ref), from: .session(ref))
                } label: {
                    Text("Execution")
                    // Nothing to count until the conversation was read.
                    if !messages.isEmpty { Text(verbatim: stepCount(messages)) }
                    Image(menu: .activity)
                }
                if machine.hubProtocol >= 21 {
                    Button {
                        model.open(.subagents(ref), from: .session(ref))
                    } label: {
                        Text("Subagents")
                        if session.subagents > 0 { Text(verbatim: "\(session.subagents)") }
                        Image(menu: .bot)
                    }
                }
            }
            Button("Files", symbol: .folder) {
                model.open(.files(ref), from: .session(ref))
            }
            Button {
                model.open(.changes(ref), from: .session(ref))
            } label: {
                Text("Changes")
                if let changes = session.changes, changes.files > 0 {
                    Text(verbatim: "+\(changes.added) −\(changes.removed)")
                }
                Image(menu: .fileDiff)
            }
            if machine.showsPages {
                Button("Pages", symbol: .globe) { model.choosesPage = (ref, byKey: false) }
            }
            if !session.chat {
                Button("New shell here", symbol: .plus) {
                    guard let folder = session.cwd else { return }
                    dialogs.run { try await model.openShell(in: folder, on: machine) }
                }
                .disabled(!controls || session.cwd == nil)
            }
            Section {
                if let search { Button("Search", symbol: .search, action: search) }
                PinButton(session: session, machine: machine, dialogs: dialogs)
                    .disabled(!controls)
                Button("Rename", symbol: .pencil) { dialogs.rename(session, on: machine) }
                    .disabled(!controls)
                if session.status == .working {
                    Button("Stop", symbol: .circleStop) {
                        dialogs.run { try await machine.stop(session: session.id) }
                    }
                    .disabled(!controls || !session.isInTurn(state))
                }
                Button("Close", symbol: .x, role: .destructive) {
                    dialogs.close(session, on: machine)
                }
                .disabled(!controls)
            }
        } label: {
            IconSpot(symbol: .ellipsis)
        }
        .plainMenu()
        .accessibilityLabel("Actions for \(session.name)")
        .asksToClose(ref, dialogs) { model.closed($0) }
    }
}

/// Keeps a session before the others of its machine, or lets it go again.
struct PinButton: View {
    let session: Session
    let machine: HubSession
    let dialogs: SessionDialogs

    var body: some View {
        Button(session.pinned ? "Unpin" : "Pin", symbol: .pin) {
            dialogs.run { try await machine.pin(session: session.id, !session.pinned) }
        }
    }
}

/// Asks for a session's new name, or whether to end it, and says what went
/// wrong; one for each screen that offers that.
@MainActor
@Observable
final class SessionDialogs {
    fileprivate struct Target {
        let machine: HubSession
        let session: Session
        var ref: SessionRef { SessionRef(machine: machine.id, session: session.id) }
    }

    fileprivate var renamed: Target?
    fileprivate var closed: Target?
    fileprivate var name = ""
    var failure: String?

    func rename(_ session: Session, on machine: HubSession) {
        name = session.name
        renamed = Target(machine: machine, session: session)
    }

    func close(_ session: Session, on machine: HubSession) {
        closed = Target(machine: machine, session: session)
    }

    func run(_ action: @escaping @MainActor () async throws -> Void) {
        Task {
            do {
                try await action()
                failure = nil
            } catch {
                failure = error.userMessage
            }
        }
    }
}

private struct SessionDialogsModifier: ViewModifier {
    @Bindable var dialogs: SessionDialogs
    let ended: (SessionRef) -> Void

    func body(content: Content) -> some View {
        content
            .alert("Rename session", isPresented: renames) {
                TextField("Name", text: $dialogs.name)
                Button("Cancel", role: .cancel) {}
                Button("Save") {
                    guard let target = dialogs.renamed else { return }
                    let name = dialogs.name.trimmingCharacters(in: .whitespacesAndNewlines)
                    dialogs.run {
                        try await target.machine.rename(
                            session: target.session.id, to: name.isEmpty ? nil : name)
                    }
                }
            } message: {
                Text("Leave empty to use the folder’s name.")
            }
            .modifier(ClosesSession(dialogs: dialogs, ref: nil, ended: ended))
    }

    private var renames: Binding<Bool> {
        Binding(
            get: { dialogs.renamed != nil },
            set: { if !$0 { dialogs.renamed = nil } })
    }
}

/// Asks whether to end a session: on an iPad at `ref`'s own row or menu, which
/// the question points at, on a phone once for the whole page.
private struct ClosesSession: ViewModifier {
    let dialogs: SessionDialogs
    /// `nil` is the page.
    let ref: SessionRef?
    let ended: (SessionRef) -> Void

    func body(content: Content) -> some View {
        content
            .asks(
                "Close \(dialogs.closed?.session.name ?? "")?", isPresented: asks, at: ref != nil
            ) {
                if dialogs.closed?.session.worktree == true {
                    Button("End and keep its working tree", role: .destructive) { close() }
                    Button("End and remove it", role: .destructive) {
                        close(removingWorktree: true)
                    }
                } else {
                    Button("Close session", role: .destructive) { close() }
                }
            } message: {
                Text("Its terminal and everything running in it ends.")
            }
    }

    private func close(removingWorktree: Bool = false) {
        guard let target = dialogs.closed else { return }
        dialogs.run {
            try await target.machine.close(
                session: target.session.id, removingWorktree: removingWorktree)
            ended(target.ref)
        }
    }

    private var asks: Binding<Bool> {
        Binding(
            get: { dialogs.closed.map { ref == nil || ref == $0.ref } ?? false },
            set: { if !$0 { dialogs.closed = nil } })
    }
}

extension View {
    func sessionDialogs(_ dialogs: SessionDialogs, ended: @escaping (SessionRef) -> Void)
        -> some View
    {
        modifier(SessionDialogsModifier(dialogs: dialogs, ended: ended))
    }

    /// Where the question whether to end the session points at on an iPad.
    func asksToClose(
        _ ref: SessionRef, _ dialogs: SessionDialogs, ended: @escaping (SessionRef) -> Void
    ) -> some View {
        modifier(ClosesSession(dialogs: dialogs, ref: ref, ended: ended))
    }
}

/// The conversation has the screen; under it what the agent asks, or the
/// composer.
private struct ConversationPage: View {
    let model: AppModel
    let machine: HubSession
    let session: Session
    let open: OpenSession
    @ViewState private var dialogs = SessionDialogs()
    @ViewState private var step: OpenedStep?
    @ViewState private var showsAgent = false
    @ViewState private var typing = false
    @ViewState private var room = CGSize.zero
    @Environment(\.ground) private var ground

    private var ref: SessionRef { open.ref }
    private var live: LiveTerminal { open.live }
    private var reader: QuestionReader { model.reader(for: ref) }
    private var connected: Bool { machine.state == .connected }
    private var controls: Bool { machine.control && connected }
    private var draft: Draft { model.draft(for: ref) }
    /// What the agent says of itself, but for how full its context is.
    private var about: [String] {
        agentAbout(about: live.state?.agent?.about ?? [], context: session.context)
    }

    var body: some View {
        sheets
            .task(id: [session.status == .blocked, connected, model.active]) {
                guard session.status == .blocked else { return reader.forget() }
                guard connected, model.active else { return }
                await reader.read { try await machine.question(session: session.id) }
            }
            // Between two screens an agent shows no field for a moment.
            .task(id: fieldIsGone) {
                open.lost = false
                guard fieldIsGone else { return }
                try? await Task.sleep(for: .seconds(1))
                if !Task.isCancelled { open.lost = true }
            }
            // Put away, it stays away only as long as the agent shows it.
            .onChange(of: dialog == nil) {
                open.hidesDialog = false
                open.wantsDialog = false
                typing = false
            }
            // The reason was read.
            .onDisappear { draft.problem = nil }
            .watchesPages(of: session, open, model)
            .sensoryFeedback(.success, trigger: reader.answers.count)
            .sensoryFeedback(.warning, trigger: session.status) { _, now in now == .blocked }
    }

    private var sheets: some View {
        page
            .sheet(item: $step) { step in
                let steps = machine.sessionChat(for: session.id).messages
                if let message = steps.first(where: { $0.seq == step.id }) {
                    StepSheet(
                        model: model, session: session, open: open, conversation: session.id,
                        step: message, from: .session(ref))
                }
            }
            .sheet(isPresented: $showsAgent) {
                AgentSettings(machine: machine, session: session, about: about, run: run)
            }
            // On a view of its own, so that it can follow the agent's sheet.
            .background { Color.clear.sheet(isPresented: sheetShown) { sheet } }
    }

    private var page: some View {
        VStack(spacing: Space.x8) {
            if !connected {
                ConnectionLine(
                    state: model.stateText(of: machine), connecting: machine.state == .connecting
                )
                .measured(Size.conversation + 2 * Space.x16)
            }
            ConversationView(
                runs: session.runs, working: session.status == .working,
                chat: machine.sessionChat(for: session.id), search: open.search,
                activity: live.state?.agent?.activity, opensSteps: model.preferences.opensSteps,
                answers: reader.answers,
                draft: draft,
                writes: machine.control,
                takeBack: connected
                    ? nil
                    : { message in Task { await model.takeBack(message, to: ref, on: machine) } },
                subagents: session.subagents == 0
                    ? nil
                    : (session.subagents, { model.open(.subagents(ref), from: .session(ref)) }),
                openStep: { step = OpenedStep(id: $0.seq) })
            if let failure = dialogs.failure ?? draft.problem {
                ErrorLine(text: failure).padding(.horizontal, Space.x16)
                    .measured(Size.conversation + 2 * Space.x16)
            }
            PageChips(model: model, open: open).measured(Size.conversation + 2 * Space.x16)
            if showsCard {
                card.measured(Size.conversation + 2 * Space.x16)
            } else {
                ComposerView(
                    model: model, machine: machine, session: session, open: open, draft: draft,
                    about: about, stops: session.isInTurn(live.state), send: send, run: run,
                    stop: { dialogs.run { try await machine.stop(session: session.id) } },
                    openAgent: { showsAgent = true }
                )
                .measured(Size.conversation + 2 * Space.x16)
            }
        }
        .takesFiles(when: machine.control && connected) { files in
            Task { draft.problem = await draft.take(files, to: machine) }
        }
        .toolbar {
            HeaderItem(.topBarTrailing) {
                Capsules {
                    IconButton(.squareTerminal, "Terminal") {
                        dialogs.run { try await model.openShell(beside: session, on: machine) }
                    }
                    .disabled(!controls)
                    SessionMenu(
                        model: model, machine: machine, session: session, dialogs: dialogs,
                        state: live.state
                    ) {
                        open.search.isOpen = true
                    }
                }
            }
        }
        .page {
            PageTitle(agent: session.agent, name: session.name, detail: session.headerDetail)
        }
        .sessionDialogs(dialogs) { model.closed($0) }
        .measuresTerminal(
            live, fontSize: model.preferences.terminalFontSize, room: $room,
            counts: !showsTerminal && !(AgentSheet.hasOwnSize && sheetShown.wrappedValue)
        )
        .showsLive(
            open, colors: ground.terminal, connected: connected,
            renewals: model.renewals[machine.id] ?? 0
        )
        .onAppear(perform: letGo)
        .onChange(of: sheetShown.wrappedValue) { _, shown in if !shown { letGo() } }
        .onChange(of: showsTerminal) { letGo() }
    }

    /// The agent's own screen stands beside this or over it.
    private var showsTerminal: Bool { model.path.contains(.terminal(ref)) }

    private var card: some View {
        QuestionCard(
            machine: machine, session: session, reader: reader,
            room: room.height * 0.85 - 2 * Space.x16,
            showsScreen: {
                if dialog == nil {
                    model.open(.terminal(ref), from: .session(ref))
                } else {
                    open.wantsDialog = true
                }
            }
        )
        .padding(Space.x16)
        .fixedSize(horizontal: false, vertical: true)
        .panel()
        .padding(.horizontal, Space.x16)
        .padding(.bottom, Space.x8)
    }

    // MARK: - The agent's own dialogs

    private var fieldIsGone: Bool {
        guard let state = live.state else { return false }
        return state.input == nil && session.agent != nil && session.status != .working
    }

    /// What the agent opened in place of its text field.
    private var dialog: AgentView.Dialog? {
        AgentView.dialog(live.state, lost: open.lost && fieldIsGone)
    }

    /// Whether the card stands in the composer's place: a question is up.
    private var showsCard: Bool { session.status == .blocked && !reader.isAnswered }

    private var sheetShown: Binding<Bool> {
        Binding(
            get: {
                guard dialog != nil, !open.hidesDialog, !showsAgent, step == nil else {
                    return false
                }
                return showsCard ? open.wantsDialog : true
            },
            set: { shown in
                guard !shown else { return }
                typing = false
                if showsCard { open.wantsDialog = false } else { open.hidesDialog = true }
            })
    }

    @ViewBuilder
    private var sheet: some View {
        @Bindable var preferences = model.preferences
        if let dialog {
            AgentSheet(
                live: live, title: session.runs, agent: session.agent, dialog: dialog,
                height: room.height, controls: controls, keys: RowKey.dialog,
                fontSize: $preferences.terminalFontSize,
                typing: Binding(get: { typing }, set: { typing = $0 && machine.control }),
                touched: claim, close: { sheetShown.wrappedValue = false })
        }
    }

    // MARK: - Sending

    /// Who uses the agent's dialog on its sheet has it in this phone's size.
    private func claim() {
        if machine.control, !model.preferences.terminalKeepsSize { live.fit(true) }
    }

    /// Nobody sees the terminal here any more, unless its own page came up.
    private func letGo() {
        if live.fits, !showsTerminal { live.fitUnseen() }
    }

    /// Submits the message to the agent, once there is a connection; it comes
    /// back into the field when it did not go.
    private func send() {
        guard draft.isReady else { return }
        live.fitUnseen()
        do {
            try model.send(to: ref, on: machine)
            dialogs.failure = nil
        } catch {
            dialogs.failure = error.userMessage
        }
    }

    private func run(_ command: AgentCommand) {
        let draft = draft
        let written = AgentView.isCommand(draft.text) ? draft.text : nil
        live.fitUnseen()
        dialogs.run {
            try await machine.prompt(command.name, session: session.id)
            if draft.text == written { draft.text = "" }
        }
    }
}

/// What is wrong with a machine's connection, over what was last heard.
struct ConnectionLine: View {
    let state: String
    let connecting: Bool

    var body: some View {
        HStack(spacing: Space.x8) {
            if connecting { Spinner() } else { Icon(.wifiOff, size: 16) }
            Text(verbatim: state).type(.caption)
        }
        .foregroundStyle(Theme.secondary)
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, Space.x16)
        .padding(.vertical, Space.x6)
    }
}
