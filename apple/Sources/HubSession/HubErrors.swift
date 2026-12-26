import Foundation
import MphantFFI

extension HubError {
    /// The text to show; every case carries one.
    public var message: String {
        switch self {
        case .Unreachable(let message), .Untrusted(let message), .Rejected(let message),
            .Outdated(let message), .Closed(let message), .Protocol(let message),
            .InvalidLogin(let message), .Refused(let message):
            message
        }
    }
}

extension Error {
    public var userMessage: String {
        (self as? HubError)?.message ?? localizedDescription
    }
}
