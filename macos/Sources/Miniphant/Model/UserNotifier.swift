import AppKit
import NotificationRules
import UserNotifications
import os

/// Shows what `NotificationPlanner` decides, and reports back when a
/// notification is clicked or answered.
@MainActor
final class UserNotifier: NSObject {
    /// What the user did with a notification.
    enum Response: Equatable {
        /// Clicked it: what it is about comes up.
        case open
        /// Allow or Deny on an approval.
        case decide(allow: Bool)
        /// One of the keys on a waiting session.
        case answer(key: String)
    }

    /// Runs with the notification's id, what it is about, and what the
    /// user did with it.
    var onRespond: ((String, NotificationTarget?, Response) -> Void)?
    /// Whether the target is already in front of the user, which makes a
    /// banner redundant.
    var isInFront: ((NotificationTarget) -> Bool)?

    /// `nil` when the process runs outside an app bundle (`swift run`), where
    /// the notification center is unavailable.
    private let center: UNUserNotificationCenter?
    /// What is posted and withdrawn, for `log stream` with the app's
    /// subsystem; what notifications say is private there.
    private let log = Logger(
        subsystem: Bundle.main.bundleIdentifier ?? "Miniphant", category: "notifications")

    override init() {
        center = Bundle.main.bundleIdentifier == nil ? nil : .current()
        super.init()
        center?.delegate = self
        // No action opens the app: the answer is sent from the background.
        center?.setNotificationCategories([
            UNNotificationCategory(
                identifier: Category.decide,
                actions: [
                    UNNotificationAction(identifier: Action.allow, title: "Allow"),
                    UNNotificationAction(
                        identifier: Action.deny, title: "Deny", options: .destructive),
                ],
                intentIdentifiers: []),
            UNNotificationCategory(
                identifier: Category.answer,
                actions: NotificationPlanner.answerKeys.map {
                    UNNotificationAction(identifier: Action.key + $0, title: $0)
                },
                intentIdentifiers: []),
        ])
    }

    /// Asks the user, the first time, to let the app notify them.
    func requestAuthorization() async {
        guard let center else { return }
        do {
            let granted = try await center.requestAuthorization(options: [.alert, .sound])
            log.info("authorization granted=\(granted, privacy: .public)")
        } catch {
            log.info("authorization failed: \(error.localizedDescription, privacy: .public)")
        }
    }

    /// Whether the user let the app notify them; `nil` outside a bundle.
    func authorization() async -> UNAuthorizationStatus? {
        await center?.notificationSettings().authorizationStatus
    }

    /// Replaces any earlier notification with its id.
    func post(_ note: PlannedNotification) {
        log.info(
            "post \(note.id, privacy: .public) kind=\(note.kind.rawValue, privacy: .public) actions=\(String(describing: note.actions), privacy: .public) quiet=\(note.quiet, privacy: .public) title=\(note.title, privacy: .private) subtitle=\(note.subtitle, privacy: .private) body=\(note.body, privacy: .private)"
        )
        guard let center else { return }
        let content = UNMutableNotificationContent()
        content.title = note.title
        content.subtitle = note.subtitle
        content.body = note.body
        content.sound = note.quiet ? nil : .default
        // Posted again with more in it: no new banner over the old.
        if note.quiet { content.interruptionLevel = .passive }
        content.userInfo = Self.userInfo(for: note.target)
        switch note.actions {
        case .decide: content.categoryIdentifier = Category.decide
        case .answer: content.categoryIdentifier = Category.answer
        case .none: break
        }
        let id = note.id
        center.add(UNNotificationRequest(identifier: id, content: content, trigger: nil)) {
            [log] error in
            guard let error else { return }
            log.info(
                "not shown \(id, privacy: .public): \(error.localizedDescription, privacy: .public)"
            )
        }
    }

    func withdraw(_ ids: [String]) {
        guard !ids.isEmpty else { return }
        log.info("withdraw \(ids.joined(separator: " "), privacy: .public)")
        center?.removeDeliveredNotifications(withIdentifiers: ids)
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

    private enum Key {
        static let machine = "machine"
        static let session = "session"
        static let bot = "bot"
        static let approval = "approval"
    }

    private static func userInfo(for target: NotificationTarget?) -> [String: String] {
        switch target {
        case .session(let machine, let session):
            [Key.machine: machine.uuidString, Key.session: session]
        case .bot(let machine, let bot): [Key.machine: machine.uuidString, Key.bot: bot]
        case .approval(let machine, let id):
            [Key.machine: machine.uuidString, Key.approval: String(id)]
        case nil: [:]
        }
    }

    private nonisolated static func target(of notification: UNNotification) -> NotificationTarget? {
        let info = notification.request.content.userInfo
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
        let id = response.notification.request.identifier
        guard let answer = Self.response(to: response.actionIdentifier) else { return }
        await MainActor.run {
            log.info(
                "response \(id, privacy: .public) \(String(describing: answer), privacy: .public)")
            onRespond?(id, target, answer)
        }
    }
}
