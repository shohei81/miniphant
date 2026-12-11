import ImportRules
import MphantFFI
import SwiftUI

/// The first thing a machine without bots shows in the Bots pane: the
/// bot's name, and what it should be like if the user wants to say. The
/// roles come next, in `NewBotSheet`, as optional starting points.
struct RolePickerView: View {
    let model: AppModel
    let machine: MachineConnection

    @ViewState private var title = ""
    @ViewState private var like = ""

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.x16) {
                Text("What should your bot be called?")
                    .text(.title, .semibold)
                    .accessibilityAddTraits(.isHeader)
                NameFields(title: $title, like: $like, problem: problem)
                HStack {
                    Spacer()
                    Button("Continue") {
                        model.botSheet = .named(
                            machine: machine.id,
                            title: title.trimmingCharacters(in: .whitespacesAndNewlines),
                            like: like.trimmingCharacters(in: .whitespacesAndNewlines))
                    }
                    .buttonStyle(.pill(.primary))
                    .keyboardShortcut(.defaultAction)
                    .disabled(problem != nil)
                }
            }
            .padding(Space.x24)
            .frame(maxWidth: Size.sheet + 2 * Space.x24)
            .frame(maxWidth: .infinity)
        }
        .frame(maxHeight: .infinity)
    }

    private var problem: String? {
        botNameProblem(title, taken: Set(machine.bots.map(\.name)))
    }
}

/// The first question of a new bot: its name, checked against the bots the
/// machine has, and, optionally, what it should be like.
private struct NameFields: View {
    @Binding var title: String
    @Binding var like: String
    let problem: String?

    var body: some View {
        Field(label: "Name") {
            TextBox(label: "Name", prompt: "e.g. Pal", text: $title)
        }
        // Said once there is a name to say it about.
        if let problem, !title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            ErrorLine(message: problem)
        }
        Field(label: "What should it be like?", note: "Optional") {
            TextBox(
                label: "What should it be like?", prompt: "e.g. brief, cheerful, plain words",
                text: $like)
        }
    }
}

/// The roles as rows, then "No starting point", then, for New bot,
/// "Blank". `choose` hears a role's name, `nil` for no starting point, or ""
/// for blank.
private struct RoleRows: View {
    let roles: [BotRole]
    let blank: Bool
    let choose: (String?) -> Void

    var body: some View {
        VStack(spacing: Space.x2) {
            // "No starting point" is the role that takes the user's words.
            ForEach(roles.filter { $0.name != NewBotSheet.ownWords }, id: \.name) { role in
                Row(name: role.title, detail: role.summary) { choose(role.name) }
            }
            Row(name: "No starting point", detail: "Just its name and what it should be like") {
                choose(nil)
            }
            if blank {
                Row(name: "Blank", detail: "A name, an engine and instructions of your own") {
                    choose("")
                }
            }
        }
    }
}

/// Makes a bot, one step at a time, each with one primary button: its name
/// and what it should be like, a role to start from if any, the connectors it works best with, what it will do by
/// itself, then Start, which has the hub make it and do its first thing in
/// its chat. The engine shows only when nothing on the machine can answer.
/// "Blank" leads to the form for a bot of one's own.
struct NewBotSheet: View {
    let model: AppModel
    let request: AppModel.BotSheetRequest

    @Environment(\.dismiss) private var dismiss
    @ViewState private var machineID: UUID?
    @ViewState private var step = Step.name
    @ViewState private var roleName: String?
    @ViewState private var botTitle = ""
    /// What the user said it should be like, in their own words.
    @ViewState private var about = ""
    /// The role's routines switched off.
    @ViewState private var routinesOff: Set<String> = []
    /// `nil` until the hub listed them.
    @ViewState private var engines: [EngineChoice]?
    /// The engine chosen in the last step; `nil` leaves it to the hub.
    @ViewState private var engine: String?
    @ViewState private var modelName = ""
    @ViewState private var apiKey = ""
    @ViewState private var failure: String?
    @ViewState private var busy = false
    @ViewState private var setUp: ConnectorRef?
    @ViewState private var notes: [String] = []
    @ViewState private var started = false

