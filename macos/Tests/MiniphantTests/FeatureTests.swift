import AppKit
import Carbon.HIToolbox
import MphantFFI
import SwiftUI
import Testing

@testable import Miniphant

@Test func explicitLanguagesResolveAndTranslate() {
    #expect(AppLanguage.english.resolved == .en)
    #expect(AppLanguage.japanese.resolved == .ja)
    #expect(AppLanguage.ResolvedLanguage.ja.t("Close", "閉じる") == "閉じる")
}

@MainActor
@Test func menusShowTheCommandKeysOfTheConfiguration() throws {
    func shortcut(_ key: KeyEquivalent, _ modifiers: SwiftUI.EventModifiers) -> KeyboardShortcut {
        KeyboardShortcut(key, modifiers: modifiers, localization: .custom)
    }
    #expect(MenuKey.shortcut("<D-l>") == shortcut("l", .command))
    #expect(MenuKey.shortcut("<D-L>") == shortcut("l", [.command, .shift]))
    #expect(MenuKey.shortcut("<D-S-d>") == shortcut("d", [.command, .shift]))
    #expect(MenuKey.shortcut("<D-A-Left>") == shortcut(.leftArrow, [.command, .option]))
    #expect(MenuKey.shortcut("<D-->") == shortcut("-", .command))
    // The key that types it with shift, as it is drawn on the keyboard.
    if let plain = LatinKeys.shared.plain(of: "}") {
        #expect(MenuKey.shortcut("<D-}>") == shortcut(.init(Character(plain)), [.command, .shift]))
    }
    // These are typed in the windows, not chosen in a menu.
    #expect(MenuKey.shortcut("<C-w>v") == nil)
    #expect(MenuKey.shortcut("<leader>ff") == nil)
}

@MainActor
@Test func aKeyIsReadWithItsShiftInTheCharacter() throws {
    func press(_ code: Int, _ flags: NSEvent.ModifierFlags) throws -> DeskKey? {
        let event = try #require(
            NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: flags, timestamp: 0,
                windowNumber: 0, context: nil, characters: "か", charactersIgnoringModifiers: "か",
                isARepeat: false, keyCode: UInt16(code)))
        return LatinKeys.shared.key(event)
    }
    // Space is where it is on every layout, whatever the input method types.
    #expect(
        try press(kVK_Space, [])
            == DeskKey(code: .char(" "), ctrl: false, alt: false, shift: false, cmd: false))
    #expect(
        try press(kVK_LeftArrow, [.command, .shift])
            == DeskKey(code: .left, ctrl: false, alt: false, shift: true, cmd: true))
    // A Japanese keyboard's keys for the input method are no space.
    #expect(try press(kVK_JIS_Eisu, []) == nil)
    #expect(try press(kVK_JIS_Kana, []) == nil)
    let plain = try #require(LatinKeys.shared.text(UInt16(kVK_ANSI_W), shift: false))
    let shifted = try #require(LatinKeys.shared.text(UInt16(kVK_ANSI_W), shift: true))
    #expect(plain.uppercased() == shifted)
    #expect(LatinKeys.shared.shifted(plain) == shifted)
    #expect(
        try press(kVK_ANSI_W, [.control, .shift])
            == DeskKey(code: .char(shifted), ctrl: true, alt: false, shift: false, cmd: false))
}

@Test func keysInASentenceStandApart() {
    typealias Part = KeyedText.Part
    func parts(_ text: String, _ keys: (UInt32, UInt32)...) -> [Part] {
        KeyedText.parts(of: text, keys: keys.map { DeskSpan(start: $0.0, end: $0.1) })
    }
    #expect(
        parts("dotfiles has ended. ␣bu opens it again", (20, 23))
            == [.words("dotfiles has ended."), .keys("␣bu"), .words("opens it again")])
    #expect(parts("␣aで戻ります", (0, 2)) == [.keys("␣a"), .words("で戻ります")])
    #expect(parts("Copied") == [.words("Copied")])
}

@Test func theWayBackIsNeverLeftOutOfTheStatusLine() {
    // 14 apart, beside what takes 100.
    let count = { MomentRoom.count(of: [50, 50, 50], kept: 1, beside: 100, in: $0) }
    #expect(count(400) == 3)
    #expect(count(291) == 2)
    #expect(count(60) == 1)
    #expect(MomentRoom.count(of: [50], kept: 0, beside: 100, in: 120) == 0)
}

private func folder(_ path: String, _ entries: [FileEntry]) -> Folder {
    Folder(path: path, entries: entries, truncated: false)
}

