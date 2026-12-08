import AppKit
import UserNotifications

/// Posts a user notification when a session starts waiting for the user and
/// reports back when one is clicked.
@MainActor
final class BlockedNotifier: NSObject {
    /// Runs when the user clicks a notification.
    var onOpen: ((SessionRef) -> Void)?
    /// Whether the session is the one already in front of the user, which
    /// makes a banner redundant.
    var isInFront: ((SessionRef) -> Bool)?

    /// `nil` when the process runs outside an app bundle (`swift run`), where
    /// the notification center is unavailable.
    private let center: UNUserNotificationCenter?

    override init() {
        center = Bundle.main.bundleIdentifier == nil ? nil : .current()
        super.init()
        center?.delegate = self
    }

    func requestAuthorization() {
        center?.requestAuthorization(options: [.alert, .sound]) { _, _ in }
    }

    func post(_ ref: SessionRef, title: String, subtitle: String, body: String) {
        guard let center else { return }
        let content = UNMutableNotificationContent()
        content.title = title
        content.subtitle = subtitle
        content.body = body
        content.sound = .default
        content.userInfo = [Key.machine: ref.machine.uuidString, Key.session: ref.session]
        // One notification per session: a repeat replaces the earlier one.
        center.add(
            UNNotificationRequest(identifier: Self.identifier(ref), content: content, trigger: nil))
    }

    /// Removes notifications for sessions that no longer wait for the user.
    func withdraw(_ refs: [SessionRef]) {
        guard let center, !refs.isEmpty else { return }
        center.removeDeliveredNotifications(withIdentifiers: refs.map(Self.identifier))
    }

    private enum Key {
        static let machine = "machine"
        static let session = "session"
    }

    private static func identifier(_ ref: SessionRef) -> String {
        "\(ref.machine.uuidString)/\(ref.session)"
    }

    private nonisolated static func ref(of notification: UNNotification) -> SessionRef? {
        let info = notification.request.content.userInfo
        guard let machine = (info[Key.machine] as? String).flatMap(UUID.init(uuidString:)),
            let session = info[Key.session] as? String
        else { return nil }
        return SessionRef(machine: machine, session: session)
    }
}

extension BlockedNotifier: UNUserNotificationCenterDelegate {
    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter,
        willPresent notification: UNNotification
    ) async -> UNNotificationPresentationOptions {
        guard let ref = Self.ref(of: notification) else { return [] }
        let redundant = await MainActor.run { NSApp.isActive && isInFront?(ref) == true }
        return redundant ? [] : [.banner, .sound]
    }

    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter,
        didReceive response: UNNotificationResponse
    ) async {
        guard let ref = Self.ref(of: response.notification) else { return }
        await MainActor.run { onOpen?(ref) }
    }
}
