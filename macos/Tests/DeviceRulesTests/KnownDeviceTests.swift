import Foundation
import Testing

@testable import DeviceRules

private let now = Date(timeIntervalSince1970: 1_797_035_400)  // 12 December 2026, 00:30 UTC
private let day = 86400.0

private func listed(
    _ name: String, _ kind: ListedDevice.Kind, key: String? = nil, machine: String? = nil,
    control: Bool = true, seen: Double? = nil, connected: Bool = false
) -> ListedDevice {
    ListedDevice(
        name: name, kind: kind, key: key, machine: machine, control: control,
        lastSeen: seen.map { now.addingTimeInterval(-$0) }, connected: connected)
}

private let mini = DeviceMachine(id: UUID(), name: "mac-mini", identity: "aa", isHere: true)
private let studio = DeviceMachine(id: UUID(), name: "studio", identity: "bb")

@Test func aComputerThatIsAMachineTooIsOneRow() throws {
    let devices = KnownDevice.all(
        machines: [mini, studio], reached: [mini.id, studio.id],
        lists: [
            (
                mini,
                [
                    // Called otherwise here: its identity tells it.
                    listed("Ann's studio", .computer, key: "1", machine: "bb", seen: 60),
                    // Another computer that calls itself the same.
                    listed("studio", .computer, key: "2", machine: "cc", seen: day),
                    // `mph` on this very Mac.
                    listed("mph", .computer, key: "3", machine: "aa"),
                ]
            )
        ])
    #expect(devices.count == 2)
    let both = try #require(devices.first { $0.machine == studio })
    #expect(both.name == "studio" && both.uses.map(\.name) == ["Ann's studio"])
    #expect(both.rights(shows: true) == "Its sessions show here · May use this Mac")
    #expect(both.rights(shows: false, japanese: true) == "このMacを操作可能")
    let other = try #require(devices.first { $0.machine == nil })
    #expect(other.rights(shows: false) == "May use this Mac")
}

@Test func aDeviceOfSeveralMachinesIsOneRow() {
    let devices = KnownDevice.all(
        machines: [mini, studio], reached: [mini.id],
        lists: [
            (
                mini,
                [
                    listed("iPad", .tablet, control: false, seen: day),
                    listed("Pixel", .phone, key: "p", seen: 60),
                    listed("Pixel", .phone, key: "q", seen: 90),
                ]
            ),
            // One machine renamed it; the other does not know its key yet.
            (
                studio,
                [
                    listed("Work phone", .phone, key: "p", connected: true),
                    listed("iPad", .tablet, control: false),
                ]
            ),
        ])
    let phones = devices.filter { $0.kind == .phone }
    #expect(phones.map { $0.uses.map(\.machine) } == [[mini, studio], [mini]])
    #expect(phones[0].connected && !phones[1].connected)
    #expect(phones[0].uses.map(\.name) == ["Pixel", "Work phone"])
    let tablet = devices.first { $0.kind == .tablet }
    #expect(tablet?.uses.count == 2)
    #expect(tablet?.rights(shows: false) == "May only watch this Mac")
    // Connected first, and a machine out of reach last.
    #expect(devices.map(\.name) == ["Pixel", "Pixel", "iPad", "studio"])
}

@Test func aRemovalSaysAllThatEnds() {
    let known = KnownDevice.all(
        machines: [mini, studio], reached: [],
        lists: [(mini, [listed("studio", .computer, machine: "bb"), listed("Pixel", .phone)])])
    let computer = known.first { $0.machine != nil }
    #expect(
        computer?.removal(shows: true)
            == "Its sessions no longer show here, and it can no longer use mac-mini. What runs on it goes on."
    )
    #expect(computer?.removal(shows: false) == "It can no longer use mac-mini.")
    #expect(
        known.first { $0.machine == nil }?.removal(shows: false, japanese: true)
            == "mac-miniを使えなくなります。")
}

@Test func eachOfTheUsersDevicesHasARowWhateverItSaysOfItself() {
    func member(_ name: String, _ key: String, on machine: String? = nil) -> MemberDevice {
        MemberDevice(id: name, name: name, kind: .phone, key: key, machine: machine)
    }
    let known = KnownDevice.all(
        machines: [mini, studio], reached: [],
        lists: [
            (
                mini,
                [
                    listed("Pixel", .phone, key: "p", seen: day),
                    listed("Ann's studio", .computer, key: "s", machine: "bb", seen: 60),
                    listed("iPad", .tablet, key: "i", seen: 2 * day),
                ]
            )
        ],
        members: [
            // One that names a machine that another is, before that one, and one
            // that names this very Mac.
            member("Thief", "t", on: "bb"), member("Other", "o", on: "aa"),
            member("Studio's app", "s", on: "bb"), member("Pixel", "p"),
        ], shared: ["bb"])
    #expect(known.map(\.name) == ["studio", "Pixel", "iPad", "Other", "Thief"])
    #expect(known.map { $0.member?.id } == ["Studio's app", "Pixel", nil, "Other", "Thief"])
    #expect(known.map(\.staysWithOthers) == [true, true, false, true, true])
    #expect(known[0].isShared && known[0].machine == studio)
    #expect(
        known[0].rights(shows: true)
            == "Its sessions show here · Opens the sessions of all your machines")
    #expect(known[4].presence(now: now) == "Not seen yet")
    #expect(
        known[0].removal(shows: true)
            == "Its sessions no longer show here. Your other devices keep it.")
}

@Test func whenADeviceWasThereIsSaidRelativeToNow() {
    func said(_ ago: Double?, japanese: Bool = false) -> String {
        KnownDevice.all(
            machines: [mini], reached: [], lists: [(mini, [listed("d", .phone, seen: ago)])]
        )[0].presence(now: now, japanese: japanese)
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
    #expect(deviceNameProblem("tablet", taken: taken) == "Take another name: “tablet” is in use")
}

@Test func aSilentMachineSaysSinceWhen() {
    var calendar = Calendar(identifier: .gregorian)
    calendar.timeZone = TimeZone(identifier: "UTC")!
    func said(_ ago: Double?, japanese: Bool = false) -> String {
        reconnectingText(
            since: ago.map { now.addingTimeInterval(-$0) }, now: now, calendar: calendar,
            japanese: japanese)
    }
    #expect(said(nil) == "Reconnecting…")
    #expect(said(600) == "Reconnecting · away since 0:20")
    // Before midnight is yesterday, however short ago.
    #expect(said(3600) == "Reconnecting · away since Friday")
    #expect(said(4 * day, japanese: true) == "再接続中 · 火曜日から切断")
    #expect(said(9 * day) == "Reconnecting · away since Dec 3")
    #expect(said(9 * day, japanese: true) == "再接続中 · 12月3日から切断")
}
