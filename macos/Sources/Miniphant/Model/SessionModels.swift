import Foundation
import MphantFFI
import SwiftUI

/// The states a hub reports for a session.
enum SessionStatus: String {
    case working, blocked, idle, done, unknown

    var label: String {
        switch self {
        case .working: "Working"
        case .blocked: "Waiting for you"
        case .idle: "Idle"
        case .done: "Done"
        case .unknown: "Unknown"
        }
    }

    var color: Color {
        switch self {
        case .working: .blue
        case .blocked: .orange
        case .idle: .secondary
        case .done: .green
        case .unknown: .secondary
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

/// Something waiting for the user's decision on one of the paired machines.
struct ApprovalRef: Hashable {
    let machine: UUID
    let id: UInt64
}

enum SidebarSelection: Hashable, Codable {
    case inbox
    case session(SessionRef)
    case bot(BotRef)
}

enum SidebarTab: String {
    case sessions, bots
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
