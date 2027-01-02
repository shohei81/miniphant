import HubSession
import MphantFFI
import QuickLook
import SwiftUI
import UIKit

/// The session's working folder: to browse, to search by name or by what is
/// written in the files, and to read.
struct FilesView: View {
    let machine: HubSession
    let session: Session
    let state: FilesState
    @ViewState private var folder: Folder?
    @ViewState private var failure: String?
    @Environment(\.pageLinks) private var links

    private var path: String { state.path }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if state.searches {
                FileSearch(machine: machine, session: session, state: state) {
                    state.path = (($0 as NSString).deletingLastPathComponent)
                    show($0, line: $1)
                    state.searches = false
                }
            } else {
                breadcrumb
                Hairline()
                if let opened = state.opened {
                    FileView(
                        machine: machine, session: session, path: opened.path, line: opened.line,
                        reading: state.reading
                    )
                    .id(opened.path)
                } else {
                    list
                }
            }
        }
        .frame(maxHeight: .infinity, alignment: .top)
        .task(id: path) { await load() }
        .page(back: .chevronLeft) {
            PageTitle(name: String(localized: "Files"), detail: session.name)
        }
        .toolbar {
            HeaderItem(.topBarTrailing) {
                Capsules { IconButton(.search, "Search files", size: 20) { state.searches = true } }
            }
        }
    }

    private var list: some View {
        VStack(alignment: .leading, spacing: 0) {
            if let failure { ErrorLine(text: failure).padding(Space.x16) }
            if let folder {
                if folder.entries.isEmpty { EmptyLine(text: "Empty folder") }
                RowList(rows: folder.entries, margins: .zero, place: state.place) { entry in
                    Button {
                        open(entry)
                    } label: {
                        FileRow(entry: entry)
                    }
                    .buttonStyle(.plain)
                    .disabled(entry.kind == .link)
                }
                .id(folder.path)
                .refreshable { await load() }
                if folder.truncated { EmptyLine(text: "Find the others with the search") }
            } else if failure == nil {
                LoadingLine(text: "Reading the folder").padding(Space.x16)
            }
        }
        .frame(maxHeight: .infinity, alignment: .top)
    }

    private var breadcrumb: some View {
        let parts = (state.opened?.path ?? path).split(separator: "/").map(String.init)
        let line = HStack(spacing: Space.x4) {
            crumb(
                session.cwd.map(FolderSearch.name(of:)) ?? session.name, to: "",
                last: parts.isEmpty)
            ForEach(parts.indices, id: \.self) { index in
                Text(verbatim: "/").foregroundStyle(Theme.tertiary)
                crumb(
                    parts[index], to: parts[...index].joined(separator: "/"),
                    last: index == parts.count - 1)
            }
        }
        .type(.control)
        .lineLimit(1)
        .padding(.horizontal, Space.x16)
        // From the left while it fits, else its end in sight.
        return ViewThatFits(in: .horizontal) {
            line.fixedSize()
            ScrollView(.horizontal, showsIndicators: false) { line }.defaultScrollAnchor(.trailing)
        }
        .frame(maxWidth: .infinity, minHeight: Size.field, alignment: .leading)
    }

    private func crumb(_ name: String, to target: String, last: Bool) -> some View {
        Button(name) {
            guard !last else { return }
            state.opened = nil
            state.path = target
        }
        .buttonStyle(.plain)
        .foregroundStyle(last ? Theme.ink : Theme.secondary)
    }

    private func open(_ entry: FileEntry) {
        let target = path.isEmpty ? entry.name : "\(path)/\(entry.name)"
        if entry.kind == .folder {
            state.path = target
        } else {
            show(target)
        }
    }

    /// An HTML file as the page it is, unless a line of it is meant.
    private func show(_ path: String, line: UInt32? = nil) {
        if line == nil, let links, let page = links.place(of: path), page.isFile {
            links.open(page)
        } else {
            state.opened = FilesState.Opened(path: path, line: line)
        }
    }

    private func load() async {
        if folder?.path != path { folder = nil }
        do {
            folder = try await machine.folder(path, session: session.id)
            failure = nil
        } catch {
            if !Task.isCancelled { failure = error.userMessage }
        }
    }
}

extension FileEntry: @retroactive Identifiable {
    public var id: String { name }
}

