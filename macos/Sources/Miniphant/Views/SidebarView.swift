import MphantFFI
import SwiftUI

/// The left rail: inbox, search, and every session grouped by machine and
/// workspace.
struct SidebarView: View {
    @Bindable var model: AppModel
    @FocusState private var focus: Field?
    @ViewState private var newName = ""

    private enum Field {
        case search, sessions
    }

    var body: some View {
        VStack(spacing: 0) {
            rail
            sessionList
        }
        // Without this the search field, as the first control, takes the
        // keyboard when the window opens.
        .defaultFocus($focus, .sessions)
        .onChange(of: model.searchFocusRequests) {
            focus = .search
        }
        .alert("Rename Machine", isPresented: presenting($model.renaming), presenting: model.renaming) {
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

    /// The fixed top of the sidebar; only the sessions below it scroll.
    private var rail: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text("Sessions")
                .font(.title3.weight(.semibold))
                .padding(.horizontal, 8)
                .padding(.bottom, 6)
            RailButton(title: "New machine", systemImage: "plus") {
                model.pairing = .add
            }
            RailButton(
                title: "Inbox", systemImage: "tray", count: model.waiting.count,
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
                        MachineRows(model: model, machine: machine, workspaces: workspaces)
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
        .focused($focus, equals: .sessions)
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

    @ViewBuilder
    private func machineMenu(_ machine: MachineConnection) -> some View {
        Button("Rename…") { model.renaming = machine }
        Button("Pair Again…") { model.pairing = .repair(machine) }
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
            machine.herdrOnline ? ("Connected", .secondary) : ("herdr offline", .orange)
        case .retrying: ("Reconnecting…", .orange)
        case .needsPairing: ("Not paired", .red)
        }
    }

    private var detail: String {
        let address = machine.address ?? "No pairing link"
        switch machine.state {
        case .retrying(let reason), .needsPairing(let reason): return "\(address)\n\(reason)"
        case .connecting, .connected: return address
        }
    }
}

/// What is listed under a machine: its sessions by workspace, or why there
/// are none.
private struct MachineRows: View {
    let model: AppModel
    let machine: MachineConnection
    let workspaces: [AppModel.WorkspaceGroup]

    var body: some View {
        switch machine.state {
        case .needsPairing(let reason):
            VStack(alignment: .leading, spacing: 6) {
                Text("This device must be paired again.")
                Text("Reason: \(reason)")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                Button("Pair Again…") { model.pairing = .repair(machine) }
            }
            .padding(.vertical, 2)
        case .connecting, .retrying, .connected:
            if case .retrying(let reason) = machine.state, machine.sessions.isEmpty {
                note(reason)
            } else if !machine.herdrOnline {
                note("herdr is not running on this machine.")
            } else if machine.sessions.isEmpty, machine.state == .connected {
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

    private func note(_ text: String) -> some View {
        Text(text)
            .font(.callout)
            .foregroundStyle(.secondary)
            .selectionDisabled()
    }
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