    private enum Step {
        case name, roles, connect, routines, engines, blank, made
    }

    /// The role behind "No starting point": what the user said it should be
    /// like goes into its instructions.
    static let ownWords = "assistant"

    var body: some View {
        Group {
            if step == .blank {
                BotSheet(model: model, request: .create)
            } else if let machine {
                frame(machine)
            } else {
                SheetFrame(title: "New bot", message: "No machine can make a bot now.") {
                } actions: {
                    Button("Close") { dismiss() }
                        .buttonStyle(.pill(.primary))
                        .keyboardShortcut(.defaultAction)
                }
            }
        }
        .onAppear(perform: begin)
        .task(id: machineID) {
            guard let machine else { return }
            do {
                try await machine.loadRoles()
                try await machine.loadConnectors()
                failure = nil
            } catch {
                failure = error.userMessage
            }
        }
        .sheet(item: $setUp) { ref in
            if let machine {
                ConnectorSheet(machine: machine, name: ref.name)
            }
        }
    }

    // MARK: Steps

    private func frame(_ machine: MachineConnection) -> some View {
        SheetFrame(title: title, message: message(machine), width: Size.wideSheet) {
            switch step {
            case .name: nameStep(machine)
            case .roles: rolesStep(machine)
            case .connect: connectStep(machine)
            case .routines: routinesStep
            case .engines: enginesStep(machine)
            case .made: madeStep
            case .blank: EmptyView()
            }
            if let failure {
                ErrorLine(message: failure)
            }
        } actions: {
            if busy {
                Spinner()
            }
            actions(machine)
        }
        .onExitCommand { dismiss() }
    }

    @ViewBuilder
    private func nameStep(_ machine: MachineConnection) -> some View {
        if model.machinesForNewBot.count > 1 {
            Field(label: "On") {
                Select(
                    label: "Machine", selection: $machineID,
                    options: model.machinesForNewBot.map {
                        SelectOption(value: UUID?.some($0.id), title: $0.name)
                    },
                    wide: true)
            }
        }
        NameFields(title: $botTitle, like: $about, problem: nameProblem(on: machine))
    }

    @ViewBuilder
    private func rolesStep(_ machine: MachineConnection) -> some View {
        if let roles = machine.roles {
            RoleRows(roles: roles, blank: true) { name in
                switch name {
                case "": step = .blank
                case nil:
                    roleName = Self.ownWords
                    afterRole()
                case let name?:
                    roleName = name
                    afterRole()
                }
            }
        } else if failure == nil {
            LoadingLine(text: "Asking “\(machine.name)”")
        }
    }

    @ViewBuilder
    private func connectStep(_ machine: MachineConnection) -> some View {
        if let role {
            SettingsGroup {
                ForEach(role.connectors, id: \.self) { name in
                    let connector = machine.connector(named: name)
                    SettingsRow(
                        label: connector?.title ?? name,
                        detail: connector.map { $0.state == .ready ? "Added" : $0.standing }
                            ?? "Not on “\(machine.name)”",
                        failure: connector?.failure
                    ) {
                        if let connector, connector.state != .ready {
                            Button(connector.state == .notAdded ? "Add" : "Set up") {
                                add(connector, on: machine)
                            }
                            .buttonStyle(.pill(height: Size.smallButton))
                            .accessibilityLabel("Add \(connector.title)")
                        }
                    }
                }
            }
            DetailText("Nothing here is required. Each can be added later on the bot's page.")
        }
    }

    @ViewBuilder
    private var routinesStep: some View {
        if let role {
            SettingsGroup {
                if role.routines.isEmpty {
                    SettingsRow(label: "Nothing yet")
                }
                ForEach(role.routines, id: \.name) { routine in
                    SettingsRow(label: routine.when, detail: routine.what) {
                        Switch(
                            label: routine.when,
                            isOn: Binding(
                                get: { !routinesOff.contains(routine.name) },
                                set: { on in
                                    if on {
                                        routinesOff.remove(routine.name)
                                    } else {
                                        routinesOff.insert(routine.name)
                                    }
                                }))
                    }
                }
            }
            DetailText("It only tells you what it finds; it changes nothing by itself.")
        }
    }

