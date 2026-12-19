import HubSession
import MphantFFI
import SessionRules
import SwiftUI

/// A session's right pane: its terminal, its working folder and what
/// changed there, under one row of tabs.
struct SidePaneView<Terminal: View>: View {
    @Environment(\.appLanguage) private var lang
    let model: AppModel
    let machine: HubSession
    let session: Session
    let ref: SessionRef
    @ViewBuilder let terminal: Terminal
    @ViewState private var terminalMounted = false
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
                        TabItem(value: $0, title: lang.localized($0.label))
                    })
                Spacer(minLength: 0)
                IconButton(
                    symbol: filled
                        ? "arrow.down.right.and.arrow.up.left"
                        : "arrow.up.left.and.arrow.down.right",
                    label: filled
                        ? lang.localized("Show the conversation")
                        : lang.localized("Fill the window")
                ) {
                    model.filledPane = filled ? nil : ref
                }
                IconButton(symbol: "xmark", label: lang.localized("Close pane")) {
                    model.updatePane(of: ref) { $0.open = false }
                }
            }
            .padding(.horizontal, Space.x12)
            .frame(height: Size.header)
            .dimmedUnlessFocused()
            Hairline()
            ZStack {
                if terminalMounted || tab == .terminal {
                    terminal.opacity(tab == .terminal ? 1 : 0)
                        .allowsHitTesting(tab == .terminal)
                        .accessibilityHidden(tab != .terminal)
                }
                if tab != .terminal {
                    Group {
                        if machine.state != .connected || !machine.hubProtocolKnown {
                            LoadingLine(text: lang.localized("Connecting"))
                        } else if !machine.showsFiles {
                            EmptyNote(
                                lang.t(
                                    "Update Miniphant on “\(machine.name)” to see its files here",
                                    "ファイルを表示するには「\(machine.name)」のMiniphantを更新してください"))
                        } else if tab == .files {
                            FilesView(machine: machine, session: session).id(ref)
                        } else {
                            DiffView(machine: machine, session: session).id(ref)
                        }
                    }.frame(maxWidth: .infinity, maxHeight: .infinity).background(theme.background)
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .onChange(of: tab, initial: true) {
                if tab == .terminal { terminalMounted = true }
            }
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
    @Environment(\.appLanguage) private var lang
    @ViewState private var refreshTick = 0
    private struct LoadKey: Equatable {
        let sessionID: String
        let cwd: String?
        let path: String
        let connected: Bool
        let tick: Int
    }
    let machine: HubSession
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
                HStack {
                    ErrorLine(message: failure)
                    Button(lang.localized("Retry")) { refreshTick += 1 }
                }
                .padding(Space.x16)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            } else if opened != nil {
                preview
            } else {
                list
            }
        }
        .task(
            id: LoadKey(
                sessionID: session.id, cwd: session.cwd, path: path,
                connected: machine.state == .connected, tick: refreshTick)
        ) { await load() }
    }

    private var localURL: URL? {
        guard machine.isLocal, let cwd = session.cwd, !cwd.isEmpty else { return nil }
        let root = (cwd as NSString).expandingTildeInPath
        guard FileManager.default.fileExists(atPath: root) else { return nil }
        return URL(fileURLWithPath: root).appendingPathComponent(path)
    }

    @ViewState private var image: NSImage?

    private var breadcrumb: some View {
        let root =
            session.cwd.map { URL(fileURLWithPath: $0).lastPathComponent }
            ?? lang.localized("Folder")
        let steps = [root] + trail + [opened].compactMap { $0 }
        return HStack {
            ScrollView(.horizontal, showsIndicators: false) {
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
            if let url = localURL {
                IconButton(symbol: "folder", label: lang.localized("Open in Finder")) {
                    if opened == nil {
                        NSWorkspace.shared.open(url)
                    } else {
                        NSWorkspace.shared.activateFileViewerSelecting([url])
                    }
                }
            }
            IconButton(symbol: "arrow.clockwise", label: lang.localized("Refresh")) {
                refreshTick += 1
            }
        }.padding(.trailing, Space.x8)
            .frame(height: Size.row + Space.x8)
    }

    @ViewBuilder
    private var list: some View {
        if let folder, folder.path == trail.joined(separator: "/") {
            if folder.entries.isEmpty {
                EmptyNote(lang.localized("This folder is empty"))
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
                            DetailText(lang.localized("More files than can be listed here"))
                                .padding(Space.x12)
                        }
                    }
                    .padding(Space.x8)
                }
            }
        } else {
            LoadingLine(text: lang.localized("Reading the folder"))
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }

    @ViewBuilder
    private var preview: some View {
        if let image {
            ScrollView { Image(nsImage: image).resizable().scaledToFit().padding() }
        } else {
            switch file?.path == path ? file?.body : nil {
            case .text(let text) where opened?.lowercased().hasSuffix(".svg") == true:
                ScrollView { SVGBlockView(source: text).padding() }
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
                EmptyNote(
                    lang.t(
                        "This file is too large to show here (\(size))",
                        "ファイルが大きすぎて表示できません（\(size)）"))
            case .binary:
                EmptyNote(lang.localized("This file is not text"))
            case nil:
                LoadingLine(text: lang.localized("Reading the file"))
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }

    }
    private var size: String {
        ByteCountFormatter.string(fromByteCount: Int64(file?.size ?? 0), countStyle: .file)
    }

    private func load() async {
        guard machine.state == .connected else { return }
        failure = nil
        image = nil
        do {
            if opened != nil {
                if let url = localURL,
                    ["png", "jpg", "jpeg", "gif", "webp", "heic", "bmp", "tiff"].contains(
                        url.pathExtension.lowercased()),
                    let loaded = NSImage(contentsOfFile: url.path)
                {
                    image = loaded
                    return
                }
                let loaded = try await machine.file(path, session: session.id)
                try Task.checkCancellation()
                file = loaded
            } else {
                let loaded = try await machine.folder(path, session: session.id)
                try Task.checkCancellation()
                folder = loaded
            }
        } catch is CancellationError {
        } catch {
            if !Task.isCancelled { failure = error.localizedDescription }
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
    @Environment(\.appLanguage) private var lang
    @ViewState private var refreshTick = 0
    private struct LoadKey: Equatable {
        let sessionID: String
        let cwd: String?
        let turn: UInt32?
        let connected: Bool
        let tick: Int
    }
    let machine: HubSession
    let session: Session
    /// The turn shown; none for the working tree against `HEAD`.
    @ViewState private var turn: UInt32?
    @ViewState private var changes: Changes?
    @ViewState private var failure: String?
    @ViewState private var folded: Set<String> = []

    /// How often what is shown is asked again while it is on show.
    private static let refresh = Duration.seconds(5)

    var body: some View {
        VStack(spacing: 0) {
            bar
            Hairline()
            if let failure, failure.localizedCaseInsensitiveContains("not a git repository") {
                EmptyNote(lang.localized("This folder is not a Git repository"))
            } else if let failure {
                HStack {
                    ErrorLine(message: failure)
                    Button(lang.localized("Retry")) { refreshTick += 1 }
                }
                .padding(Space.x16)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            } else if let changes {
                if changes.files.isEmpty {
                    EmptyNote(
                        turn == nil
                            ? lang.localized("No changes")
                            : lang.localized("This turn changed nothing"))
                } else {
                    files(changes.files)
                }
            } else {
                LoadingLine(text: lang.localized("Reading the changes"))
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .task(
            id: LoadKey(
                sessionID: session.id, cwd: session.cwd, turn: turn,
                connected: machine.state == .connected, tick: refreshTick)
        ) {
            guard machine.state == .connected else { return }
            failure = nil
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
            Select(label: lang.localized("Changes"), selection: $turn, options: options)
            Spacer(minLength: 0)
            IconButton(symbol: "arrow.clockwise", label: lang.localized("Refresh")) {
                refreshTick += 1
            }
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
            value: nil,
            title: lang.localized("Working tree") + (working.map { " · \(fileCount($0))" } ?? ""))
        let turns = (changes?.turns ?? []).reversed().map { turn in
            SelectOption<UInt32?>(
                value: turn.number,
                title: lang.t("Turn \(turn.number) · ", "ターン\(turn.number) · ")
                    + (turn.files.map { fileCount(Int($0)) } ?? lang.localized("working")))
        }
        return [tree] + turns
    }

    private func fileCount(_ count: Int) -> String {
        lang.t(count == 1 ? "1 file" : "\(count) files", "\(count)ファイル")
    }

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
            let loaded = try await machine.changes(session: session.id, turn: turn)
            try Task.checkCancellation()
            if changes != loaded { changes = loaded }
            failure = nil
        } catch is CancellationError {
        } catch {
            if !Task.isCancelled { failure = error.localizedDescription }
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
    @Environment(\.appLanguage) private var lang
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
        .accessibilityLabel(
            lang.t(
                "\(file.path), \(file.added) added, \(file.removed) removed",
                "\(file.path)、追加\(file.added)行、削除\(file.removed)行")
        )
        .accessibilityValue(folded ? lang.localized("folded") : lang.localized("open"))
    }
}

/// A file's hunks: the hunk header on a fill, then each line with its old
/// and new numbers, its mark and its code, scrollable horizontally.
private struct FileBodyView: View {
    @Environment(\.appLanguage) private var lang
    let file: FileDiff
    @Environment(\.theme) private var theme

    /// The width of a line number's column.
    private static let number: CGFloat = 40
    private static let mark: CGFloat = 20

    var body: some View {
        if file.binary {
            note(lang.localized("A binary file"))
        } else if file.tooLarge {
            note(lang.localized("Too many changes to show here"))
        } else {
            ScrollView(.horizontal) {
                VStack(alignment: .leading, spacing: 0) {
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
                .fixedSize(horizontal: true, vertical: false)
                .frame(minWidth: 120, alignment: .leading)
                .textSelection(.enabled)
            }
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

@MainActor @Observable
private final class UserShellController {
    var terminal: EmbeddedTerminal?
    var exited = false
    var failure: String?
    var directory = ""

    func start(cwd: String?, model: AppModel) {
        close()
        exited = false
        failure = nil
        let shell =
            ProcessInfo.processInfo.environment["SHELL"].flatMap { $0.isEmpty ? nil : $0 }
            ?? "/bin/zsh"
        let requested = cwd?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        let expanded = (requested as NSString).expandingTildeInPath
        let manager = FileManager.default
        var folder: ObjCBool = false
        directory =
            !expanded.isEmpty && manager.fileExists(atPath: expanded, isDirectory: &folder)
                && folder.boolValue
            ? expanded : manager.homeDirectoryForCurrentUser.path
        let command =
            #"/bin/sh -c 'cd "$MPHANT_SHELL_CWD" 2>/dev/null || cd; exec "$MPHANT_USER_SHELL" -l'"#
        terminal = EmbeddedTerminal(
            command: command,
            environment: [
                "MPHANT_SHELL_CWD": directory, "MPHANT_USER_SHELL": shell,
            ]
        ) { [weak self] in self?.exited = true }
        if terminal == nil { failure = "Could not start the shell" }
        terminal?.onPaneCommand = { [model] in model.perform($0) }
    }

    func close() {
        terminal?.close()
        terminal = nil
    }
}

struct ShellTerminalView: View {
    @Environment(\.appLanguage) private var lang
    let model: AppModel
    let machine: HubSession
    let session: Session
    @Environment(\.pane) private var pane
    @ViewState private var shell = UserShellController()

    var body: some View {
        VStack(spacing: Space.x4) {
            if !machine.isLocal && shell.terminal == nil {
                DetailText(
                    lang.localized(
                        "Local shells run on this Mac. Open a herdr pane to run commands on the remote machine."
                    ))
                Button(lang.localized("Open a new herdr pane")) {
                    if let id = pane.id { model.focusPane(id) }
                    model.openHerdrPane()
                }.buttonStyle(.pill(.primary)).disabled(
                    !machine.control || machine.state != .connected)
                Button(lang.localized("Start shell on this Mac"), action: start).buttonStyle(.pill)
            } else {
                HStack {
                    DetailText(
                        shell.exited
                            ? lang.localized("Shell exited")
                            : (shell.directory as NSString).abbreviatingWithTildeInPath
                    )
                    .lineLimit(1).truncationMode(.middle)
                    Spacer()
                    Button(
                        shell.exited
                            ? lang.localized("Restart shell") : lang.localized("New shell"),
                        action: start
                    )
                    .buttonStyle(.pill(.plain, height: Size.smallButton))
                }.padding(.horizontal, Space.x8)
                if let terminal = shell.terminal {
                    TerminalView(terminal: terminal).id(ObjectIdentifier(terminal))
                }
            }
            if let failure = shell.failure { ErrorLine(message: lang.localized(failure)) }
        }
        .onAppear { if machine.isLocal { start() } }
        .onDisappear { shell.close() }
    }

    private func start() {
        shell.start(cwd: machine.isLocal ? session.cwd : nil, model: model)
    }
}
