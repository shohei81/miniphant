import AppKit
import ConnectionRules
import DeviceRules
import HubSession
import MphantFFI
import Testing

@testable import Miniphant

/// The user's devices, by hand. The desk, which reads them itself, finds
/// nobody else.
final class MadeUpCircle: Circle, @unchecked Sendable {
    let saved: String?
    let own: OwnDevice
    let machineIds: [String]
    let sink: any CircleSink
    private let device: Device
    let attached = Guarded(0)
    let forgotten = Guarded<[String]>([])
    let startedOver = Guarded(0)
    let removed = Guarded<[(device: String, keep: [String], itsMachine: Bool)]>([])
    let told = Guarded<(devices: [CircleDevice], machines: [CircleMachine])>(([], []))

    init(
        _ device: Device, _ own: OwnDevice, _ saved: String?, _ machineIds: [String],
        _ sink: any CircleSink
    ) {
        self.saved = saved
        self.own = own
        self.machineIds = machineIds
        self.sink = sink
        self.device = device
        let empty = Circle(
            device: device, own: own, saved: nil, machineIds: [], sink: Nobody())
        super.init(unsafeFromHandle: empty.uniffiCloneHandle())
    }

    required init(unsafeFromHandle handle: UInt64) { fatalError("It is made by hand.") }

    override func attach(hub: Hub) { attached.withLock { $0 += 1 } }
    override func devices() -> [CircleDevice] { told.withLock { $0.devices } }
    override func machines() -> [CircleMachine] { told.withLock { $0.machines } }
    override func forgetMachine(machineId: String) { forgotten.withLock { $0.append(machineId) } }
    override func startOver(hub: Hub) async throws { startedOver.withLock { $0 += 1 } }
    override func removeDevice(deviceId: String, keep: [String], itsMachine: Bool) {
        removed.withLock { $0.append((deviceId, keep, itsMachine)) }
    }
}

private final class Nobody: CircleSink {
    func save(state: String) {}
    func changed() {}
    func came(machine: Enrolled, by: String?) {}
    func gone(machineIds: [String]) {}
    func removed(by: String?) {}
    func shutOut(machineId: String, by: String?) {}
    func asksToJoin(join: Joining) {}
}

/// The app with a circle by hand, in a home folder of its own.
@MainActor
private final class App {
    private(set) var model: AppModel
    private(set) var circle: MadeUpCircle
    let secrets: SecretStore
    private let home = FileManager.default.temporaryDirectory
        .appending(path: "miniphant-\(UUID().uuidString)")

    init() throws {
        // The user's own logins and settings are not for a test.
        setenv("CFFIXED_USER_HOME", home.path, 1)
        setenv("XDG_CONFIG_HOME", home.appending(path: ".config").path, 1)
        _ = NSApplication.shared
        secrets = SecretStore(folder: home.appending(path: "access"))
        Self.clear()
        (model, circle) = try Self.start(secrets)
    }

    private static func clear() {
        for key in ["desk", "machines"] { UserDefaults.standard.removeObject(forKey: key) }
    }

