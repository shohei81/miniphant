import HubSession
import MphantFFI
import SwiftUI
import UIKit

/// The session's working folder: to browse, to search by name or by what is
/// written in the files, and to read.
struct FilesView: View {
    let machine: HubSession
    let session: Session
    @ViewState private var searches = false
    @ViewState private var path = ""
    @ViewState private var folder: Folder?
    @ViewState private var opened: OpenedFile?
    @ViewState private var failure: String?

    private struct OpenedFile: Equatable {
        let path: String
        var line: UInt32?
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if searches {
                FileSearch(machine: machine, session: session, close: { searches = false }) {
                    path = (($0 as NSString).deletingLastPathComponent)
                    opened = OpenedFile(path: $0, line: $1)
                    searches = false
                }
            } else {
                breadcrumb
                Hairline()
                if let opened {
                    FileView(machine: machine, session: session, path: opened.path, line: opened.line)
                        .id(opened.path)
                } else {
                    list
                }
            }
        }
        .task(id: path) { await load() }
        .page(back: .chevronLeft) {
            PageTitle(name: String(localized: "Files"), detail: session.name)
        }
        .toolbar {
            HeaderItem(.topBarTrailing) {
                Capsules { IconButton(.search, "Search files", size: 20) { searches = true } }
            }
        }
    }

    private var list: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                if let failure { ErrorLine(text: failure).padding(Space.x16) }
                if let folder {
                    if folder.entries.isEmpty { EmptyLine(text: "This folder is empty") }
                    ForEach(folder.entries, id: \.name) { entry in
                        Button {
                            open(entry)
                        } label: {
                            FileRow(entry: entry)
                        }
                        .buttonStyle(.plain)
                        .disabled(entry.kind == .link)
                    }
                    if folder.truncated { EmptyLine(text: "More files than can be listed here") }
                } else if failure == nil {
                    LoadingLine(text: "Reading the folder").padding(Space.x16)
                }
            }
        }
        .refreshable { await load() }
    }

    private var breadcrumb: some View {
        let parts = (opened?.path ?? path).split(separator: "/").map(String.init)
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
            opened = nil
            path = target
        }
        .buttonStyle(.plain)
        .foregroundStyle(last ? Theme.ink : Theme.secondary)
    }

    private func open(_ entry: FileEntry) {
        let target = path.isEmpty ? entry.name : "\(path)/\(entry.name)"
        if entry.kind == .folder { path = target } else { opened = OpenedFile(path: target) }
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

/// A file as text with its line numbers, a Markdown file as its page, a
/// picture as the picture.
private struct FileView: View {
    let machine: HubSession
    let session: Session
    let path: String
    /// The line to start at, for one found by its text.
    let line: UInt32?
    @ViewState private var file: FileText?
    @ViewState private var picture: UIImage?
    @ViewState private var failure: String?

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
            } else if let file {
                FileTextView(file: file, path: path, line: line)
            } else {
                LoadingLine(text: "Reading the file").padding(Space.x16)
            }
        }
        .task { await load() }
    }

    private func load() async {
        do {
            if isPicture {
                let data = try await machine.download(session: session.id, path: path)
                picture = await UIImage(data: data)?.byPreparingThumbnail(fitting: 2400)
                if picture == nil { failure = String(localized: "Image could not be loaded") }
            } else {
                file = try await machine.file(path, session: session.id)
            }
        } catch {
            if !Task.isCancelled { failure = error.userMessage }
        }
    }
}

/// What a file says, or why that cannot be shown. The pictures of a Markdown
/// file are read as those of a message (`readsFile`).
struct FileTextView: View {
    let file: FileText
    /// On the machine: relative to the session's folder, or absolute.
    let path: String
    var line: UInt32?
    @Environment(\.readsFile) private var readsFile
    @ViewState private var showsSource = false
    private let lines: [String]

    init(file: FileText, path: String, line: UInt32? = nil) {
        self.file = file
        self.path = path
        self.line = line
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
        switch file.body {
        case .text(let text): page(text)
        case .tooLarge:
            EmptyLine(
                text:
                    "This file is too large to show here (\(Int64(file.size).formatted(.byteCount(style: .file))))"
            )
        case .binary: EmptyLine(text: "This file is not text")
        }
    }

    @ViewBuilder
    private func page(_ text: String) -> some View {
        let drawn = isMarkdown || suffix == "svg"
        VStack(alignment: .trailing, spacing: 0) {
            if drawn {
                Button(showsSource ? "Preview" : "Source") { showsSource.toggle() }
                    .type(.control).foregroundStyle(Theme.secondary)
                    .padding(.horizontal, Space.x16).frame(minHeight: Size.field)
            }
            if drawn, !showsSource, line == nil {
                ScrollView {
                    MarkdownView(source: isMarkdown ? text : "```svg\n\(text)\n```")
                        .padding(Space.x16)
                }
                // Pictures in it are named from where the file is.
                .environment(\.readsFile, readsFile.map(beside))
            } else {
                source
            }
        }
    }

    private func beside(_ reads: @escaping FileReader) -> FileReader {
        let folder = (path as NSString).deletingLastPathComponent
        return { source in
            try await reads(
                source.hasPrefix("/") || folder.isEmpty ? source : "\(folder)/\(source)")
        }
    }

    private func numbered(_ index: Int) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: Space.x12) {
            Text(verbatim: "\(index + 1)")
                .foregroundStyle(Theme.tertiary)
                .frame(width: 36, alignment: .trailing)
            Text(verbatim: lines[index].isEmpty ? " " : lines[index])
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
            }
            .onAppear {
                if let line { reader.scrollTo(Int(line) - 1, anchor: UnitPoint(x: 0, y: 0.4)) }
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

/// Files by their names or by their text, as it is typed.
private struct FileSearch: View {
    let machine: HubSession
    let session: Session
    let close: () -> Void
    let open: (String, UInt32?) -> Void
    @ViewState private var query = ""
    @ViewState private var inText = false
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
                FieldBox(placeholder: "Search files", text: $query, searches: true)
                IconButton(.x, "Close search", size: 20, action: close)
            }
            .padding(.leading, Space.x16)
            .padding(.trailing, Space.x4)
            .padding(.top, Space.x4)
            Segments(
                options: [(false, String(localized: "Names")), (true, String(localized: "Text"))],
                selection: $inText
            )
            .padding(.horizontal, Space.x16)
            .padding(.vertical, Space.x8)
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    if let failure { ErrorLine(text: failure).padding(Space.x16) }
                    if inText { matches } else { names }
                }
            }
            .scrollDismissesKeyboard(.immediately)
        }
        .task(id: Request(query: query, inText: inText)) { await search() }
    }

    @ViewBuilder
    private var names: some View {
        if let files {
            if files.files.isEmpty { EmptyLine(text: "Nothing found") }
            ForEach(files.files, id: \.self) { path in
                Button {
                    open(path, nil)
                } label: {
                    let folder = (path as NSString).deletingLastPathComponent
                    Row(
                        symbol: .file(path), name: (path as NSString).lastPathComponent, detail: folder.isEmpty ? nil : folder)
                }
                .buttonStyle(.plain)
            }
            if files.truncated { EmptyLine(text: "More than can be listed here") }
        }
    }

    @ViewBuilder
    private var matches: some View {
        if let found {
            if found.matches.isEmpty { EmptyLine(text: "Nothing found") }
            ForEach(Array(found.matches.enumerated()), id: \.offset) { _, match in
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
            if found.truncated { EmptyLine(text: "More than can be listed here") }
        }
    }

    private func search() async {
        let words = query.trimmingCharacters(in: .whitespaces)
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
