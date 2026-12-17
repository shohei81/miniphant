import Foundation
import MphantFFI

/// The states a hub reports for a session.
enum SessionStatus: String {
    case working, blocked, idle, done, unknown

    /// What a row says about a session in this state; nothing when it is
    /// idle, which is the state not worth a mark.
    var mark: Mark {
        switch self {
        case .working: .working
        case .blocked: .attention
        case .done: .unseen
        case .idle, .unknown: .none
        }
    }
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

    /// A header's details: the agent, where it works (the repository and
    /// branch as the hub reads them, else the folder with the home directory
    /// shortened as a shell would) and the machine.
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
struct BotRef: Hashable, Codable, Identifiable {
    let machine: UUID
    let bot: String

    var id: BotRef { self }
}

/// Something waiting for the user's decision on one of the paired machines.
struct ApprovalRef: Hashable {
    let machine: UUID
    let id: UInt64
}

/// What the pane beside the sidebar shows.
enum SidebarSelection: Hashable {
    case inbox
    case session(SessionRef)
    case bot(BotRef)
}

/// Something that waits for the user, as the inbox lists it.
enum InboxItem: Hashable {
    case approval(ApprovalRef)
    case session(SessionRef)
}

enum SidebarTab: String, CaseIterable {
    case sessions, bots, inbox

    var title: String { rawValue.capitalized }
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

extension ArchiveError {
    /// The text to show; every case carries one.
    var message: String {
        switch self {
        case .Connection(let message), .Refused(let message), .File(let message): message
        }
    }
}

extension Error {
    var userMessage: String {
        (self as? HubError)?.message ?? (self as? ArchiveError)?.message ?? localizedDescription
    }
}
