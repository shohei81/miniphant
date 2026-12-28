import HubSession
import MphantFFI
import SwiftUI

/// Starts a session: in which folder, with which agent, model and effort, on
/// which machine. All of it but the folder is filled in with what ran there
/// last.
struct NewSessionView: View {
    let model: AppModel
    let preferred: UUID?
    @ViewState private var chosenMachine: UUID?
    @ViewState private var options: StartOptions?
    /// The machine `options` are of.
    @ViewState private var asked: UUID?
    @ViewState private var picks = StartPicks()
    /// While the user is asked whether to set it up.
    @ViewState private var lacking: Lacking?
    @ViewState private var showsModels = false
    @ViewState private var query = ""
    /// What the machine found for it, and whether it still looks.
    @ViewState private var found: [KnownFolder] = []
    @ViewState private var looks = false
    @ViewState private var folder: String?
    @ViewState private var browses = false
    @ViewState private var starting = false
    @ViewState private var failure: String?

    init(model: AppModel, preferred: UUID?, folder: String?) {
        self.model = model
        self.preferred = preferred
        _folder = ViewState(initialValue: folder)
    }

    private struct InSight: Equatable {
        let active: Bool
        let machine: UUID?
    }

    private struct Search: Equatable {
        let words: String
        let machine: UUID?
    }

    private var machine: HubSession? {
        let ready = model.ready
        return ready.first { $0.id == chosenMachine ?? preferred ?? model.preferences.lastMachine }
            ?? ready.first
    }

