import HubSession
import ImportRules
import MphantFFI
import SwiftUI

/// Defines a bot on a machine this device may control, or changes one. What
/// answers for the bot is chosen from the engines its hub offers.
struct BotSheet: View {
    @Environment(\.appLanguage) private var lang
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
    /// The connectors the bot may use; `nil` for every one.
    @ViewState private var allowed: [String]?
    /// The skills the bot may follow; `nil` for every one.
    @ViewState private var skills: [String]?
    /// True until the hub's engines, and an edited bot's instructions, arrived.
    @ViewState private var loading = true
    @ViewState private var failure: String?
    @ViewState private var busy = false
    @FocusState private var focus: Focus?

    private enum Focus {
        case name, title
    }

    var body: some View {
        SheetFrame(
            title: heading,
            message:
                lang.t(
                    "A bot keeps its instructions, memory and conversation whichever engine answers for it.",
                    "エンジンを変更してもボットの指示、メモリ、会話は保持されます。"),
            width: Size.wideSheet
        ) {
            VStack(alignment: .leading, spacing: Space.x12) {
                identity
                enginePicker
                if isProvider {
                    Field(label: lang.localized("Model")) {
                        TextBox(
                            label: lang.localized("Model"),
                            prompt: lang.t("The provider's name for it", "プロバイダーのモデル名"),
                            text: $modelName)
                    }
                    if selected?.ready == false {
                        Field(
                            label: lang.localized("API key"),
                            note: lang.t(
                                "Goes to the hub's vault, not kept on this Mac",
                                "ハブの保管庫に保存され、このMacには残りません")
                        ) {
                            TextBox(label: lang.localized("API key"), text: $apiKey, secure: true)
                        }
                    }
                }
                Field(
                    label: lang.localized("Working directory"),
                    note: lang.t(
                        "Optional; the bot's own directory otherwise", "省略するとボット専用のディレクトリを使用します")
                ) {
                    TextBox(label: lang.localized("Working directory"), text: $cwd)
                }
                Field(label: lang.localized("Instructions")) {
                    TextArea(label: lang.localized("Instructions"), text: $instructions)
                }
                if let machine, machine.connectors != nil {
                    Field(label: lang.t("May use", "使用できるコネクタ")) {
                        BotConnectorsGroup(machine: machine, allowed: $allowed)
                    }
                }
                if let machine, machine.choosesSkills, machine.skills != nil {
                    Field(label: lang.t("May follow", "使用できるスキル")) {
                        BotSkillsGroup(machine: machine, allowed: $skills)
                    }
                }
            }
            .disabled(loading)
            if let failure {
                ErrorLine(message: failure)
            }
        } actions: {
            if loading {
                Spinner()
            }
            Button(lang.localized("Cancel")) { dismiss() }
                .buttonStyle(.pill)
                .keyboardShortcut(.cancelAction)
            Button(isEditing ? lang.localized("Save") : lang.localized("Import"), action: submit)
                .buttonStyle(.pill(.primary))
                .keyboardShortcut(.defaultAction)
                .disabled(busy || loading || !isComplete)
        }
        .onAppear(perform: prefill)
        // Each time the sheet is shown, and again when another machine is
        // chosen: readiness changes as harnesses are installed and keys stored.
        .task(id: machineID) { await load() }
    }

    // MARK: - Fields

    @ViewBuilder
    private var identity: some View {
        switch request {
        case .create, .named:
            if model.machinesForNewBot.count > 1 {
                Field(label: lang.t("Machine", "マシン")) {
                    Select(
                        label: lang.t("Machine", "マシン"), selection: $machineID,
                        options: model.machinesForNewBot.map {
                            SelectOption(value: UUID?.some($0.id), title: $0.name)
                        },
                        wide: true)
                }
            }
            Field(label: lang.localized("Name")) {
                TextBox(
                    label: lang.localized("Name"), prompt: lang.t("a-z, 0-9 and -", "英小文字、数字、ハイフン"),
                    text: $name
                )
                .focused($focus, equals: .name)
            }
        case .edit(let ref):
            Field(label: lang.localized("Name")) {
                Text(ref.bot)
                    .text(.body)
                    .textSelection(.enabled)
            }
        }
        Field(label: lang.localized("Title")) {
            TextBox(
                label: lang.localized("Title"),
                prompt: lang.t("How the bot is shown, e.g. Mail bot", "表示名（例：メールボット）"), text: $title
            )
            .focused($focus, equals: .title)
        }
    }

