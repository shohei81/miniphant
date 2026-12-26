import MphantFFI

/// What of an agent's real terminal a conversation shows beside its messages.
enum AgentView {
    /// The agent's own dialog.
    enum Dialog: Equatable {
        /// These rows of the screen, counted from its top.
        case rows(ClosedRange<Int>)
        /// The whole screen.
        case whole

        var rows: ClosedRange<Int>? {
            if case .rows(let rows) = self { rows } else { nil }
        }
    }

    /// What the agent opened in place of its text field, if anything.
    /// `lost`: for a moment already its field is nowhere to be seen although
    /// it does not work, as under a settings screen.
    static func dialog(_ state: TerminalState?, lost: Bool) -> Dialog? {
        guard let state else { return nil }
        guard let input = state.input else { return lost ? .whole : nil }
        guard input.dialog, input.top <= input.bottom else { return nil }
        // Nearly all of it is all of it.
        return input.bottom - input.top + 3 >= state.rows
            ? .whole : .rows(Int(input.top)...Int(input.bottom))
    }

    /// The most rows of the live card.
    static let liveRows = 10

    /// What the agent has written since the last prompt, as far as the live
    /// card shows it: the end, where it goes on. `nil` while there is nothing.
    static func live(_ agent: AgentField?) -> ClosedRange<Int>? {
        guard let writing = agent?.writing, writing.top <= writing.bottom else { return nil }
        let bottom = Int(writing.bottom)
        return max(Int(writing.top), bottom - liveRows + 1)...bottom
    }

    /// Whether `text` is a command still being written, so that the agent's
    /// are offered.
    static func isCommand(_ text: String) -> Bool {
        text.hasPrefix("/") && !text.contains(where: \.isWhitespace)
    }

    /// The commands that match what is written of one, the best first: those
    /// that begin with it, have a word that does, contain it, or have its
    /// letters in order. Equal ones stay in the agent's order.
    static func offers(_ written: String, among commands: [AgentCommand]) -> [AgentCommand] {
        let letters = written.dropFirst().lowercased()
        guard !letters.isEmpty else { return commands }
        return commands.enumerated()
            .compactMap { index, command in
                rank(letters, command.name.drop { $0 == "/" }.lowercased()).map { (index, $0, command) }
            }
            .sorted { ($0.1, $0.0) < ($1.1, $1.0) }
            .map(\.2)
    }

    /// Which letters of `name` those written of it are, by their place: in one
    /// piece where they stand so, else one after the other.
    static func matched(_ written: String, in name: String) -> Set<Int> {
        let (letters, name) = (Array(written.lowercased()), Array(name.lowercased()))
        guard !letters.isEmpty, letters.count <= name.count else { return [] }
        // The `/` both begin with, then the rest wherever it is.
        let rest = letters.dropFirst()
        for start in 1..<max(name.count - rest.count + 1, 2)
        where !rest.isEmpty && start + rest.count <= name.count
            && Array(rest) == Array(name[start..<start + rest.count])
        {
            return Set([0] + (start..<start + rest.count))
        }
        var (found, from) = ([0], 1)
        for letter in rest {
            guard let at = name[from...].firstIndex(of: letter) else { return [] }
            found.append(at)
            from = at + 1
        }
        return Set(found)
    }

    private static func rank(_ letters: String, _ name: String) -> Int? {
        if name.hasPrefix(letters) { return 0 }
        if name.split(whereSeparator: { "-_:. ".contains($0) }).contains(where: { $0.hasPrefix(letters) }) {
            return 1
        }
        if name.contains(letters) { return 2 }
        var rest = name[...]
        for letter in letters {
            guard let found = rest.firstIndex(of: letter) else { return nil }
            rest = rest[rest.index(after: found)...]
        }
        return 3
    }
}
