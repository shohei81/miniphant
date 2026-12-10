import MphantFFI
import SwiftUI

/// A session reached only through its hub: the terminal's text, refreshed
/// about once a second, with a composer and quick keys. Hubs do not offer
/// an interactive stream yet.
struct RemoteSessionView: View {
    let model: AppModel
    let machine: MachineConnection
    let session: Session
    /// Set when a session on this Mac falls back to this view; says why.
    let notice: String?

    @ViewState private var screen = ""
    @ViewState private var readError: String?
    @ViewState private var draft = ""
    @ViewState private var actionError: String?
    @ViewState private var busy = false

    private static let lines: UInt32 = 200

    var body: some View {
        VStack(spacing: 0) {
            notes
            ScrollView([.vertical, .horizontal]) {
                Text(screen)
                    .text(.mono)
                    .textSelection(.enabled)
                    .fixedSize()
                    .padding(.horizontal, Space.x16)
                    .padding(.vertical, Space.x14)
                    .overlayScrollers()
            }
            .defaultScrollAnchor(.bottomLeading)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            controls
        }
        // Reading restarts whenever the connection comes back.
        .task(id: machine.state == .connected) { await poll() }
    }

    /// Why this is not the real terminal, and what is wrong with the
    /// connection, above the text they are about.
    @ViewBuilder
    private var notes: some View {
        VStack(alignment: .leading, spacing: Space.x4) {
            if let notice {
                DetailText(notice)
            }
            switch machine.state {
            case .connected:
                if let readError { ErrorLine(message: readError, style: .detail) }
            case .connecting:
                LoadingLine(text: "Connecting")
            case .retrying(let reason):
                ErrorLine(message: "Not connected: \(reason)", style: .detail)
            case .rejected, .untrusted, .linkMissing:
                EmptyView()
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, Space.x16)
        .padding(.top, Space.x14)
    }

    private var controls: some View {
        VStack(alignment: .leading, spacing: Space.x8) {
            Composer(
                text: $draft,
                placeholder: machine.control
                    ? "Message \(session.agent)" : "This device is paired read-only",
                isEnabled: machine.control, focusRequests: model.promptFocusRequests,
                onSend: send)
            HStack(spacing: Space.x6) {
                ForEach(SessionKey.all) { key in
                    Button(key.label) { press(key) }
                        .buttonStyle(.pill(height: Size.smallButton))
                        .help("Press \(key.name) in the session")
                        .accessibilityLabel(key.name)
                }
            }
            .disabled(busy || !machine.control)
            if let actionError {
                ErrorLine(message: actionError)
            }
        }
        .frame(maxWidth: Size.column)
        .frame(maxWidth: .infinity)
        .padding(.horizontal, Space.x24)
        .padding(.bottom, Size.dockInset)
    }

    private func poll() async {
        guard machine.state == .connected else { return }
        while !Task.isCancelled {
            do {
                let text = try await machine.read(session: session.id, lines: Self.lines)
                // Trailing blank lines would push the last output out of view.
                let trimmed = text.replacing(/\s+\z/, with: "")
                if trimmed != screen { screen = trimmed }
                readError = nil
            } catch {
                readError = error.userMessage
            }
            try? await Task.sleep(for: .seconds(1))
        }
    }

    private func send() {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return }
        perform {
            try await machine.prompt(text, session: session.id)
            draft = ""
        }
    }

    private func press(_ key: SessionKey) {
        perform { try await machine.press([key.name], session: session.id) }
    }

    /// Runs a hub command and shows its refusal or failure under the composer.
    private func perform(_ command: @escaping @MainActor () async throws -> Void) {
        guard !busy else { return }
        busy = true
        Task {
            do {
                try await command()
                actionError = nil
            } catch {
                actionError = error.userMessage
            }
            busy = false
        }
    }
}

/// A key the hub can press in a session, named as its protocol names it.
struct SessionKey: Identifiable {
    let name: String
    let label: String
    var id: String { name }

    static let all = [
        SessionKey(name: "enter", label: "Enter"),
        SessionKey(name: "esc", label: "Esc"),
        SessionKey(name: "tab", label: "Tab"),
        SessionKey(name: "up", label: "↑"),
        SessionKey(name: "down", label: "↓"),
        SessionKey(name: "1", label: "1"),
        SessionKey(name: "2", label: "2"),
        SessionKey(name: "3", label: "3"),
        SessionKey(name: "y", label: "y"),
        SessionKey(name: "n", label: "n"),
    ]

    /// The keys that answer what an agent asks; the rest move around.
    static let answers = ["1", "2", "3", "y", "n", "enter", "esc"].compactMap { name in
        all.first { $0.name == name }
    }
}
