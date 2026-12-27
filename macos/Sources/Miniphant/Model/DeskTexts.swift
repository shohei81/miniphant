import Foundation
import MphantFFI

/// What the windows that show text read: a folder, a file or the changes,
/// as lines the desk moves a cursor through.
enum DeskTexts {
    typealias Language = AppLanguage.ResolvedLanguage

    /// A folder of the session's: the way up, folders, then files.
    static func folder(_ folder: Folder, in lang: Language) -> DeskText {
        var lines: [DeskTextLine] = []
        let width = String(folder.entries.count + 1).count
        func entry(_ text: String, _ target: DeskTarget?, size: UInt64? = nil) {
            lines.append(
                line(
                    text, target == nil ? .quiet : .plain,
                    gutter: padded(lines.count + 1, to: width), target: target,
                    detail: size.map(measured) ?? ""))
        }
        if !folder.path.isEmpty {
            let above = folder.path.split(separator: "/").dropLast().joined(separator: "/")
            entry("../", .folder(path: above))
        }
        for item in folder.entries {
            let path = folder.path.isEmpty ? item.name : "\(folder.path)/\(item.name)"
            switch item.kind {
            case .folder: entry("\(item.name)/", .folder(path: path))
            case .file: entry(item.name, .file(path: path, line: nil), size: item.size)
            case .link: entry(item.name, nil)
            }
        }
        if folder.entries.isEmpty {
            lines.append(line(lang.t("This folder is empty", "このフォルダは空です"), .quiet))
        }
        if folder.truncated {
            lines.append(
                line(
                    lang.t("Find the others by name", "ほかのファイルを名前で探す"),
                    target: .run(line: "file.find")))
        }
        return DeskText(lines: lines, line: 0)
    }

    /// The largest file that comes over a connection.
    static let mostBytes: UInt64 = 32 << 20

    /// What a file is that came whole.
    static func body(of data: Data) -> FileBody {
        guard !data.contains(0), let text = String(data: data, encoding: .utf8) else {
            return .binary
        }
        return .text(text: text)
    }

    static func file(_ file: FileText, in lang: Language) -> DeskText {
        let size = measured(file.size)
        switch file.body {
        case .text(let text):
            // Together, the two characters that end a line on Windows are one.
            var rows = text.split(omittingEmptySubsequences: false) {
                $0 == "\n" || $0 == "\r\n"
            }
            // The newline that ends the last line starts no other.
            if rows.count > 1, rows.last?.isEmpty == true { rows.removeLast() }
            let width = String(rows.count).count
            return DeskText(
                lines: rows.enumerated().map { index, row in
                    line(String(row), gutter: padded(index + 1, to: width))
                }, line: 0)
        case .tooLarge:
            let quoted = file.path.replacingOccurrences(of: "'", with: #"'\''"#)
            return DeskText(
                lines: [
                    line(size, .quiet),
                    line(
                        lang.t("Read it with less", "less で読む"),
                        target: .run(line: "!less -- '\(quoted)'")),
                ], line: 1)
        case .binary:
            return DeskText(
                lines: [
                    line(lang.t("A binary file", "バイナリファイル") + " · " + size, .quiet),
                    line(
                        lang.t("Save it to your downloads", "ダウンロードに保存"),
                        target: .save(path: file.path)),
                ], line: 1)
        }
    }

    /// The changes as one text: a heading for each file, then its hunks with
    /// the old and the new line numbers and the mark in the gutter.
    static func changes(_ changes: Changes, turn: UInt32?, in lang: Language) -> DeskText {
        let what =
            turn.map { lang.t("Turn \($0)", "ターン\($0)") }
            ?? lang.t("Working tree against HEAD", "作業ツリーとHEADの差分")
        guard !changes.files.isEmpty else {
            return note(
                turn == nil
                    ? lang.t("No changes", "変更なし")
                    : lang.t("No changes in this turn", "このターンの変更なし"))
        }
        var lines = [
            line(
                "\(what) · "
                    + lang.t(
                        changes.files.count == 1 ? "1 file" : "\(changes.files.count) files",
                        "\(changes.files.count)ファイル"), .quiet,
                added: changes.files.reduce(0) { $0 + $1.added },
                removed: changes.files.reduce(0) { $0 + $1.removed })
        ]
        for file in changes.files {
            let open = DeskTarget.file(path: file.path, line: nil)
            let name = file.oldPath.map { "\($0) → \(file.path)" } ?? file.path
            lines.append(line(""))
            lines.append(
                line(
                    name, .heading, target: open, added: file.binary ? nil : file.added,
                    removed: file.binary ? nil : file.removed))
            if file.binary {
                lines.append(line(lang.t("A binary file", "バイナリファイル"), .quiet, target: open))
            }
            let numbers = file.hunks.flatMap(\.lines).flatMap { [$0.old, $0.new] }
            let width = String(numbers.compactMap { $0 }.max() ?? 0).count
            for hunk in file.hunks {
                let first = hunk.lines.first { $0.new != nil }?.new
                lines.append(
                    line(hunk.header, .hunk, target: .file(path: file.path, line: first)))
                for change in hunk.lines {
                    let kind: DeskLineKind =
                        switch change.kind {
                        case .added: .added
                        case .removed: .removed
                        case .kept: .plain
                        }
                    let mark = kind == .added ? "+" : kind == .removed ? "−" : " "
                    lines.append(
                        line(
                            change.text, kind,
                            gutter:
                                "\(padded(change.old, to: width)) \(padded(change.new, to: width)) \(mark)",
                            target: .file(path: file.path, line: change.new ?? change.old)))
                }
            }
            if file.tooLarge {
                let text =
                    file.hunks.isEmpty
                    ? lang.t("Open the file", "ファイルを開く")
                    : lang.t(
                        "Open the file: it has more changes",
                        "ファイルを開く（変更はほかにもあります）")
                lines.append(line(text, target: open))
            }
        }
        return DeskText(lines: lines, line: 0)
    }

    private static func measured(_ bytes: UInt64) -> String {
        guard bytes >= 1000 else { return "\(bytes) B" }
        return ByteCountFormatter.string(fromByteCount: Int64(clamping: bytes), countStyle: .file)
    }

    /// One quiet line in place of a text: why there is none.
    static func note(_ text: String) -> DeskText {
        DeskText(lines: [line(text, .quiet)], line: 0)
    }

    static func plain(_ rows: [String], line: Int) -> DeskText {
        DeskText(lines: rows.map { self.line($0) }, line: UInt32(clamping: line))
    }

    private static func line(
        _ text: String, _ kind: DeskLineKind = .plain, gutter: String = "",
        target: DeskTarget? = nil, added: UInt32? = nil, removed: UInt32? = nil,
        detail: String = ""
    ) -> DeskTextLine {
        DeskTextLine(
            text: text, gutter: gutter, kind: kind, target: target, detail: detail,
            added: added, removed: removed)
    }

    private static func padded(_ number: some BinaryInteger, to width: Int) -> String {
        let digits = String(number)
        return String(repeating: " ", count: max(0, width - digits.count)) + digits
    }

    private static func padded(_ number: UInt32?, to width: Int) -> String {
        number.map { padded($0, to: width) } ?? String(repeating: " ", count: width)
    }
}
