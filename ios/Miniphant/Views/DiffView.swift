import HubSession
import MphantFFI
import SwiftUI

/// What changed in the session's folder: the working tree, or one turn, file
/// by file as unified diffs.
struct DiffView: View {
    let machine: HubSession
    let session: Session
    @ViewState private var turn: UInt32?
    @ViewState private var changes: Changes?
    @ViewState private var failure: String?
    @ViewState private var folded: Set<String> = []
    /// The file that is read whole.
    @ViewState private var opened: String?

    /// Read again when another turn is chosen, and when the agent stops.
    private struct Request: Equatable {
        var turn: UInt32?
        var working: Bool
        var connected: Bool
    }

    var body: some View {
        VStack(spacing: 0) {
            bar
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    if let failure {
                        ErrorLine(text: failure).padding(Space.x16)
                    } else if let changes {
                        if changes.files.isEmpty {
                            EmptyLine(text: "No changes")
                        }
                        ForEach(changes.files, id: \.path) { file in
                            FileDiffView(
                                file: file, folded: folded.contains(file.path),
                                toggle: { folded.formSymmetricDifference([file.path]) },
                                open: { opened = file.path })
                        }
                    } else {
                        LoadingLine(text: "Reading the changes").padding(Space.x16)
                    }
                }
            }
            .refreshable { await load() }
        }
        .task(
            id: Request(
                turn: turn, working: session.status == .working,
                connected: machine.state == .connected)
        ) { await load() }
        .page(String(localized: "Changes"), detail: detail)
        .sheet(
            isPresented: Binding {
                opened != nil
            } set: {
                if !$0 { opened = nil }
            }
        ) {
            if let opened { WholeFileSheet(machine: machine, session: session, path: opened) }
        }
    }

    private var detail: String {
        [session.name, session.branch].compactMap { $0 }.joined(separator: " · ")
    }

    private var bar: some View {
        HStack(spacing: Space.x8) {
            Menu {
                Button("Working tree") { turn = nil }
                ForEach((changes?.turns ?? []).reversed(), id: \.number) { turn in
                    Button(Self.label(of: turn)) { self.turn = turn.number }
                }
            } label: {
                ChipLabel(
                    label: label, symbol: turn == nil ? .fileDiff : .messageSquare,
                    leads: .chevronDown, selected: turn != nil)
            }
            .plainMenu()
            Spacer(minLength: 0)
            if let changes {
                Counts(
                    added: changes.files.reduce(0) { $0 + $1.added },
                    removed: changes.files.reduce(0) { $0 + $1.removed })
            }
        }
        .padding(.horizontal, Space.x16)
        .padding(.vertical, Space.x8)
    }

    private var label: String {
        guard let turn else { return String(localized: "Working tree") }
        return changes?.turns.first { $0.number == turn }.map(Self.label(of:)) ?? "\(turn)"
    }

    private static func label(of turn: DiffTurn) -> String {
        guard let files = turn.files else {
            return String(localized: "Turn \(Int(turn.number)) · working")
        }
        let count = String(localized: "\(Int(files)) files")
        return String(localized: "Turn \(Int(turn.number)) · \(count)")
    }

    private func load() async {
        do {
            changes = try await machine.changes(session: session.id, turn: turn)
            failure = nil
        } catch {
            if !Task.isCancelled { failure = error.userMessage }
        }
    }
}

private struct FileDiffView: View {
    let file: FileDiff
    let folded: Bool
    let toggle: () -> Void
    let open: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Button(action: toggle) {
                HStack(spacing: Space.x8) {
                    Icon(.file(file.path), size: 16).foregroundStyle(Theme.secondary)
                    Text(verbatim: file.oldPath.map { "\($0) → \(file.path)" } ?? file.path)
                        .type(.mono).fontWeight(.semibold)
                        .foregroundStyle(Theme.ink)
                        .lineLimit(1)
                        .truncationMode(.head)
                    Spacer(minLength: 0)
                    Counts(added: file.added, removed: file.removed)
                    Icon(folded ? .chevronRight : .chevronDown, size: 16)
                        .foregroundStyle(Theme.secondary)
                }
                .padding(.horizontal, Space.x16)
                .frame(minHeight: Size.field)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            Hairline()
            if !folded {
                if file.binary {
                    EmptyLine(text: "A binary file")
                } else {
                    // Long lines wrap: a phone is too narrow to cut them.
                    LazyVStack(alignment: .leading, spacing: 0) {
                        ForEach(Array(file.hunks.enumerated()), id: \.offset) { _, hunk in
                            Text(verbatim: hunk.header)
                                .type(.code)
                                .foregroundStyle(Theme.tertiary)
                                .lineLimit(1)
                                .padding(.horizontal, Space.x8)
                                .frame(maxWidth: .infinity, minHeight: 20, alignment: .leading)
                                .background(Theme.fill)
                            ForEach(Array(hunk.lines.enumerated()), id: \.offset) { _, line in
                                DiffLineView(line: line)
                            }
                        }
                    }
                    if file.tooLarge {
                        Button("Open the file: it has more changes", action: open)
                            .buttonStyle(.smallPill)
                            .padding(.horizontal, Space.x16)
                            .padding(.vertical, Space.x8)
                    }
                }
            }
        }
    }
}

private struct DiffLineView: View {
    let line: DiffLine

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 0) {
            number(line.old)
            number(line.new)
            Text(verbatim: marker)
                .foregroundStyle(markerColor)
                .frame(width: 14)
            Text(verbatim: line.text)
                .foregroundStyle(Theme.ink)
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .type(.code)
        .frame(minHeight: 20)
        .padding(.trailing, Space.x8)
        .background(fill)
    }

    private func number(_ value: UInt32?) -> some View {
        Text(verbatim: value.map(String.init) ?? "")
            .foregroundStyle(Theme.tertiary)
            .frame(width: 32, alignment: .trailing)
    }

    private var marker: String {
        switch line.kind {
        case .added: "+"
        case .removed: "−"
        case .kept: " "
        }
    }

    private var markerColor: Theme.Token {
        switch line.kind {
        case .added: Theme.addedText
        case .removed: Theme.removedText
        case .kept: Theme.tertiary
        }
    }

    private var fill: Theme.Token {
        switch line.kind {
        case .added: Theme.addedLine
        case .removed: Theme.removedLine
        case .kept: Theme.clear
        }
    }
}
