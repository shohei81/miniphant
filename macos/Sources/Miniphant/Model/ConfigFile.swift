import AppKit
import CoreServices
import MphantFFI

/// The user's configuration file, shared with the Linux app: read at start
/// and whenever it changes.
@MainActor
final class ConfigFile {
    /// As the user would write it.
    var name: String { (url.path as NSString).abbreviatingWithTildeInPath }
    let url: URL

    /// Runs with the file's text, empty when there is none, also when one of
    /// the user's themes changed.
    var onChange: ((String) -> Void)?

    private var stream: FSEventStreamRef?
    private var text: String?
    /// The files of the user's own themes, as they were read last.
    private(set) var themes: [DeskThemeFile] = []

    init() {
        let environment = ProcessInfo.processInfo.environment
        let folder =
            environment["XDG_CONFIG_HOME"].flatMap {
                $0.hasPrefix("/") ? URL(fileURLWithPath: $0) : nil
            } ?? FileManager.default.homeDirectoryForCurrentUser.appending(path: ".config")
        url = folder.appending(path: "miniphant/config.toml")
    }

    /// Runs `onChange` after each change. An editor may replace the file, and it
    /// may be a link into a folder of dotfiles, so the folders are watched and
    /// not the file.
    func watch() {
        guard stream == nil else { return }
        let folders = Set([
            url.deletingLastPathComponent().path,
            url.resolvingSymlinksInPath().deletingLastPathComponent().path,
        ])
        var context = FSEventStreamContext(
            version: 0, info: Unmanaged.passUnretained(self).toOpaque(), retain: nil, release: nil,
            copyDescription: nil)
        stream = FSEventStreamCreate(
            nil,
            { _, info, _, _, _, _ in
                guard let info else { return }
                nonisolated(unsafe) let file = info
                MainActor.assumeIsolated {
                    Unmanaged<ConfigFile>.fromOpaque(file).takeUnretainedValue().changed()
                }
            }, &context, Array(folders) as CFArray,
            FSEventStreamEventId(kFSEventStreamEventIdSinceNow), 0.2,
            FSEventStreamCreateFlags(kFSEventStreamCreateFlagFileEvents))
        guard let stream else { return }
        FSEventStreamSetDispatchQueue(stream, .main)
        FSEventStreamStart(stream)
    }

    private func changed() {
        let known = (text, themes)
        let now = read()
        if now != known.0 || themes != known.1 { onChange?(now) }
    }

    /// What it says now, empty when there is none.
    func read() -> String {
        let now = (try? String(contentsOf: url, encoding: .utf8)) ?? ""
        text = now
        themes = deskThemeFiles(folder: folder.path)
        return now
    }

    /// Writes what the desk made of it: in the place a link leads to, whole or
    /// not at all.
    func write(_ text: String) throws {
        let place = url.resolvingSymlinksInPath()
        try FileManager.default.createDirectory(
            at: place.deletingLastPathComponent(), withIntermediateDirectories: true)
        try text.write(to: place, atomically: true, encoding: .utf8)
        self.text = text
    }

    /// Writes a theme of the user's own into its folder.
    func write(_ theme: DeskThemeFile) throws {
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        try theme.text.write(
            to: place(of: theme.name).resolvingSymlinksInPath(), atomically: true, encoding: .utf8)
    }

    /// It may be gone already.
    func remove(theme name: String) { try? FileManager.default.removeItem(at: place(of: name)) }

    private var folder: URL { url.deletingLastPathComponent().appending(path: "themes") }

    private func place(of theme: String) -> URL { folder.appending(path: "\(theme).toml") }

    /// Opens the file in the user's editor, written out with every setting
    /// as a comment when there was none yet.
    func open() throws {
        if !FileManager.default.fileExists(atPath: url.path) {
            try write(configTemplate())
        }
        let workspace = NSWorkspace.shared
        guard
            let editor = workspace.urlForApplication(toOpen: url)
                ?? workspace.urlForApplication(toOpen: .plainText)
        else {
            workspace.activateFileViewerSelecting([url])
            return
        }
        workspace.open(
            [url], withApplicationAt: editor, configuration: NSWorkspace.OpenConfiguration())
    }
}
