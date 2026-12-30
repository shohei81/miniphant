import Foundation
import Testing

@testable import NotificationRules

private let mac = MachineSnapshot(
    id: UUID(uuidString: "00000000-0000-0000-0000-000000000001")!, name: "studio", control: true)
private let readOnly = MachineSnapshot(id: mac.id, name: mac.name, control: false)
private let m = mac.id.uuidString

private func session(
    _ id: String, _ status: SessionSnapshot.Status, agent: String? = "Claude Code"
) -> SessionSnapshot {
    SessionSnapshot(id: id, agent: agent, name: "repo", title: "fix tests", status: status)
}

private func target(_ id: String) -> NotificationTarget {
    .session(machine: mac.id, session: id)
}

private func posted(_ effects: [NotificationEffect]) -> [PlannedNotification] {
    effects.compactMap { effect -> PlannedNotification? in
        guard case .post(let note) = effect else { return nil }
        return note
    }
}

private func withdrawn(_ effects: [NotificationEffect]) -> [String] {
    effects.flatMap { effect -> [String] in
        guard case .withdraw(let ids) = effect else { return [] }
        return ids
    }
}

/// A planner that has had the machine's baseline: one idle session.
private func planner(enabled: Set<NotificationKind> = Set(NotificationKind.allCases))
    -> NotificationPlanner
{
    var planner = NotificationPlanner(enabled: enabled)
    _ = planner.sessions([session("1", .other)], on: mac)
    return planner
}

@Suite struct Sessions {
    @Test func firstReportIsTheBaseline() {
        var planner = NotificationPlanner()
        #expect(planner.sessions([session("1", .blocked), session("2", .done)], on: mac).isEmpty)
    }

    @Test func waitingCarriesAnswerKeysThenItsQuestion() throws {
        var planner = planner()
        let effects = planner.sessions([session("1", .blocked)], on: mac)
        let note = try #require(posted(effects).first)
        #expect(note.id == "waiting/\(m)/1")
        #expect(note.kind == .waiting)
        #expect(note.title == "Claude Code is waiting for you")
        #expect(note.subtitle == "studio · repo")
        #expect(note.body == "fix tests")
        #expect(note.actions == .answer)
        #expect(note.target == target("1"))
        #expect(effects.contains(.readQuestion(machine: mac.id, session: "1")))

        // Padded to the terminal's width, as a full-screen agent draws it.
        let terminal =
            "build ok\n\n   \n1. a   \n2. b\n3. c\nDo you want to proceed?\n❯ 1. Yes\n  2. No  \n\n"
        let asked = posted(planner.question(terminal, session: "1", machine: mac.id))
        #expect(asked.count == 1)
        #expect(asked[0].quiet)
        #expect(asked[0].body == "1. a\n2. b\n3. c\nDo you want to proceed?\n❯ 1. Yes\n  2. No")
    }

    @Test func answeredOrGoneIsWithdrawnAndStaysQuiet() {
        var planner = planner()
        _ = planner.sessions([session("1", .blocked)], on: mac)
        // The same report again is not news.
        #expect(planner.sessions([session("1", .blocked)], on: mac).isEmpty)
        // Answered here or on another device: the hub reports it working.
        #expect(withdrawn(planner.sessions([session("1", .other)], on: mac)) == ["waiting/\(m)/1"])
        // A question read after the answer changes nothing.
        #expect(planner.question("1. Yes", session: "1", machine: mac.id).isEmpty)
        _ = planner.sessions([session("1", .blocked)], on: mac)
        #expect(withdrawn(planner.sessions([], on: mac)) == ["waiting/\(m)/1"])
    }

    @Test func readOnlyDeviceGetsNoKeys() {
        var planner = NotificationPlanner()
        _ = planner.sessions([], on: readOnly)
        #expect(
            posted(planner.sessions([session("1", .blocked)], on: readOnly))[0].actions == .none)
    }

    @Test func finishedOnlyFromAnotherState() throws {
        var planner = planner()
        let note = try #require(posted(planner.sessions([session("1", .done)], on: mac)).first)
        #expect(note.id == "finished/\(m)/1")
        #expect(note.kind == .finished)
        #expect(note.title == "Claude Code finished")
        #expect(note.actions == .none)
        // A session that appears finished was not seen working.
        #expect(
            posted(planner.sessions([session("1", .done), session("2", .done)], on: mac)).isEmpty)
        // Looked at on some device: no longer done.
        #expect(withdrawn(planner.sessions([session("1", .other)], on: mac)) == ["finished/\(m)/1"])
    }

    @Test func aShellGoesByItsNameAndTheWordsAreTheApps() {
        var planner = planner()
        planner.words = .japanese
        let notes = posted(planner.sessions([session("1", .done, agent: nil)], on: mac))
        #expect(notes.map(\.title) == ["repoが終わりました"])
    }

    @Test func notForAnyOfTheSessionsInFront() {
        var planner = planner()
        _ = planner.sessions([session("1", .other), session("2", .other)], on: mac)
        _ = planner.sessions(
            [session("1", .other), session("2", .other), session("3", .other)], on: mac)
        // Two windows side by side.
        _ = planner.setInFront([target("1"), target("2")])
        let notes = posted(
            planner.sessions(
                [session("1", .blocked), session("2", .done), session("3", .done)], on: mac))
        #expect(notes.map(\.id) == ["finished/\(m)/3"])
    }

    @Test func comingInFrontWithdraws() {
        var planner = planner()
        _ = planner.sessions([session("1", .blocked)], on: mac)
        #expect(planner.setInFront([target("2")]).isEmpty)
        #expect(withdrawn(planner.setInFront([target("1"), target("2")])) == ["waiting/\(m)/1"])
        #expect(planner.setInFront([]).isEmpty)
    }

    @Test func failedAnswerSaysWhy() {
        var planner = planner()
        _ = planner.sessions([session("1", .blocked)], on: mac)
        let note = posted(planner.unanswered(session: "1", machine: mac.id, problem: "offline"))
        #expect(note.map(\.body) == ["offline"])
        #expect(note.map(\.quiet) == [false])
    }
}