    /// The chosen engine's own title says when it cannot answer yet, and why.
    private var enginePicker: some View {
        Field(label: lang.localized("Engine")) {
            Select(
                label: lang.localized("Engine"), selection: $engine, options: engineOptions,
                wide: true)
        }
    }

    /// Harnesses, then model providers, then an engine set by hand in the
    /// bot's files, which stays selectable.
    private var engineOptions: [SelectOption<String>] {
        var options: [SelectOption<String>] = []
        func add(_ choices: [EngineChoice], under header: String) {
            for (index, choice) in choices.enumerated() {
                options.append(
                    SelectOption(
                        value: choice.name, title: label(choice), header: index == 0 ? header : nil)
                )
            }
        }
        add(engines.filter { !$0.provider }, under: lang.localized("Harnesses"))
        add(engines.filter(\.provider), under: lang.t("Model providers", "モデルプロバイダー"))
        if !engine.isEmpty, selected == nil {
            options.append(
                SelectOption(value: engine, title: engine, header: lang.t("Custom", "カスタム")))
        }
        return options
    }

    private func label(_ choice: EngineChoice) -> String {
        if choice.ready { return choice.name }
        let reason =
            choice.provider
            ? lang.t("needs an API key", "APIキーが必要")
            : lang.t(
                "not installed on \(machine?.name ?? "the machine")",
                "\(machine?.name ?? "マシン") に未インストール")
        return "\(choice.name) — \(reason)"
    }

    // MARK: - State

    private var isEditing: Bool {
        if case .edit = request { true } else { false }
    }

    private var heading: String {
        switch request {
        case .create, .named: lang.localized("Import bot")
        case .edit(let ref):
            lang.t("Edit “\(editedBot?.title ?? ref.bot)”", "「\(editedBot?.title ?? ref.bot)」を編集")
        }
    }

    private var machine: HubSession? {
        switch request {
        case .create, .named: model.machinesForNewBot.first { $0.id == machineID }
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
        case .create, .named:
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
            allowed = bot.connectors
            skills = bot.skills
        }
    }

    private func load() async {
        guard let machine else { return }
        loading = true
        do {
            engines = try await machine.engines()
            try await machine.loadConnectors()
            if machine.choosesSkills {
                try await machine.loadSkills()
            }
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
                case .create, .named:
                    let sent = name.trimmingCharacters(in: .whitespaces)
                    let before = Set(machine.bots.map(\.name))
                    let warning = try await machine.createBot(
                        name: sent, title: title, engine: engine,
                        model: isProvider ? modelName : nil, cwd: cwd.isEmpty ? nil : cwd,
                        instructions: instructions)
                    let name = madeBotName(
                        sent: sent, before: before, after: machine.bots.map(\.name))
                    model.recordBotWarning(warning, of: BotRef(machine: machine.id, bot: name))
                    if allowed != nil {
                        try await machine.setBotConnectors(allowed, of: name)
                    }
                    if machine.choosesSkills, skills != nil {
                        try await machine.setBotSkills(skills, of: name)
                    }
                    model.bot = BotRef(machine: machine.id, bot: name)
                    model.show(.bots)
                case .edit(let ref):
                    let warning = try await machine.editBot(
                        ref.bot, title: title, engine: engine,
                        model: isProvider ? modelName : nil, cwd: cwd.isEmpty ? nil : cwd,
                        instructions: instructions)
                    model.recordBotWarning(warning, of: ref)
                    if allowed != editedBot?.connectors {
                        try await machine.setBotConnectors(allowed, of: ref.bot)
                    }
                    if machine.choosesSkills, skills != editedBot?.skills {
                        try await machine.setBotSkills(skills, of: ref.bot)
                    }
                }
                dismiss()
            } catch {
                failure = error.userMessage
            }
            busy = false
        }
    }
}
