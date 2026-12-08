import MphantFFI
import SwiftUI

/// A session reached only through its hub: the terminal's text, refreshed
/// about once a second, with a prompt field and quick keys. Hubs do not
/// offer an interactive stream yet.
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
    @FocusState private var promptFocused: Bool

    private static let lines: UInt32 = 200

    var body: some View {
        VStack(spacing: 0) {
            if let notice { bar(notice, systemImage: "info.circle") }
            if let status { bar(status, systemImage: "exclamationmark.triangle") }
            ScrollView([.vertical, .horizontal]) {
                Text(screen)
                    .font(.system(size: 12, design: .monospaced))
                    .textSelection(.enabled)
                    .fixedSize()
                    .padding(12)
            }
            .defaultScrollAnchor(.bottomLeading)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(Color(nsColor: .textBackgroundColor))
            Divider()
            controls
        }
        // Reading restarts whenever the connection comes back.
        .task(id: machine.state == .connected) { await poll() }
        .onChange(of: model.promptFocusRequests) { promptFocused = true }
    }

    private var status: String? {
        switch machine.state {
        case .connected: readError
        case .connecting: "Connecting…"
        case .retrying(let reason): "Not connected: \(reason)"
        case .rejected, .untrusted, .linkMissing: nil
        }
    }

    private var controls: some View {
        VStack(alignment: .leading, spacing: 8) {
            if !machine.control {
                ReadOnlyLine()
            }
            if let actionError {
                Label(actionError, systemImage: "exclamationmark.octagon.fill")
                    .font(.callout)
                    .foregroundStyle(.red)
                    .textSelection(.enabled)
            }
            Group {
                HStack(alignment: .bottom, spacing: 8) {
                    TextField("Message \(machine.botTitle(for: session) ?? session.agent)", text: $draft, axis: .vertical)
                        .lineLimit(1...6)
                        .textFieldStyle(.roundedBorder)
                        .focused($promptFocused)
                        .onSubmit(send)
                    Button("Send", action: send)
                        .disabled(
                            busy || draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
                HStack(spacing: 6) {
                    ForEach(QuickKey.all) { key in
                        Button(key.label) { press(key) }
                            .help("Press \(key.name) in the session")
                            .accessibilityLabel(key.name)
                    }
                }
                .controlSize(.small)
                .disabled(busy)
            }
            .disabled(!machine.control)
        }
        .padding(12)
        .background(.bar)
    }

    private func bar(_ text: String, systemImage: String) -> some View {
        Label(text, systemImage: systemImage)
            .font(.callout)
            .foregroundStyle(.secondary)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 12)
            .padding(.vertical, 6)
            .background(.bar)
            .overlay(alignment: .bottom) { Divider() }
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

    private func press(_ key: QuickKey) {
        perform { try await machine.press([key.name], session: session.id) }
    }

    /// Runs a hub command and shows its refusal or failure under the prompt.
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

/// Keys the hub can press in a session, named as its protocol names them.
private struct QuickKey: Identifiable {
    let name: String
    let label: String
    var id: String { name }

    static let all = [
        QuickKey(name: "enter", label: "Enter"),
        QuickKey(name: "esc", label: "Esc"),
        QuickKey(name: "tab", label: "Tab"),
        QuickKey(name: "up", label: "↑"),
        QuickKey(name: "down", label: "↓"),
        QuickKey(name: "1", label: "1"),
        QuickKey(name: "2", label: "2"),
        QuickKey(name: "3", label: "3"),
        QuickKey(name: "y", label: "y"),
        QuickKey(name: "n", label: "n"),
    ]
}

/// The one line that explains disabled controls on a read-only pairing.
struct ReadOnlyLine: View {
    var body: some View {
        Label("This device is paired read-only.", systemImage: "lock")
            .font(.callout)
            .foregroundStyle(.secondary)
    }
}