private struct FileRow: View {
    let entry: FileEntry

    var body: some View {
        HStack(spacing: Space.x12) {
            Icon(entry.kind == .folder ? .folder : .file(entry.name))
                .foregroundStyle(Theme.secondary)
            Text(verbatim: entry.name).type(.content).foregroundStyle(Theme.ink)
                .lineLimit(1).truncationMode(.middle)
            Spacer(minLength: 0)
            if let size = entry.size {
                Text(verbatim: Int64(size).formatted(.byteCount(style: .file)))
                    .type(.caption).foregroundStyle(Theme.tertiary)
            }
        }
        .padding(.horizontal, Space.x16)
        .frame(minHeight: Size.row)
        .contentShape(Rectangle())
    }
}

/// A file of the session's folder on a sheet, to be read whole.
struct WholeFileSheet: View {
    let machine: HubSession
    let session: Session
    let path: String
    @ViewState private var reading = FileReading()
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(spacing: Space.x8) {
            SheetHeader(
                title: (path as NSString).lastPathComponent, close: { dismiss() }
            ) {
                Icon(.file(path)).foregroundStyle(Theme.secondary)
            }
            FileView(machine: machine, session: session, path: path, line: nil, reading: reading)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        }
        .sheetPage(detents: [.large])
    }
}

/// A file as text with its line numbers, a Markdown file as its page, a
/// picture as the picture. One the hub does not give as text is fetched whole,
/// for the app that can show it if it is none; a large one only when asked for.
private struct FileView: View {
    let machine: HubSession
    let session: Session
    let path: String
    /// The line to start at, for one found by its text.
    let line: UInt32?
    let reading: FileReading
    @ViewState private var file: FileText?
    @ViewState private var picture: UIImage?
    @ViewState private var failure: String?
    @ViewState private var broken = false
    /// A large one is wanted all the same.
    @ViewState private var wanted = false
    /// Where one that is no text lies here, and whether it is shown.
    @ViewState private var other: URL?
    @ViewState private var shown: URL?

    /// What is fetched without being asked for: over the air it takes a moment.
    private static let unasked = 5 * 1024 * 1024

    private var name: String { (path as NSString).lastPathComponent }

    private var isPicture: Bool {
        ["png", "jpg", "jpeg", "gif", "webp", "heic", "bmp", "tiff", "ico"]
            .contains((path as NSString).pathExtension.lowercased())
    }

    var body: some View {
        Group {
            if let failure {
                ErrorLine(text: failure).padding(Space.x16)
            } else if let picture {
                ScrollView { TappablePicture(image: picture).padding(Space.x16) }
            } else if broken {
                Button("Load \(name) again") {
                    broken = false
                    Task { await load() }
                }
                .buttonStyle(.pill)
                .padding(Space.x16)
            } else if let file, case .text = file.body {
                FileTextView(file: file, path: path, line: line, reading: reading)
            } else if let file, file.size > PickedFile.largest {
                EmptyLine(text: "Open it on its machine: it is larger than 32 MB.")
            } else if let other {
                VStack(alignment: .leading, spacing: Space.x12) {
                    Text("Open it in another app?").type(.control)
                        .foregroundStyle(Theme.secondary)
                    Button("Open it") { shown = other }.buttonStyle(.pill)
                }
                .padding(Space.x16)
            } else if let file, file.size > Self.unasked, !wanted {
                Button("Load \(Int64(file.size).formatted(.byteCount(style: .file)))") {
                    wanted = true
                    Task { await loadWhole() }
                }
                .buttonStyle(.pill)
                .padding(Space.x16)
            } else {
                LoadingLine(text: "Reading the file").padding(Space.x16)
            }
        }
        .task { await load() }
        .quickLookPreview($shown)
    }

    private func load() async {
        do {
            if isPicture {
                let data = try await machine.download(session: session.id, path: path)
                picture = await NamedPicture.image(data, side: 2400)
                broken = picture == nil
            } else {
                let read = try await machine.file(path, session: session.id)
                file = read
                if case .text = read.body { return }
                if read.size <= Self.unasked { await loadWhole() }
            }
        } catch {
            if !Task.isCancelled { failure = error.userMessage }
        }
    }

