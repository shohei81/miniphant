import Foundation
import Testing

@testable import NotificationRules

private let mac = MachineSnapshot(
    id: UUID(uuidString: "00000000-0000-0000-0000-000000000001")!, name: "studio", control: true)
private let readOnly = MachineSnapshot(id: mac.id, name: mac.name, control: false)
private let m = mac.id.uuidString

private func session(_ id: String, _ status: SessionSnapshot.Status) -> SessionSnapshot {
    SessionSnapshot(id: id, agent: "claude", title: "fix tests", workspace: "repo", status: status)
}

private func approval(_ id: UInt64, bot: String? = "secretary") -> ApprovalSnapshot {
    ApprovalSnapshot(id: id, title: "Run rm", detail: "rm -rf build", bot: bot, asker: "Secretary")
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
    _ = planner.sessions([session("s1", .other)], on: mac)
    return planner
}

@Suite struct Sessions {
    @Test func firstReportIsTheBaseline() {
        var planner = NotificationPlanner()
        #expect(planner.sessions([session("s1", .blocked), session("s2", .done)], on: mac).isEmpty)
    }

    @Test func waitingCarriesAnswerKeysThenItsQuestion() {
        var planner = planner()
        let effects = planner.sessions([session("s1", .blocked)], on: mac)
        let note = try! #require(posted(effects).first)
        #expect(note.id == "waiting/\(m)/s1")
        #expect(note.kind == .waiting)
        #expect(note.title == "claude is waiting for you")
        #expect(note.subtitle == "studio · repo")
        #expect(note.body == "fix tests")
        #expect(note.actions == .answer)
        #expect(note.target == .session(machine: mac.id, session: "s1"))
        #expect(effects.contains(.readQuestion(machine: mac.id, session: "s1")))

        // Padded to the terminal's width, as a full-screen agent draws it.
        let terminal =
            "build ok\n\n   \n1. a   \n2. b\n3. c\nDo you want to proceed?\n❯ 1. Yes\n  2. No  \n\n"
        let asked = posted(planner.question(terminal, session: "s1", machine: mac.id))
        #expect(asked.count == 1)
        #expect(asked[0].quiet)
        #expect(asked[0].body == "1. a\n2. b\n3. c\nDo you want to proceed?\n❯ 1. Yes\n  2. No")
    }

    @Test func answeredOrGoneIsWithdrawnAndStaysQuiet() {
        var planner = planner()
        _ = planner.sessions([session("s1", .blocked)], on: mac)
        // The same report again is not news.
        #expect(planner.sessions([session("s1", .blocked)], on: mac).isEmpty)
        // Answered here or on another device: the hub reports it working.
        #expect(
            withdrawn(planner.sessions([session("s1", .other)], on: mac)) == ["waiting/\(m)/s1"])
        // A question read after the answer changes nothing.
        #expect(planner.question("1. Yes", session: "s1", machine: mac.id).isEmpty)
        _ = planner.sessions([session("s1", .blocked)], on: mac)
        #expect(withdrawn(planner.sessions([], on: mac)) == ["waiting/\(m)/s1"])
    }

    @Test func readOnlyDeviceGetsNoKeys() {
        var planner = NotificationPlanner()
        _ = planner.sessions([], on: readOnly)
        #expect(
            posted(planner.sessions([session("s1", .blocked)], on: readOnly))[0].actions == .none)
    }

    @Test func finishedOnlyFromAnotherState() {
        var planner = planner()
        let note = try! #require(posted(planner.sessions([session("s1", .done)], on: mac)).first)
        #expect(note.id == "finished/\(m)/s1")
        #expect(note.kind == .finished)
        #expect(note.title == "claude finished")
        #expect(note.actions == .none)
        // A session that appears finished was not seen working.
        #expect(
            posted(planner.sessions([session("s1", .done), session("s2", .done)], on: mac)).isEmpty)
        // Looked at in herdr: no longer done.
        #expect(
            withdrawn(planner.sessions([session("s1", .other)], on: mac)) == ["finished/\(m)/s1"])
    }

    @Test func notWhileInFront() {
        var planner = planner()
        _ = planner.setInFront(.session(machine: mac.id, session: "s1"))
        #expect(planner.sessions([session("s1", .blocked)], on: mac).isEmpty)
        _ = planner.setInFront(.inbox)
        _ = planner.sessions([session("s1", .other)], on: mac)
        #expect(planner.sessions([session("s1", .blocked)], on: mac).isEmpty)
        // The inbox does not list finished sessions.
        #expect(posted(planner.sessions([session("s1", .done)], on: mac)).count == 1)
    }

    @Test func comingInFrontWithdraws() {
        var planner = planner()
        _ = planner.sessions([session("s1", .blocked)], on: mac)
        #expect(planner.setInFront(.bot(machine: mac.id, bot: "x")).isEmpty)
        #expect(withdrawn(planner.setInFront(.inbox)) == ["waiting/\(m)/s1"])
    }

    @Test func failedAnswerSaysWhy() {
        var planner = planner()
        _ = planner.sessions([session("s1", .blocked)], on: mac)
        let note = posted(planner.unanswered(session: "s1", machine: mac.id, problem: "offline"))
        #expect(note.map(\.body) == ["offline"])
        #expect(note.map(\.quiet) == [false])
    }
}

