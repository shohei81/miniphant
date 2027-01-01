import CoreGraphics
import Foundation
import Testing

@testable import Miniphant

struct ColumnsTests {
    private static let upright = CGSize(width: 744, height: 1133)
    private static let turned = CGSize(width: 1133, height: 744)
    private static let large = CGSize(width: 1376, height: 1032)
    private static let phone = CGSize(width: 956, height: 440)

    private let agent = SessionRef(machine: UUID(), session: "4")
    private var shell: SessionRef { SessionRef(machine: agent.machine, session: "7") }

    @Test(arguments: [phone, CGSize(width: 699, height: 1000), CGSize(width: 1400, height: 499)])
    func aSmallWindowHasOneColumn(_ window: CGSize) {
        let path: [Screen] = [.session(agent), .changes(agent)]
        let columns = Columns(path: path, window: window)
        #expect(columns.isOne && !columns.showsList && !columns.fitsList)
        #expect(columns.main == path && columns.beside.isEmpty)
        #expect(columns.inSight == [.changes(agent)])
        #expect(columns.place(of: .changes(agent)) == .only)
    }

    @Test func whatBelongsToASessionIsPushedWhereItHasNoRoomBeside() {
        let path: [Screen] = [.session(agent), .changes(agent)]
        let columns = Columns(path: path, window: Self.upright)
        #expect(columns.showsList)
        #expect(columns.main == path && columns.beside.isEmpty)
        #expect(columns.inSight == [.changes(agent)])
        #expect(columns.place(of: .session(agent)) == .main(isFirst: true))
        #expect(columns.place(of: .changes(agent)) == .main(isFirst: false))
    }

    @Test func turnedItStandsBesideAndTheListGivesWay() {
        let path: [Screen] = [
            .session(agent), .subagents(agent), .subagent(agent, id: "a"),
        ]
        let columns = Columns(path: path, window: Self.turned)
        #expect(!columns.showsList && !columns.fitsList)
        #expect(columns.main == [.session(agent)])
        #expect(columns.beside == [.subagents(agent), .subagent(agent, id: "a")])
        #expect(columns.inSight == [.session(agent), .subagent(agent, id: "a")])
        #expect(columns.place(of: .subagents(agent)) == .beside(isFirst: true))
        #expect(columns.place(of: .subagent(agent, id: "a")) == .beside(isFirst: false))
    }

    @Test func aWideWindowHasAllThree() {
        let columns = Columns(path: [.session(agent), .files(agent)], window: Self.large)
        #expect(columns.showsList)
        #expect(columns.inSight == [.session(agent), .files(agent)])
    }

    @Test func whatLeadsToASessionStaysWithIt() {
        let columns = Columns(
            path: [.earlier(query: ""), .session(agent), .files(agent)], window: Self.turned)
        #expect(columns.main == [.earlier(query: ""), .session(agent)])
        #expect(columns.beside == [.files(agent)])
    }

    @Test func aShellStandsBesideItsSession() {
        let columns = Columns(path: [.session(agent), .session(shell)], window: Self.turned)
        #expect(columns.main == [.session(agent)])
        #expect(columns.beside == [.session(shell)])
    }

    @Test func withoutASessionAllIsInTheFirstColumn() {
        let path: [Screen] = [.settings(.root), .settings(.appearance)]
        let columns = Columns(path: path, window: Self.large)
        #expect(columns.showsList && columns.main == path && columns.beside.isEmpty)
        let setUp: [Screen] = [.newSession(machine: nil, folder: nil), .terminal(shell)]
        #expect(Columns(path: setUp, window: Self.large).main == setUp)
    }

    @Test func putAwayTheListStaysAway() {
        for window in [Self.upright, Self.turned, Self.large] {
            let columns = Columns(path: [.session(agent)], window: window, listIsAway: true)
            #expect(!columns.showsList && columns.fitsList)
        }
    }

    @Test func withoutAMachineThereIsOneColumn() {
        #expect(Columns(path: [.addMachine(nil)], window: Self.large, hasMachines: false).isOne)
    }

    @Test func goingBackLeavesTheOtherColumnAlone() {
        let columns = Columns(
            path: [
                .earlier(query: ""), .session(agent), .subagents(agent), .subagent(agent, id: "a"),
            ], window: Self.turned)
        #expect(
            columns.path(beside: [.subagents(agent)])
                == [.earlier(query: ""), .session(agent), .subagents(agent)])
        #expect(columns.path(beside: []) == [.earlier(query: ""), .session(agent)])
        // What stood beside the session goes with it.
        #expect(columns.path(main: [.earlier(query: "")]) == [.earlier(query: "")])
    }

    @Test func fromTheListItTakesThePlaceOfEverything() {
        let path: [Screen] = [.session(agent), .changes(agent)]
        #expect(path.opening([.session(shell)], from: nil) == [.session(shell)])
        #expect([].opening([.settings(.root)], from: nil) == [.settings(.root)])
    }

    @Test func fromASessionItTakesThePlaceOfWhatStoodBesideIt() {
        let path: [Screen] = [.session(agent), .subagents(agent), .subagent(agent, id: "a")]
        #expect(
            path.opening([.changes(agent)], from: .session(agent))
                == [.session(agent), .changes(agent)])
        // From a page that is the last one it is pushed.
        #expect(path.opening([.files(agent)], from: path.last) == path + [.files(agent)])
    }
}
