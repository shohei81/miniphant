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

enum SidebarSelection: Hashable, Codable {
    case inbox
    case session(SessionRef)
}

extension HubError {
    /// What to tell the user; mirrors the wording of the Rust client core.
    var userMessage: String {
        switch self {
        case .Unreachable(let message): "Cannot reach the hub: \(message)"
        case .Untrusted(let message): "The hub's certificate does not match: \(message)"
        case .Rejected: "The hub rejected this device."
        case .Closed(let message): "Not connected: \(message)"
        case .Protocol(let message): "Unexpected data from the hub: \(message)"
        case .InvalidLink: "Not a Miniphant pairing link."
        case .Refused(let message): message
        }
    }
}

extension Error {
    var userMessage: String {
        (self as? HubError)?.userMessage ?? localizedDescription
    }
}
