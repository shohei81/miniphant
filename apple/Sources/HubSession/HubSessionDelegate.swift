import Foundation
import MphantFFI

/// What differs between the apps a `HubSession` serves: where a machine's
/// login is kept, who else hears of its hub, and how a refusal names this
/// device.
@MainActor
public protocol HubSessionDelegate {
    /// Keeps `login` as the login of the machine `id`, in place of the old
    /// one: the machine is found elsewhere from now on.
    func keep(_ login: String, for machine: UUID)
    /// Runs with every hub connection made for a machine, before anything is
    /// heard of it: for `Circle.attach`.
    func dialled(_ hub: Hub)
    /// Why a command cannot go out: no hub connection is left.
    var notPaired: String { get }
    /// Why Check connection cannot run: there is no login.
    var noLogin: String { get }
}
