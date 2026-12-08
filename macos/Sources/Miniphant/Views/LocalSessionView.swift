import MphantFFI
import SwiftUI

/// A session on this Mac: the real, interactive agent terminal, shown by
/// running `herdr agent attach` in an embedded terminal. Closing the view
/// only ends the attach client; the agent keeps running in herdr.
struct LocalSessionView: View {
    let model: AppModel
    let machine: MachineConnection
    let session: Session
    @ViewState private var attachment = Attachment()

    var body: some View {
        Group {
            if let terminal = attachment.terminal {
                VStack(spacing: 0) {
                    if attachment.detached { detachedBar }
                    TerminalView(terminal: terminal)
                }
            } else if let reason = attachment.failure {
                RemoteSessionView(model: model, machine: machine, session: session, notice: reason)
            } else {
                Color.clear
            }
        }
        .onAppear(perform: attach)
        .onDisappear { attachment.close() }
        .onChange(of: session.paneId, attach)
        .onChange(of: machine.herdrSocket, attach)
        .onChange(of: model.promptFocusRequests) { attachment.terminal?.focus() }
    }

    /// Attaches through the herdr server the machine's hub follows, which is
    /// not necessarily the one this app's own environment points at.
    private func attach() {
        attachment.attach(paneID: session.paneId, socket: machine.herdrSocket)
    }

    private var detachedBar: some View {
        HStack(spacing: 8) {
            Image(systemName: "bolt.horizontal.circle")
                .foregroundStyle(.secondary)
            Text("The terminal detached from this session.")
                .font(.callout)
            Spacer()
            Button("Reattach", action: attach)
                .controlSize(.small)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 6)
        .background(.bar)
        .overlay(alignment: .bottom) { Divider() }
    }
}

/// The attach client for the session on screen.
@MainActor
@Observable
private final class Attachment {
    private(set) var terminal: EmbeddedTerminal?
    /// The attach process ended; the terminal keeps showing its last output.
    private(set) var detached = false
    /// Why no terminal can be shown here.
    private(set) var failure: String?

    func attach(paneID: String, socket: String) {
        close()
        guard let command = HerdrCLI.attachCommand(paneID: paneID) else {
            failure =
                "herdr was not found on this Mac, so this shows the hub's view of the terminal."
            return
        }
        terminal = EmbeddedTerminal(
            command: command, environment: HerdrCLI.environment(socket: socket)
        ) { [weak self] in
            self?.detached = true
        }
        if terminal == nil {
            failure =
                "The terminal engine could not start, so this shows the hub's view of the terminal."
        }
    }

    func close() {
        terminal?.close()
        terminal = nil
        detached = false
        failure = nil
    }
}
