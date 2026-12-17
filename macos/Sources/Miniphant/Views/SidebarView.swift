import MphantFFI
import SwiftUI
import UsageRules

/// The left rail: the three tabs with the `+` menu beside them, the chosen
/// tab's list, and the way into the settings.
struct SidebarView: View {
    @Bindable var model: AppModel
    @FocusState private var focus: Focus?

    private enum Focus {
        case search, list
    }

    var body: some View {
        VStack(spacing: 0) {
            // The title bar's row, with the traffic lights at its left.
            HStack {
                Spacer()
                IconButton(symbol: "sidebar.left", label: "Hide sidebar") {
                    model.sidebarHidden = true
                }
            }
            .frame(height: Size.header)

            newButton
                .padding(.bottom, Space.x10)

            Tabs(
                // A tab chosen while the settings are open leaves them.
                selection: Binding(get: { model.tab }, set: { model.show($0) }),
                items: SidebarTab.allCases.map { tab in
                    TabItem(
                        value: tab, title: tab.title,
                        attention: tab == .inbox && model.inboxCount > 0)
                },
                fills: true
            )
            .padding(.bottom, Space.x10)

            if model.tab == .sessions, model.searching {
                searchField
            }

            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    switch model.tab {
                    case .sessions: sessions
                    case .bots: bots
                    case .inbox: inbox
                    }
                }
                // A list of its own per tab: rows of different tabs can stand
                // for the same session and must not be taken for each other.
                .id(model.tab)
                .overlayScrollers()
            }
            .clipped()
            .focusable()
            .focusEffectDisabled()
            .focused($focus, equals: .list)
            .onMoveCommand(perform: move)

            if model.showsUsage {
                UsageFooter(model: model)
            }

