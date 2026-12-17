import HubSession
import MphantFFI
import SwiftUI

/// A bot's page, opened from its header: what it knows about the user, what
/// it does by itself, what it may touch, its instructions, and under More
/// what answers for it. Each is changed in place or in its own sheet; a
/// device paired read-only sees the same page without controls.
struct BotPageView: View {
    let model: AppModel
    let machine: HubSession
    let bot: Bot

    @ViewState private var memory: String?
    @ViewState private var instructions: String?
    @ViewState private var engines: [EngineChoice] = []
    @ViewState private var failure: String?
    @ViewState private var addingRoutine = false
    @ViewState private var changing: RoutineRef?
    @ViewState private var setUp: ConnectorRef?
    @ViewState private var aboutYou = false
    @ViewState private var connectors = false

    /// A routine of the bot, for the sheet that changes it.
    private struct RoutineRef: Identifiable {
        let routine: Routine
        var id: String { routine.name }
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.x24) {
                knows
                byItself
                touches
                if machine.choosesSkills {
                    skillsSection
                }
                if usesBrowser {
                    browserSection
                }
                instructionsSection
                more
                if let failure {
                    ErrorLine(message: failure)
                        .padding(.horizontal, Space.x4)
                }
                if machine.state == .connected, !machine.control {
                    DetailText("This device is paired read-only")
                        .padding(.horizontal, Space.x4)
                }
            }
            .padding(.horizontal, Space.x48)
            .padding(.vertical, Space.x24)
            .frame(maxWidth: Size.settingsColumn, alignment: .leading)
            .frame(maxWidth: .infinity)
            .overlayScrollers()
        }
        .task(id: machine.state == .connected) { await load() }
        .sheet(isPresented: $addingRoutine) {
            RoutineSheet(machine: machine, bot: bot)
        }
        .sheet(item: $changing) { ref in
            RoutineSheet(machine: machine, bot: bot, editing: ref.routine)
        }
        .sheet(item: $setUp) { ref in
            ConnectorSheet(machine: machine, name: ref.name)
        }
        .sheet(isPresented: $aboutYou) {
            AboutYouSheet(machine: machine)
        }
        .sheet(isPresented: $connectors) {
            ConnectorsSheet(machine: machine)
        }
    }

    private var ref: BotRef {
        BotRef(machine: machine.id, bot: bot.name)
    }

    private var canChange: Bool {
        machine.state == .connected && machine.control
    }

    // MARK: Groups

    private var knows: some View {
        SettingsSection(label: "What it knows about you") {
            SettingsRow(
                label: "About you",
                detail: "Shared by every bot on “\(machine.name)”"
            ) {
                Button("Open") { aboutYou = true }
                    .buttonStyle(.pill(height: Size.smallButton))
                    .accessibilityLabel("Open About you")
            }
            SettingsRow(label: "What it remembers", detail: memoryLine) {
                Button("Open") { model.memory = ref }
                    .buttonStyle(.pill(height: Size.smallButton))
                    .accessibilityLabel("Open what it remembers")
            }
        }
    }

    private var byItself: some View {
        SettingsSection(label: "What it does by itself") {
            if bot.routines.isEmpty {
                SettingsRow(label: "Nothing yet")
            }
            ForEach(bot.routines, id: \.name) { routine in
                SettingsRow(label: routine.when, detail: routine.what) {
                    if canChange {
                        Button("Change") { changing = RoutineRef(routine: routine) }
                            .buttonStyle(.pill(height: Size.smallButton))
                            .accessibilityLabel("Change “\(routine.name)”")
                    }
                }
            }
            if canChange {
                SettingsRow(label: "New routine", detail: "At a time of day or on an interval") {
                    Button("Add") { addingRoutine = true }
                        .buttonStyle(.pill(height: Size.smallButton))
                        .accessibilityLabel("Add a routine")
                }
            }
        }
    }

    private var touches: some View {
        SettingsSection(label: "What it may touch", grouped: false) {
            if machine.connectors != nil {
                BotConnectorsGroup(
                    machine: machine,
                    allowed: Binding(
                        get: { bot.connectors },
                        set: { allowed in
                            change { try await machine.setBotConnectors(allowed, of: bot.name) }
                        }),
                    editable: canChange,
                    // Added on the machine and allowed to the bot at once.
                    add: { name in
                        change {
                            try await machine.addConnector(name)
                            if let allowed = bot.connectors, !allowed.contains(name) {
                                try await machine.setBotConnectors(allowed + [name], of: bot.name)
                            }
                            if machine.connector(named: name)?.state != .ready {
                                setUp = ConnectorRef(name: name)
                            }
                        }
                    })
            } else {
                SettingsGroup {
                    SettingsRow(label: "Asking “\(machine.name)”") { Spinner() }
                }
            }
            SettingsGroup {
                SettingsRow(
                    label: "Connectors on “\(machine.name)”",
                    detail: "Shared by every bot on it: add them, sign in, remove them"
                ) {
                    Button("Open") { connectors = true }
                        .buttonStyle(.pill(height: Size.smallButton))
                        .accessibilityLabel("Open the connectors on “\(machine.name)”")
                }
            }
        }
    }

    private var skillsSection: some View {
        SettingsSection(label: "Skills it may follow", grouped: false) {
            if machine.skills != nil {
                BotSkillsGroup(
                    machine: machine,
                    allowed: Binding(
                        get: { bot.skills },
                        set: { allowed in
                            change { try await machine.setBotSkills(allowed, of: bot.name) }
                        }),
                    editable: canChange)
            } else {
                SettingsGroup {
                    SettingsRow(label: "Asking “\(machine.name)”") { Spinner() }
                }
            }
        }
    }

    /// Whether the bot has a browser of its own: it is open, or the
    /// machine has the browser connector and the bot may use it.
    private var usesBrowser: Bool {
        if bot.browser { return true }
        guard let browser = machine.connector(named: Self.browserConnector),
            browser.state != .notAdded
        else { return false }
        return bot.connectors?.contains(Self.browserConnector) ?? true
    }

    /// The hub's name for the bot's own browser among the connectors.
    private static let browserConnector = "browser"

    private var browserSection: some View {
        SettingsSection(label: "Its browser") {
            SettingsRow(
                label: bot.browser ? "Open" : "Closed",
                detail: bot.browser
                    ? "Watch what it does there"
                    : "It opens when \(bot.title) uses it"
            ) {
                if bot.browser {
                    Button("Watch") { model.showBrowser(ref) }
                        .buttonStyle(.pill(height: Size.smallButton))
                        .accessibilityLabel("Watch its browser")
                }
            }
            if canChange {
                SettingsRow(
                    label: "Sign in to a site",
                    detail: "Take its browser over and sign in; it stays signed in for \(bot.title)"
                ) {
                    Button("Take over") { signIn() }
                        .buttonStyle(.pill(height: Size.smallButton))
                        .accessibilityLabel("Take its browser over")
                }
                SettingsRow(
                    label: "Forget this browser",
                    detail:
                        "Closes it and deletes what it keeps: the sites it was signed in to forget it"
                ) {
                    Button("Forget") { model.forgettingBrowser = ref }
                        .buttonStyle(.pill(height: Size.smallButton))
                        .accessibilityLabel("Forget its browser")
                }
            }
        }
    }

    /// Takes the browser over, opening it if it is closed, and shows it.
    private func signIn() {
        change {
            try await machine.takeOver(machine.browser(for: bot.name))
            model.showBrowser(ref)
        }
    }

    private var instructionsSection: some View {
        SettingsSection(label: "Instructions") {
            SettingsRow(label: roleTitle ?? "Its own", detail: instructionsLine) {
                if canChange {
                    Button("Edit") { model.botSheet = .edit(ref) }
                        .buttonStyle(.pill(height: Size.smallButton))
                        .accessibilityLabel("Edit instructions")
                }
            }
        }
    }

    private var more: some View {
        SettingsSection(label: "More") {
            SettingsRow(label: "Answered by") {
                if canChange, !engines.isEmpty {
                    Select(
                        label: "Answered by",
                        selection: Binding(get: { bot.engine }, set: changeEngine),
                        options: engineOptions)
                } else {
                    DetailText(bot.engine)
                }
            }
            if let modelName = bot.model {
                SettingsRow(label: "Model", detail: modelName) {
                    if canChange {
                        Button("Change") { model.botSheet = .edit(ref) }
                            .buttonStyle(.pill(height: Size.smallButton))
                            .accessibilityLabel("Change the model")
                    }
                }
            }
            SettingsRow(label: "Working folder", detail: bot.cwd ?? "Its own folder") {
                if canChange {
                    Button("Change") { model.botSheet = .edit(ref) }
                        .buttonStyle(.pill(height: Size.smallButton))
                        .accessibilityLabel("Change the working folder")
                }
            }
            SettingsRow(
                label: "Export",
                detail: "An archive of its instructions, memory, routines and conversation"
            ) {
                Button("Export") { model.exportBot(ref) }
                    .buttonStyle(.pill(height: Size.smallButton))
            }
            if canChange {
                SettingsRow(label: "Remove", detail: "Deletes it from “\(machine.name)”") {
                    Button("Remove") { model.removingBot = ref }
                        .buttonStyle(.pill(height: Size.smallButton))
                }
            }
        }
    }

    // MARK: State

    private var memoryLine: String {
        guard let memory else { return " " }
        let line = memory.split(whereSeparator: \.isNewline)
            .map { $0.trimmingCharacters(in: CharacterSet(charactersIn: "#-* ")) }
            .first { !$0.isEmpty }
        return line ?? "Nothing yet"
    }

    private var instructionsLine: String {
        guard let instructions else { return " " }
        let text = instructions.split(whereSeparator: \.isNewline)
            .map { $0.trimmingCharacters(in: CharacterSet(charactersIn: "#-* ")) }
            .filter { !$0.isEmpty }
            .joined(separator: " ")
        guard !text.isEmpty else { return "None yet" }
        return text.count > 140 ? text.prefix(140) + "…" : text
    }

    private var roleTitle: String? {
        bot.role.flatMap(machine.role(named:))?.title
    }

    /// Harnesses, then model providers, then an engine set by hand in the
    /// bot's files.
    private var engineOptions: [SelectOption<String>] {
        var options: [SelectOption<String>] = []
        for (header, provider) in [("Harnesses", false), ("Model providers", true)] {
            let choices = engines.filter { $0.provider == provider }
            for (index, choice) in choices.enumerated() {
                let title =
                    choice.ready
                    ? choice.name
                    : "\(choice.name) — \(provider ? "needs an API key" : "not installed")"
                options.append(
                    SelectOption(
                        value: choice.name, title: title, header: index == 0 ? header : nil))
            }
        }
        if !engines.contains(where: { $0.name == bot.engine }) {
            options.append(SelectOption(value: bot.engine, title: bot.engine, header: "Custom"))
        }
        return options
    }

    private func load() async {
        guard machine.state == .connected else { return }
        // Each part on its own: a read-only device is refused some.
        memory = try? await machine.memory(of: bot.name)
        instructions = try? await machine.instructions(of: bot.name)
        try? await machine.loadRoles()
        if machine.control {
            engines = (try? await machine.engines()) ?? []
        }
        do {
            try await machine.loadConnectors()
        } catch {
            failure = error.userMessage
        }
        if machine.choosesSkills {
            do {
                try await machine.loadSkills()
            } catch {
                failure = error.userMessage
            }
        }
    }

    /// A harness answers at once; a model provider needs a model, which the
    /// bot's form asks for.
    private func changeEngine(to name: String) {
        guard name != bot.engine else { return }
        if engines.first(where: { $0.name == name })?.provider ?? true {
            model.botSheet = .edit(ref)
            return
        }
        change {
            let instructions = try await machine.instructions(of: bot.name)
            let warning = try await machine.editBot(
                bot.name, title: bot.title, engine: name, model: nil, cwd: bot.cwd,
                instructions: instructions)
            model.botWarning = warning.map { (ref, $0) }
        }
    }

    /// Runs one change; the hub's refusal is shown in its own words.
    private func change(_ work: @escaping () async throws -> Void) {
        Task {
            do {
                try await work()
                failure = nil
            } catch {
                failure = error.userMessage
            }
        }
    }
}
