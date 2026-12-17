import Foundation
import MphantFFI

extension HubError {
    /// The text to show; every case carries one.
    public var message: String {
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
    public var message: String {
        switch self {
        case .Connection(let message), .Refused(let message), .File(let message): message
        }
    }
}

extension Error {
    public var userMessage: String {
        (self as? HubError)?.message ?? (self as? ArchiveError)?.message ?? localizedDescription
    }
}