    var body: some View {
        CardPage {
            if let machine {
                VStack(alignment: .leading, spacing: Space.x16) {
                    if let options { folders(options, on: machine) }
                    choices(on: machine)
                    if options == nil, failure == nil { LoadingLine(text: "Asking the machine…") }
                }
            } else if !model.coming.isEmpty {
                // It is here in a moment, and then the page goes on.
                LoadingLine(text: "Connecting…")
            } else if model.shown.isEmpty {
                Button("Choose machines to show") { (model.page, model.path) = (.machines, []) }
                    .buttonStyle(.pill)
            } else {
                Text("Watching only. To type from here, connect again with a code for May type.")
                    .type(.control).foregroundStyle(Theme.secondary)
            }
            if let failure { ErrorLine(text: failure) }
        }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            if let machine, let options {
                BottomButton {
                    start(options, on: machine)
                } label: {
                    if starting {
                        Spinner()
                        Text("Starting…")
                    } else if let folder {
                        Text("Start in \(FolderSearch.name(of: folder))")
                    } else {
                        Text("Choose a folder")
                    }
                }
                .disabled(folder == nil || starting)
            }
        }
        .page(String(localized: "New session"), back: .x)
        // Also when the page is in front again, after an agent was set up.
        .task(id: InSight(active: model.active, machine: machine?.id)) {
            if model.active { await load() }
        }
        .task(id: Search(words: typed, machine: machine?.id)) { await look() }
        .sheet(isPresented: $browses) {
            if let machine {
                FolderBrowser(machine: machine, start: folder ?? "~") { path, isRepository in
                    if isRepository { picks.repository = path }
                    choose(path)
                }
            }
        }
        .sheet(item: $lacking) { lacking in
            if let machine {
                SetUpSheet(
                    harness: lacking.harness, step: lacking.step, on: model.name(of: machine)
                ) {
                    setUp(lacking.harness, lacking.step, on: machine)
                }
            }
        }
    }

    /// An agent that has to be installed or signed in to first.
    private struct Lacking: Identifiable {
        let harness: Harness
        let step: SetUpStep
        var id: String { harness.name }
    }

    // MARK: - Choices

    private func plan(_ options: StartOptions, on machine: HubSession) -> StartPlan {
        StartPlan(
            picks, options: options,
            folder: folder.map { FolderSearch.absolute($0, home: options.home) },
            machine: machine.id, memory: model.preferences.started)
    }

    /// The agent, its model and effort, whether it has a working tree of its
    /// own, and the machine where there are several.
    @ViewBuilder
    private func choices(on machine: HubSession) -> some View {
        let machines = model.ready
        let plan = options.map { self.plan($0, on: machine) }
        if options != nil || machines.count > 1 {
            CardSection(
                footer: plan?.worktree == nil
                    ? nil
                    : String(
                        localized:
                            "On a branch of its own, from the last commit. What is not committed stays behind."
                    )
            ) {
                CardGroup {
                    if let options, let plan {
                        agent(options, plan)
                        if let harness = plan.harness {
                            if !harness.models.isEmpty || options.more { models(harness, plan) }
                            if let runs = plan.runs, !runs.efforts.isEmpty {
                                efforts(harness, runs, plan)
                            }
                        }
                        if plan.inRepository { worktree }
                    }
                    if machines.count > 1 {
                        ChoiceRow(
                            symbol: .server, title: String(localized: "Machine"),
                            value: model.name(of: machine)
                        ) {
                            ForEach(machines) { one in
                                MenuChoice(title: model.name(of: one), chosen: one === machine) {
                                    guard one !== machine else { return }
                                    chosenMachine = one.id
                                    folder = nil
                                    picks = StartPicks()
                                }
                            }
                        }
                    }
                }
                .sensoryFeedback(.selection, trigger: picks.agent)
                .sensoryFeedback(.selection, trigger: picks.model)
                .sensoryFeedback(.selection, trigger: picks.effort)
            }
        }
        if let options, let harness = plan?.harness, harness.models.isEmpty, !options.more,
            let detail = harness.detail
        {
            Text(verbatim: detail).type(.caption).foregroundStyle(Theme.secondary)
                .padding(.horizontal, Space.x16)
        }
    }

    private func agent(_ options: StartOptions, _ plan: StartPlan) -> some View {
        ChoiceRow(
            symbol: .bot, title: String(localized: "Agent"),
            value: plan.harness?.title ?? String(localized: "Shell"),
            mark: .some(plan.harness?.name)
        ) {
            ForEach(options.harnesses, id: \.name) { harness in
                MenuChoice(
                    title: harness.title, detail: harness.needs, mark: .some(harness.name),
                    quiet: !harness.isReady, chosen: harness.name == plan.harness?.name
                ) {
                    if harness.isReady {
                        picks.take(agent: harness.name)
                    } else if let step = harness.step {
                        lacking = Lacking(harness: harness, step: step)
                    }
                }
                .disabled(!harness.isReady && harness.step == nil)
            }
            MenuChoice(
                title: String(localized: "Shell"), mark: .some(nil), chosen: plan.harness == nil
            ) { picks.take(agent: nil) }
        }
    }

    @ViewBuilder
    private func models(_ harness: Harness, _ plan: StartPlan) -> some View {
        let own = harness.ownModel?.title ?? harness.defaultModel
        let title = String(localized: "Model")
        let value =
            harness.models.isEmpty
            ? String(localized: "Reading the models…")
            : plan.model?.title ?? own ?? String(localized: "Default")
        if harness.models.count > ModelSheet.mostInMenu {
            Button {
                showsModels = true
            } label: {
                ChoiceLabel(symbol: .slidersHorizontal, title: title, value: value)
            }
            .buttonStyle(.cardRow)
            .sheet(isPresented: $showsModels) {
                ModelSheet(models: harness.models, own: own, chosen: plan.model?.id) {
                    picks.model = .some($0)
                }
            }
        } else {
            ChoiceRow(symbol: .slidersHorizontal, title: title, value: value) {
                MenuChoice(
                    title: String(localized: "Default"), detail: own, chosen: plan.model == nil
                ) { picks.model = .some(nil) }
                ForEach(harness.models, id: \.id) { one in
                    MenuChoice(
                        title: one.title, detail: one.detail, chosen: one.id == plan.model?.id
                    ) { picks.model = one.id }
                }
            }
            .disabled(harness.models.isEmpty)
        }
    }

    private func efforts(_ harness: Harness, _ runs: AgentModel, _ plan: StartPlan) -> some View {
        let own = harness.ownEffort(runs).map(effortTitle)
        return ChoiceRow(
            symbol: .gauge, title: String(localized: "Effort"),
            value: plan.effort.map(effortTitle) ?? own ?? String(localized: "Default")
        ) {
            MenuChoice(
                title: String(localized: "Default"), detail: own, chosen: plan.effort == nil
            ) { picks.effort = .some(nil) }
            ForEach(runs.efforts, id: \.self) { one in
                MenuChoice(title: effortTitle(effort: one), chosen: one == plan.effort) {
                    picks.effort = one
                }
            }
        }
    }

    /// Whether it works in a working tree of its own, and on which branch.
    @ViewBuilder
    private var worktree: some View {
        SwitchRow(
            symbol: .gitBranch, title: String(localized: "Working tree of its own"),
            isOn: $picks.worktree)
        if picks.worktree {
            LabelledField(label: "Branch (one is made up without a name)") {
                TextField(text: $picks.branch) { Text(verbatim: "") }
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
            }
            .padding(.horizontal, Space.x16)
            .padding(.vertical, Space.x12)
            .overlay(alignment: .bottom) { Hairline().padding(.leading, Space.x16) }
        }
    }

    private func folders(_ options: StartOptions, on machine: HubSession) -> some View {
        let listed = shown(options)
        return VStack(alignment: .leading, spacing: Space.x8) {
            FieldBox(placeholder: "Search, or type a path", text: $query, searches: true) {
                if FolderSearch.isPath(typed) { choose(typed) }
            }
            .keyboardType(.URL)
            CardGroup {
                if FolderSearch.isPath(typed) {
                    Button {
                        choose(typed)
                    } label: {
                        CardRow(symbol: .folder, title: String(localized: "Use \(typed)"))
                    }
                }
                ForEach(listed, id: \.path) { known in
                    Button {
                        // The machine may not know it from elsewhere.
                        if known.repo { picks.repository = known.path }
                        choose(known.path)
                    } label: {
                        FolderRow(folder: known, machine: machine) {
                            Chosen(chosen: known.path == folder)
                        }
                    }
                    .accessibilityAddTraits(known.path == folder ? .isSelected : [])
                }
                Button {
                    browses = true
                } label: {
                    CardRow(symbol: .folderSearch, title: String(localized: "Browse folders")) {
                        Leads()
                    }
                }
            }
            .buttonStyle(.cardRow)
            if listed.isEmpty, !looks, !typed.isEmpty, !FolderSearch.isPath(typed) {
                Text("Browse, type a path that starts with / or ~, or make the folder first.")
                    .type(.caption).foregroundStyle(Theme.secondary)
                    .padding(.horizontal, Space.x16)
            }
        }
    }

    private var typed: String { query.trimmingCharacters(in: .whitespaces) }

    /// The folders used last and, once something is looked for, all the
    /// machine knows; the chosen one is always among them.
    private func shown(_ options: StartOptions) -> [KnownFolder] {
        let recent = options.folders.filter { $0.usedAt != nil }
        guard typed.isEmpty else {
            // As much of a path as is typed narrows them down like any words;
            // `~` stands for the home folder they all start with.
            let words = typed.hasPrefix("~") ? options.home + typed.dropFirst() : typed
            let listed = FolderSearch.listed(words, known: options.folders, found: found)
            return Array(listed.prefix(30))
        }
        let first = Array((recent.isEmpty ? options.folders : recent).prefix(6))
        guard let folder, !first.contains(where: { $0.path == folder }) else { return first }
        return [
            options.folders.first { $0.path == folder } ?? KnownFolder(path: folder, usedAt: nil)
        ]
            + first
    }

    // MARK: - What it does

    private func choose(_ path: String) {
        folder = path.trimmingCharacters(in: .whitespaces)
        query = ""
        browses = false
        if let options, let machine, !plan(options, on: machine).inRepository {
            picks.worktree = false
        }
    }

    /// Has the machine look for what is typed below its home folder, again while
    /// it finds more. An older one refuses, and what it knows is all there is.
    private func look() async {
        guard let machine, !typed.isEmpty, !FolderSearch.isPath(typed) else {
            (found, looks) = ([], false)
            return
        }
        looks = true
        while !Task.isCancelled {
            let answer = try? await machine.findFolders(typed)
            guard !Task.isCancelled else { return }
            found = answer?.folders ?? []
            looks = answer?.more == true
            guard looks else { return }
            try? await Task.sleep(for: .milliseconds(200))
        }
    }

    /// Asks what the machine has on offer, again while it is still asking its
    /// agents itself.
    private func load() async {
        guard let machine else { return }
        if asked != machine.id {
            asked = machine.id
            options = nil
        }
        failure = nil
        repeat {
            do {
                let options = try await machine.startOptions()
                self.options = options
                if folder == nil {
                    folder =
                        model.preferences.defaultFolder
                        ?? options.folders.first { $0.usedAt != nil }?.path
                }
            } catch {
                if !Task.isCancelled, options == nil { failure = error.userMessage }
                return
            }
            guard options?.more == true else { return }
            try? await Task.sleep(for: .seconds(1))
        } while !Task.isCancelled
    }

    private func start(_ options: StartOptions, on machine: HubSession) {
        guard let folder else { return }
        let plan = plan(options, on: machine)
        run {
            let opened = try await machine.newSession(
                in: folder, harness: plan.harness?.name, model: plan.model?.id,
                effort: plan.effort, text: nil, vim: model.preferences.startsInVim,
                worktree: plan.worktree)
            if let kept = plan.kept {
                let folder = FolderSearch.absolute(folder, home: options.home)
                model.preferences.started.keep(kept, in: folder, on: machine.id)
            }
            model.preferences.lastMachine = machine.id
            model.sessionOpened(opened.session, on: machine)
        }
    }

    /// Opens the terminal in which the agent is installed or signed in to;
    /// afterwards it is the one chosen here.
    private func setUp(_ harness: Harness, _ step: SetUpStep, on machine: HubSession) {
        run {
            let opened = try await machine.setUpAgent(harness.name, step: step)
            picks.take(agent: harness.name)
            model.setUpOpened(opened.session, on: machine)
        }
    }

    private func run(_ action: @escaping @MainActor () async throws -> Void) {
        guard !starting else { return }
        starting = true
        failure = nil
        Task {
            defer { starting = false }
            do { try await action() } catch { failure = error.userMessage }
        }
    }
}