    @ViewBuilder
    private func enginesStep(_ machine: MachineConnection) -> some View {
        VStack(spacing: Space.x2) {
            ForEach(engines ?? [], id: \.name) { choice in
                Row(
                    name: choice.name, detail: need(of: choice, on: machine),
                    selected: engine == choice.name, dimmed: !choosable(choice)
                ) {
                    engine = choice.name
                    modelName = ""
                    apiKey = ""
                }
                .disabled(!choosable(choice))
            }
        }
        if let chosen, chosen.provider {
            Field(label: "Model") {
                TextBox(label: "Model", prompt: "The provider's name for it", text: $modelName)
            }
            if !chosen.ready {
                Field(label: "API key", note: "Goes to the hub's vault, not kept on this Mac") {
                    TextBox(label: "API key", text: $apiKey, secure: true)
                }
            }
        }
    }

    @ViewBuilder
    private var madeStep: some View {
        ForEach(notes, id: \.self) { note in
            Text(note)
                .text(.body)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    @ViewBuilder
    private func actions(_ machine: MachineConnection) -> some View {
        switch step {
        case .name:
            Button("Cancel") { dismiss() }
                .buttonStyle(.pill)
                .keyboardShortcut(.cancelAction)
            Button("Continue") { step = .roles }
                .buttonStyle(.pill(.primary))
                .keyboardShortcut(.defaultAction)
                .disabled(nameProblem(on: machine) != nil)
        case .roles:
            Button("Back") { step = .name }
                .buttonStyle(.pill(.plain))
        case .blank:
            Button("Cancel") { dismiss() }
                .buttonStyle(.pill)
                .keyboardShortcut(.cancelAction)
        case .connect:
            Button("Skip") { step = .routines }
                .buttonStyle(.pill(.plain))
            Button("Continue") { step = .routines }
                .buttonStyle(.pill(.primary))
                .keyboardShortcut(.defaultAction)
        case .routines:
            if engineReady(on: machine) {
                Button("Start") { start(on: machine) }
                    .buttonStyle(.pill(.primary))
                    .keyboardShortcut(.defaultAction)
                    .disabled(busy || started)
            } else {
                Button("Choose what answers") { step = .engines }
                    .buttonStyle(.pill(.primary))
                    .keyboardShortcut(.defaultAction)
            }
        case .engines:
            Button("Start") { start(on: machine) }
                .buttonStyle(.pill(.primary))
                .keyboardShortcut(.defaultAction)
                .disabled(busy || started || !engineComplete)
        case .made:
            Button("Open chat") { dismiss() }
                .buttonStyle(.pill(.primary))
                .keyboardShortcut(.defaultAction)
        }
    }

    // MARK: State

    private var machine: MachineConnection? {
        model.machinesForNewBot.first { $0.id == machineID }
    }

    private var role: BotRole? {
        roleName.flatMap { machine?.role(named: $0) }
    }

    private var title: String {
        switch step {
        case .name: "New bot"
        case .roles: "Start from a role?"
        case .connect, .routines: trimmedTitle
        case .engines: "Choose what answers"
        case .made: "\(trimmedTitle) is ready"
        case .blank: "New bot"
        }
    }

    private func message(_ machine: MachineConnection) -> String? {
        switch step {
        case .name, .blank, .made: nil
        case .roles:
            "Optional: a role gives “\(trimmedTitle)” instructions, connectors and routines to start from."
        case .connect: "\(trimmedTitle) works best with:"
        case .routines: "It will also do this by itself:"
        case .engines:
            "Nothing on “\(machine.name)” can answer for it yet. Choose what should; it can be changed later on its page."
        }
    }

    private var trimmedTitle: String {
        botTitle.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private func nameProblem(on machine: MachineConnection) -> String? {
        botNameProblem(botTitle, taken: Set(machine.bots.map(\.name)))
    }

    private var chosen: EngineChoice? {
        engines?.first { $0.name == engine }
    }

    /// A harness needs to be installed; a provider can get its key here.
    private func choosable(_ choice: EngineChoice) -> Bool {
        choice.provider || choice.ready
    }

    private func need(of choice: EngineChoice, on machine: MachineConnection) -> String {
        if choice.ready { return choice.provider ? "Needs a model" : "Ready" }
        return choice.provider ? "Needs an API key" : "Install it on “\(machine.name)”"
    }

    private var engineComplete: Bool {
        guard let chosen else { return false }
        guard chosen.provider else { return chosen.ready }
        let hasKey = chosen.ready || !apiKey.trimmingCharacters(in: .whitespaces).isEmpty
        return hasKey && !modelName.trimmingCharacters(in: .whitespaces).isEmpty
    }

    /// Whether the hub has something to answer for a new bot by itself:
    /// what its bots already have, or a harness that asks before it acts.
    /// While the hub has not said, it is left to the hub.
    private func engineReady(on machine: MachineConnection) -> Bool {
        guard let engines else { return true }
        if engines.contains(where: { $0.ready && !$0.provider && $0.capabilities.asksBeforeActing })
        {
            return true
        }
        return machine.bots.contains { bot in
            engines.first { $0.name == bot.engine }?.ready ?? true
        }
    }

    /// Where the request leads first: the name, or, after the first run
    /// named the bot, the roles.
    private func begin() {
        switch request {
        case .create, .edit:
            let preferred = model.selectedMachine.flatMap { selected in
                model.machinesForNewBot.first { $0.id == selected.id }
            }
            machineID = (preferred ?? model.machinesForNewBot.first)?.id
        case .named(let machine, let title, let like):
            machineID = machine
            botTitle = title
            about = like
            step = .roles
        }
        Task { await loadEngines() }
    }

    /// The connectors step only when the role has connectors.
    private func afterRole() {
        let connectors = role?.connectors ?? []
        step = connectors.isEmpty ? .routines : .connect
        Task { await loadEngines() }
    }

    private func loadEngines() async {
        guard let machine, engines == nil else { return }
        engines = try? await machine.engines()
    }

    /// Adds it and opens its sheet for the keys or the sign-in it needs.
    private func add(_ connector: Connector, on machine: MachineConnection) {
        Task {
            do {
                if connector.state == .notAdded {
                    try await machine.addConnector(connector.name)
                }
                failure = nil
                if machine.connector(named: connector.name)?.state != .ready {
                    setUp = ConnectorRef(name: connector.name)
                }
            } catch {
                failure = error.userMessage
            }
        }
    }

    /// Has the hub make the bot and do its first thing; its chat opens on
    /// it. Without anything to answer, the engines are offered.
    private func start(on machine: MachineConnection) {
        guard let role else { return }
        busy = true
        let words = about.trimmingCharacters(in: .whitespacesAndNewlines)
        let chosen = chosen
        Task {
            do {
                if let chosen, chosen.provider, !chosen.ready {
                    let key = apiKey.trimmingCharacters(in: .whitespacesAndNewlines)
                    // The provider's key is the vault secret named like it.
                    try await machine.setSecret(key, named: chosen.name)
                    apiKey = ""
                }
                let kept = role.routines.map(\.name).filter { !routinesOff.contains($0) }
                let created = try await machine.createBot(
                    fromRole: role.name, name: botName(for: trimmedTitle), title: trimmedTitle,
                    about: words.isEmpty ? nil : words,
                    routines: routinesOff.isEmpty ? nil : kept, engine: chosen?.name,
                    model: chosen?.provider == true
                        ? modelName.trimmingCharacters(in: .whitespaces) : nil)
                started = true
                failure = nil
                model.bot = BotRef(machine: machine.id, bot: created.bot)
                model.show(.bots)
                if created.notes.isEmpty {
                    dismiss()
                } else {
                    notes = created.notes
                    step = .made
                }
            } catch {
                failure = error.userMessage
                // The hub found nothing to answer: the user chooses.
                if step == .routines, chosen == nil {
                    await loadEngines()
                    if engines?.isEmpty == false { step = .engines }
                }
            }
            busy = false
        }
    }
}
