import AppKit

/// The hub and the command line as the app puts them where launchd runs them,
/// with the version of the app they are from written beside them.
struct HubPrograms {
    /// Where the app carries them, and where they go.
    let source: URL
    let bin: URL
    /// The app's own version.
    let version: String

    private var note: URL { bin.appending(path: "version") }

    /// The version of the programs that are there; nil when there are none, or
    /// when nothing beside them says it in a way that can be compared.
    static func version(in bin: URL) -> String? {
        guard FileManager.default.fileExists(atPath: bin.appending(path: "mphd").path),
            let said = try? String(contentsOf: bin.appending(path: "version"), encoding: .utf8)
        else { return nil }
        let version = said.trimmingCharacters(in: .whitespacesAndNewlines)
        return NewerMiniphant.isVersion(version) ? version : nil
    }

    /// Puts the app's programs there, if they are not the same already.
    /// Returns whether anything changed.
    func install() throws -> Bool {
        let files = FileManager.default
        try files.createDirectory(at: bin, withIntermediateDirectories: true)
        // First: should this be cut short, an older app still leaves them alone.
        let said = Data("\(version)\n".utf8)
        if files.contents(atPath: note.path) != said { try said.write(to: note, options: .atomic) }
        var changed = false
        for name in HubInstall.programs {
            let source = source.appending(path: name)
            let destination = bin.appending(path: name)
            if files.contentsEqual(atPath: source.path, andPath: destination.path) { continue }
            // Beside it first and then renamed over it: a hub that is
            // running keeps the file it was started from.
            let fresh = bin.appending(path: ".\(name).new")
            try? files.removeItem(at: fresh)
            try files.copyItem(at: source, to: fresh)
            guard rename(fresh.path, destination.path) == 0 else {
                throw CocoaError(
                    .fileWriteUnknown, userInfo: [NSFilePathErrorKey: destination.path])
            }
            changed = true
        }
        return changed
    }
}

/// A newer Miniphant than this one on this Mac, whose hub this one leaves as it is.
struct NewerMiniphant: Identifiable, Equatable {
    struct Copy: Equatable {
        let version: String
        let url: URL
    }

    let version: String
    /// Where the app of that version is; nil when only its hub is there.
    let app: URL?

    var id: String { version }

    /// `programs`: the version of the hub's programs, when it is known.
    /// `copies`: the apps of this name on the Mac.
    static func than(
        _ version: String, programs: String?, copies: [Copy]
    ) -> NewerMiniphant? {
        func isNewer(_ other: String) -> Bool { Updates.isNewer(other, than: version) }
        let programs = programs.flatMap { isVersion($0) && isNewer($0) ? $0 : nil }
        let copy =
            copies
            .filter { isVersion($0.version) && isNewer($0.version) }
            .max { Updates.isNewer($1.version, than: $0.version) }
        // An app older than the hub would only ask the same again.
        if let programs, copy.map({ Updates.isNewer(programs, than: $0.version) }) ?? true {
            return NewerMiniphant(version: programs, app: nil)
        }
        return copy.map { NewerMiniphant(version: $0.version, app: $0.url) }
    }

    /// Whether this is a version as releases have them, with or without a suffix.
    static func isVersion(_ text: String) -> Bool {
        text.wholeMatch(of: /[0-9]+(\.[0-9]+)+(-.+)?/) != nil
    }

    /// The copies of the app with this identifier that one could open: none in
    /// the Trash, and none on a disk image, which is there to be copied from.
    static func copies(of appID: String) -> [Copy] {
        NSWorkspace.shared.urlsForApplications(withBundleIdentifier: appID).compactMap { url in
            let isReadOnly =
                (try? url.resourceValues(forKeys: [.volumeIsReadOnlyKey]))?.volumeIsReadOnly
            guard isReadOnly != true, !url.pathComponents.contains(where: trash.contains),
                // Not by `Bundle`, which keeps what it read of one that was replaced.
                let about = NSDictionary(contentsOf: url.appending(path: "Contents/Info.plist")),
                let version = about["CFBundleShortVersionString"] as? String
            else { return nil }
            return Copy(version: version, url: url)
        }
    }

    private static let trash: Set = [".Trash", ".Trashes"]
}
