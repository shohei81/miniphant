import Foundation
import Testing

@testable import DeviceRules

private let now = Date(timeIntervalSince1970: 1_797_035_400)  // 12 December 2026, 00:30 UTC
private let day = 86400.0

@Test func aDeviceOfSeveralMachinesIsOneInTheList() {
    let mini = DeviceMachine(id: UUID(), name: "mac-mini")
    let studio = DeviceMachine(id: UUID(), name: "studio")
    func listed(
        _ name: String, _ kind: ListedDevice.Kind, control: Bool = true, seen: Double? = nil,
        connected: Bool = false
    ) -> ListedDevice {
        ListedDevice(
            name: name, kind: kind, control: control,
            lastSeen: seen.map { now.addingTimeInterval(-$0) }, connected: connected)
    }
    let devices = PairedDevice.merging([
        (mini, [listed("iPad", .tablet, control: false, seen: day), listed("Pixel", .phone)]),
        (
            studio,
            [listed("Pixel", .phone, connected: true), listed("Pixel", .computer, seen: 60)]
        ),
    ])
    // The same name on two kinds of things is two devices.
    #expect(devices.map(\.id) == ["phone/Pixel", "computer/Pixel", "tablet/iPad"])
    #expect(devices[0].machines == [mini, studio] && devices[0].connected)
    #expect(devices[0].reach() == "mac-mini, studio")
    #expect(devices[2].reach() == "mac-mini · only watches")
    #expect(devices[2].reach(japanese: true) == "mac-mini · 表示のみ")
}

@Test func whenADeviceWasThereIsSaidRelativeToNow() {
    func said(_ ago: Double?, japanese: Bool = false) -> String {
        PairedDevice.merging([
            (
                DeviceMachine(id: UUID(), name: "m"),
                [
                    ListedDevice(
                        name: "d", kind: .phone, control: true,
                        lastSeen: ago.map { now.addingTimeInterval(-$0) }, connected: false)
                ]
            )
        ])[0].presence(now: now, japanese: japanese)
    }
    #expect(said(nil) == "Never connected")
    #expect(said(20) == "Just now")
    #expect(said(day) == "Yesterday")
    #expect(said(21 * day) == "3 weeks ago")
    #expect(said(21 * day, japanese: true) == "3週間前")
}

@Test func aNewNameTheHubWouldRefuseIsCaughtFirst() {
    let taken: Set = ["mac", "tablet"]
    #expect(deviceNameProblem("pixel", taken: taken) == nil)
    #expect(deviceNameProblem("", taken: taken) != nil)
    #expect(deviceNameProblem("-x", taken: taken) != nil)
    #expect(deviceNameProblem("tablet", taken: taken) == "Another device is called “tablet”")
}

@Test func aSilentMachineSaysSinceWhen() {
    var calendar = Calendar(identifier: .gregorian)
    calendar.timeZone = TimeZone(identifier: "UTC")!
    func said(_ ago: Double?, japanese: Bool = false) -> String {
        noAnswerText(
            since: ago.map { now.addingTimeInterval(-$0) }, now: now, calendar: calendar,
            japanese: japanese)
    }
    #expect(said(nil) == "No answer")
    #expect(said(600) == "No answer since 0:20")
    // Before midnight is yesterday, however short ago.
    #expect(said(3600) == "No answer since Friday")
    #expect(said(4 * day, japanese: true) == "火曜日から応答なし")
    #expect(said(9 * day) == "No answer since Dec 3")
    #expect(said(9 * day, japanese: true) == "12月3日から応答なし")
}
