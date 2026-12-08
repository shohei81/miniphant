import MphantFFI
import SwiftUI

/// Defines a bot on one of the machines this device may control.
struct NewBotSheet: View {
    let model: AppModel

    @Environment(\.dismiss) private var dismiss
    @ViewState private var machineID: UUID?
    @ViewState private var name = ""
    @ViewState private var title = ""
    @ViewState private var harness = HerdrCLI.agentKinds[0]
    @ViewState private var cwd = ""
    @ViewState private var instructions = ""
    @ViewState private var failure: String?
    @ViewState private var busy = false

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("New Bot")
                .font(.headline)
            Text("A bot keeps its instructions and memory whichever harness runs it.")
                .font(.callout)
                .foregroundStyle(.secondary)

            Form {
                if model.machinesForNewBot.count > 1 {
                    Picker("Machine", selection: $machineID) {
                        ForEach(model.machinesForNewBot) { machine in
                            Text(machine.name).tag(UUID?.some(machine.id))
                        }
                    }
                }
                TextField("Name", text: $name, prompt: Text("a-z, 0-9 and -"))
                TextField(
                    "Title", text: $title, prompt: Text("How the bot is shown, e.g. Mail bot"))
                Picker("Harness", selection: $harness) {
                    ForEach(HerdrCLI.agentKinds, id: \.self) { kind in
                        Text(kind).tag(kind)
                    }
                }
                TextField(
                    "Working directory", text: $cwd,
                    prompt: Text("Optional; the bot's own directory otherwise"))
                LabeledContent("Instructions") {
                    TextEditor(text: $instructions)
                        .font(.body)
                        .frame(height: 120)
                        .overlay(RoundedRectangle(cornerRadius: 4).stroke(.separator))
                }
            }

            if let failure {
                Label(failure, systemImage: "exclamationmark.octagon.fill")
                    .font(.callout)
                    .foregroundStyle(.red)
                    .textSelection(.enabled)
            }

            HStack {
                Spacer()
                Button("Cancel", role: .cancel) { dismiss() }
                    .keyboardShortcut(.cancelAction)
                Button("Create", action: create)
                    .keyboardShortcut(.defaultAction)
                    .disabled(busy || machine == nil || name.isEmpty || title.isEmpty)
            }
        }
        .padding(20)
        .frame(width: 500)
        .onAppear {
            // The machine in front of the user, if a bot can be made there.
            let preferred = model.selectedMachine.flatMap { selected in
                model.machinesForNewBot.first { $0.id == selected.id }
            }
            machineID = (preferred ?? model.machinesForNewBot.first)?.id
        }
    }

    private var machine: MachineConnection? {
        model.machinesForNewBot.first { $0.id == machineID }
    }

    private func create() {
        guard let machine else { return }
        let name = name.trimmingCharacters(in: .whitespaces)
        let cwd = cwd.trimmingCharacters(in: .whitespaces)
        busy = true
        Task {
            do {
                try await machine.createBot(
                    name: name,
                    title: title.trimmingCharacters(in: .whitespaces),
                    harness: harness,
                    cwd: cwd.isEmpty ? nil : cwd,
                    instructions: instructions)
                model.tab = .bots
                model.selection = .bot(BotRef(machine: machine.id, bot: name))
                dismiss()
            } catch {
                failure = error.userMessage
            }
            busy = false
        }
    }
}
