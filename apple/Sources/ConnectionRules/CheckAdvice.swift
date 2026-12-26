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
    /// The machine uses no relay: only a direct way leads to it.
    case noRelay
    /// This device may have no connection to the internet.
    case offline
    /// The user's own relay may be down or out of reach.
    case relayReachable
    /// The user's own relay does not take its token.
    case notAdmitted

    /// The advice for a check that did not reach the machine: `hints`, the
    /// check's own, mapped one to one; first the local-network permission when
    /// nothing but that network leads there now (`onlyDirect`) and the app is
    /// not known to be allowed there (`localNetworkAllowed`; the system cannot
    /// say, so `nil`).
    public static func advice(
        hints: [CheckAdvice], onlyDirect: Bool, localNetworkAllowed: Bool?
    ) -> [CheckAdvice] {
        (onlyDirect && localNetworkAllowed != true ? [.localNetwork] : []) + hints
    }

    /// The machine itself said why: there is nothing to look for.
    public var isFinal: Bool { self == .revoked || self == .outdated }
}
