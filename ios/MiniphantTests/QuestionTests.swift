import Foundation
import MphantFFI
import NotificationRules
import Testing
import UIKit
import UserNotifications

@testable import Miniphant

private func choice(_ label: String, _ kind: ChoiceKind = .pick, detail: String? = nil, writes: Bool = false)
    -> Choice
{
    Choice(label: label, detail: detail, kind: kind, keys: [label], writes: writes)
}

private func approval(_ text: String = "", code: String?, _ choices: [Choice] = []) -> Question {
    Question(kind: .approval, title: nil, text: text, code: code, choices: choices, seen: "x")
}

struct QuestionTests {
    @Test(arguments: [
        ("npm install --save-dev vite", false),
        ("git commit -m 'x'\n- one more", false),
        ("@@ -1,2 +1,2 @@\n-old\n+new", true),
        ("41   fn drop() {\n42 - old();\n42 + new();", true),
        ("+new\n-old", true),
        ("ls -la", false),
    ])
    func aChangeIsToldFromACommand(code: String, patch: Bool) {
        #expect(Question.isPatch(code) == patch)
    }

    @Test func theAgentsOwnAskingIsLeftOut() {
        let whole = "Fetches a page\nDo you want to proceed?"
        #expect(approval(whole, code: "curl a").explanation == "Fetches a page")
        #expect(approval("Do you want to proceed?", code: "curl a").explanation == nil)
        // Without a command it is all that says what this is about.
        #expect(approval("Read outside the folder?", code: nil).explanation == "Read outside the folder?")
    }

    @Test func anApprovalsButtonsBeginWithWhatAllowsOnce() {
        let question = approval(
            code: "ls",
            [choice("No", .deny), choice("Other"), choice("Always", .allowMore), choice("Yes", .allow)])
        #expect(question.buttons.map(\.label) == ["Yes", "Always", "Other", "No"])
    }

    @Test func aRecommendationIsATagAndNotPartOfTheName() {
        #expect(choice("Opus (recommended)").isRecommended)
        #expect(choice("Opus (Recommended)").name == "Opus")
        #expect(choice("Opus", detail: "The best (recommended)").explanation == "The best")
        #expect(!choice("The recommended one").isRecommended)
    }
}

struct AskedLayoutTests {
    @Test func theAnswersStayOnShowUnderACommandOfAnyLength() {
        #expect(AskedLayout.heights(asked: 100, answers: 160, room: 500) == (100, 160))
        #expect(AskedLayout.heights(asked: 9000, answers: 160, room: 500) == (340, 160))
        // Answers that are long themselves leave the command its place.
        #expect(AskedLayout.heights(asked: 9000, answers: 900, room: 500) == (300, 200))
        #expect(AskedLayout.heights(asked: 100, answers: 900, room: 500) == (100, 400))
    }

    @Test func atAnySizeOfTheTextThreeLinesOfTheCommandShow() {
        // The answers scroll in what the command leaves them.
        #expect(
            AskedLayout.heights(asked: 9000, answers: 900, room: 500, command: 380) == (380, 120))
        // A command of one line needs no more than it has.
        #expect(
            AskedLayout.heights(asked: 330, answers: 900, room: 500, command: 380) == (330, 170))
        #expect(!AskedLayout.isLow(500, command: 380, answer: 120))
        // No room for that and an answer: both scroll as one.
        #expect(AskedLayout.isLow(499, command: 380, answer: 120))
        // Without a command there is nothing to keep in sight.
        #expect(!AskedLayout.isLow(100, command: 0, answer: 120))
    }
}

@MainActor
struct StandingTests {
    private let standing = Standing(after: .milliseconds(200))
    private let question = approval(code: "ls", [choice("Yes", .allow)])

    private func settle(_ question: Question) async throws {
        while !standing.takes(question) { try await Task.sleep(for: .milliseconds(5)) }
    }

    @Test(.timeLimit(.minutes(1)))
    func aTapCountsOnceTheQuestionHasStoodAWhile() async throws {
        #expect(Standing().takes(nil) == false)
        let since = ContinuousClock.now
        standing.show(question)
        #expect(!standing.takes(question))
        try await settle(question)
        #expect(ContinuousClock.now - since >= .milliseconds(200))
        // Read again, it is the same.
        standing.show(question)
        #expect(standing.takes(question))
        standing.show(nil)
        #expect(!standing.takes(question))
    }

