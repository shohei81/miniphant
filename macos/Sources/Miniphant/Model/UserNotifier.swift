import AppKit
import UserNotifications

/// Posts user notifications for sessions that start waiting and for notices
/// from bots, and reports back when one is clicked.
@MainActor
final class UserNotifier: NSObject {
    /// What a click on a notification should bring up.
    enum Target: Hashable {
        case session(SessionRef)
        case bot(BotRef)
    }

    /// Runs when the user clicks a notification; `nil` when it names nothing
    /// to select.
    var onOpen: ((Target?) -> Void)?
    /// Whether the target is already in front of the user, which makes a
    /// banner redundant.
    var isInFront: ((Target) -> Bool)?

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

    /// A later notification with the same `id` replaces the earlier one.
    func post(id: String, title: String, subtitle: String, body: String, target: Target?) {
        guard let center else { return }
        let content = UNMutableNotificationContent()
        content.title = title
        content.subtitle = subtitle
        content.body = body
        content.sound = .default
        content.userInfo = Self.userInfo(for: target)
        center.add(UNNotificationRequest(identifier: id, content: content, trigger: nil))
    }

    func withdraw(ids: [String]) {
        guard let center, !ids.isEmpty else { return }
        center.removeDeliveredNotifications(withIdentifiers: ids)
    }

    private enum Key {
        static let machine = "machine"
        static let session = "session"
        static let bot = "bot"
    }

    private static func userInfo(for target: Target?) -> [String: String] {
        switch target {
        case .session(let ref): [Key.machine: ref.machine.uuidString, Key.session: ref.session]
        case .bot(let ref): [Key.machine: ref.machine.uuidString, Key.bot: ref.bot]
        case nil: [:]
        }
    }

    private nonisolated static func target(of notification: UNNotification) -> Target? {
        let info = notification.request.content.userInfo
        guard let machine = (info[Key.machine] as? String).flatMap(UUID.init(uuidString:)) else {
            return nil
        }
        if let session = info[Key.session] as? String {
            return .session(SessionRef(machine: machine, session: session))
        }
        if let bot = info[Key.bot] as? String {
            return .bot(BotRef(machine: machine, bot: bot))
        }
        return nil
    }
}

extension UserNotifier: UNUserNotificationCenterDelegate {
    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter,
        willPresent notification: UNNotification
    ) async -> UNNotificationPresentationOptions {
        let target = Self.target(of: notification)
        let redundant = await MainActor.run {
            NSApp.isActive && target.map { isInFront?($0) == true } == true
        }
        return redundant ? [] : [.banner, .sound]
    }

    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter,
        didReceive response: UNNotificationResponse
    ) async {
        let target = Self.target(of: response.notification)
        await MainActor.run { onOpen?(target) }
    }
}
