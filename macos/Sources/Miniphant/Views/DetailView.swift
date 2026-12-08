import MphantFFI
import SwiftUI

/// The pane next to the sidebar: the selected session or bot, the inbox, or
/// why there is nothing to show.
struct DetailView: View {
    let model: AppModel

    var body: some View {
        if model.windowOpen {
            content
        } else {
            // Nobody is looking: no attach client, no polling.
            Color.clear
        }
    }

    @ViewBuilder
    private var content: some View {
        switch model.selection {
        case .inbox:
            InboxView(model: model)
        case .session(let ref):
            if let machine = model.machine(id: ref.machine) {
                sessionDetail(ref, on: machine)
            } else {
                noSelection
            }
        case .bot(let ref):
            if let machine = model.machine(id: ref.machine) {
                if machine.isStopped {
                    StoppedMachineView(model: model, machine: machine)
                } else {
                    BotDetailView(model: model, machine: machine, ref: ref)
                }
            } else {
                noSelection
            }
        case nil:
            noSelection
        }
    }

    @ViewBuilder
    private func sessionDetail(_ ref: SessionRef, on machine: MachineConnection) -> some View {
        if machine.isStopped {
            StoppedMachineView(model: model, machine: machine)
        } else if let session = machine.session(id: ref.session) {
            SessionContentView(model: model, machine: machine, session: session)
                // A fresh view per session, so each gets its own terminal.
                .id(ref)
                .navigationTitle(session.agent)
                .navigationSubtitle(
                    "\(machine.name) · \(session.workspace) · \(session.displayTitle)")
        } else if !machine.herdrOnline {
            ContentUnavailableView(
                "herdr Is Not Running", systemImage: "moon.zzz",
                description: Text("“\(machine.name)” is reachable, but herdr is not running there.")
            )
        } else if machine.state == .connected {
            ContentUnavailableView(
                "Session Ended", systemImage: "terminal",
                description: Text("This session no longer exists on “\(machine.name)”."))
        } else {
            ConnectingView(machine: machine)
        }
    }

    @ViewBuilder
    private var noSelection: some View {
        if model.machines.isEmpty {
            ContentUnavailableView {
                Label("No Machines", systemImage: "desktopcomputer")
            } description: {
                Text("Pair a machine that runs mphantd to see its agent sessions here.")
            } actions: {
                Button("New Machine…") { model.pairing = .add }
            }
        } else {
            ContentUnavailableView(
                "Nothing Selected", systemImage: "terminal",
                description: Text("Select a session or a bot in the sidebar."))
        }
    }
}

/// One session: a bar when it waits for the user, above its terminal. A
/// session on this Mac gets the real terminal; anything else, and a device
/// paired read-only, gets the hub's view of it.
struct SessionContentView: View {
    let model: AppModel
    let machine: MachineConnection
    let session: Session

    var body: some View {
        VStack(spacing: 0) {
            if session.state == .blocked {
                WaitingBar(name: session.agent)
            }
            if machine.isLocal, machine.control {
                LocalSessionView(model: model, machine: machine, session: session)
            } else {
                RemoteSessionView(model: model, machine: machine, session: session, notice: nil)
            }
        }
    }
}

/// Shown while a machine's hub has not been reached yet.
struct ConnectingView: View {
    let machine: MachineConnection

    var body: some View {
        ContentUnavailableView {
            Label("Connecting to “\(machine.name)”", systemImage: "network")
        } description: {
            if case .retrying(let reason) = machine.state { Text(reason) }
        }
    }
}

/// Why a machine's hub connection ended for good, and what to do about it.
struct StoppedMachineView: View {
    let model: AppModel
    let machine: MachineConnection

    var body: some View {
        switch machine.state {
        case .untrusted(let reason):
            // No button here on purpose: pairing again without checking the
            // hub would accept whatever answered in its place.
            ContentUnavailableView {
                Label(
                    "“\(machine.name)” Is Not the Hub You Paired With",
                    systemImage: "exclamationmark.shield")
            } description: {
                Text(
                    "The hub's certificate is not the one from the pairing link: its identity was reset, or something sits between this Mac and the hub. Check the hub on its machine first. Only if you reset it yourself, pair again from the machine's menu in the sidebar.\n\n\(reason)"
                )
            }
        case .rejected:
            repair("The hub no longer knows this device, for example after “mphantd revoke”.")
        case .linkMissing:
            repair("The pairing link for this machine is missing from the Keychain.")
        case .connecting, .connected, .retrying:
            EmptyView()
        }
    }

    private func repair(_ explanation: String) -> some View {
        ContentUnavailableView {
            Label("Pair “\(machine.name)” Again", systemImage: "link.badge.plus")
        } description: {
            Text(explanation)
        } actions: {
            Button("Pair Again…") { model.pairing = .repair(machine) }
        }
    }
}

private struct WaitingBar: View {
    let name: String

    var body: some View {
        HStack(spacing: 8) {
            StatusDot(status: .blocked)
            Text("\(name) is waiting for you")
                .font(.callout)
            Spacer()
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 6)
        .background(.orange.opacity(0.14))
        .overlay(alignment: .bottom) { Divider() }
        .accessibilityElement(children: .combine)
    }
}

/// Everything that waits for the user, across machines: approvals to give
/// or deny, and sessions that need an answer.
private struct InboxView: View {
    let model: AppModel

    var body: some View {
        let approvals = model.approvals
        let waiting = model.waiting
        Group {
            if approvals.isEmpty, waiting.isEmpty {
                ContentUnavailableView(
                    "Nothing Is Waiting for You", systemImage: "tray",
                    description: Text(
                        "Approvals a bot asks for and sessions that need an answer appear here."))
            } else {
                List {
                    if !approvals.isEmpty {
                        Section("Approvals") {
                            ForEach(approvals) { pending in
                                ApprovalCard(model: model, pending: pending)
                                    .listRowSeparator(.hidden)
                            }
                        }
                    }
                    if !waiting.isEmpty {
                        Section("Sessions") {
                            ForEach(waiting) { item in
                                Button {
                                    model.selection = .session(item.ref)
                                } label: {
                                    HStack {
                                        SessionRow(session: item.session)
                                        Spacer()
                                        Text("\(item.machine.name) · \(item.session.workspace)")
                                            .font(.callout)
                                            .foregroundStyle(.secondary)
                                            .lineLimit(1)
                                    }
                                    .contentShape(Rectangle())
                                }
                                .buttonStyle(.plain)
                            }
                        }
                    }
                }
            }
        }
        .navigationTitle("Inbox")
        .navigationSubtitle(model.inboxCount == 0 ? "" : "\(model.inboxCount) waiting for you")
    }
}