            Button("Settings") {
                model.settings = model.settings == nil ? model.lastSettingsPage : nil
            }
            .buttonStyle(.pill(.plain))
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, Space.x8)
            .padding(.top, Space.x6)
        }
        .padding(.horizontal, Space.x10)
        .padding(.bottom, Space.x10)
        // Without this the first text control takes the keyboard when the
        // window opens.
        .defaultFocus($focus, .list)
        // The search field goes when it is left empty.
        .onChange(of: focus) {
            if focus != .search, !model.isSearching { model.searching = false }
        }
        .onChange(of: model.searchFocusRequests) {
            focus = .search
        }
        // Asked again each minute while shown, and as soon as a machine
        // connects.
        .task(id: UsagePoll(shown: model.showsUsage, connected: connectedMachines)) {
            guard model.showsUsage else { return }
            while !Task.isCancelled {
                for machine in model.machines where machine.state == .connected {
                    await machine.refreshUsage()
                }
                try? await Task.sleep(for: .seconds(60))
            }
        }
    }

    /// New session on the Sessions tab, New bot on the Bots tab; the inbox
    /// keeps the place empty so the tabs stay where they are.
    @ViewBuilder
    private var newButton: some View {
        switch model.tab {
        case .sessions:
            Button {
                model.newSession = true
            } label: {
                wide("New session")
            }
            .buttonStyle(.pill(.outline, height: Size.newButton))
            .disabled(
                !model.machines.contains(where: \.control)
                    || model.machinesForNewSession.isEmpty)
        case .bots:
            Button {
                model.botSheet = .create
            } label: {
                wide("New bot")
            }
            .buttonStyle(.pill(.outline, height: Size.newButton))
            .disabled(model.machinesForNewBot.isEmpty)
        case .inbox:
            Color.clear.frame(height: Size.newButton)
        }
    }

    private func wide(_ title: String) -> some View {
        Text(title).frame(maxWidth: .infinity)
    }

    private var connectedMachines: [UUID] {
        model.machines.filter { $0.state == .connected }.map(\.id)
    }

    // MARK: - Sessions

    @ViewBuilder
    private var sessions: some View {
        ForEach(model.machines) { machine in
            let sessions = model.sessions(of: machine)
            // A search hides machines without a match.
            if !model.isSearching || !sessions.isEmpty {
                header(machine)
                MachineNotice(model: model, machine: machine, forSessions: true)
                if machine.state == .connected, machine.herdrOnline, machine.sessions.isEmpty {
                    ListNote("No sessions")
                }
                // A hub's ids are only unique on its machine, so a row is
                // told apart by both.
                ForEach(
                    sessions.map {
                        (ref: SessionRef(machine: machine.id, session: $0.id), session: $0)
                    },
                    id: \.ref
                ) { item in
                    let ref = item.ref
                    let session = item.session
                    Row(
                        name: session.name, mark: session.state.mark,
                        activeAt: session.activeAt,
                        selected: model.session == ref && !model.newSession,
                        dimmed: machine.state != .connected
                    ) {
                        model.settings = nil
                        model.session = ref
                        focus = .list
                    }
                }
            }
        }
        if model.isSearching, model.machines.allSatisfy({ model.sessions(of: $0).isEmpty }) {
            ListNote("No matching sessions")
        }
    }

    private var searchField: some View {
        TextBox(label: "Search sessions", prompt: "Search sessions", text: $model.searchText)
            .focused($focus, equals: .search)
            .onExitCommand { model.endSearch() }
            .padding(.bottom, Space.x10)
    }

    // MARK: - Bots

    @ViewBuilder
    private var bots: some View {
        ForEach(model.machines) { machine in
            header(machine)
            MachineNotice(model: model, machine: machine, forSessions: false)
            if machine.state == .connected, machine.bots.isEmpty {
                ListNote("No bots yet")
            }
            ForEach(
                machine.bots.map { (ref: BotRef(machine: machine.id, bot: $0.name), bot: $0) },
                id: \.ref
            ) { item in
                let ref = item.ref
                let bot = item.bot
                Row(
                    name: bot.title, mark: mark(of: bot, on: machine), activeAt: bot.activeAt,
                    selected: model.bot == ref, dimmed: machine.state != .connected
                ) {
                    model.settings = nil
                    model.bot = ref
                    focus = .list
                }
                .contextMenu {
                    Button("Memory…") { model.memory = ref }
                    Button("Export…") { model.exportBot(ref) }
                    Divider()
                    Group {
                        Button("Edit…") { model.botSheet = .edit(ref) }
                        Button("New conversation…") { model.resettingBot = ref }
                        Divider()
                        Button("Remove…") { model.removingBot = ref }
                    }
                    .disabled(!machine.control)
                }
            }
        }
    }

    /// Waiting for the user says more than working, and a row has one mark.
    private func mark(of bot: Bot, on machine: MachineConnection) -> Mark {
        if machine.approvals.contains(where: { $0.bot == bot.name }) { return .attention }
        return bot.busy ? .working : .none
    }

    // MARK: - Inbox

    @ViewBuilder
    private var inbox: some View {
        let approvals = model.approvals.map { (item: InboxItem.approval($0.ref), pending: $0) }
        let waiting = model.waiting.map { (item: InboxItem.session($0.ref), entry: $0) }
        ForEach(approvals, id: \.item) { row in
            let item = row.item
            let pending = row.pending
            Row(
                name: "\(pending.asker): \(pending.approval.title)",
                activeAt: pending.approval.activeAt, selected: model.inboxFocus == item
            ) {
                model.settings = nil
                model.inboxFocus = item
                focus = .list
            }
        }
        ForEach(waiting, id: \.item) { row in
            let item = row.item
            let entry = row.entry
            Row(
                name: entry.session.name, activeAt: entry.session.activeAt,
                selected: model.inboxFocus == item
            ) {
                model.settings = nil
                model.inboxFocus = item
                focus = .list
            }
        }
    }

    // MARK: - Machines

    /// The machine's name above its rows, only when there is more than one
    /// machine to tell apart.
    @ViewBuilder
    private func header(_ machine: MachineConnection) -> some View {
        if model.machines.count > 1 {
            SectionHeader(
                title: machine.state == .connected ? machine.name : "\(machine.name) · offline"
            )
            .padding(.top, machine.id == model.machines.first?.id ? 0 : Space.x6)
            .help(machine.connectionDetail)
            .contextMenu {
                if !machine.isLocal {
                    Button("Check connection…") { model.checking = machine }
                }
                Button("Rename…") { model.renaming = machine }
                Button("Pair again…") { model.pairAgain(machine) }
                Button("Voice…") { model.showVoiceSettings(for: machine) }
                    .disabled(!machine.canChangeVoice)
                if !machine.isLocal {
                    Button("Relay…") { model.relaying = machine }
                }
                Divider()
                Button("Remove…") { model.removing = machine }
            }
        }
    }

    // MARK: - Keyboard

    /// The arrow keys move through the list on show.
    private func move(_ direction: MoveCommandDirection) {
        let offset: Int
        switch direction {
        case .up: offset = -1
        case .down: offset = 1
        default: return
        }
        switch model.tab {
        case .sessions:
            model.selectSession(offset: offset)
        case .bots:
            let refs = model.machines.flatMap { machine in
                machine.bots.map { BotRef(machine: machine.id, bot: $0.name) }
            }
            model.settings = nil
            model.bot = stepped(model.bot, in: refs, by: offset)
        case .inbox:
            let items =
                model.approvals.map { InboxItem.approval($0.ref) }
                + model.waiting.map { InboxItem.session($0.ref) }
            model.settings = nil
            model.inboxFocus = stepped(model.inboxFocus, in: items, by: offset)
        }
    }

    private func stepped<Item: Equatable>(_ current: Item?, in items: [Item], by offset: Int)
        -> Item?
    {
        guard !items.isEmpty else { return current }
        guard let index = current.flatMap(items.firstIndex(of:)) else {
            return offset > 0 ? items.first : items.last
        }
        return items[min(max(index + offset, 0), items.count - 1)]
    }
}

