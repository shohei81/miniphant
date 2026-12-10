import MphantFFI
import SwiftUI

/// The left rail. Two tabs: every session, grouped by machine and workspace
/// under an inbox and a search field, and the roster of bots by machine.
struct SidebarView: View {
    @Bindable var model: AppModel
    @FocusState private var focus: Field?
    @ViewState private var newName = ""

    private enum Field {
        case search, list
    }

    var body: some View {
        VStack(spacing: 0) {
            Picker("Show", selection: $model.tab) {
                Text("Sessions").tag(SidebarTab.sessions)
                Text("Bots").tag(SidebarTab.bots)
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .padding(.horizontal, 10)
            .padding(.bottom, 8)

            switch model.tab {
            case .sessions:
                sessionsRail
                sessionList
            case .bots:
                botsRail
                botList
            }
        }
        // Without this the search field, as the first text control, takes
        // the keyboard when the window opens.
        .defaultFocus($focus, .list)
        .onChange(of: model.searchFocusRequests) {
            focus = .search
        }
        .alert(
            "Rename Machine", isPresented: presenting($model.renaming), presenting: model.renaming
        ) {
            machine in
            TextField("Name", text: $newName)
            Button("Rename") { model.rename(machine, to: newName) }
            Button("Cancel", role: .cancel) {}
        } message: { _ in
            Text("The name is only used in this app. Leave it empty to use the hub's name.")
        }
        .onChange(of: model.renaming?.id) {
            newName = model.renaming?.customName ?? ""
        }
        .confirmationDialog(
            "Remove “\(model.removing?.name ?? "")”?", isPresented: presenting($model.removing),
            presenting: model.removing
        ) { machine in
            Button("Remove", role: .destructive) { model.remove(machine) }
        } message: { _ in
            Text(
                "Its pairing link is deleted from the Keychain. To stop the hub from accepting the link, also run “mphantd revoke” on that machine."
            )
        }
    }

    // MARK: - Sessions

    /// The fixed top of the Sessions tab; only the sessions below it scroll.
    private var sessionsRail: some View {
        VStack(alignment: .leading, spacing: 2) {
            RailButton(title: "New machine", systemImage: "plus") {
                model.pairing = .add
            }
            RailButton(
                title: "Inbox", systemImage: "tray", count: model.inboxCount,
                selected: model.selection == .inbox
            ) {
                model.selection = .inbox
            }
            searchField
                .padding(.top, 6)
        }
        .padding(.horizontal, 10)
        .padding(.bottom, 6)
    }

    private var sessionList: some View {
        List(selection: $model.selection) {
            ForEach(model.machines) { machine in
                let workspaces = model.workspaces(of: machine)
                // A search hides machines without a match.
                if !model.isSearching || !workspaces.isEmpty {
                    Section {
                        SessionRows(model: model, machine: machine, workspaces: workspaces)
                    } header: {
                        MachineHeader(machine: machine)
                            .contextMenu { machineMenu(machine) }
                    }
                }
            }

            if model.isSearching, model.machines.allSatisfy({ model.workspaces(of: $0).isEmpty }) {
                Text("No matching sessions")
                    .foregroundStyle(.secondary)
            }
        }
        .listStyle(.sidebar)
        .focused($focus, equals: .list)
    }

    private var searchField: some View {
        HStack(spacing: 6) {
            Image(systemName: "magnifyingglass")
                .foregroundStyle(.secondary)
            TextField("Search", text: $model.searchText)
                .textFieldStyle(.plain)
                .focused($focus, equals: .search)
                .onExitCommand { model.searchText = "" }
            if !model.searchText.isEmpty {
                Button {
                    model.searchText = ""
                } label: {
                    Image(systemName: "xmark.circle.fill")
                        .foregroundStyle(.secondary)
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Clear search")
            }
        }
        .padding(.vertical, 4)
        .padding(.horizontal, 6)
        .background(.quaternary.opacity(0.6), in: RoundedRectangle(cornerRadius: 6))
    }

    // MARK: - Bots

    private var botsRail: some View {
        RailButton(title: "New bot", systemImage: "plus") {
            model.botSheet = .create
        }
        .disabled(model.machinesForNewBot.isEmpty)
        .help(
            model.machinesForNewBot.isEmpty
                ? "Needs a connected machine this device may control" : "Define a bot on a machine"
        )
        .padding(.horizontal, 10)
        .padding(.bottom, 6)
    }

    private var botList: some View {
        List(selection: $model.selection) {
            ForEach(model.machines) { machine in
                Section {
                    BotRows(model: model, machine: machine)
                } header: {
                    MachineHeader(machine: machine)
                        .contextMenu { machineMenu(machine) }
                }
            }
        }
        .listStyle(.sidebar)
        .focused($focus, equals: .list)
    }

    // MARK: - Machines

    @ViewBuilder
    private func machineMenu(_ machine: MachineConnection) -> some View {
        Button("Rename…") { model.renaming = machine }
        Button("Pair Again…") { model.pairing = .repair(machine) }
        Button("Voice…") { model.voiceSettings = .init(machine: machine) }
            .disabled(!machine.canChangeVoice)
        Divider()
        Button("Remove…", role: .destructive) { model.removing = machine }
    }

    private func presenting(_ item: Binding<MachineConnection?>) -> Binding<Bool> {
        Binding(get: { item.wrappedValue != nil }, set: { if !$0 { item.wrappedValue = nil } })
    }
}

/// A machine's name and the state of its hub connection.
private struct MachineHeader: View {
    let machine: MachineConnection

    var body: some View {
        HStack(spacing: 6) {
            Text(machine.name)
                .lineLimit(1)
            Spacer(minLength: 4)
            Text(status.text)
                .font(.caption)
                .foregroundStyle(status.color)
                .lineLimit(1)
        }
        .padding(.trailing, 8)
        .help(detail)
        .accessibilityElement(children: .combine)
    }

    private var status: (text: String, color: Color) {
        switch machine.state {
        case .connecting: ("Connecting…", .secondary)
        case .connected:
            if !machine.herdrOnline {
                ("herdr offline", .orange)
            } else {
                (machine.control ? "Connected" : "Read-only", .secondary)
            }
        case .retrying: ("Reconnecting…", .orange)
        case .rejected, .linkMissing: ("Not paired", .red)
        case .untrusted: ("Not trusted", .red)
        }
    }

    private var detail: String {
        let address = machine.address ?? "No pairing link"
        switch machine.state {
        case .retrying(let reason), .untrusted(let reason): return "\(address)\n\(reason)"
        case .connecting, .connected, .rejected, .linkMissing: return address
        }
    }
}

/// What a machine lists instead of sessions or bots while its hub cannot be
/// used; nothing when it can.
private struct MachineNotice: View {
    let model: AppModel
    let machine: MachineConnection

    var body: some View {
        switch machine.state {
        case .rejected, .linkMissing:
            VStack(alignment: .leading, spacing: 6) {
                Text("This device must be paired again.")
                Button("Pair Again…") { model.pairing = .repair(machine) }
            }
            .padding(.vertical, 2)
            .selectionDisabled()
        case .untrusted:
            // Pairing again stays in the context menu: it is only right after
            // the hub itself was checked.
            note(
                "The hub's certificate does not match the pairing link. Check the hub before pairing again."
            )
        case .retrying(let reason):
            if machine.sessions.isEmpty { note(reason) }
        case .connected:
            if !machine.herdrOnline { note("herdr is not running on this machine.") }
        case .connecting:
            EmptyView()
        }
    }
}

/// A machine's sessions by workspace, or why there are none.
private struct SessionRows: View {
    let model: AppModel
    let machine: MachineConnection
    let workspaces: [AppModel.WorkspaceGroup]

    var body: some View {
        MachineNotice(model: model, machine: machine)
        if machine.state == .connected, machine.herdrOnline, machine.sessions.isEmpty {
            note("No sessions")
        }
        ForEach(workspaces) { workspace in
            Label(workspace.name, systemImage: "folder")
                .font(.subheadline)
                .foregroundStyle(.secondary)
                .selectionDisabled()
            ForEach(workspace.sessions, id: \.id) { session in
                SessionRow(session: session)
                    .padding(.leading, 12)
                    .tag(
                        SidebarSelection.session(
                            SessionRef(machine: machine.id, session: session.id)))
            }
        }
    }
}

/// A machine's bots, or why there are none.
private struct BotRows: View {
    let model: AppModel
    let machine: MachineConnection

    var body: some View {
        MachineNotice(model: model, machine: machine)
        if machine.state == .connected, machine.bots.isEmpty {
            note("No bots")
        }
        ForEach(machine.bots, id: \.name) { bot in
            let ref = BotRef(machine: machine.id, bot: bot.name)
            BotRow(bot: bot)
                .tag(SidebarSelection.bot(ref))
                .contextMenu {
                    Group {
                        Button("Edit…") { model.botSheet = .edit(ref) }
                        Button("New Conversation…") { model.resettingBot = ref }
                        Divider()
                        Button("Remove…", role: .destructive) { model.removingBot = ref }
                    }
                    .disabled(!machine.control)
                }
        }
    }
}

private func note(_ text: String) -> some View {
    Text(text)
        .font(.callout)
        .foregroundStyle(.secondary)
        .lineLimit(4)
        .selectionDisabled()
}

/// Status dot, agent name and terminal title.
struct SessionRow: View {
    let session: Session

    var body: some View {
        HStack(spacing: 8) {
            StatusDot(status: session.state)
            VStack(alignment: .leading, spacing: 1) {
                Text(session.agent)
                    .lineLimit(1)
                Text(session.displayTitle)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .truncationMode(.middle)
            }
        }
        .padding(.vertical, 1)
        .accessibilityElement(children: .combine)
        .accessibilityValue(session.state.label)
    }
}

/// Title, engine and model, how many routines, and a spinner while it works.
private struct BotRow: View {
    let bot: Bot

    var body: some View {
        HStack(spacing: 8) {
            VStack(alignment: .leading, spacing: 1) {
                Text(bot.title)
                    .lineLimit(1)
                Text("\(bot.engineLabel) · \(routines)")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }
            Spacer(minLength: 4)
            if bot.busy {
                ProgressView()
                    .controlSize(.small)
                    .help("Working")
            }
        }
        .padding(.vertical, 1)
        .accessibilityElement(children: .combine)
        .accessibilityValue(bot.busy ? "Working" : "")
    }

    private var routines: String {
        switch bot.routines.count {
        case 0: "no routines"
        case 1: "1 routine"
        case let count: "\(count) routines"
        }
    }
}

struct StatusDot: View {
    let status: SessionStatus

    var body: some View {
        Group {
            // "Unknown" is drawn hollow so it does not read as idle.
            if status == .unknown {
                Circle().strokeBorder(status.color, lineWidth: 1.5)
            } else {
                Circle().fill(status.color)
            }
        }
        .frame(width: 9, height: 9)
        .help(status.label)
        .accessibilityLabel(status.label)
    }
}

/// A full-width action at the top of the sidebar, optionally showing a count
/// and a selected state.
private struct RailButton: View {
    let title: String
    let systemImage: String
    var count = 0
    var selected = false
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 8) {
                Image(systemName: systemImage)
                    .foregroundStyle(.tint)
                    .frame(width: 18)
                Text(title)
                Spacer()
                if count > 0 {
                    Text(count, format: .number)
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(.white)
                        .padding(.horizontal, 6)
                        .padding(.vertical, 1)
                        .background(.orange, in: Capsule())
                }
            }
            .padding(.vertical, 5)
            .padding(.horizontal, 8)
            .background(
                selected ? AnyShapeStyle(.quaternary) : AnyShapeStyle(.clear),
                in: RoundedRectangle(cornerRadius: 6)
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityValue(count > 0 ? "\(count) waiting for you" : "")
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}
