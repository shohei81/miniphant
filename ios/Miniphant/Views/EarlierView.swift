import HubSession
import MphantFFI
import SwiftUI

/// The conversations the agents of all machines kept, to go on with one: by
/// what they are called, and by what was said in them.
struct EarlierView: View {
    let model: AppModel
    @ViewState private var query: String
    /// What each machine kept.
    @ViewState private var kept: [UUID: [EarlierConversation]] = [:]
    /// Why a machine could not say.
    @ViewState private var problems: [UUID: String] = [:]
    @ViewState private var said: Said?
    /// The one that is opened now.
    @ViewState private var opening: EarlierConversation.ID?
    @ViewState private var failure: String?

    init(model: AppModel, query: String) {
        self.model = model
        _query = ViewState(initialValue: query)
    }

    /// What was found in what was said.
    private struct Said {
        let words: String
        var found: [SaidInConversation] = []
        /// A machine did not get through all of it.
        var more = false
    }

    private struct Search: Equatable {
        let words: String?
        let machines: [UUID]
    }

    var body: some View {
        let listing = model.shown.filter(\.listsConversations).map(\.id)
        let searching = model.shown.filter(\.searchesConversations).map(\.id)
        let titled = kept.values.joined().filter { $0.matches(query) }
            .sorted { $0.conversation.usedAt > $1.conversation.usedAt }
        let words = searching.isEmpty ? nil : EarlierConversation.sought(in: query)
        VStack(spacing: 0) {
            FieldBox(placeholder: "Search", text: $query, searches: true)
                .padding(.horizontal, Space.x16)
                .padding(.vertical, Space.x8)
                .measured(Size.form + 2 * Space.x16)
            RowList(rows: rows(titled, words, listing), most: Size.form) { content(of: $0) }
        }
        .page(String(localized: "Earlier conversations"))
        .task(id: listing) { await read(listing) }
        .task(id: Search(words: words, machines: searching)) {
            if let words { await search(words, on: searching) }
        }
    }

    // MARK: - Its rows

    private enum EarlierRow: Identifiable {
        case failure(String)
        case problem(HubSession, String)
        case titled(EarlierConversation)
        case reading
        case heading
        case said(SaidInConversation, words: String)
        case readingWords
        /// What there is to know under what was found.
        case note(LocalizedStringResource, inWords: Bool)

        enum ID: Hashable {
            case failure, reading, heading, readingWords
            case problem(UUID)
            case titled(EarlierConversation.ID)
            case said(EarlierConversation.ID)
            case note(inWords: Bool)
        }

        var id: ID {
            switch self {
            case .failure: .failure
            case .problem(let machine, _): .problem(machine.id)
            case .titled(let one): .titled(one.id)
            case .reading: .reading
            case .heading: .heading
            case .said(let one, _): .said(one.id)
            case .readingWords: .readingWords
            case .note(_, let inWords): .note(inWords: inWords)
            }
        }
    }

    private func rows(_ titled: [EarlierConversation], _ words: String?, _ listing: [UUID])
        -> [EarlierRow]
    {
        var rows = failure.map { [EarlierRow.failure($0)] } ?? []
        rows += model.shown.compactMap { machine in
            problems[machine.id].map { .problem(machine, $0) }
        }
        rows += titled.map(EarlierRow.titled)
        if listing.contains(where: { kept[$0] == nil && problems[$0] == nil }) {
            rows.append(.reading)
        } else if titled.isEmpty, words == nil {
            rows.append(
                .note(query.isEmpty ? "No earlier conversations" : "No matches", inWords: false))
        }
        guard let words else { return rows }
        rows.append(.heading)
        guard let said, said.words == words else { return rows + [.readingWords] }
        let found = SaidInConversation.beside(titled, among: said.found)
        rows += found.map { .said($0, words: words) }
        if said.more {
            rows.append(.note("Type more to find the rest", inWords: true))
        } else if found.isEmpty {
            rows.append(.note("No matches", inWords: true))
        }
        return rows
    }

    @ViewBuilder
    private func content(of row: EarlierRow) -> some View {
        switch row {
        case .failure(let failure): ErrorLine(text: failure).padding(.vertical, Space.x8)
        case .problem(let machine, let problem):
            ErrorLine(text: "\(model.name(of: machine)): \(problem)").padding(.vertical, Space.x8)
        case .titled(let one): self.row(one, name: Text(verbatim: one.conversation.title))
        case .reading, .readingWords:
            LoadingLine(text: "Reading the conversations…").padding(.vertical, Space.x16)
        case .heading:
            SectionHeader(String(localized: "In what was said"))
                .padding(.top, Space.x20)
                .padding(.bottom, Space.x8)
        case .said(let one, let words):
            self.row(
                one.earlier, name: Text(marked(one.text(around: words), words)),
                title: one.earlier.conversation.title)
        case .note(let text, _): note(text)
        }
    }

