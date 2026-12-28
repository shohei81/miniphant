import Foundation
import MphantFFI
import Observation
import Testing

@testable import HubSession
@testable import Miniphant

@MainActor
struct AnywhereTests {
    private final class StandIn: Hub, @unchecked Sendable {
        override func route() -> MphantFFI.Route? { nil }
        override func devices() async throws -> [DeviceInfo] { [] }
    }

    /// A login as a hub gives it, for a machine at `addresses`.
    private func login(at addresses: [[UInt8]]) -> String {
        var bytes = Data([2]) + Data(repeating: 1, count: 64) + Data([0x12, 0x8c, 0])
        bytes.append(UInt8(addresses.count))
        for address in addresses { bytes += [4] + address }
        let text = bytes.base64EncodedString().replacing("+", with: "-").replacing("/", with: "_")
        return "mphant://login/" + text.replacing("=", with: "")
    }

    /// The page of the steps is on show while Tailscale is turned on there.
    @Test(.timeLimit(.minutes(1)))
    func aNewAddressOfTheMachineIsSeenByWhoLooksOn() async throws {
        let machine = HubSession(
            id: UUID(), customName: nil, login: nil, device: try Device(key: generateDeviceKey()),
            delegate: PhoneSession(devices: .alone))
        var heard: (any HubObserver)?
        try machine.connect(
            login: login(at: [[192, 168, 1, 20]]), host: nil,
            check: { throw HubError.Closed(message: "away") },
            dial: {
                heard = $0
                return StandIn(noHandle: .init())
            })
        #expect(machine.addresses == ["192.168.1.20"])
        let observer = try #require(heard)
        await withCheckedContinuation { changed in
            withObservationTracking {
                _ = machine.addresses
            } onChange: {
                changed.resume()
            }
            observer.loginChanged(login: login(at: [[192, 168, 1, 20], [100, 101, 102, 103]]))
        }
        while machine.addresses.count < 2 { await Task.yield() }
        #expect(machine.addresses == ["192.168.1.20", "100.101.102.103"])
    }
}
