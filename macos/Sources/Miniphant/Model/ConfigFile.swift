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

    /// Runs with the file's text, empty when there is none.
    var onChange: ((String) -> Void)?

    private var stream: FSEventStreamRef?
    private var text: String?

    init() {
        let environment = ProcessInfo.processInfo.environment
        let folder =
            environment["XDG_CONFIG_HOME"].flatMap {
                $0.hasPrefix("/") ? URL(fileURLWithPath: $0) : nil
            } ?? FileManager.default.homeDirectoryForCurrentUser.appending(path: ".config")
        url = folder.appending(path: "miniphant/config.toml")
    }

    /// Reads the file, and again after each change. An editor may replace
    /// it, and it may be a link into a folder of dotfiles, so the folders
    /// are watched and not the file.
    func start() {
        read()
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
                    Unmanaged<ConfigFile>.fromOpaque(file).takeUnretainedValue().read()
                }
            }, &context, Array(folders) as CFArray,
            FSEventStreamEventId(kFSEventStreamEventIdSinceNow), 0.2,
            FSEventStreamCreateFlags(kFSEventStreamCreateFlagFileEvents))
        guard let stream else { return }
        FSEventStreamSetDispatchQueue(stream, .main)
        FSEventStreamStart(stream)
    }

    private func read() {
        let now = (try? String(contentsOf: url, encoding: .utf8)) ?? ""
        guard now != text else { return }
        text = now
        onChange?(now)
    }

    /// Opens the file in the user's editor, written out with every setting
    /// as a comment when there was none yet.
    func open() throws {
        if !FileManager.default.fileExists(atPath: url.path) {
            try FileManager.default.createDirectory(
                at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
            try configTemplate().write(to: url, atomically: true, encoding: .utf8)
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
