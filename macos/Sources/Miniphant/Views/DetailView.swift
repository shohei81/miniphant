import MphantFFI
import SwiftUI

/// The pane next to the sidebar: the selected session, the inbox, or why
/// there is nothing to show.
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
        case nil:
            noSelection
        }
    }

    @ViewBuilder
    private func sessionDetail(_ ref: SessionRef, on machine: MachineConnection) -> some View {
        if case .needsPairing(let reason) = machine.state {
            ContentUnavailableView {
                Label("Pair “\(machine.name)” Again", systemImage: "link.badge.plus")
            } description: {
                Text("This device is no longer paired with the machine.\nReason: \(reason)")
            } actions: {
                Button("Pair Again…") { model.pairing = .repair(machine) }
            }
        } else if let session = machine.session(id: ref.session) {
            SessionDetailView(model: model, machine: machine, session: session)
                // A fresh view per session, so each gets its own terminal.
                .id(ref)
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
            ContentUnavailableView {
                Label("Connecting to “\(machine.name)”", systemImage: "network")
            } description: {
                if case .retrying(let reason) = machine.state { Text(reason) }
            }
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
                "No Session Selected", systemImage: "terminal",
                description: Text("Select a session in the sidebar."))
        }
    }
}

/// One session: a bar when it waits for the user, above its terminal.
private struct SessionDetailView: View {
    let model: AppModel
    let machine: MachineConnection
    let session: Session

    var body: some View {
        VStack(spacing: 0) {
            if session.state == .blocked {
                WaitingBar(agent: session.agent)
            }
            if machine.isLocal {
                LocalSessionView(model: model, machine: machine, session: session)
            } else {
                RemoteSessionView(model: model, machine: machine, session: session, notice: nil)
            }
        }
        .navigationTitle(session.agent)
        .navigationSubtitle("\(machine.name) · \(session.workspace) · \(session.displayTitle)")
    }
}

private struct WaitingBar: View {
    let agent: String

    var body: some View {
        HStack(spacing: 8) {
            StatusDot(status: .blocked)
            Text("\(agent) is waiting for you")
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

/// Every session that waits for the user, across machines.
private struct InboxView: View {
    let model: AppModel

    var body: some View {
        let waiting = model.waiting
        Group {
            if waiting.isEmpty {
                ContentUnavailableView(
                    "Nothing Is Waiting for You", systemImage: "tray",
                    description: Text("Sessions that need an answer appear here."))
            } else {
                List(waiting) { item in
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
        .navigationTitle("Inbox")
        .navigationSubtitle(waiting.isEmpty ? "" : "\(waiting.count) waiting for you")
    }
}
