import MphantFFI
import NotificationRules
import UIKit
import UserNotifications

/// Shows what `NotificationPlanner` decides as local notifications, and
/// reports back when one is tapped or answered.
///
/// Local only: they are posted by this process from what its hub
/// connections report, so they come while the app runs, in front or for the
/// short while iOS keeps it running behind another app. There is no push for
/// when it is suspended: docs/design.md, Notifications.
@MainActor
final class Notifier: NSObject {
    /// One notification, replacing any earlier one with its `id`.
    struct Note {
        var id: String
        var title: String
        var subtitle = ""
        var body: String
        var target: NotificationTarget?
        /// Without a sound: it was shown before.
        var quiet = false
        /// What it can be answered to, with the agent's own answers.
        var question: Question?
        /// It has not all of what is asked, and offers to show that.
        var offersAll = false
    }

    enum Response: Equatable {
        /// Tapped: what it is about comes up.
        case open
        /// All of what is asked comes up.
        case showAll
        /// One of the answers on a waiting session, by its place among the
        /// question's, with the user's own words where it takes some.
        case answer(index: Int, words: String?)
    }

    /// iOS lets the app run until it returns.
    var onRespond: ((String, NotificationTarget?, Response) async -> Void)?
    /// Whether the target is already on screen, which makes a banner redundant.
    var isInFront: ((NotificationTarget) -> Bool)?

    private let center = UNUserNotificationCenter.current()
    /// The answers of each notification that shows: iOS knows actions by
    /// category, so that every question has one of its own.
    private var categories: [String: UNNotificationCategory] = [:]

    override init() {
        super.init()
        center.delegate = self
    }

    func requestAuthorization() async {
        _ = try? await center.requestAuthorization(options: [.alert, .sound, .badge])
    }

    func authorization() async -> UNAuthorizationStatus {
        await center.notificationSettings().authorizationStatus
    }

    func post(_ note: Note) {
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
        if let question = note.question, !question.choices.isEmpty {
            categories[note.id] = Self.category(note.id, question)
            content.categoryIdentifier = note.id
            center.setNotificationCategories(Set(categories.values))
        } else if note.offersAll {
            categories[Action.showAll] = Self.showAll
            content.categoryIdentifier = Action.showAll
            center.setNotificationCategories(Set(categories.values))
        }
        center.add(UNNotificationRequest(identifier: note.id, content: content, trigger: nil))
    }

    func withdraw(_ ids: [String]) {
        guard !ids.isEmpty else { return }
        center.removeDeliveredNotifications(withIdentifiers: ids)
        ids.forEach { categories[$0] = nil }
    }

    func setBadge(_ count: Int) {
        center.setBadgeCount(count)
    }

    /// The question's answers as buttons, in the order the card has them;
    /// iOS shows four at most.
    static func category(_ id: String, _ question: Question) -> UNNotificationCategory {
        let ordered = question.kind == .approval ? question.buttons : question.choices
        let actions = ordered.prefix(4).compactMap { choice -> UNNotificationAction? in
            guard let index = question.choices.firstIndex(of: choice) else { return nil }
            var options: UNNotificationActionOptions = .authenticationRequired
            if choice.kind == .deny { options.insert(.destructive) }
            let action = Action.answer + String(index)
            // A refusal needs no reason here; any other answer in own words does.
            if choice.writes, choice.kind != .deny {
                return UNTextInputNotificationAction(
                    identifier: action, title: choice.name, options: options)
            }
            return UNNotificationAction(identifier: action, title: choice.name, options: options)
        }
        return UNNotificationCategory(identifier: id, actions: actions, intentIdentifiers: [])
    }

    /// One button, which opens the app.
    static var showAll: UNNotificationCategory {
        let show = UNNotificationAction(
            identifier: Action.showAll, title: String(localized: "Show all"), options: .foreground)
        return UNNotificationCategory(
            identifier: Action.showAll, actions: [show], intentIdentifiers: [])
    }

    private enum Action {
        static let showAll = "show-all"
        /// Followed by the answer's place.
        static let answer = "answer."
    }

    enum Key {
        static let machine = "machine"
        static let session = "session"
    }

    static func userInfo(for target: NotificationTarget?) -> [String: String] {
        switch target {
        case .session(let machine, let session):
            [Key.machine: machine.uuidString, Key.session: session]
        case nil: [:]
        }
    }

    nonisolated static func target(of info: [AnyHashable: Any]) -> NotificationTarget? {
        guard let machine = (info[Key.machine] as? String).flatMap(UUID.init(uuidString:)),
            let session = info[Key.session] as? String
        else { return nil }
        return .session(machine: machine, session: session)
    }

    nonisolated static func response(to action: String, words: String?) -> Response? {
        if action == UNNotificationDefaultActionIdentifier { return .open }
        if action == Action.showAll { return .showAll }
        guard action.hasPrefix(Action.answer), let index = Int(action.dropFirst(Action.answer.count))
        else { return nil }
        return .answer(index: index, words: words)
    }
}

/// With completion handlers rather than `async`: UIKit ends the app when it is
/// told off the main thread that a response was handled, and that is where
/// Swift calls the handler of an `async` method.
extension Notifier: UNUserNotificationCenterDelegate {
    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter, willPresent notification: UNNotification,
        withCompletionHandler done: @escaping (UNNotificationPresentationOptions) -> Void
    ) {
        let target = Self.target(of: notification.request.content.userInfo)
        nonisolated(unsafe) let done = done
        Task { @MainActor in
            let redundant =
                UIApplication.shared.applicationState == .active
                && target.map { isInFront?($0) == true } == true
            done(redundant ? [] : [.banner, .list, .sound])
        }
    }

    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse,
        withCompletionHandler done: @escaping () -> Void
    ) {
        let target = Self.target(of: response.notification.request.content.userInfo)
        let id = response.notification.request.identifier
        let words = (response as? UNTextInputNotificationResponse)?.userText
        let answer = Self.response(to: response.actionIdentifier, words: words)
        nonisolated(unsafe) let done = done
        Task { @MainActor in
            if let answer { await onRespond?(id, target, answer) }
            done()
        }
    }
}