    private func note(_ text: LocalizedStringResource) -> some View {
        Text(text).type(.control).foregroundStyle(Theme.secondary).padding(.vertical, Space.x16)
            .frame(maxWidth: .infinity, alignment: .leading)
    }

    @Environment(\.palette) private var palette

    /// The line with the words looked for on the ground of a match.
    private func marked(_ line: String, _ words: String) -> AttributedString {
        var text = AttributedString(line)
        var rest = text.startIndex..<text.endIndex
        while let found = text[rest].range(of: words, options: .caseInsensitive) {
            text[found].backgroundColor = Color(hex: palette.pressed)
            rest = found.upperBound..<text.endIndex
        }
        return text
    }

    /// Looks like a session in the list, which it is once it is opened.
    private func row(_ one: EarlierConversation, name: Text, title: String? = nil) -> some View {
        let conversation = one.conversation
        let machine = model.shown.count > 1 ? model.machine(id: one.machine).map(model.name) : nil
        let place = [title, FolderSearch.name(of: conversation.cwd), machine]
        return Button {
            open(one)
        } label: {
            HStack(spacing: Space.x12) {
                AgentTile(agent: conversation.agent)
                VStack(alignment: .leading, spacing: 0) {
                    name.type(title == nil ? .contentStrong : .content).foregroundStyle(Theme.ink)
                        .lineLimit(title == nil ? 1 : 2)
                    Text(verbatim: place.compactMap { $0 }.joined(separator: " · "))
                        .type(.control).foregroundStyle(Theme.secondary).lineLimit(1)
                }
                .multilineTextAlignment(.leading)
                Spacer(minLength: 0)
                if opening == one.id {
                    MarkView(mark: .working)
                } else if conversation.session != nil {
                    Text("open").type(.caption).foregroundStyle(Theme.tertiary)
                } else {
                    MarkView(mark: Mark.age(conversation.usedAt))
                }
            }
            .padding(.vertical, Space.x6)
            .frame(minHeight: Size.session)
            .contentShape(Rectangle())
            .accessibilityElement(children: .combine)
        }
        .buttonStyle(SessionRowStyle())
        .disabled(opening != nil)
    }

    // MARK: - What it does

    private func read(_ machines: [UUID]) async {
        // All at once: one may take its time.
        let asked = machines.compactMap(model.machine(id:)).map { machine in
            Task {
                do {
                    kept[machine.id] = try await machine.conversations().map {
                        EarlierConversation(machine: machine.id, conversation: $0)
                    }
                    problems[machine.id] = nil
                } catch {
                    problems[machine.id] = error.userMessage
                }
            }
        }
        for one in asked { await one.value }
    }

    private func search(_ words: String, on machines: [UUID]) async {
        try? await Task.sleep(for: .milliseconds(300))
        guard !Task.isCancelled else { return }
        let asked = machines.compactMap(model.machine(id:)).map { machine in
            (machine.id, Task { try? await machine.findConversations(words) })
        }
        var said = Said(words: words)
        for (machine, answer) in asked {
            guard let answer = await answer.value else {
                said.more = true
                continue
            }
            said.found += answer.found.map {
                SaidInConversation(
                    earlier: EarlierConversation(machine: machine, conversation: $0.conversation),
                    text: $0.text)
            }
            if answer.truncated { said.more = true }
        }
        if !Task.isCancelled { self.said = said }
    }

    private func open(_ one: EarlierConversation) {
        let conversation = one.conversation
        guard let machine = model.machine(id: one.machine) else { return }
        func show(_ session: String) {
            model.path.append(.session(SessionRef(machine: machine.id, session: session)))
        }
        if let session = conversation.session { return show(session) }
        opening = one.id
        failure = nil
        Task {
            defer { opening = nil }
            do {
                let opened = try await machine.newSession(
                    in: conversation.cwd, harness: conversation.agent, text: nil,
                    vim: model.preferences.startsInVim, resume: conversation.id)
                show(opened.session)
            } catch {
                failure = error.userMessage
            }
        }
    }
}