    private static func start(_ secrets: SecretStore) throws -> (AppModel, MadeUpCircle) {
        // macOS is not to be asked about the network.
        let free = LocalNetworkPermission { _ in AsyncStream { $0.finish() } }
        var made: MadeUpCircle?
        let model = AppModel(localNetwork: free, secrets: secrets) {
            device, own, saved, machineIds, sink in
            let circle = MadeUpCircle(device, own, saved, machineIds, sink)
            made = circle
            return circle
        }
        return (model, try #require(made))
    }

    /// Ends the app and starts it again.
    func restart() throws { (model, circle) = try Self.start(secrets) }

    func close() {
        Self.clear()
        try? FileManager.default.removeItem(at: home)
    }

    var said: String? { model.desk.shown.status.message?.text }
    var asked: DeskAskCard? { model.desk.shown.asks }

    /// Another of the user's devices shares the machine `number`.
    func shares(_ number: Int, _ name: String) {
        circle.sink.came(
            machine: Enrolled(
                login: login(number), machineId: id(number), machine: name, name: "Mac",
                control: true), by: "MacBook Air")
    }
}

private func id(_ number: Int) -> String {
    String(repeating: String(format: "%02x", number), count: 32)
}

/// Of another machine, at 127.0.0.1 on a port nobody has.
private func login(_ number: Int) -> String {
    let address: [UInt8] = [0, 1, 0, 1, 4, 127, 0, 0, 1]
    let secret = [UInt8](repeating: 0, count: 32)
    let bytes = [2] + [UInt8](repeating: UInt8(number), count: 32) + secret + address
    let text = Data(bytes).base64EncodedString().replacingOccurrences(of: "/", with: "_")
    return "mphant://login/\(text.replacingOccurrences(of: "=", with: ""))"
}

/// Returns once it is so, or gives up after a few seconds.
@MainActor
private func wait(until isSo: () -> Bool) async throws {
    for _ in 0..<300 where !isSo() { try await Task.sleep(for: .milliseconds(10)) }
}

@MainActor
@Test func aMachineAnotherDeviceSharesIsKeptAndConnected() async throws {
    let app = try App()
    defer { app.close() }
    app.shares(1, "studio")
    try await wait { !app.model.machines.isEmpty }
    let machine = try #require(app.model.machines.first)
    #expect(machine.name == "studio" && machine.machineId == id(1))
    #expect(machine.state != .loginMissing)
    #expect(app.circle.attached.withLock { $0 } == 1)
    #expect(app.secrets.access(to: machine.id)?.login == login(1))
    #expect(app.said == "studio was added by MacBook Air")

    // A new login for a machine that is there takes the place of the old one,
    // and is no news.
    app.model.desk.say("Something else")
    app.shares(1, "studio")
    try await wait { app.circle.attached.withLock { $0 } == 2 }
    #expect(app.model.machines.map(\.id) == [machine.id])
    #expect(app.said == "Something else")
}

@MainActor
@Test func aMachineThatIsGoneIsDroppedWithItsLogin() async throws {
    let app = try App()
    defer { app.close() }
    for (number, name) in [(1, "studio"), (2, "mini"), (3, "home")] { app.shares(number, name) }
    try await wait { app.model.machines.count == 3 }
    let ids = app.model.machines.map(\.id)
    // One whose sessions do not show here has a login all the same.
    app.model.setShows(ids[1], false)
    app.circle.sink.gone(machineIds: [id(1), id(2)])
    try await wait { app.model.machines.count == 1 }
    #expect(app.model.machines.map(\.name) == ["home"] && app.model.resting.isEmpty)
    #expect(ids.map { app.secrets.access(to: $0) != nil } == [false, false, true])
    #expect(app.said == "studio and mini were taken off this device")
    // Nobody has taken them off this Mac alone.
    #expect(app.circle.forgotten.withLock { $0 } == [])
}

@MainActor
@Test func aMachineTakenOffHereAloneIsLeftToTheOtherDevices() async throws {
    let app = try App()
    defer { app.close() }
    app.shares(1, "studio")
    try await wait { !app.model.machines.isEmpty }
    app.circle.told.withLock {
        $0.machines = [
            CircleMachine(machineId: id(1), name: "studio", sharedBy: nil, hasLogin: true)
        ]
    }
    app.circle.sink.changed()
    try await wait { !app.model.sharedMachines.isEmpty }
    let machine = app.model.machines[0].id
    let device = try #require(app.model.device(of: app.model.machines[0]))
    #expect(device.staysWithOthers)
    app.model.remove(device)
    #expect(app.model.machines.isEmpty && app.secrets.access(to: machine) == nil)
    #expect(app.circle.forgotten.withLock { $0 } == [id(1)])
}

@MainActor
@Test func beingRemovedAndShutOutIsSaid() async throws {
    let app = try App()
    defer { app.close() }
    app.shares(1, "studio")
    try await wait { !app.model.machines.isEmpty }
    app.circle.sink.removed(by: "MacBook Air")
    try await wait { app.asked != nil }
    #expect(app.asked?.title == "This device was removed by MacBook Air")
    // Not before it could be read. The first answer adds a machine.
    app.model.desk.click(.answer(index: 1))
    #expect(app.asked != nil)
    try await Task.sleep(for: .milliseconds(600))
    app.model.desk.click(.answer(index: 1))
    #expect(app.asked == nil)

    app.circle.sink.shutOut(machineId: id(1), by: "iPhone")
    try await wait { app.asked != nil }
    #expect(app.asked?.title == "Add studio again?")
    #expect(app.asked?.text?.contains("mphd distrust") == true)
}

@MainActor
@Test func theHubOfThisMacStartsOverOnceItShutItOut() async throws {
    let app = try App()
    defer { app.close() }
    try app.model.connect(login: "mphant://127.0.0.1:1/mph1.\(id(7)).\(id(0))", called: "home")
    app.circle.sink.shutOut(machineId: id(7), by: "iPhone")
    try await wait { app.asked != nil }
    #expect(app.asked?.choices.map(\.label) == ["Start over", "Not now"])
    #expect(app.asked?.chosen == nil)
    try await Task.sleep(for: .milliseconds(600))
    app.model.desk.click(.answer(index: 0))
    try await wait { app.circle.startedOver.withLock { $0 } == 1 }
    #expect(app.asked == nil && app.circle.startedOver.withLock { $0 } == 1)

    // The others know from the start which machine this Mac is.
    app.model.rename(app.model.machines[0], to: "")
    try app.restart()
    #expect(app.circle.own.machine == id(7))
}

@MainActor
@Test func whatTheDevicesKnowSurvivesARestart() async throws {
    let app = try App()
    defer { app.close() }
    #expect(app.circle.saved == nil && app.circle.own.kind == .computer)
    app.shares(1, "studio")
    try await wait { !app.model.machines.isEmpty }
    let machine = app.model.machines[0]
    // Nothing else runs in between: other tests write to the same places.
    app.circle.sink.save(state: "what they know")
    let file = app.secrets.folder.appending(path: "circle")
    let mode = try FileManager.default.attributesOfItem(atPath: file.path)[.posixPermissions]
    app.model.rename(machine, to: "")
    try app.restart()
    #expect(mode as? Int == 0o600)
    #expect(app.circle.saved == "what they know")
    #expect(app.circle.machineIds == [id(1)])
    #expect(app.model.machines.map(\.id) == [machine.id])
    #expect(app.circle.attached.withLock { $0 } == 1)
}

@MainActor
@Test func aDeviceIsRemovedWithoutThoseTheUserKeeps() async throws {
    let app = try App()
    defer { app.close() }
    app.model.showSettings(detail: .device("p"))
    app.model.carryOut(.removeDevice(id: "a"), keep: ["b"], itsMachine: true)
    let removed = app.circle.removed.withLock { $0 }
    #expect(removed.map(\.device) == ["a"] && removed.map(\.keep) == [["b"]])
    #expect(removed.map(\.itsMachine) == [true])
    #expect(app.model.settingsDetail == nil)
}