    @Test(.timeLimit(.minutes(1)))
    func anotherQuestionOrOtherAnswersBeginAnew() async throws {
        standing.show(question)
        try await settle(question)
        for other in [
            approval(code: "rm -rf /", question.choices),
            approval(code: "ls", [choice("Yes, always", .allowMore)] + question.choices),
        ] {
            // Also before the card has heard of it.
            #expect(!standing.takes(other))
            standing.show(other)
            #expect(!standing.takes(other) && !standing.takes(question))
            try await settle(other)
        }
    }

    @Test(.timeLimit(.minutes(1)))
    func inAnotherPlaceItBeginsAnew() async throws {
        standing.show(question)
        try await settle(question)
        let since = ContinuousClock.now
        standing.move(to: CGRect(x: 0, y: 90, width: 300, height: 100))
        #expect(!standing.takes(question))
        try await settle(question)
        #expect(ContinuousClock.now - since >= .milliseconds(200))
        standing.move(to: CGRect(x: 0, y: 90.4, width: 300, height: 100))
        #expect(standing.takes(question))
    }

    /// The card in a list, and its answers in a part that scrolls as well.
    @Test func scrollingIsNoOtherPlaceButARowAboveIs() {
        let list = UIScrollView(frame: CGRect(x: 0, y: 100, width: 300, height: 400))
        let card = UIView(frame: CGRect(x: 0, y: 200, width: 300, height: 300))
        let part = UIScrollView(frame: CGRect(x: 10, y: 20, width: 280, height: 100))
        let probe = PlaceProbe.Probe(frame: CGRect(x: 0, y: 30, width: 280, height: 200))
        let screen = UIView(frame: CGRect(x: 0, y: 0, width: 300, height: 600))
        screen.addSubview(list)
        list.addSubview(card)
        card.addSubview(part)
        part.addSubview(probe)
        let place = probe.place
        #expect(place == CGRect(x: 10, y: 350, width: 280, height: 200))
        list.contentOffset.y = 120
        part.contentOffset.y = 40
        #expect(probe.place == place)
        card.frame.origin.y += 60
        #expect(probe.place == place.offsetBy(dx: 0, dy: 60))
    }
}

@MainActor
struct QuestionReaderTests {
    @Test func oneAsksForAllWhoLook() async throws {
        let reader = QuestionReader(every: .milliseconds(5))
        var (list, screen) = (0, 0)
        let onList = Task {
            await reader.read {
                list += 1
                return nil
            }
        }
        try await until { list > 2 }
        let onScreen = Task {
            await reader.read {
                screen += 1
                return nil
            }
        }
        try await until { screen > 0 }
        let before = list
        try await until { screen > 5 }
        #expect(list == before)

        // Back on the list, which goes on.
        onScreen.cancel()
        await onScreen.value
        try await until { list > before + 2 }
        onList.cancel()
        await onList.value
        let last = (list, screen)
        try await Task.sleep(for: .milliseconds(50))
        #expect((list, screen) == last)
    }

    @Test func whatComesOnShowIsReadAtOnce() async throws {
        let reader = QuestionReader(every: .seconds(3600))
        var asked = 0
        let ask: @MainActor () async throws -> Question? = {
            asked += 1
            return approval(code: "ls \(asked)")
        }
        let list = Task { await reader.read(ask) }
        try await until { reader.question?.code == "ls 1" }
        let screen = Task { await reader.read(ask) }
        try await until { reader.question?.code == "ls 2" }
        list.cancel()
        screen.cancel()
    }
}

@MainActor
struct NotificationAnswerTests {
    private let question = approval(
        code: "ls",
        [
            choice("No, and tell it why", .deny, writes: true), choice("Yes", .allow),
            choice("Yes, but", .pick, writes: true),
        ])

    /// The buttons stand in another order than the agent's list; a press has
    /// to give the answer that is written on it.
    @Test func aButtonGivesTheAnswerWrittenOnIt() throws {
        for action in Notifier.category("c", question).actions {
            let response = try #require(Notifier.response(to: action.identifier, words: nil))
            guard case .answer(let index, _) = response else {
                Issue.record("\(action.title) answers nothing")
                continue
            }
            #expect(question.choices[index].name == action.title)
        }
    }

    @Test func aRefusalIsOneTapAndOwnWordsAreAskedFor() {
        let actions = Notifier.category("c", question).actions
        #expect(actions.map(\.title) == ["Yes", "Yes, but", "No, and tell it why"])
        #expect(actions.map { $0 is UNTextInputNotificationAction } == [false, true, false])
        // Nobody answers for the user from a locked phone.
        #expect(actions.allSatisfy { $0.options.contains(.authenticationRequired) })
    }

