import HubSession
import MphantFFI
import SwiftUI

/// Starts a session: on which machine, which agent, in which folder.
struct NewSessionView: View {
    let model: AppModel
    let preferred: UUID?
    @ViewState private var chosenMachine: UUID?
    @ViewState private var options: StartOptions?
    /// `nil` is a shell.
    @ViewState private var harness: String?
    @ViewState private var query = ""
    @ViewState private var folder: String?
    @ViewState private var browses = false
    @ViewState private var starting = false
    @ViewState private var failure: String?

    init(model: AppModel, preferred: UUID?, folder: String?) {
        self.model = model
        self.preferred = preferred
        _folder = ViewState(initialValue: folder)
    }

    private var machine: HubSession? {
        let ready = model.ready
        return ready.first { $0.id == chosenMachine ?? preferred ?? model.preferences.lastMachine }
            ?? ready.first
    }

    var body: some View {
        CardPage {
            if let machine {
                if model.ready.count > 1 { machineChoice(machine) }
                if let options {
                    CardSection(title: String(localized: "Agent")) { agents(options) }
                    CardSection(title: String(localized: "Folder")) { folders(options, on: machine) }
                } else if failure == nil {
                    LoadingLine(text: "Asking the machine…")
                }
            } else {
                Text("No machine takes commands from this phone right now")
                    .type(.control).foregroundStyle(Theme.secondary)
            }
            if let failure { ErrorLine(text: failure) }
        }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            if let machine, options != nil {
                BottomButton {
                    start(on: machine)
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
        .task(id: machine?.id) { await load() }
        .sheet(isPresented: $browses) {
            if let machine {
                FolderBrowser(machine: machine, start: folder ?? "~") { choose($0) }
            }
        }
    }

    // MARK: - Choices

    @ViewBuilder
    private func machineChoice(_ machine: HubSession) -> some View {
        let chosen = Binding(
            get: { machine.id },
            set: {
                chosenMachine = $0
                folder = nil
            })
        let machines = model.ready.map { ($0.id, model.name(of: $0)) }
        // More do not fit side by side.
        if machines.count < 4 {
            Segments(options: machines, selection: chosen)
        } else {
            Menu {
                Picker("Machine", selection: chosen) {
                    ForEach(machines, id: \.0) { Text(verbatim: $0.1).tag($0.0) }
                }
            } label: {
                CardGroup {
                    CardRow(symbol: .laptop, title: model.name(of: machine)) {
                        Icon(.chevronsUpDown, size: 16).foregroundStyle(Theme.tertiary)
                    }
                }
            }
        }
    }

    private func agents(_ options: StartOptions) -> some View {
        LazyVGrid(
            columns: Array(repeating: GridItem(.flexible(), spacing: Space.x8), count: 2),
            spacing: Space.x8
        ) {
            ForEach(options.harnesses.filter(\.installed), id: \.name) { harness in
                AgentCard(agent: harness.name, title: harness.title, selected: self.harness == harness.name)
                { self.harness = harness.name }
            }
            AgentCard(agent: nil, title: String(localized: "Shell"), selected: harness == nil) {
                harness = nil
            }
        }
        .sensoryFeedback(.selection, trigger: harness)
    }

    private func folders(_ options: StartOptions, on machine: HubSession) -> some View {
        let found = shown(options)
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
                ForEach(found, id: \.path) { known in
                    Button {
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
                    CardRow(symbol: .folderSearch, title: String(localized: "Browse folders")) { Leads() }
                }
            }
            .buttonStyle(.cardRow)
            if found.isEmpty, !typed.isEmpty, !FolderSearch.isPath(typed) {
                Text("No folder matches. Browse, or type a path that starts with / or ~.")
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
            let known = Dictionary(options.folders.map { ($0.path, $0) }, uniquingKeysWith: { a, _ in a })
            return FolderSearch.matches(words, in: options.folders.map(\.path)).prefix(30)
                .compactMap { known[$0] }
        }
        let first = Array((recent.isEmpty ? options.folders : recent).prefix(6))
        guard let folder, !first.contains(where: { $0.path == folder }) else { return first }
        return [options.folders.first { $0.path == folder } ?? KnownFolder(path: folder, usedAt: nil)]
            + first
    }

    // MARK: - What it does

    private func choose(_ path: String) {
        folder = path.trimmingCharacters(in: .whitespaces)
        query = ""
        browses = false
    }

    private func load() async {
        options = nil
        failure = nil
        guard let machine else { return }
        do {
            let options = try await machine.startOptions()
            self.options = options
            let installed = options.harnesses.filter(\.installed).map(\.name)
            // As chosen in Settings, else the same as last time, where that
            // is there.
            switch model.preferences.defaultAgent ?? model.preferences.lastHarness {
            case .some(let wanted) where wanted.isEmpty: harness = nil
            case .some(let wanted) where installed.contains(wanted): harness = wanted
            default: harness = installed.first
            }
            if folder == nil {
                folder =
                    model.preferences.defaultFolder ?? options.folders.first { $0.usedAt != nil }?.path
            }
        } catch {
            if !Task.isCancelled { failure = error.userMessage }
        }
    }

    private func start(on machine: HubSession) {
        guard let folder, !starting else { return }
        starting = true
        failure = nil
        Task {
            defer { starting = false }
            do {
                let opened = try await machine.newSession(
                    in: folder, harness: harness, text: nil, vim: model.preferences.startsInVim)
                model.preferences.lastHarness = harness ?? ""
                model.preferences.lastMachine = machine.id
                model.sessionOpened(opened.session, on: machine)
            } catch {
                failure = error.userMessage
            }
        }
    }
}

private struct AgentCard: View {
    let agent: String?
    let title: String
    let selected: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: Space.x10) {
                AgentMark(agent: agent)
                Text(verbatim: title).type(.detail).fontWeight(selected ? .medium : .regular)
                    .lineLimit(1)
                Spacer(minLength: 0)
            }
            .foregroundStyle(selected ? Theme.ink : Theme.secondary)
            .padding(.horizontal, Space.x14)
            .frame(minHeight: Size.row)
            .background(Theme.card, in: RoundedRectangle(cornerRadius: Radius.field))
            .overlay(
                RoundedRectangle(cornerRadius: Radius.field).strokeBorder(
                    selected ? Theme.accent : Theme.line, lineWidth: selected ? 2 : Size.hairline))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

/// The machine's folders, one level at a time.
private struct FolderBrowser: View {
    let machine: HubSession
    let start: String
    let use: (String) -> Void
    @Environment(\.dismiss) private var dismiss
    @ViewState private var path: String?
    @ViewState private var listing: Folders?
    @ViewState private var failure: String?

    var body: some View {
        VStack(spacing: 0) {
            SheetHeader(
                title: listing.map { FolderSearch.name(of: $0.path) } ?? String(localized: "Choose a folder"),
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
                Button("Use this folder") { use(listing.path) }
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
                    path = FolderSearch.child(entry.name, of: listing.path)
                } label: {
                    CardRow(symbol: entry.repo ? .folderGit : .folder, title: entry.name) { Leads() }
                }
            }
        }
        .buttonStyle(.cardRow)
        if listing.folders.isEmpty || listing.truncated {
            Text(listing.truncated ? "More folders than can be listed here" : "No folders in here")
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
