import AppKit
import HubSession
import ImportRules
import MphantFFI
import SwiftUI

private func displayName(_ engine: String) -> String {
    switch engine.lowercased() {
    case "claude", "claude-code": "Claude"
    case "codex": "Codex"
    case "opencode": "OpenCode"
    case "deepseek": "DeepSeek"
    case "openai": "OpenAI"
    case "openai-agents": "OpenAI Agents"
    case "xai": "xAI"
    case "glm": "GLM"
    case "omp": "omp"
    default: engine.prefix(1).uppercased() + engine.dropFirst()
    }
}

struct RolePickerView: View {
    let model: AppModel
    let machine: HubSession
    @Environment(\.appLanguage) private var lang
    @ViewState private var engines: [EngineChoice]?

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.x16) {
                Text(lang.t("Import an external bot", "外部ボットを読み込む"))
                    .text(.title, .semibold)
                    .accessibilityAddTraits(.isHeader)
                DetailText(
                    lang.t(
                        "Connect Claude, Codex, OpenCode, or another external bot to chat with it here.",
                        "Claude、Codex、OpenCodeなどの外部ボットを接続してここでチャットできます。"))
                HStack {
                    Button(lang.localized("Import bot")) { model.botSheet = .create }
                        .buttonStyle(.pill(.primary))
                    Button(lang.localized("From archive (.zip)")) { model.importBot() }
                        .buttonStyle(.pill)
                }
                VStack(spacing: Space.x2) {
                    ForEach((engines ?? []).filter(\.ready), id: \.name) { engine in
                        Row(name: displayName(engine.name), detail: lang.t("Ready", "準備完了")) {
                            model.botSheet = .create
                        }
                    }
                }
            }
            .padding(Space.x24)
            .frame(maxWidth: Size.sheet + 2 * Space.x24)
            .frame(maxWidth: .infinity)
        }
        .task(id: machine.id) {
            engines = nil
            let result = try? await machine.engines()
            if !Task.isCancelled { engines = result }
        }
    }
}

struct NewBotSheet: View {
    let model: AppModel
    let request: AppModel.BotSheetRequest
    private enum Mode { case external, archive }
    @Environment(\.dismiss) private var dismiss
    @Environment(\.appLanguage) private var lang
    @Environment(\.theme) private var theme
    @ViewState private var mode = Mode.external
    @ViewState private var machineID: UUID?
    @ViewState private var engines: [EngineChoice]?
    @ViewState private var chosen: EngineChoice?
    @ViewState private var title = ""
    @ViewState private var customTitle = false
    @ViewState private var modelName = ""
    @ViewState private var savedKeys: Set<String> = []
    @ViewState private var apiKey = ""
    @ViewState private var cwd = ""
    @ViewState private var instructions = ""
    @ViewState private var failure: String?
    @ViewState private var busy = false

    private var machine: HubSession? {
        model.machinesForNewBot.first { $0.id == machineID }
    }

    var body: some View {
        SheetFrame(
            title: lang.localized("Import bot"),
            message: lang.t(
                "Wrap an external bot, harness, or agent so you can chat with it from Miniphant.",
                "外部のボットやハーネス、エージェントを読み込んで、Miniphantからやり取りできるようにします。"),
            width: Size.wideSheet
        ) {
            Tabs(
                selection: $mode,
                items: [
                    TabItem(value: .external, title: lang.localized("Connect external bot")),
                    TabItem(value: .archive, title: lang.localized("From archive (.zip)")),
                ], fills: true)
            if mode == .archive {
                Card {
                    CardTitle(
                        title: lang.localized("From archive (.zip)"),
                        detail: lang.t(
                            "Import an exported bot with its instructions, memory, and conversation history.",
                            "書き出したボットを指示、メモリ、会話履歴と一緒に読み込みます。"))
                }
            } else {
                external
            }
        } actions: {
            if busy { Spinner() }
            Button(lang.localized("Cancel")) { dismiss() }
                .buttonStyle(.pill)
                .keyboardShortcut(.cancelAction)
            if mode == .archive {
                Button(lang.t("Choose archive (.zip)…", "アーカイブ（.zip）を選択…")) {
                    dismiss()
                    Task { @MainActor in
                        await Task.yield()
                        model.importBot()
                    }
                }
                .buttonStyle(.pill(.primary))
                .keyboardShortcut(.defaultAction)
            } else {
                Button(lang.localized("Import"), action: submit)
                    .buttonStyle(.pill(.primary))
                    .keyboardShortcut(.defaultAction)
                    .disabled(!complete)
            }
        }
        .disabled(busy)
        .interactiveDismissDisabled(busy)
        .onAppear {
            if case .named(let id, let name, let like) = request {
                machineID = id
                title = name
                customTitle = !name.isEmpty
                instructions = like
            } else {
                let preferred = model.machinesForNewBot.first { $0.id == model.selectedMachine?.id }
                machineID = (preferred ?? model.machinesForNewBot.first)?.id
            }
        }
        .task(id: machine?.id) { await load() }
    }