@Suite struct Notices {
    private let notice = NoticeSnapshot(id: 41, title: "Deploy", body: "It is out.", session: "1")

    @Test func shownOpenedAndSeen() {
        var planner = planner()
        let note = posted(planner.notice(notice, on: mac))
        #expect(note.map(\.id) == ["notice/\(m)/41"])
        #expect(note[0].subtitle == "studio · repo")
        #expect(note[0].target == target("1"))
        #expect(planner.opened("notice/\(m)/41") == [.seenNotice(machine: mac.id, notice: 41)])
        #expect(planner.opened("waiting/\(m)/1").isEmpty)
    }

    @Test func withoutASessionItNamesTheMachine() {
        var planner = planner()
        var notice = notice
        notice.session = nil
        let note = posted(planner.notice(notice, on: mac))
        #expect(note.map(\.subtitle) == ["studio"])
        #expect(note[0].target == nil)
    }

    @Test func seenElsewhereIsWithdrawnAndNotShownLate() {
        var planner = planner()
        _ = planner.notice(notice, on: mac)
        #expect(planner.noticesSeen([41, 40], machine: mac.id) == [.withdraw(["notice/\(m)/41"])])
        #expect(planner.notice(notice, on: mac).isEmpty)
    }

    @Test func aboutASessionInFrontItIsSeenAtOnce() {
        var planner = planner()
        _ = planner.notice(notice, on: mac)
        #expect(withdrawn(planner.setInFront([target("1")])) == ["notice/\(m)/41"])
        var later = notice
        later.id = 42
        #expect(planner.notice(later, on: mac) == [.seenNotice(machine: mac.id, notice: 42)])
    }

    @Test func aboutSeveralSessionsItStaysUntilTheHubSaysItWasSeen() {
        var planner = planner()
        _ = planner.setInFront([target("1")])
        var several = notice
        several.stays = true
        let note = posted(planner.notice(several, on: mac))
        #expect(note.map(\.target) == [target("1")])
        #expect(note.map(\.subtitle) == ["studio"])
        _ = planner.setInFront([])
        #expect(planner.setInFront([target("1")]).isEmpty)
        #expect(planner.noticesSeen([41], machine: mac.id) == [.withdraw(["notice/\(m)/41"])])
    }
}

@Suite struct CutOff {
    private func works(_ run: String?, _ status: SessionSnapshot.Status) -> [SessionSnapshot] {
        var session = session("1", status)
        session.run = run
        return [session]
    }

    @Test func anAgentThatWasCutOffDidNotFinish() {
        var planner = planner()
        _ = planner.sessions(works("4-1", .other), on: mac)
        #expect(planner.sessions(works(nil, .done), on: mac).isEmpty)
        #expect(planner.sessions(works("9-2", .done), on: mac).isEmpty)
        _ = planner.sessions(works("9-2", .other), on: mac)
        #expect(posted(planner.sessions(works("9-2", .done), on: mac)).count == 1)
    }
}

@Suite struct Switches {
    @Test func offKindIsNeitherPostedNorRead() {
        var planner = planner(enabled: Set(NotificationKind.allCases).subtracting([.waiting]))
        #expect(planner.sessions([session("1", .blocked)], on: mac).isEmpty)
        #expect(planner.question("1. Yes", session: "1", machine: mac.id).isEmpty)
        #expect(posted(planner.sessions([session("1", .done)], on: mac)).count == 1)
    }

    @Test func switchingOffWithdrawsThatKindOnly() {
        var planner = planner()
        _ = planner.sessions([session("1", .blocked)], on: mac)
        _ = planner.notice(
            NoticeSnapshot(id: 3, title: "t", body: "b", session: nil), on: mac)
        #expect(planner.setEnabled(.waiting, false) == [.withdraw(["waiting/\(m)/1"])])
        #expect(planner.deliveredIDs == ["notice/\(m)/3"])
        #expect(planner.setEnabled(.waiting, true).isEmpty)
    }

    @Test func machineGoneWithdrawsItsAllAndStartsANewBaseline() {
        var planner = planner()
        _ = planner.sessions([session("1", .blocked)], on: mac)
        _ = planner.notice(
            NoticeSnapshot(id: 3, title: "t", body: "b", session: nil), on: mac)
        #expect(
            Set(withdrawn(planner.machineGone(mac.id))) == ["waiting/\(m)/1", "notice/\(m)/3"])
        #expect(planner.sessions([session("1", .blocked)], on: mac).isEmpty)
    }
}
