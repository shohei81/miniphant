import Foundation
import Testing

@testable import Miniphant

@MainActor
@Test func onlyAnAnswerCountsAsTheDaysCheck() async {
    // The tests have defaults of their own, apart from the app's.
    let defaults = UserDefaults.standard
    let keys = ["updateFeed", "updateLastCheck", "updateCheck"]
    defer { keys.forEach(defaults.removeObject) }
    keys.forEach(defaults.removeObject)
    func answer(_ json: String) {
        let data = Data(json.utf8).base64EncodedString()
        defaults.set("data:application/json;base64,\(data)", forKey: "updateFeed")
    }
    let updates = Updates()

    // What GitHub says instead of the releases to somebody who asked too often.
    let refusal = #"{"message": "API rate limit exceeded"}"#
    answer(refusal)
    await updates.checkIfDue()
    #expect(updates.state == .failed)
    answer("[]")
    await updates.checkIfDue()
    #expect(updates.state == .current)

    // That was today's.
    answer(refusal)
    await updates.checkIfDue()
    #expect(updates.state == .current)
}