@Test func aFolderLeadsUpAndIntoWhatItHolds() {
    let text = DeskTexts.folder(
        folder(
            "src/desk",
            [
                FileEntry(name: "keys", kind: .folder, size: nil),
                FileEntry(name: "lib.rs", kind: .file, size: 9),
                FileEntry(name: "out", kind: .link, size: nil),
            ]), in: .en)
    #expect(text.lines.map(\.text) == ["../", "keys/", "lib.rs", "out"])
    #expect(text.lines.map(\.gutter) == ["1", "2", "3", "4"])
    #expect(text.lines.map(\.detail.isEmpty) == [true, true, false, true], "a file has its size")
    #expect(
        text.lines.map(\.target) == [
            .folder(path: "src"), .folder(path: "src/desk/keys"),
            .file(path: "src/desk/lib.rs", line: nil), nil,
        ])
    let top = DeskTexts.folder(folder("", []), in: .en)
    #expect(top.lines.map(\.text) == ["This folder is empty"])
}

@Test func aFileHasItsLineNumbersBesideIt() {
    let file = FileText(
        path: "a", size: 4,
        body: .text(text: (1...10).map { "l\($0)" }.joined(separator: "\r\n") + "\n"))
    let lines = DeskTexts.file(file, in: .en).lines
    #expect(lines.count == 10)
    #expect(lines[0].gutter == " 1" && lines[0].text == "l1")
    #expect(lines[9].gutter == "10" && lines[9].text == "l10")
}

@Test func whatIsNoTextToShowIsOffered() {
    func offer(_ path: String, _ body: FileBody) -> DeskTarget? {
        let text = DeskTexts.file(FileText(path: path, size: 40 << 20, body: body), in: .en)
        return text.lines[Int(text.line)].target
    }
    #expect(offer("a/logo.zip", .binary) == .save(path: "a/logo.zip"))
    #expect(offer("Ann's log", .tooLarge) == .run(line: #"!less -- 'Ann'\''s log'"#))
    #expect(DeskTexts.body(of: Data("一行\n".utf8)) == .text(text: "一行\n"))
    #expect(DeskTexts.body(of: Data([0x50, 0x4b, 0])) == .binary)
}

@Test func whatIsSavedTakesNoFilesPlace() throws {
    let folder = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: folder) }
    let files = try ["one", "two", "three"].map {
        try Downloads.keep(Data($0.utf8), as: "a.tar.gz", in: folder)
    }
    #expect(files.map(\.lastPathComponent) == ["a.tar.gz", "a.tar 2.gz", "a.tar 3.gz"])
    #expect(try String(contentsOf: files[0], encoding: .utf8) == "one")
    let marks = try files[2].resourceValues(forKeys: [.quarantinePropertiesKey])
    #expect(marks.quarantineProperties != nil, "macOS asks before it opens it")
}

@Test func aChangeOpensItsFileAtItsLine() {
    let changes = Changes(
        files: [
            FileDiff(
                path: "new.rs", oldPath: "old.rs", added: 1, removed: 1, binary: false,
                tooLarge: false,
                hunks: [
                    DiffHunk(
                        header: "@@ -9,2 +9,2 @@",
                        lines: [
                            DiffLine(kind: .kept, old: 9, new: 9, text: "a"),
                            DiffLine(kind: .removed, old: 10, new: nil, text: "b"),
                            DiffLine(kind: .added, old: nil, new: 10, text: "c"),
                        ])
                ])
        ], turns: [])
    let lines = DeskTexts.changes(changes, turn: nil, in: .en).lines
    let heading = lines.first { $0.kind == .heading }
    #expect(heading?.text == "old.rs → new.rs")
    #expect(heading?.added == 1 && heading?.removed == 1)
    #expect(heading?.target == .file(path: "new.rs", line: nil))
    #expect(lines.first { $0.kind == .hunk }?.target == .file(path: "new.rs", line: 9))
    #expect(lines.suffix(3).map(\.gutter) == [" 9  9  ", "10    −", "   10 +"])
    #expect(lines.suffix(3).map(\.text) == ["a", "b", "c"], "the marks are no part of the code")
    #expect(lines.last?.target == .file(path: "new.rs", line: 10))
}

private func said(_ seq: UInt64, _ role: ChatRole, _ text: String, step: Step? = nil)
    -> ChatMessage
{
    ChatMessage(
        seq: seq, at: Int64(seq), role: role, text: text, done: true, failed: false, step: step)
}

private func step(_ kind: StepKind, _ target: String) -> Step {
    Step(kind: kind, title: "It", target: target, added: nil, removed: nil, tookMs: nil)
}

@MainActor
@Test func aConversationsBlocksKeepTheNumbersOfTheirMessages() {
    let messages = [
        said(3, .user, "Do it"), said(4, .action, "", step: step(.edit, "a")),
        said(5, .action, "", step: step(.run, "b")),
        said(7, .agent, "Done:\n```sh\nls\n```"),
    ]
    let blocks = Entry.grouping(messages, running: false).map(\.block)
    #expect(blocks.map(\.seq) == [3, 4, 7])
    #expect(blocks.map(\.user) == [true, false, false])
    #expect(blocks.map(\.folds) == [false, true, false])
    #expect(blocks[1].steps.map(\.seq) == [4, 5] && blocks[1].steps.map(\.target) == ["a", "b"])
    #expect(blocks[1].tookMs == 3000)
    #expect(blocks[2].code == ["ls"])
    // While the turn runs the latest step is on show, right below the others.
    let running = Entry.grouping(Array(messages.dropLast()), running: true)
    #expect(running.map(\.block.folds) == [false, true, false])
    #expect(running.map(\.block.steps.count) == [0, 1, 1])
    #expect(running.map(\.joins) == [false, false, true])
}

