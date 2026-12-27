import Foundation
import HubSession
import MphantFFI
import Testing

@testable import Miniphant

/// What the phone does with the user's devices, over a client core and
/// machines that are made up.
@MainActor
final class UserDevicesTests {
    private let name = "UserDevicesTests.\(UUID())"
    private let defaults: UserDefaults
    private let core = MadeUpCircle()
    private let machines = Machines()
    private let saved = Guarded<String?>(nil)
    private var devices: UserDevices!

    init() throws {
        defaults = try #require(UserDefaults(suiteName: name))
        start()
    }

    deinit { UserDefaults().removePersistentDomain(forName: name) }

    /// The app as it starts, with what was kept.
    private func start() {
        devices = UserDevices(defaults: defaults) { [saved] state in
            saved.withLock { $0 = state }
        } open: { [core, saved] sink in
            core.start(saved.withLock { $0 }, sink)
            return core
        }
        devices.machines = machines
        core.sink.changed()
    }

    /// The core says something on a thread of its own, and the app has heard it.
    private func hears(_ say: @escaping @Sendable (any CircleSink) -> Void) async {
        let sink = core.sink!
        await Task.detached { say(sink) }.value
        await withCheckedContinuation { heard in DispatchQueue.main.async { heard.resume() } }
    }

    private func enrolled(_ machine: String, _ login: String = "login") -> Enrolled {
        Enrolled(login: login, machineId: machine, machine: machine, name: "phone", control: true)
    }

    private func joining(_ machine: String) -> Joining {
        Joining(
            number: 1, machineId: machine, from: "MacBook Air", devices: ["iPad"],
            machines: ["studio", "mini"], ourDevices: [], ourMachines: ["home"])
    }

    @Test func whatTheCoreSavesIsThereAtTheNextStart() async {
        await hears { $0.save(state: "first") }
        await hears { $0.save(state: "second") }
        start()
        #expect(core.saved == "second")
    }

    @Test func aMachineThatCameIsKeptAndToldOfUntilTheUserHasReadIt() async {
        let studio = enrolled("studio")
        await hears { $0.came(machine: studio, by: "MacBook Air") }
        #expect(machines.logins["studio"] == "login")

        start()
        let news = [News.added(machine: "studio", name: "studio", by: "MacBook Air")]
        #expect(devices.untold == [news])

        devices.told(news)
        start()
        #expect(devices.untold.isEmpty)
    }

    @Test func whatOneDeviceAddedStandsOnOneCard() async {
        for (machine, by) in [("studio", "MacBook Air"), ("nas", "iPad"), ("mini", "MacBook Air")] {
            let machine = enrolled(machine)
            await hears { $0.came(machine: machine, by: by) }
        }
        #expect(devices.untold.map { $0.map(\.machine) } == [["studio", "mini"], ["nas"]])
    }

    @Test func aNewLoginForAMachineThePhoneHasIsNoNews() async {
        let home = enrolled("home", "anew")
        await hears { $0.came(machine: home, by: "MacBook Air") }
        #expect(machines.logins["home"] == "anew")
        #expect(devices.news.isEmpty)
    }

    @Test func aMachineWhoseLoginCannotBeKeptIsNotSaidToBeHere() async {
        machines.refuses = true
        let studio = enrolled("studio")
        await hears { $0.came(machine: studio, by: "MacBook Air") }
        #expect(devices.news.isEmpty)
    }

    @Test func aMachineThatIsGoneTakesItsLoginAndWhatWaitedAboutItAlong() async {
        let (studio, question) = (enrolled("studio"), joining("studio"))
        await hears { $0.came(machine: studio, by: "MacBook Air") }
        await hears { $0.asksToJoin(join: question) }
        await hears { $0.gone(machineIds: ["studio"]) }
        #expect(machines.logins.keys.sorted() == ["home"])
        #expect(devices.news.isEmpty)
        #expect(devices.joining.isEmpty)
    }

    @Test func aMachineTakenOffThisPhoneIsNotWantedBack() async {
        let studio = enrolled("studio")
        await hears { $0.came(machine: studio, by: "MacBook Air") }
        machines.drop(["studio"])
        devices.forget("studio")
        #expect(core.done == ["forget studio"])
        start()
        #expect(devices.news.isEmpty)
    }

    @Test func aPhoneThatWasRemovedSaysSoAndAsksNothingMore() async {
        core.gives = ["home"]
        devices.userAdded("home")
        await hears { $0.removed(by: "MacBook Air") }
        #expect(devices.unasked == nil)
        start()
        #expect(devices.untold == [[.removed(by: "MacBook Air")]])
        devices.told(devices.untold[0])
        #expect(devices.news.isEmpty)
    }

