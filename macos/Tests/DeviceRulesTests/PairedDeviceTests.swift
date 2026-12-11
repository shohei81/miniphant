import Foundation
import Testing

@testable import DeviceRules

@Test func everyListedDeviceIsReadWithItsAccessAndLastConnection() {
    let devices = pairedDevices(
        in:
            "mac\tcontrol\t2026-12-12T09:30:00+09:00\npixel\tread-only\tnever\nbot:mail\tcontrol\tnever\n"
    )
    #expect(devices.map(\.name) == ["mac", "pixel", "bot:mail"])
    #expect(devices.map(\.control) == [true, false, true])
    #expect(devices[0].lastSeen == Date(timeIntervalSince1970: 1_797_035_400))
    #expect(devices[1].lastSeen == nil)
    #expect(devices.map(\.isBot) == [false, false, true])
}

@Test func aHubFromBeforeLastConnectionsStillListsItsDevices() {
    let devices = pairedDevices(in: "phone\tcontrol\ntablet\tread-only\n")
    #expect(
        devices == [
            PairedDevice(name: "phone", control: true, lastSeen: nil),
            PairedDevice(name: "tablet", control: false, lastSeen: nil),
        ])
}

@Test func aNewNameTheHubWouldRefuseIsCaughtFirst() {
    let taken: Set = ["mac", "tablet"]
    #expect(deviceNameProblem("pixel", taken: taken) == nil)
    #expect(deviceNameProblem("", taken: taken) != nil)
    #expect(deviceNameProblem("-x", taken: taken) != nil)
    #expect(deviceNameProblem("bot:mail", taken: taken) != nil)
    #expect(deviceNameProblem("tablet", taken: taken) == "Another device is called “tablet”")
}

@Test func theLastConnectionIsSaidRelativeToNow() {
    let now = Date(timeIntervalSince1970: 1_797_035_400)
    #expect(lastSeenText(nil, now: now) == "Never connected")
    #expect(lastSeenText(now.addingTimeInterval(-20), now: now) == "Last seen just now")
    #expect(lastSeenText(now.addingTimeInterval(-300), now: now) == "Last seen 5 minutes ago")
    #expect(lastSeenText(now.addingTimeInterval(-3 * 86400), now: now) == "Last seen 3 days ago")
}
