import NotificationRules
import UIKit
import UserNotifications

/// Shows what `NotificationPlanner` decides as local notifications, and
/// reports back when one is tapped or answered.
///
/// Local only: they are posted by this process from what its hub
/// connections report, so they come while the app runs, in front or for the
/// short while iOS keeps it running behind another app. Notifications while
/// it is suspended need push through APNs: docs/relay.md, Push notifications.
@MainActor
final class Notifier: NSObject {
    enum Response: Equatable {
        /// Tapped: what it is about comes up.
        case open
        /// Allow or Deny on an approval.
        case decide(allow: Bool)
        /// One of the keys on a waiting session.
        case answer(key: String)
    }

    var onRespond: ((String, NotificationTarget?, Response) -> Void)?
    /// Whether the target is already on screen, which makes a banner redundant.
    var isInFront: ((NotificationTarget) -> Bool)?

    private let center = UNUserNotificationCenter.current()

    override init() {
        super.init()
        center.delegate = self
        center.setNotificationCategories([
            UNNotificationCategory(
                identifier: Category.decide,
                actions: [
                    // Allowing from the lock screen needs the phone unlocked.
                    UNNotificationAction(
                        identifier: Action.allow, title: "Allow",
                        options: .authenticationRequired),
                    UNNotificationAction(
                        identifier: Action.deny, title: "Deny", options: .destructive),
                ],
                intentIdentifiers: []),
            UNNotificationCategory(
                identifier: Category.answer,
                actions: NotificationPlanner.answerKeys.map {
                    UNNotificationAction(
                        identifier: Action.key + $0, title: $0, options: .authenticationRequired)
                },
                intentIdentifiers: []),
        ])
    }

    func requestAuthorization() async {
        _ = try? await center.requestAuthorization(options: [.alert, .sound, .badge])
    }

    func authorization() async -> UNAuthorizationStatus {
        await center.notificationSettings().authorizationStatus
    }

    func post(_ note: PlannedNotification) {
        let content = UNMutableNotificationContent()
        content.title = note.title
        content.subtitle = note.subtitle
        content.body = note.body
        content.sound = note.quiet ? nil : .default
        if note.quiet { content.interruptionLevel = .passive }
        content.userInfo = Self.userInfo(for: note.target)
        // Notifications of one machine stack together.
        if let machine = content.userInfo[Key.machine] as? String {
            content.threadIdentifier = machine
        }
        switch note.actions {
        case .decide: content.categoryIdentifier = Category.decide
        case .answer: content.categoryIdentifier = Category.answer
        case .none: break
        }
        center.add(UNNotificationRequest(identifier: note.id, content: content, trigger: nil))
    }

    func withdraw(_ ids: [String]) {
        guard !ids.isEmpty else { return }
        center.removeDeliveredNotifications(withIdentifiers: ids)
    }

    func setBadge(_ count: Int) {
        center.setBadgeCount(count)
    }

    private enum Category {
        static let decide = "approval"
        static let answer = "waiting"
    }

    private enum Action {
        static let allow = "allow"
        static let deny = "deny"
        /// Followed by the key.
        static let key = "key."
    }

    enum Key {
        static let machine = "machine"
        static let session = "session"
        static let bot = "bot"
        static let approval = "approval"
    }

    static func userInfo(for target: NotificationTarget?) -> [String: String] {
        switch target {
        case .session(let machine, let session):
            [Key.machine: machine.uuidString, Key.session: session]
        case .bot(let machine, let bot): [Key.machine: machine.uuidString, Key.bot: bot]
        case .approval(let machine, let id):
            [Key.machine: machine.uuidString, Key.approval: String(id)]
        case nil: [:]
        }
    }

    nonisolated static func target(of info: [AnyHashable: Any]) -> NotificationTarget? {
        guard let machine = (info[Key.machine] as? String).flatMap(UUID.init(uuidString:)) else {
            return nil
        }
        if let session = info[Key.session] as? String {
            return .session(machine: machine, session: session)
        }
        if let bot = info[Key.bot] as? String {
            return .bot(machine: machine, bot: bot)
        }
        if let id = (info[Key.approval] as? String).flatMap(UInt64.init) {
            return .approval(machine: machine, id: id)
        }
        return nil
    }

    private nonisolated static func response(to action: String) -> Response? {
        switch action {
        case UNNotificationDefaultActionIdentifier: .open
        case Action.allow: .decide(allow: true)
        case Action.deny: .decide(allow: false)
        case _ where action.hasPrefix(Action.key):
            .answer(key: String(action.dropFirst(Action.key.count)))
        default: nil
        }
    }
}

extension Notifier: UNUserNotificationCenterDelegate {
    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter,
        willPresent notification: UNNotification
    ) async -> UNNotificationPresentationOptions {
        let target = Self.target(of: notification.request.content.userInfo)
        let redundant = await MainActor.run {
            UIApplication.shared.applicationState == .active
                && target.map { isInFront?($0) == true } == true
        }
        return redundant ? [] : [.banner, .list, .sound]
    }

    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter,
        didReceive response: UNNotificationResponse
    ) async {
        let target = Self.target(of: response.notification.request.content.userInfo)
        let id = response.notification.request.identifier
        guard let answer = Self.response(to: response.actionIdentifier) else { return }
        await MainActor.run { onRespond?(id, target, answer) }
    }
}