    @ViewBuilder private var external: some View {
        if model.machinesForNewBot.count > 1 {
            Field(label: lang.t("Machine", "マシン")) {
                Select(
                    label: lang.t("Machine", "マシン"), selection: $machineID,
                    options: model.machinesForNewBot.map {
                        SelectOption(value: UUID?.some($0.id), title: $0.name)
                    }, wide: true)
            }
        }
        if let machine {
            if let engines {
                engineGroup(lang.localized("Harnesses"), engines.filter { !$0.provider })
                engineGroup(
                    lang.t("Remote agents & providers", "リモートエージェントとプロバイダー"),
                    engines.filter(\.provider))
                if let chosen {
                    fields(machine, chosen)
                } else if !engines.contains(where: { $0.provider || $0.ready }) {
                    DetailText(lang.t("No engines are available.", "利用可能なエンジンがありません。"))
                }
            } else if failure == nil {
                LoadingLine(text: lang.t("Loading engines…", "エンジンを読み込み中…"))
            }
            if let failure { ErrorLine(message: failure) }
        } else {
            DetailText(lang.t("No machine can import a bot now.", "現在ボットを読み込めるマシンがありません。"))
        }
    }

    @ViewBuilder private func engineGroup(_ heading: String, _ choices: [EngineChoice]) -> some View
    {
        if !choices.isEmpty {
            Field(label: heading) {
                VStack(spacing: Space.x2) {
                    ForEach(choices, id: \.name) { choice in
                        let selected = chosen?.name == choice.name
                        let available = choice.provider || choice.ready
                        Button {
                            select(choice)
                        } label: {
                            HStack {
                                Image(systemName: selected ? "checkmark.circle.fill" : "circle")
                                    .foregroundStyle(selected ? theme.accent : theme.tertiary)
                                Text(displayName(choice.name))
                                Spacer()
                                Text(
                                    (choice.ready || savedKeys.contains(choice.name))
                                        ? lang.t("Ready", "準備完了")
                                        : choice.provider
                                            ? lang.t("Needs an API key", "APIキーが必要")
                                            : lang.t("Not installed", "未インストール")
                                )
                                .font(.caption)
                                .foregroundStyle(choice.ready ? theme.accent : theme.secondary)
                                .padding(.horizontal, Space.x8).padding(.vertical, Space.x4)
                                .background(
                                    choice.ready ? theme.accentSoft : theme.fill, in: Capsule())
                            }
                            .padding(Space.x6)
                            .background(
                                selected ? theme.accentSoft : theme.cardFill,
                                in: RoundedRectangle(cornerRadius: Radius.tab)
                            )
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .disabled(!available)
                        .opacity(available ? 1 : 0.55)
                    }
                }
            }
        }
    }

    @ViewBuilder private func fields(_ machine: HubSession, _ choice: EngineChoice) -> some View {
        let label = lang.t("Display name", "表示名")
        Field(label: label) {
            TextBox(
                label: label,
                text: Binding(
                    get: { title },
                    set: {
                        title = $0
                        customTitle = !trim($0).isEmpty
                    }))
        }
        if let problem { ErrorLine(message: problem) }
        if choice.provider {
            Field(label: lang.localized("Model")) {
                TextBox(
                    label: lang.localized("Model"),
                    prompt: lang.t("The provider's name for it", "プロバイダーのモデル名"), text: $modelName)
            }
            if !choice.ready && !savedKeys.contains(choice.name) {
                Field(
                    label: lang.localized("API key"),
                    note: lang.t(
                        "Stored in the hub's vault, not kept on this Mac",
                        "ハブの保管庫に保存され、このMacには残りません")
                ) {
                    TextBox(label: lang.localized("API key"), text: $apiKey, secure: true)
                }
            }
        }
        Field(label: lang.localized("Working directory"), note: lang.t("Optional", "任意")) {
            HStack {
                TextBox(label: lang.localized("Working directory"), text: $cwd)
                if machine.isLocal {
                    Button(lang.t("Browse…", "参照…")) {
                        let panel = NSOpenPanel()
                        panel.canChooseFiles = false
                        panel.canChooseDirectories = true
                        if panel.runModal() == .OK, let url = panel.url { cwd = url.path }
                    }.buttonStyle(.pill)
                }
            }
        }
        let wrapper = lang.t("Wrapper instructions", "ラッパーへの指示")
        Field(label: wrapper, note: lang.t("Optional", "任意")) {
            TextArea(label: wrapper, text: $instructions, height: 80)
        }
    }

    private func load() async {
        savedKeys = []
        engines = nil
        chosen = nil
        apiKey = ""
        modelName = ""
        cwd = ""
        failure = nil
        guard let machine else { return }
        do {
            let result = try await machine.engines()
            guard !Task.isCancelled else { return }
            engines = result
            if let first = result.first(where: { $0.ready && !$0.provider }) ?? result.first(
                where: {
                    $0.ready
                }) ?? result.first(where: { $0.provider })
            {
                select(first)
            }
        } catch {
            if !Task.isCancelled { failure = error.userMessage }
        }
    }

    private func select(_ choice: EngineChoice) {
        guard chosen?.name != choice.name else { return }
        chosen = choice
        apiKey = ""
        modelName = ""
        failure = nil
        if !customTitle { title = displayName(choice.name) }
    }

    private func trim(_ value: String) -> String {
        value.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private var problem: String? {
        guard let machine,
            let message = botNameProblem(trim(title), taken: Set(machine.bots.map(\.name)))
        else { return nil }
        return lang.t(
            message, trim(title).isEmpty ? "表示名を入力してください。" : "同じ名前のボットがあります。別の名前を入力してください。")
    }

    private var complete: Bool {
        guard machine != nil, let chosen, problem == nil else { return false }
        return chosen.provider
            ? !trim(modelName).isEmpty
                && (chosen.ready || savedKeys.contains(chosen.name) || !trim(apiKey).isEmpty)
            : chosen.ready
    }

    private func submit() {
        guard complete, !busy, let machine, let chosen else { return }
        let before = Set(machine.bots.map(\.name))
        let title = trim(title)
        // A display name entirely in Japanese has no ASCII slug.
        let base = String((botName(for: chosen.name) ?? "bot").prefix(22))
        var sent = botName(for: title) ?? base
        var suffix = 2
        while before.contains(sent) {
            sent = "\(base)-\(suffix)"
            suffix += 1
        }
        let directory = trim(cwd)
        busy = true
        failure = nil
        Task { @MainActor in
            defer { busy = false }
            do {
                if chosen.provider && !chosen.ready && !savedKeys.contains(chosen.name) {
                    try await machine.setSecret(trim(apiKey), named: chosen.name)
                    apiKey = ""
                    savedKeys.insert(chosen.name)
                }
                let warning = try await machine.createBot(
                    name: sent, title: title, engine: chosen.name,
                    model: chosen.provider ? trim(modelName) : nil,
                    cwd: directory.isEmpty ? nil : directory, instructions: instructions)
                let name = madeBotName(sent: sent, before: before, after: machine.bots.map(\.name))
                let ref = BotRef(machine: machine.id, bot: name)
                model.recordBotWarning(warning, of: ref)
                model.bot = ref
                model.show(.bots)
                dismiss()
            } catch {
                failure = error.userMessage
            }
        }
    }
}
