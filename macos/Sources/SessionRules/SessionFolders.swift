import Foundation

/// The folders New session offers on a machine: those sessions were last
/// opened in from this Mac, most recent first, then the folders its live
/// sessions work in, each once and at most `limit` in all.
public func sessionFolders(recent: [String], working: [String?], limit: Int = 8) -> [String] {
    var seen = Set<String>()
    var folders: [String] = []
    for folder in recent + working.compactMap({ $0 }) {
        let folder = trimmedFolder(folder)
        guard !folder.isEmpty, folders.count < limit, seen.insert(folder).inserted else {
            continue
        }
        folders.append(folder)
    }
    return folders
}

/// `recent` with `folder` put first, as kept after a session opens in it.
public func rememberingFolder(_ folder: String, in recent: [String], limit: Int = 8) -> [String] {
    let folder = trimmedFolder(folder)
    return Array(([folder] + recent.filter { $0 != folder }).prefix(limit))
}

/// The same folder however it was written: no trailing slash but on `/`.
func trimmedFolder(_ folder: String) -> String {
    var folder = folder.trimmingCharacters(in: .whitespaces)
    while folder.count > 1, folder.hasSuffix("/") { folder.removeLast() }
    return folder
}

/// The harnesses New session starts, in herdr's names; `nil` is a plain
/// shell.
public let sessionHarnesses: [String?] = ["claude", "codex", "opencode", "omp", "grok", nil]
