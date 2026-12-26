import Foundation

/// What differs between the apps a `HubSession` serves: where a machine's
/// login is kept, and how a refusal names this device.
@MainActor
public protocol HubSessionDelegate {
    /// Keeps `login` as the login of the machine `id`, in place of the old
    /// one: the machine is to be found in another way from now on.
    func keep(_ login: String, for machine: UUID)
    /// Why a command cannot go out: no hub connection is left.
    var notPaired: String { get }
    /// Why Check connection cannot run: there is no login.
    var noLogin: String { get }
}
