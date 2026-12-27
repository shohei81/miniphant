import Foundation
import Observation

/// The machines that are not reached because the system keeps the app from
/// the local network.
@MainActor
@Observable
public final class KeptBack {
    private var access: [UUID: LocalNetworkAccess] = [:]
    @ObservationIgnored private var looks: [UUID: Task<Void, Never>] = [:]
    @ObservationIgnored private let permission: LocalNetworkPermission

    public init(_ permission: LocalNetworkPermission) { self.permission = permission }

    /// `asked` or `denied`, or `nil` when the system is not why.
    public subscript(machine: UUID) -> LocalNetworkAccess? { access[machine] }

    /// An attempt at a machine failed: asks the system about the way to its
    /// `places`, and has it tried `again` as soon as that is free once more.
    public func missed(
        _ machine: UUID, at places: @escaping @MainActor () async -> [String],
        again: @escaping @MainActor () -> Void
    ) {
        guard looks[machine] == nil else { return }
        looks[machine] = Task { [weak self, permission] in
            for await access in permission.access(await places()) {
                guard let self, !Task.isCancelled else { return }
                if access != .free {
                    self.access[machine] = access
                } else if self.access.removeValue(forKey: machine) != nil {
                    again()
                }
            }
            if !Task.isCancelled { self?.looks[machine] = nil }
        }
    }

    /// It was reached, or is not tried any more.
    public func forget(_ machine: UUID) {
        looks.removeValue(forKey: machine)?.cancel()
        // Observers hear of every change, also of one that is none.
        if access[machine] != nil { access[machine] = nil }
    }
}
