import Foundation
import Observation

/// What became of the connections since the app started, to look at when one
/// does not come about.
@MainActor
@Observable
final class ConnectionLog {
    struct Entry: Identifiable, Equatable {
        let id: Int
        let at: Date
        let machine: String
        let text: String
    }

    /// The oldest first.
    private(set) var entries: [Entry] = []
    @ObservationIgnored private var last: [UUID: String] = [:]
    @ObservationIgnored private var written = 0

    private static let kept = 500

    /// Writes down what a machine's connection is now, unless that was the
    /// last thing said of it.
    func note(_ text: String, of machine: UUID, named name: String, at: Date = .now) {
        guard last[machine] != text else { return }
        last[machine] = text
        written += 1
        entries.append(Entry(id: written, at: at, machine: name, text: text))
        if entries.count > Self.kept { entries.removeFirst(entries.count - Self.kept) }
    }

    func forget(_ machine: UUID) {
        last[machine] = nil
    }

    /// All of it, a line for each, for a report.
    var text: String {
        entries.map { "\($0.at.ISO8601Format()) \($0.machine): \($0.text)" }.joined(separator: "\n")
    }
}