    private func loadWhole() async {
        do {
            let data = try await machine.download(session: session.id, path: path)
            let (name, path) = (name, path)
            let (text, place) = try await Task.detached { () throws -> (FileText?, URL?) in
                if let text = FileText(data, at: path) { return (text, nil) }
                // As it is now, not as it was when it was opened before.
                let folder = FileManager.default.temporaryDirectory
                    .appending(path: UUID().uuidString)
                try FileManager.default.createDirectory(
                    at: folder, withIntermediateDirectories: true)
                let place = folder.appending(path: name)
                try data.write(to: place, options: .completeFileProtection)
                return (nil, place)
            }.value
            if let text { file = text } else { other = place }
        } catch {
            if !Task.isCancelled { failure = error.userMessage }
        }
    }
}

extension FileText {
    /// Longer texts are not laid out.
    private static let longest = 2 * 1024 * 1024

    /// The text in `data`, if it is one that can be read here.
    init?(_ data: Data, at path: String) {
        guard data.count <= Self.longest, !data.contains(0),
            let text = String(data: data, encoding: .utf8)
        else { return nil }
        self.init(path: path, size: UInt64(data.count), body: .text(text: text))
    }
}

/// What a file says. The pictures of a Markdown file are read as those of a
/// message (`sessionFiles`).
struct FileTextView: View {
    let file: FileText
    /// On the machine: relative to the session's folder, or absolute.
    let path: String
    var line: UInt32?
    let reading: FileReading
    private let lines: [String]

    init(file: FileText, path: String, line: UInt32? = nil, reading: FileReading) {
        self.file = file
        self.path = path
        self.line = line
        self.reading = reading
        lines =
            if case .text(let text) = file.body {
                text.split(separator: "\n", omittingEmptySubsequences: false).map {
                    String($0).replacing("\t", with: "    ")
                }
            } else { [] }
    }

    private var suffix: String { (path as NSString).pathExtension.lowercased() }
    private var isMarkdown: Bool { ["md", "markdown"].contains(suffix) }

    var body: some View {
        if case .text(let text) = file.body { page(text) }
    }

    @ViewBuilder
    private func page(_ text: String) -> some View {
        let drawn = isMarkdown || suffix == "svg"
        VStack(alignment: .trailing, spacing: 0) {
            if drawn {
                Button(reading.showsSource ? "Preview" : "Source") {
                    reading.showsSource.toggle()
                }
                .type(.control).foregroundStyle(Theme.secondary)
                .padding(.horizontal, Space.x16).frame(minHeight: Size.field)
            }
            if drawn, !reading.showsSource, line == nil {
                ScrollView {
                    MarkdownView(source: isMarkdown ? text : "```svg\n\(text)\n```")
                        .padding(Space.x16)
                        .keepsPlace(reading.drawn)
                }
                // Pictures in it are named from where the file is.
                .transformEnvironment(\.sessionFiles) {
                    $0?.folder = (path as NSString).deletingLastPathComponent
                }
            } else {
                source
            }
        }
    }

    private func numbered(_ index: Int) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: Space.x12) {
            Text(verbatim: "\(index + 1)")
                .foregroundStyle(Theme.tertiary)
                .frame(width: 36, alignment: .trailing)
            LinkedText(lines[index].isEmpty ? " " : lines[index])
                .foregroundStyle(Theme.ink)
                .textSelection(.enabled)
                .fixedSize()
        }
        .type(.code)
        .frame(minHeight: 20)
        .background(line == UInt32(index + 1) ? Theme.fillPressed : Theme.clear)
    }

    private var source: some View {
        ScrollViewReader { reader in
            ScrollView([.vertical, .horizontal]) {
                LazyVStack(alignment: .leading, spacing: 0) {
                    ForEach(lines.indices, id: \.self) { index in
                        numbered(index)
                    }
                }
                .padding(Space.x12)
                .frame(minWidth: width, alignment: .leading)
                .keepsPlace(reading.source)
            }
            // A short one stands at the top of an iPad's tall page, not in its middle.
            .defaultScrollAnchor(UIDevice.current.userInterfaceIdiom == .pad ? .topLeading : nil)
            .onAppear {
                if let line, reading.source.above == 0 {
                    reader.scrollTo(Int(line) - 1, anchor: UnitPoint(x: 0, y: 0.4))
                }
            }
        }
    }

    /// A lazy column takes the width it is given, not that of its longest
    /// line: that is reckoned from the characters.
    private var width: CGFloat {
        let longest = lines.map { $0.utf16.count }.max() ?? 0
        return CGFloat(longest) * 7.6 + 80
    }
}

