import MphantFFI
import SessionRules
import SwiftUI

/// A session's right pane: its terminal, its working folder and what
/// changed there, under one row of tabs.
struct SidePaneView<Terminal: View>: View {
    let model: AppModel
    let machine: MachineConnection
    let session: Session
    let ref: SessionRef
    @ViewBuilder let terminal: Terminal
    @Environment(\.theme) private var theme

    var body: some View {
        let tab = model.pane(of: ref).shown(chat: session.chat)
        let filled = model.filledPane == ref
        VStack(spacing: 0) {
            HStack(spacing: Space.x8) {
                Tabs(
                    selection: Binding(
                        get: { tab },
                        set: { chosen in model.updatePane(of: ref) { $0.tab = chosen } }),
                    items: PaneTab.offered(chat: session.chat).map {
                        TabItem(value: $0, title: $0.label)
                    })
                Spacer(minLength: 0)
                IconButton(
                    symbol: filled
                        ? "arrow.down.right.and.arrow.up.left"
                        : "arrow.up.left.and.arrow.down.right",
                    label: filled ? "Show the conversation" : "Fill the window"
                ) {
                    model.filledPane = filled ? nil : ref
                }
                IconButton(symbol: "xmark", label: "Close pane") {
                    model.updatePane(of: ref) { $0.open = false }
                }
            }
            .padding(.horizontal, Space.x12)
            .frame(height: Size.header)
            .dimmedUnlessFocused()
            Hairline()
            Group {
                switch tab {
                case .terminal:
                    terminal
                case _ where !machine.showsFiles:
                    EmptyNote("Update Miniphant on “\(machine.name)” to see its files here")
                case .files:
                    FilesView(machine: machine, session: session)
                case .diff:
                    DiffView(machine: machine, session: session.id)
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .background(theme.background)
        .overlay(alignment: .leading) { Hairline(vertical: true) }
    }
}

/// A 1 px line of the theme's line colour.
private struct Hairline: View {
    var vertical = false
    @Environment(\.theme) private var theme

    var body: some View {
        Rectangle()
            .fill(theme.line)
            .frame(width: vertical ? Size.line : nil, height: vertical ? nil : Size.line)
    }
}

// MARK: - Files

/// The session's working folder as a list, the path as a breadcrumb above
/// it; a file opens in place in a monospace preview.
private struct FilesView: View {
    let machine: MachineConnection
    let session: Session
    /// The folders opened, from the working folder down.
    @ViewState private var trail: [String] = []
    /// The file on show, by name in the last folder of `trail`.
    @ViewState private var opened: String?
    @ViewState private var folder: Folder?
    @ViewState private var file: FileText?
    @ViewState private var failure: String?
    @Environment(\.theme) private var theme

    private var path: String { (trail + [opened].compactMap { $0 }).joined(separator: "/") }

    var body: some View {
        VStack(spacing: 0) {
            breadcrumb
            Hairline()
            if let failure {
                ErrorLine(message: failure)
                    .padding(Space.x16)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            } else if opened != nil {
                preview
            } else {
                list
            }
        }
        .task(id: path) { await load() }
    }

    private var breadcrumb: some View {
        let root = session.cwd.map { URL(fileURLWithPath: $0).lastPathComponent } ?? "Folder"
        let steps = [root] + trail + [opened].compactMap { $0 }
        return ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: Space.x4) {
                ForEach(Array(steps.enumerated()), id: \.offset) { index, name in
                    if index > 0 {
                        Text("/").foregroundStyle(theme.tertiary)
                    }
                    let last = index == steps.count - 1
                    Button(name) {
                        opened = nil
                        trail = Array(trail.prefix(index))
                    }
                    .buttonStyle(.plain)
                    .foregroundStyle(last ? theme.ink : theme.secondary)
                    .disabled(last)
                }
            }
            .text(.body)
            .padding(.horizontal, Space.x16)
        }
        .frame(height: Size.row + Space.x8)
    }

    @ViewBuilder
    private var list: some View {
        if let folder, folder.path == trail.joined(separator: "/") {
            if folder.entries.isEmpty {
                EmptyNote("This folder is empty")
            } else {
                ScrollView {
                    LazyVStack(spacing: 0) {
                        ForEach(folder.entries, id: \.name) { entry in
                            FileRow(entry: entry) {
                                switch entry.kind {
                                case .folder: trail.append(entry.name)
                                case .file: opened = entry.name
                                case .link: break
                                }
                            }
                        }
                        if folder.truncated {
                            DetailText("More files than can be listed here")
                                .padding(Space.x12)
                        }
                    }
                    .padding(Space.x8)
                }
            }
        } else {
            LoadingLine(text: "Reading the folder")
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }

    @ViewBuilder
    private var preview: some View {
        switch file?.path == path ? file?.body : nil {
        case .text(let text):
            ScrollView([.vertical, .horizontal]) {
                Text(text)
                    .text(.mono)
                    .textSelection(.enabled)
                    .fixedSize()
                    .frame(maxWidth: .infinity, alignment: .topLeading)
                    .padding(Space.x16)
            }
        case .tooLarge:
            EmptyNote("This file is too large to show here (\(size))")
        case .binary:
            EmptyNote("This file is not text")
        case nil:
            LoadingLine(text: "Reading the file")
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }

    private var size: String {
        ByteCountFormatter.string(fromByteCount: Int64(file?.size ?? 0), countStyle: .file)
    }

    private func load() async {
        failure = nil
        do {
            if opened != nil {
                file = try await machine.file(path, session: session.id)
            } else {
                folder = try await machine.folder(path, session: session.id)
            }
        } catch is CancellationError {
        } catch {
            failure = error.localizedDescription
        }
    }
}

/// One entry of a folder: its name, and a chevron for a folder or the
/// size of a file.
private struct FileRow: View {
    let entry: FileEntry
    let open: () -> Void
    @ViewState private var hovered = false
    @Environment(\.theme) private var theme

    var body: some View {
        Button(action: open) {
            HStack(spacing: Space.x8) {
                Text(entry.name)
                    .text(.body)
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .foregroundStyle(entry.kind == .link ? theme.tertiary : theme.ink)
                    .frame(maxWidth: .infinity, alignment: .leading)
                switch entry.kind {
                case .folder:
                    Image(systemName: "chevron.right")
                        .font(.system(size: Space.x10, weight: .medium))
                        .foregroundStyle(theme.tertiary)
                case .file:
                    Text(
                        ByteCountFormatter.string(
                            fromByteCount: Int64(entry.size ?? 0), countStyle: .file)
                    )
                    .text(.detail)
                    .foregroundStyle(theme.tertiary)
                case .link:
                    EmptyView()
                }
            }
            .padding(.horizontal, Space.x12)
            .frame(height: Size.row)
            .background(
                hovered ? theme.fill : .clear, in: RoundedRectangle(cornerRadius: Radius.control)
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(entry.kind == .link)
        .onHover { hovered = $0 }
    }
}

// MARK: - Diff

/// What changed in the session's folder: a select of the working tree or
/// one of the turns the hub saw, the total counts, then each file's
/// unified diff under a header that folds it.
private struct DiffView: View {
    let machine: MachineConnection
    let session: String
    /// The turn shown; none for the working tree against `HEAD`.
    @ViewState private var turn: UInt32?
    @ViewState private var changes: Changes?
    @ViewState private var failure: String?
    @ViewState private var folded: Set<String> = []
    @Environment(\.theme) private var theme

    /// How often what is shown is asked again while it is on show.
    private static let refresh = Duration.seconds(5)

    var body: some View {
        VStack(spacing: 0) {
            bar
            Hairline()
            if let failure {
                ErrorLine(message: failure)
                    .padding(Space.x16)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            } else if let changes {
                if changes.files.isEmpty {
                    EmptyNote(turn == nil ? "No changes" : "This turn changed nothing")
                } else {
                    files(changes.files)
                }
            } else {
                LoadingLine(text: "Reading the changes")
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .task(id: turn) {
            changes = nil
            while !Task.isCancelled {
                await load()
                try? await Task.sleep(for: Self.refresh)
            }
        }
    }

    private var bar: some View {
        let files = changes?.files ?? []
        return HStack(spacing: Space.x8) {
            Select(label: "Changes", selection: $turn, options: options)
            Spacer(minLength: 0)
            if !files.isEmpty {
                Counts(
                    added: files.reduce(0) { $0 + $1.added },
                    removed: files.reduce(0) { $0 + $1.removed })
            }
        }
        .padding(.horizontal, Space.x16)
        .frame(height: Size.header)
    }

    private var options: [SelectOption<UInt32?>] {
        let working = changes.flatMap { turn == nil ? $0.files.count : nil }
        let tree = SelectOption<UInt32?>(
            value: nil, title: "Working tree" + (working.map { " · \(Self.files($0))" } ?? ""))
        let turns = (changes?.turns ?? []).reversed().map { turn in
            SelectOption<UInt32?>(
                value: turn.number,
                title: "Turn \(turn.number) · "
                    + (turn.files.map { Self.files(Int($0)) } ?? "working"))
        }
        return [tree] + turns
    }

    private static func files(_ count: Int) -> String { count == 1 ? "1 file" : "\(count) files" }

    private func files(_ files: [FileDiff]) -> some View {
        ScrollView {
            LazyVStack(spacing: 0) {
                ForEach(Array(files.enumerated()), id: \.element.path) { index, file in
                    if index > 0 { Hairline() }
                    FileHeader(file: file, folded: folded.contains(file.path)) {
                        if folded.contains(file.path) {
                            folded.remove(file.path)
                        } else {
                            folded.insert(file.path)
                        }
                    }
                    if !folded.contains(file.path) {
                        FileBodyView(file: file)
                    }
                }
            }
        }
    }

    private func load() async {
        do {
            let loaded = try await machine.changes(session: session, turn: turn)
            if changes != loaded { changes = loaded }
            failure = nil
        } catch is CancellationError {
        } catch {
            failure = error.localizedDescription
        }
    }
}

/// `+N −N`, green and red: only inside the diff view.
private struct Counts: View {
    let added: UInt32
    let removed: UInt32
    @Environment(\.theme) private var theme

    var body: some View {
        HStack(spacing: Space.x4) {
            Text("+\(added)").foregroundStyle(theme.diffAdded)
            Text("−\(removed)").foregroundStyle(theme.diffRemoved)
        }
        .text(.detail)
        .monospacedDigit()
    }
}

/// A file's header, 40 tall: its path, its counts and the fold chevron.
private struct FileHeader: View {
    let file: FileDiff
    let folded: Bool
    let toggle: () -> Void
    @Environment(\.theme) private var theme

    var body: some View {
        Button(action: toggle) {
            HStack(spacing: Space.x8) {
                Text(file.oldPath.map { "\($0) → \(file.path)" } ?? file.path)
                    .text(.body, .medium)
                    .lineLimit(1)
                    .truncationMode(.head)
                    .frame(maxWidth: .infinity, alignment: .leading)
                Counts(added: file.added, removed: file.removed)
                Image(systemName: folded ? "chevron.right" : "chevron.down")
                    .font(.system(size: Space.x10, weight: .medium))
                    .foregroundStyle(theme.tertiary)
                    .frame(width: Space.x16)
            }
            .padding(.horizontal, Space.x16)
            .frame(height: 40)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel("\(file.path), \(file.added) added, \(file.removed) removed")
        .accessibilityValue(folded ? "folded" : "open")
    }
}

/// A file's hunks: the hunk header on a fill, then each line with its old
/// and new numbers, its mark and its code, cut with an ellipsis.
private struct FileBodyView: View {
    let file: FileDiff
    @Environment(\.theme) private var theme

    /// The width of a line number's column.
    private static let number: CGFloat = 40
    private static let mark: CGFloat = 20

    var body: some View {
        if file.binary {
            note("A binary file")
        } else if file.tooLarge {
            note("Too many changes to show here")
        } else {
            VStack(spacing: 0) {
                ForEach(Array(file.hunks.enumerated()), id: \.offset) { _, hunk in
                    Text(hunk.header)
                        .foregroundStyle(theme.tertiary)
                        .padding(.leading, Self.number * 2 + Self.mark)
                        .frame(maxWidth: .infinity, minHeight: 20, alignment: .leading)
                        .background(theme.fill)
                    ForEach(Array(hunk.lines.enumerated()), id: \.offset) { _, line in
                        row(line)
                    }
                }
            }
            .font(TextStyle.mono.font())
            .lineLimit(1)
            .truncationMode(.tail)
        }
    }

    private func row(_ line: DiffLine) -> some View {
        let (mark, colour, fill): (String, Color, Color) =
            switch line.kind {
            case .added: ("+", theme.diffAdded, theme.diffAddedLine)
            case .removed: ("−", theme.diffRemoved, theme.diffRemovedLine)
            case .kept: ("", theme.ink, .clear)
            }
        return HStack(spacing: 0) {
            Text(line.old.map(String.init) ?? "")
                .foregroundStyle(theme.tertiary)
                .frame(width: Self.number, alignment: .trailing)
            Text(line.new.map(String.init) ?? "")
                .foregroundStyle(theme.tertiary)
                .frame(width: Self.number, alignment: .trailing)
            Text(mark)
                .foregroundStyle(colour)
                .frame(width: Self.mark)
            Text(line.text)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .frame(height: 20)
        .background(fill)
    }

    private func note(_ text: String) -> some View {
        DetailText(text)
            .padding(.horizontal, Space.x16)
            .frame(maxWidth: .infinity, minHeight: 32, alignment: .leading)
    }
}