@Suite struct Approvals {
    @Test func eachNewOneWithAllowAndDeny() {
        var planner = NotificationPlanner()
        let notes = posted(planner.approvals([approval(7)], on: mac))
        #expect(notes.map(\.id) == ["approval/\(m)/7"])
        #expect(notes[0].title == "Secretary asks: Run rm")
        #expect(notes[0].body == "rm -rf build")
        #expect(notes[0].actions == .decide)
        #expect(notes[0].target == .approval(machine: mac.id, id: 7))
        #expect(planner.approvals([approval(7)], on: mac).isEmpty)
        #expect(
            posted(planner.approvals([approval(7), approval(8)], on: readOnly))[0].actions == .none)
    }

    @Test func decidedAnywhereIsWithdrawn() {
        var planner = NotificationPlanner()
        _ = planner.approvals([approval(7), approval(8)], on: mac)
        #expect(planner.approvals([approval(8)], on: mac) == [.withdraw(["approval/\(m)/7"])])
    }

    @Test func notWhileTheInboxOrItsBotIsInFront() {
        var planner = NotificationPlanner()
        _ = planner.setInFront(.bot(machine: mac.id, bot: "secretary"))
        #expect(planner.approvals([approval(1)], on: mac).isEmpty)
        #expect(
            posted(planner.approvals([approval(1), approval(2, bot: nil)], on: mac)).count == 1)
        #expect(withdrawn(planner.setInFront(.inbox)) == ["approval/\(m)/2"])
    }
}

@Suite struct Replies {
    @Test func replyAndRoutineAreKindsOfTheirOwn() {
        var planner = NotificationPlanner()
        let reply = posted(
            planner.answered(
                ReplySnapshot(seq: 4, text: "Done.", routine: nil), bot: "sec", title: "Secretary",
                on: mac))
        #expect(reply.map(\.id) == ["reply/\(m)/sec"])
        #expect(reply[0].kind == .replies)
        #expect(reply[0].subtitle == "studio")
        let routine = posted(
            planner.answered(
                ReplySnapshot(seq: 6, text: "3 tasks", routine: "Morning"), bot: "sec",
                title: "Secretary", on: mac))
        #expect(routine.map(\.id) == ["routine/\(m)/sec"])
        #expect(routine[0].kind == .routines)
        #expect(routine[0].subtitle == "Routine: Morning · studio")
        #expect(routine[0].target == .bot(machine: mac.id, bot: "sec"))
    }

