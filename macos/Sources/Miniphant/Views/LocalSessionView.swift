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
                    if attachment.detached { detachedBar.dimmedUnlessFocused() }
                    TerminalPane(model: model, terminal: terminal)
                        // A search belongs to the terminal it was typed for.
                        .id(ObjectIdentifier(terminal))
                }
            } else if let reason = attachment.failure {
                RemoteSessionView(model: model, machine: machine, session: session, notice: reason)
                    .dimmedUnlessFocused()
            } else {
                Color.clear
            }
        }
        .onAppear(perform: attach)
        .onDisappear { attachment.close() }
        .onChange(of: session.paneId, attach)
        .onChange(of: machine.herdrSocket, attach)
        .onKeyboardRequest(model) { attachment.terminal?.focus() }
    }

    /// Attaches through the herdr server the machine's hub follows, which is
    /// not necessarily the one this app's own environment points at.
    private func attach() {
        attachment.attach(paneID: session.paneId, socket: machine.herdrSocket)
        attachment.terminal?.onPaneCommand = { [model] in model.perform($0) }
    }

    /// The attach process ended; the terminal keeps its last output below.
    private var detachedBar: some View {
        HStack(spacing: Space.x8) {
            DetailText("The terminal detached from this session")
                .frame(maxWidth: .infinity, alignment: .leading)
            Button("Reattach", action: attach)
                .buttonStyle(.pill)
        }
        .padding(.leading, Space.x20)
        .padding(.trailing, Space.x12)
        .frame(height: Size.header)
    }
}

/// The terminal and, over its top right corner while its text is searched,
/// the search field. The search is the terminal engine's own: it covers the
/// scrollback, and marks and shows what it finds itself.
private struct TerminalPane: View {
    let model: AppModel
    let terminal: EmbeddedTerminal
    @ViewState private var finding = false
    @ViewState private var needle = ""
    @ViewState private var focusRequests = 0
    @Environment(\.pane) private var pane

    var body: some View {
        TerminalView(terminal: terminal)
            .dimmedUnlessFocused(towards: EmbeddedTerminal.unfocusedFill)
            .overlay(alignment: .topTrailing) {
                if finding {
                    SearchField(
                        text: $needle, total: terminal.search.total,
                        current: terminal.search.selected, focusRequests: focusRequests,
                        onNext: terminal.findNext, onPrevious: terminal.findPrevious,
                        onClose: close
                    )
                    .padding(Space.x12)
                }
            }
            .onChange(of: model.findRequest) { _, request in
                guard pane.focused else { return }
                switch request.kind {
                case .open: open()
                case .next: finding ? terminal.findNext() : open()
                case .previous: finding ? terminal.findPrevious() : open()
                }
            }
            // The engine searches while the words are typed. One or two
            // letters stand in so many places that it waits for more first.
            .task(id: finding ? needle : nil) {
                guard finding else { return }
                if (1...2).contains(needle.count) {
                    try? await Task.sleep(for: .milliseconds(300))
                    if Task.isCancelled { return }
                }
                terminal.find(needle)
            }
            // A key bound in the terminal's own configuration asks for the
            // search, with the selected text if that is what it is for.
            .onChange(of: terminal.search.requests) {
                if !terminal.search.requested.isEmpty { needle = terminal.search.requested }
                open()
            }
            // Esc in the terminal ends its search; the field goes with it.
            .onChange(of: terminal.search.ends) { finding = false }
    }

    private func open() {
        finding = true
        focusRequests += 1
    }

    /// Ends the search and gives the keyboard back to the terminal.
    private func close() {
        finding = false
        terminal.endFind()
        terminal.focus()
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
