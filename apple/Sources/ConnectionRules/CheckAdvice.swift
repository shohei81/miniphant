/// What a failed Check connection asks the user to look at: the hints of the
/// check in its order, and before them the permission to use the local
/// network when that may be what is in the way. Never trusting another
/// certificate.
public enum CheckAdvice: Equatable, Sendable {
    /// The app may not reach the local network (iOS: Settings › Privacy &
    /// Security › Local Network; the Mac has the same page).
    case localNetwork
    case revoked
    /// Miniphant on the machine is too old for this app: update it there.
    case outdated
    case otherHub
    case hubAwake
    /// The machine is on Tailscale: away from its network, Tailscale has to be
    /// on there and here.
    case tailscaleOn
    /// The machine is not on Tailscale: only its own network leads to it.
    case sameNetwork

    /// The advice for a check that did not reach the machine: `hints`, the
    /// check's own, mapped one to one; first the local-network permission when
    /// the machine is silent on whatever network it is (`tailscaleOn` or
    /// `sameNetwork` is among them) and the app is not known to be allowed on
    /// the local one (`localNetworkAllowed`; the system cannot say, so `nil`).
    public static func advice(hints: [CheckAdvice], localNetworkAllowed: Bool?) -> [CheckAdvice] {
        let overNetwork = hints.contains(.tailscaleOn) || hints.contains(.sameNetwork)
        return (overNetwork && localNetworkAllowed != true ? [.localNetwork] : []) + hints
    }

    /// The machine itself said why: there is nothing to look for.
    public var isFinal: Bool { self == .revoked || self == .outdated }
}
