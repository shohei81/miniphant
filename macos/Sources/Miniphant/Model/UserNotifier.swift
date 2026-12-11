import AppKit
import UserNotifications

/// Posts user notifications (sessions that start waiting, approvals, bot
/// replies, notices) and reports back when one is clicked or answered.
@MainActor
final class UserNotifier: NSObject {
    /// What a click on a notification should bring up.
    enum Target: Hashable {
        case session(SessionRef)
        case bot(BotRef)
        case approval(ApprovalRef)
    }

    /// Runs when the user clicks a notification, with what it names to
    /// select (`nil` for nothing) and the identifier it was posted with.
    var onOpen: ((Target?, String) -> Void)?
    /// Runs when the user answers an approval from its notification, without
    /// the app coming forward.
    var onDecide: ((ApprovalRef, Bool) -> Void)?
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
        // Neither action opens the app: the decision is sent from the background.
        center?.setNotificationCategories([
            UNNotificationCategory(
                identifier: Category.approval,
                actions: [
                    UNNotificationAction(identifier: Action.allow, title: "Allow"),
                    UNNotificationAction(
                        identifier: Action.deny, title: "Deny", options: .destructive),
                ],
                intentIdentifiers: [])
        ])
    }

    func requestAuthorization() {
        center?.requestAuthorization(options: [.alert, .sound]) { _, _ in }
    }

    /// A later notification with the same `id` replaces the earlier one.
    /// `decidable` adds Allow and Deny to a notification about an approval.
    func post(
        id: String, title: String, subtitle: String, body: String, target: Target?,
        decidable: Bool = false
    ) {
        guard let center else { return }
        let content = UNMutableNotificationContent()
        content.title = title
        content.subtitle = subtitle
        content.body = body
        content.sound = .default
        content.userInfo = Self.userInfo(for: target)
        if decidable { content.categoryIdentifier = Category.approval }
        center.add(UNNotificationRequest(identifier: id, content: content, trigger: nil))
    }

    func withdraw(ids: [String]) {
        guard let center, !ids.isEmpty else { return }
        center.removeDeliveredNotifications(withIdentifiers: ids)
    }

    private enum Category {
        static let approval = "approval"
    }

    private enum Action {
        static let allow = "allow"
        static let deny = "deny"
    }

    private enum Key {
        static let machine = "machine"
        static let session = "session"
        static let bot = "bot"
        static let approval = "approval"
    }

    private static func userInfo(for target: Target?) -> [String: String] {
        switch target {
        case .session(let ref): [Key.machine: ref.machine.uuidString, Key.session: ref.session]
        case .bot(let ref): [Key.machine: ref.machine.uuidString, Key.bot: ref.bot]
        case .approval(let ref):
            [Key.machine: ref.machine.uuidString, Key.approval: String(ref.id)]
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
        if let id = (info[Key.approval] as? String).flatMap(UInt64.init) {
            return .approval(ApprovalRef(machine: machine, id: id))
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
        let action = response.actionIdentifier
        let id = response.notification.request.identifier
        await MainActor.run {
            if case .approval(let ref) = target, action == Action.allow || action == Action.deny {
                onDecide?(ref, action == Action.allow)
            } else {
                onOpen?(target, id)
            }
        }
    }
}
