import HubSession
import MphantFFI
import SwiftUI
import UsageRules

private enum SidebarFocus: Hashable { case search, list }

struct SidebarView: View {
    let model: AppModel
    @FocusState private var focus: SidebarFocus?

    var body: some View {
        VStack(spacing: 0) {
            SidebarHeader(model: model)
            SidebarActionButton(model: model).padding(.bottom, Space.x10)
            SidebarTabBar(model: model).padding(.bottom, Space.x10)
            if model.tab == .sessions && model.searching {
                SidebarSearchBar(model: model, focus: $focus)
            }
            SidebarListScroll(model: model, focus: $focus)
            UsageFooter(model: model)
            SidebarSettingsButton(model: model)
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
    }
}

private struct SidebarHeader: View {
    @Environment(\.appLanguage) private var lang
    let model: AppModel
    var body: some View {
        HStack {
            Spacer()
            NotificationBellButton(model: model)
            IconButton(symbol: "sidebar.left", label: lang.localized("Hide sidebar")) {
                model.sidebarHidden = true
            }
        }.frame(height: Size.header)
    }
}

struct NotificationBellButton: View {
    @Environment(\.appLanguage) private var lang
    let model: AppModel
    var body: some View {
        IconButton(
            symbol: model.showingInbox ? "bell.fill" : "bell",
            label: lang.localized("Notifications"), on: model.showingInbox
        ) {
            model.toggleInbox()
        }.overlay(alignment: .topTrailing) {
            if model.inboxCount > 0 { AttentionDot().allowsHitTesting(false) }
        }
    }
}

private struct SidebarTabBar: View {
    @Environment(\.appLanguage) private var lang
    let model: AppModel
    var body: some View {
        Tabs(
            selection: Binding(get: { model.tab }, set: { model.show($0) }),
            items: SidebarTab.allCases.map { TabItem(value: $0, title: $0.title(in: lang)) },
            fills: true
        )
        .transaction { $0.animation = nil }
    }
}

private struct SidebarSettingsButton: View {
    @Environment(\.appLanguage) private var lang
    let model: AppModel
    var body: some View {
        Button(lang.localized("Settings")) {
            model.settings = model.settings == nil ? model.lastSettingsPage : nil
        }
        .buttonStyle(.pill(.plain))
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, Space.x8)
        .padding(.top, Space.x6)
    }
}

private struct SidebarActionButton: View {
    @Environment(\.appLanguage) private var lang
    let model: AppModel
    @ViewBuilder
    var body: some View {
        switch model.tab {
        case .sessions:
            Button {
                model.newSession = true
            } label: {
                wide(lang.localized("New session"))
            }
            .buttonStyle(.pill(.outline, height: Size.newButton))
            .disabled(
                !model.machines.contains(where: \.control)
                    || model.machinesForNewSession.isEmpty)
        case .bots:
            Button {
                model.botSheet = .create
            } label: {
                wide(lang.localized("Import bot"))
            }
            .buttonStyle(.pill(.outline, height: Size.newButton))
            .disabled(model.machinesForNewBot.isEmpty)
        }
    }

    private func wide(_ title: String) -> some View {
        Text(title).frame(maxWidth: .infinity)
    }

}

private struct SidebarSearchBar: View {
    @Environment(\.appLanguage) private var lang
    @Bindable var model: AppModel
    let focus: FocusState<SidebarFocus?>.Binding
    var body: some View {
        TextBox(
            label: lang.localized("Search sessions"), prompt: lang.localized("Search sessions"),
            text: $model.searchText
        )
        .focused(focus, equals: .search)
        .onExitCommand { model.endSearch() }
        .padding(.bottom, Space.x10)
    }

}

