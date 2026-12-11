import MphantFFI
import SwiftUI

/// The pane beside the sidebar: what the chosen tab shows, or one line
/// saying why there is nothing to show.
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
        switch model.tab {
        case .inbox:
            InboxView(model: model)
        case .sessions:
            if let ref = model.session, let machine = model.machine(id: ref.machine) {
                sessionDetail(ref, on: machine)
            } else {
                nothing("No session selected")
            }
        case .bots:
            // A machine without bots starts with what the user wants help
            // with, also where the bot last shown was removed.
            let empty = model.machinesForNewBot.first(where: \.bots.isEmpty)
            if let ref = model.bot, let machine = model.machine(id: ref.machine),
                machine !== empty
            {
                if machine.isStopped {
                    StoppedMachineView(model: model, machine: machine)
                } else {
                    BotDetailView(model: model, machine: machine, ref: ref)
                }
            } else if let empty {
                RolePickerView(model: model, machine: empty)
            } else {
                nothing("No bot selected")
            }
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
        } else if !machine.herdrOnline {
            EmptyNote("herdr is not running on “\(machine.name)”")
        } else if machine.state == .connected {
            EmptyNote("This session has ended")
        } else {
            ConnectingView(machine: machine)
        }
    }

    @ViewBuilder
    private func nothing(_ text: String) -> some View {
        if model.machines.isEmpty {
            if model.localHub.available {
                FirstRunView(model: model)
            } else {
                EmptyNote(text: "No machines yet") {
                    Button("Add machine") { model.pairing = .add }
                        .buttonStyle(.pill)
                }
            }
        } else if model.tab != .inbox, model.isNew {
            NextStepsView(model: model)
        } else {
            EmptyNote(text)
        }
    }
}

/// The strip at the top of a pane: a name in semibold, a secondary line
/// beside it, and the pane's icon buttons at the right.
struct PaneHeader<Trailing: View>: View {
    let model: AppModel
    let name: String
    var detail = ""
    @ViewBuilder let trailing: Trailing
    @Environment(\.theme) private var theme

    var body: some View {
        HStack(spacing: Space.x8) {
            Text(name)
                .text(.header, .semibold)
                .lineLimit(1)
                .accessibilityAddTraits(.isHeader)
            Text(detail)
                .text(.body)
                .foregroundStyle(theme.secondary)
                .lineLimit(1)
                .frame(maxWidth: .infinity, alignment: .leading)
            trailing
        }
        // Without the sidebar the window's buttons sit over this strip.
        .padding(.leading, model.sidebarHidden ? Size.windowButtons : Space.x20)
        .padding(.trailing, Space.x12)
        .frame(height: Size.header)
    }
}

extension PaneHeader where Trailing == EmptyView {
    init(model: AppModel, name: String) {
        self.init(model: model, name: name) {}
    }
}

/// One session, edge to edge. A session on this Mac gets the real terminal;
/// anything else, and a device paired read-only, gets the hub's view of it.
struct SessionContentView: View {
    let model: AppModel
    let machine: MachineConnection
    let session: Session

    var body: some View {
        if session.chat {
            // The hub can read this session's conversation: a switch
            // between it and the terminal, the terminal first.
            let ref = SessionRef(machine: machine.id, session: session.id)
            let chat = model.chatSessions.contains(ref)
            VStack(spacing: 0) {
                PaneHeader(model: model, name: session.name, detail: session.detail) {
                    Tabs(
                        selection: Binding(
                            get: { chat },
                            set: { model.showChat($0, of: ref) }),
                        items: [
                            TabItem(value: true, title: "Chat"),
                            TabItem(value: false, title: "Terminal"),
                        ])
                }
                if chat {
                    SessionChatView(model: model, machine: machine, session: session)
                } else {
                    terminal
                }
            }
        } else {
            terminal
                // Without the sidebar the window's buttons would sit on the terminal.
                .padding(.top, model.sidebarHidden ? Size.header : 0)
        }
    }

    @ViewBuilder
    private var terminal: some View {
        if machine.isLocal, machine.control {
            LocalSessionView(model: model, machine: machine, session: session)
        } else {
            RemoteSessionView(model: model, machine: machine, session: session, notice: nil)
        }
    }
}

/// Shown while a machine's hub has not been reached yet.
struct ConnectingView: View {
    let machine: MachineConnection

    var body: some View {
        VStack(spacing: Space.x8) {
            LoadingLine(text: "Connecting to “\(machine.name)”")
            if case .retrying(let reason) = machine.state {
                ErrorLine(message: reason)
                    .multilineTextAlignment(.center)
                    .frame(maxWidth: Size.sheet)
            }
        }
        .padding(Space.x24)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// Why a machine's hub connection ended for good, and what to do about it.
struct StoppedMachineView: View {
    let model: AppModel
    let machine: MachineConnection
    @Environment(\.theme) private var theme

    var body: some View {
        switch machine.state {
        case .untrusted(let reason):
            // No button here on purpose: pairing again without checking the
            // hub would accept whatever answered in its place.
            VStack(spacing: Space.x8) {
                ErrorLine(message: "“\(machine.name)” is not the hub you paired with")
                Text(
                    "The hub's certificate is not the one from the pairing link: its identity was reset, or something sits between this Mac and the hub. Check the hub on its machine first. Only if you reset it yourself, pair again from the Machine menu.\n\n\(reason)"
                )
                .text(.body)
                .foregroundStyle(theme.secondary)
                .textSelection(.enabled)
            }
            .multilineTextAlignment(.center)
            .frame(maxWidth: Size.sheet)
            .padding(Space.x24)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        case .rejected:
            repair("The hub no longer knows this device, for example after “mphd revoke”")
        case .linkMissing:
            repair("The pairing link for “\(machine.name)” is missing from the Keychain")
        case .connecting, .connected, .retrying:
            EmptyView()
        }
    }

    private func repair(_ explanation: String) -> some View {
        EmptyNote(text: explanation) {
            Button("Pair again") { model.pairAgain(machine) }
                .buttonStyle(.pill)
        }
    }
}
