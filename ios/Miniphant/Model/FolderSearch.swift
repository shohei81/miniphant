import Foundation
import MphantFFI

/// Which of the folders a machine proposes match what was typed.
enum FolderSearch {
    /// The folders whose path has the letters of `query` in order, the best
    /// first; all of them, in the order given, for an empty query.
    static func matches(_ query: String, in folders: [String]) -> [String] {
        let letters = Array(query.lowercased().filter { !$0.isWhitespace })
        guard !letters.isEmpty else { return folders }
        return folders.enumerated()
            .compactMap { index, path in
                score(letters, Array(path.lowercased())).map { (index, path, $0) }
            }
            // Equal ones stay in the machine's order: the latest first.
            .sorted { $0.2 != $1.2 ? $0.2 > $1.2 : $0.0 < $1.0 }
            .map(\.1)
    }

    /// What to list for `query`: those of the `known` folders whose name has its
    /// last word as it is written, then what the machine `found`, then the known
    /// ones that only have its letters somewhere.
    static func listed(_ query: String, known: [KnownFolder], found: [KnownFolder])
        -> [KnownFolder]
    {
        let byPath = Dictionary(known.map { ($0.path, $0) }, uniquingKeysWith: { a, _ in a })
        let matches = matches(query, in: known.map(\.path))
        let word = query.split(whereSeparator: \.isWhitespace).last.map(String.init) ?? ""
        let named = matches.filter { name(of: $0).localizedCaseInsensitiveContains(word) }
        let far = matches.filter { !named.contains($0) }
        return named.compactMap { byPath[$0] } + found.filter { byPath[$0.path] == nil }
            + far.compactMap { byPath[$0] }
    }

    /// Whether `text` is a path to go to rather than words to look for.
    static func isPath(_ text: String) -> Bool {
        text.hasPrefix("/") || text == "~" || text.hasPrefix("~/")
    }

    /// `path` with the machine's home folder in the place of `~`, as the hub
    /// names folders.
    static func absolute(_ path: String, home: String) -> String {
        path == "~" || path.hasPrefix("~/") ? home + path.dropFirst() : path
    }

    /// The folder above, or `nil` at the top.
    static func parent(of path: String) -> String? {
        let parent = (path as NSString).deletingLastPathComponent
        return parent.isEmpty || parent == path ? nil : parent
    }

    static func child(_ name: String, of path: String) -> String {
        path.hasSuffix("/") ? path + name : "\(path)/\(name)"
    }

    static func name(of path: String) -> String {
        path == "/" || path == "~" ? path : (path as NSString).lastPathComponent
    }

    /// Letters next to each other, at the start of a word and in the last
    /// folder count for more. The search runs from the end, where the name
    /// people remember is.
    private static func score(_ letters: [Character], _ path: [Character]) -> Int? {
        let name = (path.lastIndex(of: "/") ?? -1) + 1
        var score = 0
        var at = path.count
        var last: Int?
        for letter in letters.reversed() {
            guard let found = path[..<at].lastIndex(of: letter) else { return nil }
            score += 1
            if found >= name { score += 4 }
            if let last, last == found + 1 { score += 6 }
            if found == 0 || "/-_. ".contains(path[found - 1]) { score += 3 }
            last = found
            at = found
        }
        return score
    }
}