private struct SidebarListScroll: View {
    @Environment(\.appLanguage) private var lang
    let model: AppModel
    let focus: FocusState<SidebarFocus?>.Binding
    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                switch model.tab {
                case .sessions: sessions
                case .bots: bots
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
        .focused(focus, equals: .list)
        .onMoveCommand(perform: move)
        .transaction { $0.animation = nil }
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
                    ListNote(lang.localized("No sessions"))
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
                        selected: !model.showingInbox && model.session == ref && !model.newSession,
                        dimmed: machine.state != .connected
                    ) {
                        model.settings = nil
                        model.session = ref
                        focus.wrappedValue = .list
                    }
                }
            }
        }
        if model.isSearching, model.machines.allSatisfy({ model.sessions(of: $0).isEmpty }) {
            ListNote(lang.localized("No matching sessions"))
        }
    }

    // MARK: - Bots

    @ViewBuilder
    private var bots: some View {
        ForEach(model.machines) { machine in
            header(machine)
            MachineNotice(model: model, machine: machine, forSessions: false)
            if machine.state == .connected, machine.bots.isEmpty {
                ListNote(lang.localized("No bots yet"))
            }
            ForEach(
                machine.bots.map { (ref: BotRef(machine: machine.id, bot: $0.name), bot: $0) },
                id: \.ref
            ) { item in
                let ref = item.ref
                let bot = item.bot
                Row(
                    name: bot.title, mark: mark(of: bot, on: machine), activeAt: bot.activeAt,
                    selected: !model.showingInbox && model.bot == ref,
                    dimmed: machine.state != .connected
                ) {
                    model.settings = nil
                    model.bot = ref
                    focus.wrappedValue = .list
                }
                .contextMenu {
                    Button(lang.localized("Memory…")) { model.memory = ref }
                    Button(lang.localized("Export…")) { model.exportBot(ref) }
                    Divider()
                    Group {
                        Button(lang.localized("Edit…")) { model.botSheet = .edit(ref) }
                        Button(lang.localized("New conversation…")) { model.resettingBot = ref }
                        Divider()
                        Button(lang.localized("Remove…")) { model.removingBot = ref }
                    }
                    .disabled(!machine.control)
                }
            }
        }
    }

    /// Waiting for the user says more than working, and a row has one mark.
    private func mark(of bot: Bot, on machine: HubSession) -> Mark {
        if machine.approvals.contains(where: { $0.bot == bot.name }) { return .attention }
        return bot.busy ? .working : .none
    }

    // MARK: - Machines

    /// The machine's name above its rows, only when there is more than one
    /// machine to tell apart.
    @ViewBuilder
    private func header(_ machine: HubSession) -> some View {
        if model.machines.count > 1 {
            SectionHeader(
                title: machine.state == .connected
                    ? machine.name : "\(machine.name) · \(lang.localized("offline"))"
            )
            .padding(.top, machine.id == model.machines.first?.id ? 0 : Space.x6)
            .help(machine.connectionDetail(in: lang))
            .contextMenu {
                if !machine.isLocal {
                    Button(lang.localized("Check connection…")) { model.checking = machine }
                }
                Button(lang.localized("Rename…")) { model.renaming = machine }
                Button(lang.localized("Pair again…")) { model.pairAgain(machine) }
                Button(lang.localized("Voice…")) { model.showVoiceSettings(for: machine) }
                    .disabled(!machine.canChangeVoice)
                if !machine.isLocal {
                    Button(lang.localized("Relay…")) { model.relaying = machine }
                }
                Divider()
                Button(lang.localized("Remove…")) { model.removing = machine }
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

extension HubSession {
    /// Where the machine's hub is and, if it cannot be reached, why.
    func connectionDetail(in lang: AppLanguage.ResolvedLanguage) -> String {
        let address = address ?? lang.localized("No pairing link")
        switch state {
        case .retrying(let reason), .untrusted(let reason): return "\(address)\n\(reason)"
        case .connecting, .connected, .rejected, .linkMissing: return address
        }
    }
}

/// What a machine lists above its sessions or bots while its hub, or herdr
/// on it, cannot be used; nothing when it can.
private struct MachineNotice: View {
    @Environment(\.appLanguage) private var lang
    let model: AppModel
    let machine: HubSession
    /// herdr only matters to sessions.
    let forSessions: Bool

    var body: some View {
        switch machine.state {
        case .connecting:
            LoadingLine(text: lang.localized("Connecting"))
                .padding(.horizontal, Space.x10)
                .padding(.vertical, Space.x6)
        case .rejected, .linkMissing:
            ListNote(lang.localized("This device must be paired again"))
            Button(lang.localized("Pair again")) { model.pairAgain(machine) }
                .buttonStyle(.pill(height: Size.smallButton))
                .padding(.horizontal, Space.x10)
                .padding(.bottom, Space.x6)
        case .untrusted:
            // Pairing again stays in the machine's menu: it is only right
            // after the hub itself was checked.
            ListNote(
                lang.localized(
                    "The hub's certificate does not match the pairing link. Check the hub before pairing again."
                ),
                failed: true)
        case .retrying(let reason):
            if machine.sessions.isEmpty, machine.bots.isEmpty {
                ListNote(reason, failed: true)
            }
        case .connected:
            if forSessions, !machine.herdrOnline {
                ListNote(lang.t("herdr is not running on this machine", "このマシンでherdrが動作していません"))
            }
        }
    }
}

private struct UsagePoll: Equatable {
    let working: [UUID: Int]
    let tick: Int
}

private struct UsageFooter: View {
    @Environment(\.appLanguage) private var lang
    let model: AppModel
    @Environment(\.theme) private var theme
    @ViewState private var tick = 0

    var body: some View {
        if model.showsUsage {
            let connected = model.machines.filter { $0.state == .connected }
            let working = Dictionary(
                uniqueKeysWithValues: connected.map { machine in
                    (machine.id, machine.sessions.filter { $0.state == .working }.count)
                })
            VStack(spacing: Space.x4) {
                if !connected.isEmpty {
                    HStack {
                        DetailText(lang.localized("Usage limits"))
                        Spacer()
                        IconButton(symbol: "arrow.clockwise", label: lang.localized("Refresh")) {
                            tick += 1
                        }
                    }
                }
                ForEach(connected) { machine in
                    ForEach(machine.usage, id: \.engine) { engine in
                        let name = usageEngineName(engine.engine)
                        VStack(alignment: .leading, spacing: Space.x4) {
                            Text(model.machines.count > 1 ? "\(name) · \(machine.name)" : name)
                                .text(.detail, .semibold)
                            ForEach(Array(engine.meters.enumerated()), id: \.offset) { _, meter in
                                usageRow(meter)
                            }
                        }
                        .padding(Space.x8)
                        .background(theme.cardFill, in: RoundedRectangle(cornerRadius: Radius.tab))
                        .overlay(
                            RoundedRectangle(cornerRadius: Radius.tab).strokeBorder(
                                theme.line, lineWidth: Size.line))
                    }
                }
            }
            .transaction { $0.animation = nil }
            .task(id: UsagePoll(working: working, tick: tick)) {
                while !Task.isCancelled && !connected.isEmpty {
                    for machine in connected {
                        guard !Task.isCancelled else { return }
                        await machine.refreshUsage()
                    }
                    try? await Task.sleep(for: .seconds(45))
                }
            }
        }
    }

    private func usageRow(_ meter: UsageMeter) -> some View {
        let left = max(0, 100 - Int(meter.usedPercent))
        let color = left <= 5 ? theme.danger : left <= 20 ? theme.attention : theme.accent
        let label = usageWindowName(meter)
        return HStack(spacing: Space.x4) {
            Text(lang.localized(label))
            GeometryReader { proxy in
                Capsule().fill(theme.fillPressed).overlay(alignment: .leading) {
                    Capsule().fill(color).frame(width: proxy.size.width * CGFloat(left) / 100)
                }
            }.frame(minWidth: 20).frame(height: 4)
            Text("\(left)%").monospacedDigit()
            if let reset = meter.resetsAt {
                DetailText(Self.time(Date(timeIntervalSince1970: TimeInterval(reset))))
            }
        }.text(.detail).lineLimit(1)
    }
    private static func time(_ date: Date) -> String {
        let today = Calendar.current.isDateInToday(date)
        return date.formatted(
            today ? .dateTime.hour().minute() : .dateTime.weekday().hour().minute())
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
