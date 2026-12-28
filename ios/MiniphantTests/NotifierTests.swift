import Testing
import UIKit
import UserNotifications

@testable import Miniphant

@MainActor
struct NotifierTests {
    /// Stands in for what only iOS makes: whatever is asked of it is empty.
    private final class Empty: NSKeyedArchiver {
        override func decodeObject(forKey key: String) -> Any? { "" }
        override func decodeInt64(forKey key: String) -> Int64 { 0 }
    }

    /// UIKit ends the app when it hears so on another thread.
    @Test func thatItWasAnsweredIsSaidOnTheMainThreadAndAfterwards() async throws {
        let content = UNMutableNotificationContent()
        let notification = try #require(UNNotification(coder: Empty(requiringSecureCoding: false)))
        notification.setValue(
            UNNotificationRequest(identifier: "one", content: content, trigger: nil),
            forKey: "request")
        let response = try #require(
            UNNotificationResponse(coder: Empty(requiringSecureCoding: false)))
        response.setValue(notification, forKey: "notification")
        response.setValue("answer.1", forKey: "actionIdentifier")

        let notifier = Notifier()
        var heard: [Notifier.Response] = []
        notifier.onRespond = { id, _, answer in
            #expect(id == "one")
            await Task.yield()
            heard.append(answer)
        }
        let delegate: any UNUserNotificationCenterDelegate = notifier
        let onMain = await withCheckedContinuation { said in
            delegate.userNotificationCenter?(.current(), didReceive: response) {
                said.resume(returning: Thread.isMainThread)
            }
        }
        #expect(onMain)
        #expect(heard == [.answer(index: 1, words: nil)])
    }
}