    @Test func seenElsewhereWithdrawsUpToThere() {
        var planner = NotificationPlanner()
        _ = planner.answered(
            ReplySnapshot(seq: 4, text: "a", routine: nil), bot: "sec", title: "S", on: mac)
        _ = planner.answered(
            ReplySnapshot(seq: 6, text: "b", routine: "R"), bot: "sec", title: "S", on: mac)
        #expect(
            withdrawn(planner.chatSeen(bot: "sec", upTo: 5, machine: mac.id)) == ["reply/\(m)/sec"])
        #expect(
            withdrawn(planner.chatSeen(bot: "sec", upTo: 6, machine: mac.id)) == [
                "routine/\(m)/sec"
            ])
        // Read on another device before the news got here.
        #expect(
            planner.answered(
                ReplySnapshot(seq: 6, text: "b", routine: nil), bot: "sec", title: "S", on: mac
            ).isEmpty)
        // The conversation started over, and its numbers with it.
        planner.chatCleared(bot: "sec", machine: mac.id)
        #expect(
            posted(
                planner.answered(
                    ReplySnapshot(seq: 2, text: "c", routine: nil), bot: "sec", title: "S", on: mac)
            ).count == 1)
    }

    @Test func notWhileTheChatIsInFront() {
        var planner = NotificationPlanner()
        _ = planner.answered(
            ReplySnapshot(seq: 4, text: "a", routine: nil), bot: "sec", title: "S", on: mac)
        #expect(
            withdrawn(planner.setInFront(.bot(machine: mac.id, bot: "sec"))) == ["reply/\(m)/sec"])
        #expect(
            planner.answered(
                ReplySnapshot(seq: 8, text: "a", routine: nil), bot: "sec", title: "S", on: mac
            ).isEmpty)
    }
}

@Suite struct Notices {
    private let notice = NoticeSnapshot(
        id: 41, title: "Feed", body: "Feed the cat", bot: "sec", botTitle: "Secretary")

    @Test func shownOpenedAndSeen() {
        var planner = NotificationPlanner()
        let note = posted(planner.notice(notice, on: mac))
        #expect(note.map(\.id) == ["notice/\(m)/41"])
        #expect(note[0].subtitle == "Secretary")
        #expect(note[0].target == .bot(machine: mac.id, bot: "sec"))
        #expect(planner.opened("notice/\(m)/41") == [.seenNotice(machine: mac.id, notice: 41)])
        #expect(planner.opened("reply/\(m)/sec").isEmpty)
    }

    @Test func seenElsewhereIsWithdrawnAndNotShownLate() {
        var planner = NotificationPlanner()
        _ = planner.notice(notice, on: mac)
        #expect(planner.noticesSeen([41, 40], machine: mac.id) == [.withdraw(["notice/\(m)/41"])])
        #expect(planner.notice(notice, on: mac).isEmpty)
    }

    @Test func unnumberedNeverReplaceOneAnother() {
        var planner = NotificationPlanner()
        var old = notice
        old.id = 0
        let ids = (posted(planner.notice(old, on: mac)) + posted(planner.notice(old, on: mac))).map(
            \.id)
        #expect(Set(ids).count == 2)
        #expect(planner.opened(ids[0]).isEmpty)
    }
}

@Suite struct Switches {
    @Test func offKindIsNeitherPostedNorRead() {
        var planner = planner(enabled: Set(NotificationKind.allCases).subtracting([.waiting]))
        #expect(planner.sessions([session("s1", .blocked)], on: mac).isEmpty)
        #expect(planner.question("1. Yes", session: "s1", machine: mac.id).isEmpty)
        #expect(posted(planner.sessions([session("s1", .done)], on: mac)).count == 1)
    }

    @Test func switchingOffWithdrawsThatKindOnly() {
        var planner = planner()
        _ = planner.sessions([session("s1", .blocked)], on: mac)
        _ = planner.approvals([approval(3)], on: mac)
        #expect(planner.setEnabled(.waiting, false) == [.withdraw(["waiting/\(m)/s1"])])
        #expect(planner.deliveredIDs == ["approval/\(m)/3"])
        #expect(planner.setEnabled(.waiting, true).isEmpty)
    }

    @Test func machineGoneWithdrawsItsAllAndStartsANewBaseline() {
        var planner = planner()
        _ = planner.sessions([session("s1", .blocked)], on: mac)
        _ = planner.approvals([approval(3)], on: mac)
        #expect(
            Set(withdrawn(planner.machineGone(mac.id))) == ["waiting/\(m)/s1", "approval/\(m)/3"])
        #expect(planner.sessions([session("s1", .blocked)], on: mac).isEmpty)
        #expect(posted(planner.approvals([approval(3)], on: mac)).count == 1)
    }
}
