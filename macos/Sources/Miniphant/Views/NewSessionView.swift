import AppKit
import SessionRules
import SwiftUI

/// A session with nothing said yet, in the place of the Sessions tab's
/// panes: where it works (`machine · folder`) and what runs in it as two
/// selects above a composer in the middle, a little above half height.
/// The first send opens the session in herdr with that message; the
/// session then shows as any other, the composer at the bottom.
struct NewSessionView: View {
    let model: AppModel

    @ViewState private var machineID: UUID?
    @ViewState private var folder = ""
    @ViewState private var harness: String? = "claude"
    @ViewState private var draft = ""
    @ViewState private var failure: String?
    @ViewState private var busy = false
    @ViewState private var typingFolder = false
    @ViewState private var typedFolder = ""
    @ViewState private var focusRequests = 0

    var body: some View {
        Group {
            if let machine {
                VStack(spacing: 0) {
                    Spacer(minLength: Space.x24)
                    VStack(spacing: Space.x12) {
                        HStack(spacing: Space.x8) {
                            ComposerMenu(
                                title: place(of: machine), label: "Where the session works",
                                filled: true, entries: placeEntries)
                            ComposerMenu(
                                title: harness ?? "Shell", label: "What runs in the session",
                                filled: true, entries: harnessEntries)
                        }
                        Composer(
                            text: $draft,
                            placeholder: harness.map { "Message \($0)" } ?? "Return opens a shell",
                            isEnabled: !busy && harness != nil, focusRequests: focusRequests,
                            onSend: send, minLines: Size.newSessionLines
                        ) {
                        } trailing: {
                            if busy { Spinner() }
                        }
                        if let failure {
                            ErrorLine(message: failure)
                        }
                    }
                    .readingColumn(extra: Size.composerOverhang)
                    Spacer(minLength: Space.x24)
                    // A little above half height.
                    Color.clear.frame(height: Size.newSessionLift)
                }
                .onKeyboardRequest(model) { focusRequests += 1 }
                .onExitCommand { model.newSession = false }
                .background {
                    // Return opens a shell, which takes no message.
                    if harness == nil {
                        Button("Open") { send() }
                            .keyboardShortcut(.defaultAction)
                            .opacity(0)
                            .accessibilityHidden(true)
                    }
                }
            } else {
                EmptyNote("No machine can open a session now")
            }
        }
        .onAppear(perform: begin)
        .alert("Folder on \(machine?.name ?? "the machine")", isPresented: $typingFolder) {
            TextField("/path/on/\(machine?.name ?? "machine")", text: $typedFolder)
            Button("Cancel", role: .cancel) {}
            Button("Use") { folder = typedFolder.trimmingCharacters(in: .whitespaces) }
        }
    }

    private var machine: MachineConnection? {
        model.machinesForNewSession.first { $0.id == machineID }
    }

    private func place(of machine: MachineConnection) -> String {
        guard !folder.isEmpty else { return "\(machine.name) · Choose a folder" }
        let path = machine.isLocal ? (folder as NSString).abbreviatingWithTildeInPath : folder
        return "\(machine.name) · \(path)"
    }

    /// Each machine's recent folders under its name; this Mac's folders can
    /// also be browsed, and any machine's typed.
    private func placeEntries() -> [MenuEntry] {
        model.machinesForNewSession.flatMap { machine -> [MenuEntry] in
            var entries: [MenuEntry] = [.header(machine.name)]
            entries += model.sessionFolders(on: machine).map { path in
                .item(
                    machine.isLocal ? (path as NSString).abbreviatingWithTildeInPath : path,
                    on: machine.id == machineID && path == folder
                ) {
                    machineID = machine.id
                    folder = path
                }
            }
            if machine.isLocal {
                entries.append(.item("Choose…") { choose(on: machine) })
            }
            entries.append(
                .item("Other folder…") {
                    typedFolder = machine.id == machineID ? folder : ""
                    if machine.id != machineID { folder = "" }
                    machineID = machine.id
                    typingFolder = true
                })
            return entries
        }
    }

    private func harnessEntries() -> [MenuEntry] {
        sessionHarnesses.map { choice in
            .item(choice ?? "Shell", on: choice == harness) { harness = choice }
        }
    }

    /// The machine selected in the sidebar if it can, else the first, with
    /// its most recent folder.
    private func begin() {
        let preferred = model.selectedMachine.flatMap { selected in
            model.machinesForNewSession.first { $0.id == selected.id }
        }
        guard let machine = preferred ?? model.machinesForNewSession.first else { return }
        machineID = machine.id
        folder = model.sessionFolders(on: machine).first ?? ""
        focusRequests += 1
    }

    private func choose(on machine: MachineConnection) {
        let panel = NSOpenPanel()
        panel.canChooseFiles = false
        panel.canChooseDirectories = true
        panel.allowsMultipleSelection = false
        panel.prompt = "Choose"
        if machine.id == machineID, !folder.isEmpty {
            panel.directoryURL = URL(fileURLWithPath: folder, isDirectory: true)
        }
        if panel.runModal() == .OK, let url = panel.url {
            machineID = machine.id
            folder = url.path
        }
    }

    private func send() {
        guard let machine, !busy else { return }
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !folder.isEmpty else {
            failure = "Choose a folder for the session"
            return
        }
        guard harness == nil || !text.isEmpty else { return }
        busy = true
        failure = nil
        let folder = folder
        let harness = harness
        Task {
            do {
                try await model.openSession(
                    on: machine, in: folder, harness: harness, prompt: harness == nil ? nil : text)
            } catch {
                failure = error.userMessage
            }
            busy = false
        }
    }
}