    @Test func aMachineThatShutThePhoneOutSaysWhyUntilItLetsItIn() async {
        await hears { $0.shutOut(machineId: "home", by: "iPad") }
        devices.told(devices.untold[0])
        start()
        #expect(devices.untold.isEmpty)
        #expect(
            devices.shutOut(at: "home")
                == .shutOut(machine: "home", name: "home", by: "iPad", told: true))
        devices.letIn("home")
        #expect(devices.shutOut(at: "home") == nil)
    }

    @Test func aMachineThatNeverLetThePhoneInIsNamedByTheOthers() async {
        core.shared = [machine("studio", "Studio")]
        await hears { $0.shutOut(machineId: "studio", by: nil) }
        let news = News.shutOut(machine: "studio", name: "Studio", by: nil, told: false)
        #expect(devices.untold == [[news]])
        // It has no page that could go on saying it.
        devices.told([news])
        #expect(devices.news.isEmpty)
    }

    @Test func whetherTheOthersGetAMachineIsAskedOnceItCanBeGivenAlsoAfterANewStart() async throws {
        devices.userAdded("home")
        #expect(devices.unasked == nil)

        core.gives = ["home"]
        start()
        await hears { $0.changed() }
        #expect(devices.unasked?.machine == "home")

        core.failure = HubError.Closed(message: "not connected")
        await #expect(throws: HubError.self) { try await self.devices.share("home") }
        #expect(devices.unasked?.machine == "home")
        core.failure = nil
        try await devices.share("home")
        #expect(core.done == ["share home"])
        #expect(devices.unasked == nil)
    }

    @Test func aMachineKeptHereIsAskedAboutOnlyWhenTheUserWantsTo() async {
        core.gives = ["home"]
        devices.userAdded("home")
        devices.keepHere("home")
        #expect(core.done == ["keep home"])
        start()
        await hears { $0.changed() }
        #expect(devices.unasked == nil)
        devices.askToShare("home")
        #expect(devices.unasked?.machine == "home")
    }

    @Test func aMachineTheOthersHaveIsNotAskedAbout() async {
        devices.userAdded("home")
        core.shared = [machine("home", "home")]
        await hears { $0.changed() }
        #expect(devices.isShared("home"))
        #expect(devices.news.isEmpty)
    }

    @Test func whetherToJoinIsAnsweredOnceAndIsNoAfterANewStart() async {
        let question = joining("studio")
        await hears { $0.asksToJoin(join: question) }
        #expect(devices.joining == [question])
        start()
        #expect(devices.joining.isEmpty)

        await hears { $0.asksToJoin(join: question) }
        devices.join(question)
        #expect(core.done == ["join 1"])
        #expect(devices.joining.isEmpty)
    }

    @Test func everybodyWhoWouldOpenSessionsIsNamed() {
        let one = joining("studio").meaning
        #expect(["iPad", "MacBook Air", "home", "studio", "mini"].allSatisfy(one.contains))
        let ours = Joining(
            number: 1, machineId: "studio", from: "MacBook Air", devices: [], machines: ["studio"],
            ourDevices: ["iPhone 12"], ourMachines: [])
        #expect(ours.meaning.contains("iPhone 12"))
    }

    private func machine(_ id: String, _ name: String) -> CircleMachine {
        CircleMachine(machineId: id, name: name, sharedBy: nil, hasLogin: true)
    }
}

/// The phone's logins, by machine.
@MainActor
private final class Machines: KnownMachines {
    struct Full: Error {}

    var logins = ["home": "login"]
    var refuses = false

    var connecting: [String] { logins.keys.sorted() }
    func name(of machine: String) -> String? { logins[machine] == nil ? nil : machine }
    func keep(_ enrolled: Enrolled) throws {
        if refuses { throw Full() }
        logins[enrolled.machineId] = enrolled.login
    }
    func drop(_ machines: [String]) { machines.forEach { logins[$0] = nil } }
}

/// The client core, which does nothing and says what it was told to do.
final class MadeUpCircle: CircleProtocol, @unchecked Sendable {
    private(set) var saved: String?
    private(set) var sink: (any CircleSink)!
    private(set) var done: [String] = []
    var shared: [CircleMachine] = []
    var gives: Set<String> = []
    var failure: (any Error)?

    private let mac = CircleDevice(
        id: "1", name: "MacBook Air", kind: .computer, this: false, letInBy: nil, since: nil,
        machine: nil, infoId: "mac")

    func start(_ saved: String?, _ sink: any CircleSink) { (self.saved, self.sink) = (saved, sink) }

    func devices() -> [CircleDevice] { [mac] }
    func machines() -> [CircleMachine] { shared }
    func sharing(machineId: String) -> Sharing? {
        gives.contains(machineId) ? Sharing(others: [mac], first: false) : nil
    }
    func share(machineId: String) async throws {
        if let failure { throw failure }
        done.append("share \(machineId)")
    }
    func keepHere(machineId: String) { done.append("keep \(machineId)") }
    func forgetMachine(machineId: String) { done.append("forget \(machineId)") }
    func join(number: UInt64) { done.append("join \(number)") }
    func decline(number: UInt64) { done.append("decline \(number)") }
    func goesWith(deviceId: String) -> [CircleDevice] { [] }
    func removeDevice(deviceId: String, keep: [String], itsMachine: Bool) throws {}
    func removeMachine(machineId: String) {}
    func leave() async {}
    func attach(hub: Hub) {}
    func setOwn(own: OwnDevice) {}
    func asks(hub: Hub, ticket: UInt64) -> Newcomer? { nil }
    func joins(hub: Hub, ticket: UInt64) async throws {}
    func letsIn(hub: Hub, ask: UInt64) async throws {}
    func startOver(hub: Hub) async throws {}
}

extension UserDevices {
    /// For a machine that no others are to hear of.
    static var alone: UserDevices {
        UserDevices(defaults: UserDefaults(suiteName: "alone")!, keep: { _ in }) {
            let core = MadeUpCircle()
            core.start(nil, $0)
            return core
        }
    }
}
