import MphantFFI
import SessionRules
import SwiftUI

/// The right pane of a session, a screen of its own on a phone: the tabs
/// Terminal · Files · Diff under the top bar, with the same content.
struct PaneScreen: View {
    let machine: MachineConnection
    let session: Session
    @ViewState private var tab: PaneTab = .terminal

    var body: some View {
        let offered = PaneTab.offered(chat: session.chat).filter {
            $0 == .terminal || machine.showsFiles
        }
        VStack(spacing: 0) {
            TextTabs(tabs: offered.map { ($0, $0.label) }, selection: $tab)
            Hairline()
            switch offered.contains(tab) ? tab : offered.first ?? .terminal {
            case .terminal:
                TerminalText(machine: machine, session: session)
                KeyRow(machine: machine, session: session)
            case .files:
                FilesView(machine: machine, session: session)
            case .diff:
                DiffView(machine: machine, session: session)
            }
        }
        .toolbar {
            ToolbarItem(placement: .principal) {
                TwoLineTitle(name: session.name, detail: session.headerDetail(machine: machine.name))
            }
        }
    }
}

/// The session's working folder as a list, the path as a breadcrumb above it.
private struct FilesView: View {
    let machine: MachineConnection
    let session: Session
    @ViewState private var path = ""
    @ViewState private var folder: Folder?
    @ViewState private var file: FileText?
    @ViewState private var failure: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            breadcrumb
            Hairline()
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    if let failure {
                        ErrorLine(text: failure).padding(Space.x16)
                    } else if let file {
                        FileBodyView(file: file)
                    } else if let folder {
                        if folder.entries.isEmpty { EmptyLine(text: "This folder is empty") }
                        ForEach(folder.entries, id: \.name) { entry in
                            Button {
                                open(entry)
                            } label: {
                                Row(
                                    name: entry.kind == .folder ? entry.name + "/" : entry.name,
                                    mark: .none)
                            }
                            .buttonStyle(.plain)
                        }
                        if folder.truncated { EmptyLine(text: "More files are not listed") }
                    } else {
                        Spinner().padding(Space.x16)
                    }
                }
            }
        }
        .task(id: path) { await load() }
    }

    private var breadcrumb: some View {
        let parts = path.split(separator: "/").map(String.init)
        return ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: Space.x4) {
                crumb(session.workspace.isEmpty ? "Folder" : session.workspace, to: "")
                ForEach(parts.indices, id: \.self) { index in
                    Text("/").foregroundStyle(Theme.tertiary)
                    crumb(parts[index], to: parts[...index].joined(separator: "/"))
                }
            }
            .font(.control)
            .padding(.horizontal, Space.x16)
            .frame(height: Size.tab)
        }
    }

    private func crumb(_ name: String, to target: String) -> some View {
        Button(name) {
            file = nil
            path = target
        }
        .buttonStyle(.plain)
        .foregroundStyle(target == path && file == nil ? Theme.ink : Theme.secondary)
    }

    private func open(_ entry: FileEntry) {
        let target = path.isEmpty ? entry.name : "\(path)/\(entry.name)"
        if entry.kind == .folder {
            path = target
            return
        }
        Task {
            do {
                file = try await machine.file(target, session: session.id)
                failure = nil
            } catch {
                failure = error.userMessage
            }
        }
    }

    private func load() async {
        folder = nil
        do {
            folder = try await machine.folder(path, session: session.id)
            failure = nil
        } catch {
            failure = error.userMessage
        }
    }
}

private struct FileBodyView: View {
    let file: FileText

    var body: some View {
        switch file.body {
        case .text(let text):
            ScrollView(.horizontal) {
                Text(text)
                    .font(.code)
                    .foregroundStyle(Theme.ink)
                    .textSelection(.enabled)
                    .fixedSize()
                    .padding(Space.x16)
            }
        case .tooLarge:
            EmptyLine(text: "This file is too large to show")
        case .binary:
            EmptyLine(text: "This file is not text")
        }
    }
}

/// What changed in the session's folder: everything since the session
/// began, or one turn, file by file as unified diffs.
private struct DiffView: View {
    let machine: MachineConnection
    let session: Session
    @ViewState private var turn: UInt32?
    @ViewState private var changes: Changes?
    @ViewState private var failure: String?
    @ViewState private var folded: Set<String> = []