/// A row that says what is chosen; a tap opens the menu of what there is.
private struct ChoiceRow<Choices: View>: View {
    let symbol: Symbol
    let title: String
    let value: String
    /// `.some(nil)` is a shell's.
    var mark: String??
    @ViewBuilder let choices: Choices

    var body: some View {
        Menu {
            choices
        } label: {
            ChoiceLabel(symbol: symbol, title: title, value: value, mark: mark)
        }
        // In the order written, whichever way the menu opens.
        .menuOrder(.fixed)
        .plainMenu()
        .accessibilityElement(children: .combine)
    }
}

private struct ChoiceLabel: View {
    let symbol: Symbol
    let title: String
    let value: String
    var mark: String??

    var body: some View {
        CardRow(symbol: symbol, title: title, value: RowValue(text: value, mark: mark)) {
            Icon(.chevronsUpDown, size: 16).foregroundStyle(Theme.tertiary)
        }
    }
}

/// One of the things a menu offers, with a check when it is in force.
private struct MenuChoice: View {
    let title: String
    var detail: String?
    var mark: String??
    /// It cannot be used as it is.
    var quiet = false
    let chosen: Bool
    let action: () -> Void
    @Environment(\.palette) private var palette

    var body: some View {
        Toggle(isOn: Binding(get: { chosen }, set: { _ in action() })) {
            Text(verbatim: title)
            if let detail { Text(verbatim: detail) }
            if let mark {
                Image(menu: agentIcon(harness: mark), color: quiet ? palette.tertiary : nil)
            }
        }
    }
}

