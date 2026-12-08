import AppKit
import Network

/// Watches for the moments a dropped hub connection is likely to work again,
/// waking from sleep and the network coming back, so the client cores can
/// retry at once instead of sitting out their backoff.
@MainActor
final class ReconnectTriggers {
    private let reconnect: @MainActor () -> Void
    private let monitor = NWPathMonitor()
    /// `nil` until the monitor's first report, which is not a change.
    private var networkWasUp: Bool?

    init(reconnect: @escaping @MainActor () -> Void) {
        self.reconnect = reconnect
        _ = NSWorkspace.shared.notificationCenter.addObserver(
            forName: NSWorkspace.didWakeNotification, object: nil, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.reconnect() }
        }
        monitor.pathUpdateHandler = { [weak self] path in
            let up = path.status == .satisfied
            MainActor.assumeIsolated { self?.networkChanged(up: up) }
        }
        // On the main queue, so the handler above runs on the main actor.
        monitor.start(queue: .main)
    }

    private func networkChanged(up: Bool) {
        if up, networkWasUp == false { reconnect() }
        networkWasUp = up
    }
}