@MainActor
@Test func aSessionsStepsStandUnderWhatWasAsked() {
    let messages = [
        said(1, .user, "One"), said(2, .action, "", step: step(.read, "a")),
        said(3, .agent, "Hm."), said(5, .action, "", step: step(.run, "b")),
        said(6, .agent, "Done."), said(7, .user, "Two"), said(8, .agent, "Nothing to do."),
        said(9, .user, "Three"), said(10, .action, "", step: step(.run, "c")),
    ]
    let turns = Turn.starting(in: Entry.grouping(messages, running: true))
    // Two rows of steps with words between them are one turn; one without
    // steps has no head.
    #expect(turns.keys.sorted() == [2, 10])
    #expect(turns[2] == Turn(text: "One", at: 1, steps: 2, tookMs: 2000))
    #expect(turns[10] == Turn(text: "Three", at: 9, steps: 1, tookMs: nil))
}

@MainActor
@Test func everyIconTheAppNamesIsThere() {
    Icons.folder =
        URL(filePath: #filePath).appending(path: "../../../Resources/icons")
        .standardizedFileURL
    #expect(Glyph.allCases.filter { !Icons.has($0.rawValue) } == [])
    let kinds: [StepKind] = [
        .run, .read, .edit, .search, .web, .agent, .plan, .ask, .compact, .tool,
    ]
    #expect(kinds.map(stepIcon(kind:)).filter { !Icons.has($0) } == [])
    let commands = Desk(saved: nil).commands().compactMap(\.icon)
    #expect(!commands.isEmpty)
    #expect(Set(commands).filter { !Icons.has($0) } == [])
    #expect(Icons.has(agentIcon(harness: nil)) && !Icons.has(agentIcon(harness: "unheard-of")))
}

@Test func linksOfOthersOpenOnlyPagesAndMail() throws {
    for link in ["https://example.com", "HTTP://example.com", "mailto:ann@example.com"] {
        #expect(WebLink.allows(try #require(URL(string: link))))
    }
    for link in [
        "file:///Applications/Calculator.app", "smb://host/share", "shortcuts://run-shortcut",
        "mphant://pair/x", "//example.com", "javascript:alert(1)",
    ] {
        #expect(!WebLink.allows(try #require(URL(string: link))))
    }
}

@MainActor
@Test func aNotificationAnswersOnlyWhatCanBeChosen() {
    let question = Question(
        kind: .approval, title: nil, text: "", code: "rm -rf target",
        choices: [
            Choice(label: "Yes", detail: nil, kind: .allow, keys: ["y"], writes: false),
            Choice(label: "No, and say why", detail: nil, kind: .deny, keys: ["n"], writes: true),
        ], seen: "a")
    #expect(AppModel.keys(answering: question, with: "1") == ["y"])
    #expect(AppModel.keys(answering: question, with: "2") == nil)
    #expect(AppModel.keys(answering: question, with: "3") == nil)
    #expect(AppModel.keys(answering: question, with: "0") == nil)
}

@MainActor
@Test func aQuestionIsForgottenOnceItsSessionWaitsNoMore() {
    func session(_ id: String, _ status: SessionStatus) -> Session {
        Session(
            id: id, agent: nil, name: "", status: status, title: nil, cwd: nil, chat: false,
            repo: nil, branch: nil, activeAt: nil, changes: nil, conversation: nil, model: nil,
            effort: nil, pinned: false)
    }
    let question = Question(
        kind: .approval, title: nil, text: "", code: nil, choices: [], seen: "a")
    let (mac, other) = (UUID(), UUID())
    let waits = SessionRef(machine: mac, session: "1")
    let works = SessionRef(machine: mac, session: "2")
    let ended = SessionRef(machine: mac, session: "3")
    let elsewhere = SessionRef(machine: other, session: "2")
    let asked = [waits: question, works: question, ended: question, elsewhere: question]
    let left = AppModel.stillAsked(
        asked, on: mac, by: [session("1", .blocked), session("2", .working)])
    #expect(Set(left.keys) == [waits, elsewhere])
}

@MainActor
@Test func machinesThatCameAlongAreNamed() {
    #expect(AppModel.addedToo(["studio"], in: .en) == "studio was added too")
    #expect(
        AppModel.addedToo(["studio", "build-01"], in: .en) == "studio, build-01 were added too")
    #expect(AppModel.addedToo(["studio", "build-01"], in: .ja) == "studio、build-01も追加しました")
}