/// The models of an agent that has more than a menu is good for.
struct ModelSheet: View {
    let models: [AgentModel]
    /// What runs when none is chosen.
    let own: String?
    let chosen: String?
    let pick: (String?) -> Void
    @Environment(\.dismiss) private var dismiss
    @ViewState private var query = ""

    static let mostInMenu = 12

    /// Those that have every word of `query` somewhere.
    nonisolated static func matches(_ query: String, in models: [AgentModel]) -> [AgentModel] {
        let words = query.split(whereSeparator: \.isWhitespace)
        return models.filter { model in
            let known = [model.title, model.detail ?? "", model.id].joined(separator: "\n")
            return words.allSatisfy { known.localizedStandardContains($0) }
        }
    }

    /// A model, or that the agent chooses.
    private struct Offer: Identifiable {
        let model: String?
        let title: String
        let detail: String?
        var id: String { model ?? "" }

        static func all(_ models: [AgentModel], own: String??) -> [Offer] {
            (own.map {
                [Offer(model: nil, title: String(localized: "Default"), detail: $0)]
            } ?? []) + models.map { Offer(model: $0.id, title: $0.title, detail: $0.detail) }
        }
    }

    var body: some View {
        let found = Self.matches(query, in: models)
        VStack(spacing: Space.x8) {
            SheetHeader(title: String(localized: "Model"), close: { dismiss() }) {
                Icon(.slidersHorizontal).foregroundStyle(Theme.secondary)
            }
            FieldBox(placeholder: "Search", text: $query, searches: true)
                .padding(.horizontal, Space.x16)
            if found.isEmpty { EmptyLine(text: "No matches") }
            RowList(rows: Offer.all(found, own: query.isEmpty ? .some(own) : nil), margins: .zero) {
                row($0.model, $0.title, $0.detail)
            }
            .buttonStyle(.cardRow)
        }
        .sheetPage(detents: [.large])
    }