/// A file found by its name.
private struct FoundFile: Identifiable {
    /// Its path.
    let id: String
}

/// A line found by its text, by its place among them.
private struct FoundLine: Identifiable {
    let id: Int
    let match: TextMatch

    static func all(_ matches: [TextMatch]) -> [FoundLine] {
        matches.enumerated().map { FoundLine(id: $0, match: $1) }
    }
}

/// Files by their names or by their text, as it is typed.
private struct FileSearch: View {
    let machine: HubSession
    let session: Session
    @Bindable var state: FilesState
    let open: (String, UInt32?) -> Void
    @ViewState private var files: FoundFiles?
    @ViewState private var found: FoundText?
    @ViewState private var failure: String?

    private struct Request: Equatable {
        var query: String
        var inText: Bool
    }

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: Space.x4) {
                FieldBox(
                    placeholder: "Search files", text: $state.query, searches: true,
                    takesKeyboard: true)
                IconButton(.x, "Close search", size: 20) { state.searches = false }
            }
            .padding(.leading, Space.x16)
            .padding(.trailing, Space.x4)
            .padding(.top, Space.x4)
            Segments(
                options: [(false, String(localized: "Names")), (true, String(localized: "Text"))],
                selection: $state.searchesText
            )
            .padding(.horizontal, Space.x16)
            .padding(.vertical, Space.x8)
            if let failure { ErrorLine(text: failure).padding(Space.x16) }
            Group { if state.searchesText { matches } else { names } }
                .frame(maxHeight: .infinity, alignment: .top)
        }
        .task(id: Request(query: state.query, inText: state.searchesText)) { await search() }
    }

    @ViewBuilder
    private var names: some View {
        if let files {
            VStack(spacing: 0) {
                if files.files.isEmpty { EmptyLine(text: "No matches") }
                RowList(rows: files.files.map(FoundFile.init), margins: .zero) { file in
                    Button {
                        open(file.id, nil)
                    } label: {
                        let path = file.id as NSString
                        let folder = path.deletingLastPathComponent
                        Row(
                            symbol: .file(file.id), name: path.lastPathComponent,
                            detail: folder.isEmpty ? nil : folder)
                    }
                    .buttonStyle(.plain)
                }
                if files.truncated { EmptyLine(text: "Type more to narrow it down") }
            }
        }
    }

    @ViewBuilder
    private var matches: some View {
        if let found {
            VStack(spacing: 0) {
                if found.matches.isEmpty { EmptyLine(text: "No matches") }
                RowList(rows: FoundLine.all(found.matches), margins: .zero) { line in
                    let match = line.match
                    Button {
                        open(match.path, match.line)
                    } label: {
                        VStack(alignment: .leading, spacing: Space.x2) {
                            Text(verbatim: match.text.trimmingCharacters(in: .whitespaces))
                                .type(.code).foregroundStyle(Theme.ink)
                            Text(verbatim: "\(match.path):\(match.line)")
                                .type(.caption).foregroundStyle(Theme.secondary)
                                .truncationMode(.head)
                        }
                        .lineLimit(1)
                        .frame(maxWidth: .infinity, minHeight: Size.row, alignment: .leading)
                        .padding(.horizontal, Space.x16)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                }
                if found.truncated { EmptyLine(text: "Type more to narrow it down") }
            }
        }
    }

    private func search() async {
        let inText = state.searchesText
        let words = state.query.trimmingCharacters(in: .whitespaces)
        if inText, words.isEmpty {
            found = nil
            return
        }
        do {
            // Not for every letter of a word typed quickly.
            try await Task.sleep(for: .milliseconds(150))
            if inText {
                let result = try await machine.findText(words, session: session.id, limit: 200)
                if !Task.isCancelled { found = result }
            } else {
                let result = try await machine.findFiles(words, session: session.id, limit: 200)
                if !Task.isCancelled { files = result }
            }
            failure = nil
        } catch {
            if !Task.isCancelled { failure = error.userMessage }
        }
    }
}
