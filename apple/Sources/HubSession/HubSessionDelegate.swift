import Foundation

/// What differs between the apps a `HubSession` serves: where a machine's
/// pairing link is kept, and how a refusal names this device.
@MainActor
public protocol HubSessionDelegate {
    /// Keeps `link` as the pairing link of the machine `id`, in place of the
    /// old one: the hub moved to the relay it names.
    func keep(_ link: String, for machine: UUID)
    /// Why a command cannot go out: no hub connection is left.
    var notPaired: String { get }
    /// Why Check connection cannot run: there is no pairing link.
    var noLink: String { get }
}

/// Where the bot's voice goes during a call. The hub delivers it on a thread
/// of its own, as it arrives.
public protocol CallSound: AnyObject, Sendable {
    func play(_ audio: Data)
    /// The bot was interrupted: what is still queued is not played.
    func flush()
}
