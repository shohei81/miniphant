import AppKit
import SessionRules
import SwiftUI

/// Opens a session in herdr: the machine, the folder it works in (recent
/// ones first, any folder of this Mac through Choose…, or a path typed for
/// another machine), and what runs in it. It opens selected in the Sessions
/// tab.
struct NewSessionSheet: View {
    let model: AppModel

    @Environment(\.dismiss) private var dismiss
    @ViewState private var machineID: UUID?
    @ViewState private var folder = ""
    @ViewState private var harness: String? = "claude"
    @ViewState private var failure: String?
    @ViewState private var busy = false

    var body: some View {
        Group {
            content
        }
        .onAppear(perform: begin)
        .onChange(of: machineID) {
            folder = machine.flatMap { model.sessionFolders(on: $0).first } ?? ""
        }
    }

    @ViewBuilder
    private var content: some View {
        if let machine {
            SheetFrame(title: "New session", width: Size.wideSheet) {
                if model.machinesForNewSession.count > 1 {
                    Field(label: "On") {
                        Select(
                            label: "Machine", selection: $machineID,
                            options: model.machinesForNewSession.map {
                                SelectOption(value: UUID?.some($0.id), title: $0.name)
                            },
                            wide: true)
                    }
                }
                folders(machine)
                Field(label: "Runs") {
                    Select(
                        label: "Runs", selection: $harness,
                        options: sessionHarnesses.map {
                            SelectOption(value: $0, title: $0 ?? "Shell")
                        },
                        wide: true)
                }
                if let failure {
                    ErrorLine(message: failure)
                }
            } actions: {
                if busy {
                    Spinner()
                }
                Button("Cancel") { dismiss() }
                    .buttonStyle(.pill)
                    .keyboardShortcut(.cancelAction)
                Button("Open") { open(on: machine) }
                    .buttonStyle(.pill(.primary))
                    .keyboardShortcut(.defaultAction)
                    .disabled(busy || chosenFolder.isEmpty)
            }
            .onExitCommand { dismiss() }
        } else {
            SheetFrame(title: "New session", message: "No machine can open a session now.") {
            } actions: {
                Button("Close") { dismiss() }
                    .buttonStyle(.pill(.primary))
                    .keyboardShortcut(.defaultAction)
            }
        }
    }

    @ViewBuilder
    private func folders(_ machine: MachineConnection) -> some View {
        let recent = model.sessionFolders(on: machine)
        Field(label: "Folder") {
            VStack(alignment: .leading, spacing: Space.x8) {
                if !recent.isEmpty {
                    VStack(spacing: Space.x2) {
                        ForEach(recent, id: \.self) { path in
                            Row(
                                name: (path as NSString).lastPathComponent,
                                detail: path, selected: chosenFolder == path
                            ) { folder = path }
                        }
                    }
                }
                HStack(spacing: Space.x8) {
                    TextBox(label: "Folder", prompt: "/path/on/\(machine.name)", text: $folder)
                    // Only this Mac's folders can be browsed.
                    if machine.isLocal {
                        Button("Choose…") { choose() }
                            .buttonStyle(.pill)
                    }
                }
            }
        }
    }

    private var machine: MachineConnection? {
        model.machinesForNewSession.first { $0.id == machineID }
    }

    private var chosenFolder: String {
        folder.trimmingCharacters(in: .whitespaces)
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
    }

    private func choose() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = false
        panel.canChooseDirectories = true
        panel.allowsMultipleSelection = false
        panel.prompt = "Choose"
        if !chosenFolder.isEmpty {
            panel.directoryURL = URL(fileURLWithPath: chosenFolder, isDirectory: true)
        }
        if panel.runModal() == .OK, let url = panel.url {
            folder = url.path
        }
    }

    private func open(on machine: MachineConnection) {
        busy = true
        let folder = chosenFolder
        let harness = harness
        Task {
            do {
                try await model.openSession(on: machine, in: folder, harness: harness)
                dismiss()
            } catch {
                failure = error.userMessage
            }
            busy = false
        }
    }
}