    var body: some View {
        VStack(spacing: 0) {
            bar
            Hairline()
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    if let failure {
                        ErrorLine(text: failure).padding(Space.x16)
                    } else if let changes {
                        if changes.files.isEmpty { EmptyLine(text: "No changes") }
                        ForEach(changes.files, id: \.path) { file in
                            FileDiffView(
                                file: file, folded: folded.contains(file.path),
                                toggle: { toggle(file.path) })
                        }
                    } else {
                        Spinner().padding(Space.x16)
                    }
                }
            }
        }
        .task(id: turn) { await load() }
    }

    private var bar: some View {
        HStack(spacing: Space.x8) {
            ComposerMenu(label: label, accessibility: "Changes to show") {
                Button("All changes") { turn = nil }
                ForEach(changes?.turns ?? [], id: \.number) { turn in
                    Button(Self.label(of: turn)) { self.turn = turn.number }
                }
            }
            Spacer(minLength: 0)
            if let changes {
                Counts(
                    added: changes.files.reduce(0) { $0 + $1.added },
                    removed: changes.files.reduce(0) { $0 + $1.removed })
            }
        }
        .padding(.horizontal, Space.x8)
        .frame(height: Size.row)
    }

    private var label: String {
        guard let turn else { return "All changes" }
        return changes?.turns.first { $0.number == turn }.map(Self.label(of:)) ?? "Turn \(turn)"
    }

    private static func label(of turn: DiffTurn) -> String {
        let files = turn.files.map { " · \($0) file\($0 == 1 ? "" : "s")" } ?? ""
        return "Turn \(turn.number)\(files)"
    }

    private func toggle(_ path: String) {
        if folded.contains(path) { folded.remove(path) } else { folded.insert(path) }
    }

    private func load() async {
        do {
            changes = try await machine.changes(session: session.id, turn: turn)
            failure = nil
        } catch {
            failure = error.userMessage
        }
    }
}

/// `+N −N` in green and red: inside the diff view only.
private struct Counts: View {
    let added: UInt32
    let removed: UInt32

    var body: some View {
        HStack(spacing: Space.x6) {
            Text("+\(added)").foregroundStyle(Theme.addedText)
            Text("−\(removed)").foregroundStyle(Theme.removedText)
        }
        .font(.caption13)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(added) added, \(removed) removed")
    }
}

private struct FileDiffView: View {
    let file: FileDiff
    let folded: Bool
    let toggle: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Button(action: toggle) {
                HStack(spacing: Space.x8) {
                    Text(file.path)
                        .font(.system(size: 13, weight: .medium))
                        .foregroundStyle(Theme.ink)
                        .lineLimit(1)
                        .truncationMode(.head)
                    Spacer(minLength: 0)
                    Counts(added: file.added, removed: file.removed)
                    Image(systemName: folded ? "chevron.right" : "chevron.down")
                        .font(.system(size: 10, weight: .semibold))
                        .foregroundStyle(Theme.secondary)
                }
                .padding(.horizontal, Space.x16)
                .frame(height: 40)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            Hairline()
            if !folded {
                if file.binary {
                    EmptyLine(text: "A binary file")
                } else if file.tooLarge {
                    EmptyLine(text: "Too large to show")
                } else {
                    // Long lines cut with an ellipsis; the screen scrolls.
                    VStack(alignment: .leading, spacing: 0) {
                        ForEach(Array(file.hunks.enumerated()), id: \.offset) { _, hunk in
                            Text(hunk.header)
                                .font(.code)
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
                }
            }
        }
    }
}

private struct DiffLineView: View {
    let line: DiffLine

    var body: some View {
        HStack(spacing: 0) {
            number(line.old)
            number(line.new)
            Text(marker)
                .foregroundStyle(markerColor)
                .frame(width: 14)
            Text(line.text)
                .foregroundStyle(Theme.ink)
                .lineLimit(1)
                .truncationMode(.tail)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .font(.code)
        .frame(minHeight: 20)
        .padding(.trailing, Space.x8)
        .background(fill)
    }

    private func number(_ value: UInt32?) -> some View {
        Text(value.map(String.init) ?? "")
            .foregroundStyle(Theme.tertiary)
            .frame(width: 36, alignment: .trailing)
            .padding(.trailing, Space.x4)
    }

    private var marker: String {
        switch line.kind {
        case .added: "+"
        case .removed: "−"
        case .kept: " "
        }
    }

    private var markerColor: Color {
        switch line.kind {
        case .added: Theme.addedText
        case .removed: Theme.removedText
        case .kept: Theme.tertiary
        }
    }

    private var fill: Color {
        switch line.kind {
        case .added: Theme.addedLine
        case .removed: Theme.removedLine
        case .kept: .clear
        }
    }
}
