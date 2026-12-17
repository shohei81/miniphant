import MphantFFI
import SwiftUI
import UIKit

/// Bottom tabs Sessions, Bots and Inbox, each a stack of screens.
struct RootView: View {
    @Bindable var model: AppModel

    var body: some View {
        TabView(selection: $model.tab) {
            stack($model.sessionsPath) { SessionsTab(model: model) }
                .tabItem { Label("Sessions", systemImage: "terminal") }
                .tag(AppModel.Tab.sessions)
            stack($model.botsPath) { BotsTab(model: model) }
                .tabItem { Label("Bots", systemImage: "bubble.left") }
                .tag(AppModel.Tab.bots)
            stack($model.inboxPath) { InboxTab(model: model) }
                .tabItem { Label("Inbox", systemImage: "tray") }
                // The attention dot: a blank badge, drawn orange (see init).
                .badge(model.inbox.isEmpty ? nil : " ")
                .tag(AppModel.Tab.inbox)
        }
        .tint(Theme.ink)
        .sheet(item: $model.pairing) { request in
            PairingView(model: model, replaces: request.machine.flatMap(model.machine(id:)))
        }
        .sheet(isPresented: $model.showsSettings) { SettingsView(model: model) }
        .preferredColorScheme(model.themeChoice.scheme)
        .onChange(of: model.tab) { model.frontChanged() }
        .onChange(of: model.sessionsPath) { model.frontChanged() }
        .onChange(of: model.botsPath) { model.frontChanged() }
        .onChange(of: model.inboxPath) { model.frontChanged() }
        .onChange(of: model.showsSettings) { model.frontChanged() }
        .onChange(of: model.pairing?.id) { model.frontChanged() }
    }

    init(model: AppModel) {
        self.model = model
        let appearance = UITabBarAppearance()
        appearance.configureWithDefaultBackground()
        // The system orange is the attention token in both themes.
        let attention = UIColor.systemOrange
        for item in [
            appearance.stackedLayoutAppearance, appearance.inlineLayoutAppearance,
            appearance.compactInlineLayoutAppearance,
        ] {
            item.normal.badgeBackgroundColor = attention
            item.selected.badgeBackgroundColor = attention
        }
        UITabBar.appearance().standardAppearance = appearance
        UITabBar.appearance().scrollEdgeAppearance = appearance
    }

    private func stack<Root: View>(
        _ path: Binding<[Screen]>, @ViewBuilder root: () -> Root
    ) -> some View {
        NavigationStack(path: path) {
            root()
                .screen()
                .toolbar {
                    ToolbarItem(placement: .topBarTrailing) {
                        Button {
                            model.showsSettings = true
                        } label: {
                            Image(systemName: "gearshape")
                        }
                        .accessibilityLabel("Settings")
                    }
                }
                .navigationDestination(for: Screen.self) { screen in
                    ScreenView(model: model, screen: screen)
                }
        }
    }
}

/// A pushed screen, or why it cannot be shown any more.
private struct ScreenView: View {
    let model: AppModel
    let screen: Screen

    var body: some View {
        Group {
            switch screen {
            case .session(let ref):
                if let machine = model.machine(id: ref.machine),
                    let session = machine.session(id: ref.session)
                {
                    SessionScreen(model: model, machine: machine, session: session)
                } else {
                    EmptyLine(text: "This session has ended.")
                }
            case .pane(let ref):
                if let machine = model.machine(id: ref.machine),
                    let session = machine.session(id: ref.session)
                {
                    PaneScreen(machine: machine, session: session)
                } else {
                    EmptyLine(text: "This session has ended.")
                }
            case .bot(let ref):
                if let machine = model.machine(id: ref.machine),
                    let bot = machine.bot(named: ref.bot)
                {
                    BotScreen(model: model, machine: machine, bot: bot)
                } else {
                    EmptyLine(text: "This bot is gone.")
                }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .screen()
    }
}

/// The machines' rows, a section each when more than one is paired.
private struct MachineSections<Item: Identifiable, RowContent: View>: View {
    let model: AppModel
    let items: (MachineConnection) -> [Item]
    let empty: String
    @ViewBuilder let row: (MachineConnection, Item) -> RowContent

    var body: some View {
        ScrollView {
            LazyVStack(spacing: 0) {
                if model.machines.isEmpty {
                    NoMachines(model: model)
                } else if model.machines.allSatisfy({ items($0).isEmpty }) {
                    EmptyLine(text: empty)
                }
                ForEach(model.machines) { machine in
                    let list = items(machine)
                    if model.machines.count > 1 {
                        SectionHeader(
                            text: machine.stateText.map { "\(machine.name) · \($0)" }
                                ?? machine.name)
                    } else if let state = machine.stateText {
                        SectionHeader(text: state)
                    }
                    ForEach(list) { item in
                        row(machine, item)
                    }
                    .opacity(machine.state == .connected ? 1 : 0.5)
                }
            }
        }
        .refreshable { model.reconnectAll() }
    }
}

private struct NoMachines: View {
    let model: AppModel

    var body: some View {
        VStack(alignment: .leading, spacing: Space.x12) {
            Text("No machines yet").font(.title14).foregroundStyle(Theme.ink)
            Text("Pair this phone with the hub on a machine to see its sessions and bots.")
                .font(.control).foregroundStyle(Theme.secondary)
            Button("Pair a machine") { model.pairing = .init() }
                .buttonStyle(.pill(.primary, fullWidth: true))
        }
        .padding(Space.x16)
    }
}

struct SessionsTab: View {
    let model: AppModel

    var body: some View {
        MachineSections(model: model, items: \.sessions, empty: "No sessions") { machine, session in
            NavigationLink(value: Screen.session(SessionRef(machine: machine.id, session: session.id))) {
                TimelineView(.periodic(from: .now, by: 60)) { context in
                    Row(name: session.name, mark: Mark.of(session, now: context.date))
                }
            }
            .buttonStyle(.plain)
        }
        .navigationTitle("Sessions")
    }
}

extension Bot: @retroactive Identifiable {
    public var id: String { name }
}

extension Session: @retroactive Identifiable {}

struct BotsTab: View {
    let model: AppModel

    var body: some View {
        MachineSections(model: model, items: \.bots, empty: "No bots yet") { machine, bot in
            NavigationLink(value: Screen.bot(BotRef(machine: machine.id, bot: bot.name))) {
                TimelineView(.periodic(from: .now, by: 60)) { context in
                    Row(name: bot.title, mark: mark(of: bot, on: machine, now: context.date))
                }
            }
            .buttonStyle(.plain)
        }
        .navigationTitle("Bots")
    }

    private func mark(of bot: Bot, on machine: MachineConnection, now: Date) -> Mark {
        if bot.busy { return .working }
        if machine.approvals.contains(where: { $0.bot == bot.name }) { return .attention }
        return .age(bot.activeAt, now: now)
    }
}

struct InboxTab: View {
    let model: AppModel

    var body: some View {
        ScrollView {
            LazyVStack(spacing: Space.x12) {
                let items = model.inbox
                if items.isEmpty { EmptyLine(text: "Nothing waits for you") }
                ForEach(items) { item in
                    switch item {
                    case .approval(let machine, let approval):
                        ApprovalCard(machine: machine, approval: approval)
                    case .session(let machine, let session):
                        QuestionCard(machine: machine, session: session) {
                            model.show(.session(SessionRef(machine: machine.id, session: session.id)))
                        }
                    }
                }
            }
            .padding(Space.x16)
        }
        .navigationTitle("Inbox")
    }
}
