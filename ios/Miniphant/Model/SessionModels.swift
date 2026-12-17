import Foundation
import MphantFFI

/// The states a hub reports for a session.
enum SessionStatus: String {
    case working, blocked, idle, done, unknown
}

extension Session {
    var state: SessionStatus {
        SessionStatus(rawValue: status) ?? .unknown
    }

    /// The terminal title, or the best stand-in when the agent has not set one.
    var displayTitle: String {
        if let title, !title.isEmpty { return title }
        if let cwd, !cwd.isEmpty { return (cwd as NSString).lastPathComponent }
        return paneId
    }

    /// What a row calls the session: its workspace.
    var name: String {
        workspace.isEmpty ? displayTitle : workspace
    }

    /// The header's second line: the agent, where it works (the repository
    /// and branch, else the folder with the home directory shortened as a
    /// shell would) and the machine.
    func headerDetail(machine: String) -> String {
        let place: String? =
            if let repo { repo + (branch.map { " on \($0)" } ?? "") } else {
                cwd.flatMap {
                    $0.isEmpty ? nil : $0.replacing(/^\/(Users|home)\/[^\/]+/, with: "~")
                }
            }
        return ([agent] + (place.map { [$0] } ?? []) + [machine]).joined(separator: " · ")
    }
}

/// A session on one of the paired machines.
struct SessionRef: Hashable, Codable {
    let machine: UUID
    let session: String
}

/// A bot on one of the paired machines, by its name there.
struct BotRef: Hashable, Codable {
    let machine: UUID
    let bot: String
}

/// A screen pushed onto a tab's stack.
enum Screen: Hashable {
    case session(SessionRef)
    /// The session's right pane, a screen of its own on a phone.
    case pane(SessionRef)
    case bot(BotRef)
}

extension HubError {
    /// The text to show; every case carries one.
    var message: String {
        switch self {
        case .Unreachable(let message), .Untrusted(let message), .Rejected(let message),
            .Closed(let message), .Protocol(let message), .InvalidLink(let message),
            .Refused(let message):
            message
        }
    }
}

extension Error {
    var userMessage: String {
        (self as? HubError)?.message ?? localizedDescription
    }
}