extension MachineConnection {
    /// Where the machine's hub is and, if it cannot be reached, why.
    var connectionDetail: String {
        let address = address ?? "No pairing link"
        switch state {
        case .retrying(let reason), .untrusted(let reason): return "\(address)\n\(reason)"
        case .connecting, .connected, .rejected, .linkMissing: return address
        }
    }
}

/// What a machine lists above its sessions or bots while its hub, or herdr
/// on it, cannot be used; nothing when it can.
private struct MachineNotice: View {
    let model: AppModel
    let machine: MachineConnection
    /// herdr only matters to sessions.
    let forSessions: Bool

    var body: some View {
        switch machine.state {
        case .connecting:
            LoadingLine(text: "Connecting")
                .padding(.horizontal, Space.x10)
                .padding(.vertical, Space.x6)
        case .rejected, .linkMissing:
            ListNote("This device must be paired again")
            Button("Pair again") { model.pairAgain(machine) }
                .buttonStyle(.pill(height: Size.smallButton))
                .padding(.horizontal, Space.x10)
                .padding(.bottom, Space.x6)
        case .untrusted:
            // Pairing again stays in the machine's menu: it is only right
            // after the hub itself was checked.
            ListNote(
                "The hub's certificate does not match the pairing link. Check the hub before pairing again.",
                failed: true)
        case .retrying(let reason):
            if machine.sessions.isEmpty, machine.bots.isEmpty {
                ListNote(reason, failed: true)
            }
        case .connected:
            if forSessions, !machine.herdrOnline {
                ListNote("herdr is not running on this machine")
            }
        }
    }
}

/// When the sidebar asks the hubs for their usage again.
private struct UsagePoll: Hashable {
    let shown: Bool
    let connected: [UUID]
}

/// What is left of each engine's usage windows, a line per engine, below
/// the list. With several machines, each line says which.
private struct UsageFooter: View {
    let model: AppModel

    var body: some View {
        let machines = model.machines.filter { $0.state == .connected && !$0.usage.isEmpty }
        if !machines.isEmpty {
            VStack(alignment: .leading, spacing: Space.x2) {
                ForEach(machines) { machine in
                    ForEach(machine.usage, id: \.engine) { engine in
                        let name = usageEngineName(engine.engine)
                        HStack(alignment: .firstTextBaseline, spacing: Space.x6) {
                            Text(machines.count > 1 ? "\(name) on \(machine.name)" : name)
                                .text(.detail, .semibold)
                            DetailText(usageLine(engine.meters, time: Self.time))
                        }
                        .lineLimit(1)
                        .help(Self.recorded(engine))
                    }
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, Space.x10)
            .padding(.vertical, Space.x6)
        }
    }

    private static func time(_ date: Date) -> String {
        let today = Calendar.current.isDateInToday(date)
        return date.formatted(
            today ? .dateTime.hour().minute() : .dateTime.weekday().hour().minute())
    }

    private static func recorded(_ engine: EngineUsage) -> String {
        let at = Date(timeIntervalSince1970: TimeInterval(engine.asOf))
        let name = usageEngineName(engine.engine)
        return "As \(name) last recorded it, \(at.formatted(.relative(presentation: .named)))"
    }
}

extension EngineUsage {
    var meters: [UsageMeter] {
        windows.map {
            UsageMeter(
                minutes: $0.minutes, models: $0.models, usedPercent: $0.usedPercent,
                resetsAt: $0.resetsAt)
        }
    }
}

/// A line of the list that is not a row: why there are none, or what is
/// wrong with the machine.
private struct ListNote: View {
    let text: String
    var failed = false

    init(_ text: String, failed: Bool = false) {
        self.text = text
        self.failed = failed
    }

    var body: some View {
        Group {
            if failed {
                ErrorLine(message: text, style: .detail)
            } else {
                DetailText(text)
            }
        }
        .lineLimit(4)
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, Space.x10)
        .padding(.vertical, Space.x6)
    }
}