    private func row(_ id: String?, _ title: String, _ detail: String?) -> some View {
        Button {
            pick(id)
            dismiss()
        } label: {
            CardRow(title: title, detail: detail) { Chosen(chosen: id == chosen) }
        }
        .accessibilityAddTraits(id == chosen ? .isSelected : [])
    }
}

/// Says what happens before an agent is installed or signed in to.
struct SetUpSheet: View {
    let harness: Harness
    let step: SetUpStep
    /// The machine's name.
    let on: String
    let start: () -> Void
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(alignment: .leading, spacing: Space.x12) {
            SheetHeader(title: step.title(of: harness.title), close: { dismiss() }) {
                AgentMark(agent: harness.name).foregroundStyle(Theme.ink)
            }
            VStack(alignment: .leading, spacing: Space.x20) {
                Text("The agent’s own command for it runs in a terminal on \(on).")
                    .type(.detail).foregroundStyle(Theme.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                HStack(spacing: Space.x8) {
                    Button("Cancel") { dismiss() }.buttonStyle(.pill)
                    Button(step.title) {
                        dismiss()
                        start()
                    }
                    .buttonStyle(.pill(.primary))
                }
            }
            .padding(.horizontal, Space.x16)
        }
        .sheetPage(detents: [.height(210), .medium])
    }
}

/// The machine's folders, one level at a time.
private struct FolderBrowser: View {
    let machine: HubSession
    let start: String
    /// Its path, and whether it is a repository.
    let use: (String, Bool) -> Void
    @Environment(\.dismiss) private var dismiss
    /// Only the folder above says that one is a repository.
    @ViewState private var repository: String?
    @ViewState private var path: String?
    @ViewState private var listing: Folders?
    @ViewState private var failure: String?

    var body: some View {
        VStack(spacing: 0) {
            SheetHeader(
                title: listing.map { FolderSearch.name(of: $0.path) }
                    ?? String(localized: "Choose a folder"),
                close: { dismiss() }
            ) {
                Icon(.folder).foregroundStyle(Theme.secondary)
            }
            ScrollView {
                VStack(alignment: .leading, spacing: Space.x8) {
                    if let listing {
                        Text(verbatim: shortenedPath(listing.path)).type(.mono)
                            .foregroundStyle(Theme.secondary)
                    }
                    if let failure { ErrorLine(text: failure) }
                    if let listing {
                        rows(listing)
                    } else if failure == nil {
                        LoadingLine(text: "Reading the folder")
                    }
                }
                .padding(.horizontal, Space.x16)
                .padding(.bottom, Space.x16)
            }
        }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            if let listing {
                Button("Use this folder") { use(listing.path, listing.path == repository) }
                    .buttonStyle(.pill(.primary))
                    .padding(.horizontal, Space.x16)
                    .padding(.vertical, Space.x8)
                    .background(Theme.raised)
            }
        }
        .sheetPage(detents: [.large])
        .task(id: path) { await load() }
    }

    @ViewBuilder
    private func rows(_ listing: Folders) -> some View {
        CardGroup {
            if let above = FolderSearch.parent(of: listing.path) {
                Button {
                    path = above
                } label: {
                    CardRow(symbol: .arrowUp, title: String(localized: "Parent folder"))
                }
            }
            ForEach(listing.folders, id: \.name) { entry in
                Button {
                    let below = FolderSearch.child(entry.name, of: listing.path)
                    if entry.repo { repository = below }
                    path = below
                } label: {
                    CardRow(symbol: entry.repo ? .folderGit : .folder, title: entry.name) {
                        Leads()
                    }
                }
            }
        }
        .buttonStyle(.cardRow)
        if listing.folders.isEmpty || listing.truncated {
            Text(
                listing.truncated
                    ? "Find the others with the search, one page back" : "No folders in here"
            )
            .type(.caption).foregroundStyle(Theme.secondary)
            .padding(.horizontal, Space.x16)
        }
    }

    private func load() async {
        do {
            listing = try await machine.folders(in: path ?? start)
            failure = nil
        } catch {
            // What was listed stays, to go on from there.
            if !Task.isCancelled { failure = error.userMessage }
        }
    }
}
