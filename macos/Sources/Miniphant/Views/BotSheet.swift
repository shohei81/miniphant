import MphantFFI
import SwiftUI

/// Defines a bot on a machine this device may control, or changes one. What
/// answers for the bot is chosen from the engines its hub offers.
struct BotSheet: View {
    let model: AppModel
    let request: AppModel.BotSheetRequest

    @Environment(\.dismiss) private var dismiss
    @ViewState private var machineID: UUID?
    @ViewState private var name = ""
    @ViewState private var title = ""
    @ViewState private var engine = ""
    @ViewState private var modelName = ""
    @ViewState private var apiKey = ""
    @ViewState private var cwd = ""
    @ViewState private var instructions = ""
    @ViewState private var engines: [EngineChoice] = []
    /// True until the hub's engines, and an edited bot's instructions, arrived.
    @ViewState private var loading = true
    @ViewState private var failure: String?
    @ViewState private var busy = false
    @FocusState private var focus: Field?

    private enum Field {
        case name, title
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(heading)
                .font(.headline)
            Text(
                "A bot keeps its instructions, memory and conversation whichever engine answers for it."
            )
            .font(.callout)
            .foregroundStyle(.secondary)
            .fixedSize(horizontal: false, vertical: true)

            Form {
                identity
                enginePicker
                if isProvider {
                    TextField("Model", text: $modelName, prompt: Text("The provider's name for it"))
                    if selected?.ready == false {
                        SecureField(
                            "API key", text: $apiKey,
                            prompt: Text("Goes to the hub's vault, not kept on this Mac"))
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
            .disabled(loading)

            if let failure {
                Label(failure, systemImage: "exclamationmark.octagon.fill")
                    .font(.callout)
                    .foregroundStyle(.red)
                    .textSelection(.enabled)
            }

            HStack {
                if loading {
                    ProgressView()
                        .controlSize(.small)
                }
                Spacer()
                Button("Cancel", role: .cancel) { dismiss() }
                    .keyboardShortcut(.cancelAction)
                Button(isEditing ? "Save" : "Create", action: submit)
                    .keyboardShortcut(.defaultAction)
                    .disabled(busy || loading || !isComplete)
            }
        }
        .padding(20)
        .frame(width: 520)
        .onAppear(perform: prefill)
        // Each time the sheet is shown, and again when another machine is
        // chosen: readiness changes as harnesses are installed and keys stored.
        .task(id: machineID) { await load() }
    }

    // MARK: - Fields

    @ViewBuilder
    private var identity: some View {
        switch request {
        case .create:
            if model.machinesForNewBot.count > 1 {
                Picker("Machine", selection: $machineID) {
                    ForEach(model.machinesForNewBot) { machine in
                        Text(machine.name).tag(UUID?.some(machine.id))
                    }
                }
            }
            TextField("Name", text: $name, prompt: Text("a-z, 0-9 and -"))
                .focused($focus, equals: .name)
        case .edit(let ref):
            LabeledContent("Name", value: ref.bot)
        }
        TextField("Title", text: $title, prompt: Text("How the bot is shown, e.g. Mail bot"))
            .focused($focus, equals: .title)
    }

    private var enginePicker: some View {
        LabeledContent("Engine") {
            VStack(alignment: .leading, spacing: 4) {
                Picker("Engine", selection: $engine) {
                    Section("Harnesses") {
                        ForEach(engines.filter { !$0.provider }, id: \.name) { choice in
                            Text(label(choice)).tag(choice.name)
                        }
                    }
                    Section("Model providers") {
                        ForEach(engines.filter(\.provider), id: \.name) { choice in
                            Text(label(choice)).tag(choice.name)
                        }
                    }
                    // An engine set by hand in the bot's files stays selectable.
                    if !engine.isEmpty, selected == nil {
                        Section("Custom") {
                            Text(engine).tag(engine)
                        }
                    }
                }
                .labelsHidden()
                if let selected, !selected.ready {
                    Text(
                        selected.provider
                            ? "\(selected.name) needs an API key before it can answer."
                            : "\(selected.name) is not installed on \(machine?.name ?? "the machine"); the bot cannot answer until it is."
                    )
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                }
            }
        }
    }

    private func label(_ choice: EngineChoice) -> String {
        if choice.ready { return choice.name }
        let reason =
            choice.provider
            ? "Needs an API key" : "Not installed on \(machine?.name ?? "the machine")"
        return "\(choice.name) — \(reason)"
    }

    // MARK: - State

    private var isEditing: Bool {
        if case .edit = request { true } else { false }
    }

    private var heading: String {
        switch request {
        case .create: "New Bot"
        case .edit(let ref): "Edit “\(editedBot?.title ?? ref.bot)”"
        }
    }

    private var machine: MachineConnection? {
        switch request {
        case .create: model.machinesForNewBot.first { $0.id == machineID }
        case .edit(let ref): model.machine(id: ref.machine)
        }
    }

    private var editedBot: Bot? {
        guard case .edit(let ref) = request else { return nil }
        return model.machine(id: ref.machine)?.bot(named: ref.bot)
    }

    private var selected: EngineChoice? {
        engines.first { $0.name == engine }
    }

    /// A provider needs a model; an engine the hub does not list is taken
    /// for one when the bot already has a model.
    private var isProvider: Bool {
        selected?.provider ?? (editedBot?.model != nil)
    }

    private var isComplete: Bool {
        let named = isEditing || !name.trimmingCharacters(in: .whitespaces).isEmpty
        let hasModel = !isProvider || !modelName.trimmingCharacters(in: .whitespaces).isEmpty
        return machine != nil && named && hasModel && !engine.isEmpty
            && !title.trimmingCharacters(in: .whitespaces).isEmpty
    }

    private func prefill() {
        switch request {
        case .create:
            // The machine in front of the user, if a bot can be made there.
            let preferred = model.selectedMachine.flatMap { selected in
                model.machinesForNewBot.first { $0.id == selected.id }
            }
            machineID = (preferred ?? model.machinesForNewBot.first)?.id
        case .edit(let ref):
            machineID = ref.machine
            guard let bot = editedBot else { return }
            title = bot.title
            engine = bot.engine
            modelName = bot.model ?? ""
            cwd = bot.cwd ?? ""
        }
    }

    private func load() async {
        guard let machine else { return }
        loading = true
        do {
            engines = try await machine.engines()
            if case .edit(let ref) = request {
                instructions = try await machine.instructions(of: ref.bot)
            } else if selected == nil {
                engine = (engines.first { $0.ready && !$0.provider } ?? engines.first)?.name ?? ""
            }
            failure = nil
        } catch {
            failure = error.userMessage
        }
        loading = false
        // The form was disabled until now, so nothing took the keyboard yet.
        focus = isEditing ? .title : .name
    }

    private func submit() {
        guard let machine else { return }
        let title = title.trimmingCharacters(in: .whitespaces)
        let modelName = modelName.trimmingCharacters(in: .whitespaces)
        let cwd = cwd.trimmingCharacters(in: .whitespaces)
        let key = apiKey.trimmingCharacters(in: .whitespacesAndNewlines)
        busy = true
        Task {
            do {
                if isProvider, selected?.ready == false, !key.isEmpty {
                    // The provider's key is the vault secret named like it.
                    try await machine.setSecret(key, named: engine)
                    apiKey = ""
                }
                switch request {
                case .create:
                    let name = name.trimmingCharacters(in: .whitespaces)
                    try await machine.createBot(
                        name: name, title: title, engine: engine,
                        model: isProvider ? modelName : nil, cwd: cwd.isEmpty ? nil : cwd,
                        instructions: instructions)
                    model.tab = .bots
                    model.selection = .bot(BotRef(machine: machine.id, bot: name))
                case .edit(let ref):
                    try await machine.editBot(
                        ref.bot, title: title, engine: engine,
                        model: isProvider ? modelName : nil, cwd: cwd.isEmpty ? nil : cwd,
                        instructions: instructions)
                }
                dismiss()
            } catch {
                failure = error.userMessage
            }
            busy = false
        }
    }
}