    @Test func atMostFourAnswersFit() {
        let many = Question(
            kind: .question, title: nil, text: "Which?", code: nil,
            choices: (1...6).map { choice("\($0)") }, seen: "x")
        #expect(Notifier.category("c", many).actions.map(\.title) == ["1", "2", "3", "4"])
    }

    @Test func aNotificationThatDoesNotShowAllHasNoAnswers() throws {
        let name = "NotificationWholeTests"
        let defaults = try #require(UserDefaults(suiteName: name))
        defer { defaults.removePersistentDomain(forName: name) }
        let preferences = Preferences(defaults)
        func answers(_ question: Question) -> Bool {
            AppModel.answerable(question, .answer, preferences) != nil
        }
        let yes = choice("Yes", .allow)
        #expect(answers(approval(code: "rm -rf target/", [yes])))
        let long = [
            String(repeating: "a", count: 300), String(repeating: "消す", count: 60),
            (1...7).map { "rm \($0)" }.joined(separator: "\n"),
        ]
        for code in long { #expect(!answers(approval(code: code, [yes])), "\(code)") }
        #expect(!answers(approval(code: "ls", [choice(long[0], .allowMore)])))
        #expect(!answers(approval(code: "ls", [choice("Always", .allowMore, detail: "rm")])))
        var cut = approval(code: "ls", [yes])
        cut.cut = true
        #expect(!answers(cut))
    }

    /// Its beginning, never its end alone, and a word that there is more.
    @Test func aNotificationBeginsWhereTheCommandDoes() {
        let command = "rm -rf target/ && " + String(repeating: "x", count: 500)
        let lines = approval(code: command).notice.text.split(separator: "\n").map(String.init)
        #expect(command.hasPrefix(lines[0]) && lines.count == 2)
        #expect(lines[0].count == 5 * 36)
        #expect(approval(code: "ls\n\npwd").notice.text == "ls\npwd")
        // The planner keeps the last six lines: more would lose the first.
        let many = approval(code: (1...40).map { "step \($0)" }.joined(separator: "\n")).notice.text
        #expect(many.hasPrefix("step 1\n") && many.split(separator: "\n").count == 6)
        var cut = approval(code: command)
        cut.cut = true
        #expect(cut.notice.text.split(separator: "\n").count == 2)
        #expect(!cut.notice.text.hasPrefix("rm"))
    }

    /// The title is one line: of a long question it would show the beginning,
    /// over the same words again.
    @Test func aNotificationSaysAQuestionOnce() {
        let question = Question(
            kind: .question, title: "Database", text: "Where should they be kept?", code: nil,
            choices: [choice("SQLite")], seen: "x")
        #expect(question.noticeTitle == nil)
        #expect(question.notice.text == "Where should they be kept?")
        #expect(approval(code: "ls").noticeTitle?.isEmpty == false)
    }

    @Test func whatANotificationHasNoRoomForIsOneTapAway() throws {
        let show = try #require(Notifier.showAll.actions.first)
        #expect(Notifier.response(to: show.identifier, words: nil) == .showAll)
        #expect(show.options.contains(.foreground))
    }

    /// Whoever holds the phone could answer past the app's own lock.
    @Test func withTheAppLockThereIsNothingToAnswerWith() throws {
        let name = "NotificationAnswerTests"
        let defaults = try #require(UserDefaults(suiteName: name))
        defer { defaults.removePersistentDomain(forName: name) }
        let preferences = Preferences(defaults)
        #expect(AppModel.answerable(question, .answer, preferences) == question)
        preferences.locksApp = true
        #expect(AppModel.answerable(question, .answer, preferences) == nil)
    }
}

@MainActor
struct CodeLinesTests {
    @Test func aLongOutputIsLaidOutInPiecesWithoutLosingALine() {
        let lines = (1...250).map { "line \($0)" }
        let blocks = CodeLines.blocks(of: lines)
        #expect(blocks.map(\.lines.count) == [100, 100, 50])
        #expect(blocks.flatMap(\.lines) == lines)
    }

    @Test func whatChangedStandsApart() {
        let blocks = CodeLines.blocks(of: [
            "@@ -1,3 +1,3 @@", " one", "-two", "-three", "+drei", " four",
        ])
        #expect(blocks.map(\.sign) == [nil, "-", "+", nil])
        #expect(blocks[1].lines == ["-two", "-three"])
    }
}
