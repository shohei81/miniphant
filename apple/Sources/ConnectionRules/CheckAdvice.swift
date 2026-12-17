/// What a failed Check connection asks the user to look at: the hub's hints
/// in its order, and before them the phone's local-network permission when
/// that may be what kept the machine's address from answering. Never pairing
/// again, never trusting another certificate.
public enum CheckAdvice: Equatable, Sendable {
    /// The app may not reach the local network (iOS: Settings › Privacy &
    /// Security › Local Network).
    case localNetwork
    case revoked
    case otherHub
    case hubAwake
    case noRelay
    case relayReachable
    case hubOnRelay
    case notAdmitted
    case relayBusy

    /// The advice for a check that did not reach the machine at `address`:
    /// `hints`, the check's own, mapped one to one; first the local-network
    /// permission when the address did not answer (`directUnanswered`), may
    /// be on the local network, and the app is not known to be allowed
    /// there (`localNetworkAllowed`; iOS cannot say, so `nil`). A revoked
    /// device is told only that it was revoked.
    public static func advice(
        hints: [CheckAdvice], directUnanswered: Bool, localNetworkAllowed: Bool?,
        address: String
    ) -> [CheckAdvice] {
        if hints.contains(.revoked) { return [.revoked] }
        let local =
            directUnanswered && localNetworkAllowed != true && HubAddress.mayBeLocal(address)
        return (local ? [.localNetwork] : []) + hints.filter { $0 != .localNetwork }
    }
}
