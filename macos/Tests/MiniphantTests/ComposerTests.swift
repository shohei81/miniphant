import AppKit
import MphantFFI
import SwiftUI
import Testing

@testable import Miniphant

/// A composer in a window of its own, and what it told.
@MainActor
private final class Bench {
    let view = ComposerText()
    let window: NSWindow
    var written: [String] = []
    var composed: [String] = []
    var dropped: [ComposerDrop] = []

    init() {
        view.setFrameSize(NSSize(width: 400, height: 100))
        window = NSWindow(
            contentRect: view.frame, styleMask: .borderless, backing: .buffered, defer: true)
        window.contentView = view
        view.actions = ComposerActions(
            written: { [unowned self] in written.append("\($0)|\($1)") },
            compose: { [unowned self] in composed.append("\($0) \($1)") }, ground: {},
            run: { _ in }, compact: {}, offer: { _ in }, send: {}, attach: {}, detach: { _ in },
            open: { _ in },
            drop: { [unowned self] in dropped += $0 })
    }

    func show(
        _ text: String, revision: UInt32, cursor: UInt32, insert: Bool, selected: DeskSpan? = nil,
        focused: Bool = true, session: String? = nil
    ) {
        view.show(
            DeskComposer(
                draft: 1, text: text, revision: revision, cursor: cursor, selected: selected,
                insert: insert, placeholder: "", attachments: [], strip: [], about: [],
                working: false,
                offers: nil),
            of: session.map { DeskSessionRef(machine: "m", session: $0) }, focused: focused,
            theme: .light)
    }

    func settle() async {
        for _ in 0..<50 where window.firstResponder !== view { await Task.yield() }
    }

    func type(_ text: String) {
        view.insertText(text, replacementRange: NSRange(location: NSNotFound, length: 0))
    }
}

@MainActor
@Test func composerTellsWhatIsWritten() async {
    let bench = Bench()
    bench.show("", revision: 1, cursor: 0, insert: true)
    await bench.settle()
    #expect(bench.window.firstResponder === bench.view)
    #expect(bench.written.isEmpty)
    bench.type("a👩‍💻")
    // Offsets are Unicode scalars: the emoji is three.
    #expect(bench.written.last == "a👩‍💻|4")

    // The desk repeats what it was told: the field stays as it is.
    bench.type("b")
    bench.show("a👩‍💻", revision: 1, cursor: 4, insert: true)
    #expect(bench.view.string == "a👩‍💻b")
    // It took an offer: its text and cursor count.
    let told = bench.written.count
    bench.show("/model ", revision: 2, cursor: 7, insert: true)
    #expect(bench.view.string == "/model ")
    #expect(bench.view.selectedRange() == NSRange(location: 7, length: 0))
    #expect(bench.written.count == told)
}

/// Whoever hears of a new text may ask at once how tall the field is, as SwiftUI does.
/// In the middle of a change that ends the app.
@MainActor
@Test func theFieldIsMeasuredOnlyWhenAChangeIsDone() async {
    let bench = Bench()
    var heights: [CGFloat] = []
    bench.view.actions = ComposerActions(
        written: { text, _ in
            bench.written.append(text)
            heights.append(bench.view.height(for: 300))
        }, compose: { _, _ in }, ground: {}, run: { _ in }, compact: {}, offer: { _ in },
        send: {}, attach: {}, detach: { _ in }, open: { _ in }, drop: { _ in })
    bench.show("", revision: 1, cursor: 0, insert: true)
    await bench.settle()
    let none = NSRange(location: NSNotFound, length: 0)
    bench.type("one")
    bench.type("\ntwo")
    #expect(heights.last ?? 0 > heights[0], "the height is that of the new text")
    bench.view.setSelectedRange(NSRange(location: 0, length: 3))
    bench.type("one")
    #expect(bench.written.last == "one\ntwo")
    bench.view.setMarkedText(
        "かん", selectedRange: NSRange(location: 2, length: 0), replacementRange: none)
    bench.type("漢")
    #expect(bench.written.last == "one漢\ntwo")
    bench.view.deleteBackward(nil)
    #expect(bench.written.last == "one\ntwo")
    bench.view.setSelectedRange(NSRange(location: 3, length: 4))
    bench.view.delete(nil)
    #expect(bench.written.last == "one")
    #expect(heights.last == heights[0])
    bench.view.breakUndoCoalescing()
    bench.view.undoManager?.undo()
    #expect(bench.written.last == bench.view.string && bench.view.string != "one")
    // A cursor that only moves is told still.
    let told = bench.written.count
    bench.view.setSelectedRange(NSRange(location: 1, length: 0))
    #expect(bench.written.count == told + 1)
}

@MainActor
@Test func composerLeavesInputMethodsAlone() async {
    let bench = Bench()
    bench.show("", revision: 1, cursor: 0, insert: true)
    await bench.settle()
    bench.view.setMarkedText(
        "かん", selectedRange: NSRange(location: 2, length: 0),
        replacementRange: NSRange(location: NSNotFound, length: 0))
    #expect(DeskField.isComposing(in: bench.window))
    // Something else changed meanwhile, such as what the agent says.
    bench.show("", revision: 1, cursor: 0, insert: true)
    #expect(bench.view.string == "かん")
    #expect(bench.written.isEmpty)
    bench.type("漢")
    #expect(bench.written.last == "漢|1")
    #expect(!DeskField.isComposing(in: bench.window))
}

/// The first words are written while the agent starts: when it is there, and
/// when it says what stands in its own field, half a word must go on.
@MainActor
@Test func aWordBeingComposedOutlivesTheStartOfItsSession() async {
    let bench = Bench()
    bench.show("", revision: 0, cursor: 0, insert: true)
    await bench.settle()
    bench.type("これは")
    let none = NSRange(location: NSNotFound, length: 0)
    bench.view.setMarkedText(
        "にほんg", selectedRange: NSRange(location: 4, length: 0), replacementRange: none)
    bench.show("これは", revision: 0, cursor: 3, insert: true, session: "1")
    bench.show("別の文", revision: 5, cursor: 3, insert: true, session: "1")
    #expect(bench.view.string == "これはにほんg")
    #expect(DeskField.isComposing(in: bench.window))
    bench.type("日本語")
    #expect(bench.view.string == "これは日本語")
    #expect(bench.written.last == "これは日本語|6")
    // The desk repeats that; nothing of what it said meanwhile comes back.
    bench.show("これは日本語", revision: 5, cursor: 6, insert: true, session: "1")
    #expect(bench.view.string == "これは日本語")

    // Another session in the same window has a message of its own, also when
    // both were changed equally often.
    bench.view.setMarkedText(
        "か", selectedRange: NSRange(location: 1, length: 0), replacementRange: none)
    bench.show("two", revision: 5, cursor: 3, insert: true, session: "2")
    #expect(bench.view.string == "two" && !bench.view.hasMarkedText())
}

@MainActor
@Test func aMessageSentByClickTakesTheHalfWordAlong() async {
    let bench = Bench()
    bench.show("", revision: 0, cursor: 0, insert: true)
    await bench.settle()
    bench.view.setMarkedText(
        "はい", selectedRange: NSRange(location: 2, length: 0),
        replacementRange: NSRange(location: NSNotFound, length: 0))
    bench.view.finishComposing()
    #expect(!bench.view.hasMarkedText())
    #expect(bench.written.last == "はい|2")
}

@MainActor
@Test func composerTakesNoKeysInNormalMode() async throws {
    let bench = Bench()
    bench.show("one two", revision: 1, cursor: 4, insert: false)
    await bench.settle()
    let key = try #require(
        NSEvent.keyEvent(
            with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0,
            windowNumber: bench.window.windowNumber, context: nil, characters: "x",
            charactersIgnoringModifiers: "x", isARepeat: false, keyCode: 7))
    bench.view.keyDown(with: key)
    #expect(bench.view.string == "one two")
    #expect(bench.view.inputContext == nil)

    // Insert begins where the desk's cursor is.
    bench.show("one two", revision: 1, cursor: 4, insert: true)
    bench.type("x")
    #expect(bench.written.last == "one xtwo|5")
}

@MainActor
@Test func composerPastesInEveryMode() async throws {
    let bench = Bench()
    let board = NSPasteboard(name: .init("miniphant-test-\(UUID().uuidString)"))
    defer { board.releaseGlobally() }
    board.clearContents()
    board.setString("two\r\nlines", forType: .string)
    bench.show("日本語", revision: 1, cursor: 1, insert: false)
    bench.view.paste(from: board)
    #expect(bench.written == ["日two\nlines本語|10"])
    bench.show(
        "日本語", revision: 2, cursor: 1, insert: false, selected: DeskSpan(start: 0, end: 2))
    bench.view.paste(from: board)
    #expect(bench.written.last == "two\nlines語|9")

    // Pictures and files go along with the message instead.
    let picture = NSImage(size: NSSize(width: 2, height: 2), flipped: false) {
        NSColor.red.setFill()
        $0.fill()
        return true
    }
    board.clearContents()
    board.setData(try #require(picture.tiffRepresentation), forType: .tiff)
    bench.view.paste(from: board)
    guard case .data(let png, let name)? = bench.dropped.first else {
        Issue.record("no picture")
        return
    }
    #expect(png.starts(with: [0x89, 0x50, 0x4E, 0x47]) && name == "image.png")
    let file = URL(fileURLWithPath: "/tmp/計画.md")
    board.clearContents()
    board.writeObjects([file as NSURL])
    bench.view.paste(from: board)
    #expect(bench.dropped.last == .file(file))
    #expect(bench.written.count == 2)
}

@MainActor
@Test func clickOutsideInsertGoesToTheDesk() async throws {
    let bench = Bench()
    bench.show("日本語 text", revision: 1, cursor: 0, insert: false)
    func event(_ type: NSEvent.EventType, x: CGFloat) throws -> NSEvent {
        try #require(
            NSEvent.mouseEvent(
                with: type, location: bench.view.convert(CGPoint(x: x, y: 8), to: nil),
                modifierFlags: [], timestamp: 0, windowNumber: bench.window.windowNumber,
                context: nil, eventNumber: 0, clickCount: 1, pressure: 1))
    }
    bench.view.mouseDown(with: try event(.leftMouseDown, x: 16))
    bench.view.mouseDragged(with: try event(.leftMouseDragged, x: 34))
    #expect(bench.composed == ["1 false", "2 true"])
}

@MainActor
@Test func composerGrowsWithItsText() {
    let bench = Bench()
    bench.show("", revision: 1, cursor: 0, insert: true)
    let line = bench.view.height(for: 400)
    bench.show("a\n日本語\n", revision: 2, cursor: 0, insert: true)
    #expect(bench.view.height(for: 400) == line * 3)
}

/// The letter under the block cursor takes the colour of the panel, and the one
/// it left its own again.
@MainActor
@Test func theLetterUnderTheCursorIsPaintedWhereverTheDeskPutsIt() {
    let bench = Bench()
    func painted() -> [Int] {
        (0..<3).filter {
            bench.view.layoutManager?.temporaryAttribute(
                .foregroundColor, atCharacterIndex: $0, effectiveRange: nil) != nil
        }
    }
    bench.show("abc", revision: 1, cursor: 0, insert: false)
    #expect(painted() == [0])
    bench.show("abc", revision: 1, cursor: 2, insert: false)
    #expect(painted() == [2])
    // Text of the same length, with the cursor where it was.
    bench.show("xyz", revision: 2, cursor: 2, insert: false)
    #expect(painted() == [2])
    bench.show("xyz", revision: 2, cursor: 2, insert: false, focused: false)
    #expect(painted() == [])
}

/// The composer as a conversation shows it: at the foot of a window, as tall as
/// its text, with a desk that repeats what it is told.
@MainActor
private final class Foot {
    @Observable final class Said {
        var text = ""
        var cursor: UInt32 = 0
        var revision: UInt32 = 1
        var insert = true
        var about = "omp"
    }

    private struct Shown: View {
        let said: Said

        var body: some View {
            VStack(spacing: 0) {
                Color.clear
                DeskComposerView(
                    composer: DeskComposer(
                        draft: 1,
                        text: said.text, revision: said.revision, cursor: said.cursor,
                        selected: nil, insert: said.insert, placeholder: "", attachments: [],
                        strip: [], about: [said.about], working: false, offers: nil),
                    session: nil, icon: nil, focused: true, limit: 240,
                    actions: ComposerActions(
                        written: { (said.text, said.cursor) = ($0, UInt32($1)) },
                        compose: { _, _ in }, ground: {}, run: { _ in }, compact: {},
                        offer: { _ in },
                        send: {}, attach: {},
                        detach: { _ in }, open: { _ in }, drop: { _ in }))
            }
            .environment(\.theme, .light)
        }
    }

    let said = Said()
    let window: NSWindow
    let field: ComposerText

    init() throws {
        window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 420, height: 400), styleMask: .borderless,
            backing: .buffered, defer: true)
        let host = NSHostingView(rootView: Shown(said: said))
        window.contentView = host
        host.layoutSubtreeIfNeeded()
        func find(in view: NSView) -> ComposerText? {
            view as? ComposerText ?? view.subviews.lazy.compactMap(find).first
        }
        field = try #require(find(in: host))
    }

    /// As long as SwiftUI and the field take to answer each other: until nothing
    /// has moved four times in a row, which takes longer beside other tests.
    func settle() async throws {
        var (still, last) = (0, NSRect.zero)
        for _ in 0..<100 where still < 4 {
            try await Task.sleep(for: .milliseconds(10))
            window.contentView?.layoutSubtreeIfNeeded()
            still = field.visibleRect == last ? still + 1 : 0
            last = field.visibleRect
        }
    }

    /// The beginning of the text is on show, and its end.
    var showsAll: Bool {
        let shown = field.visibleRect
        return shown.contains(NSPoint(x: 0, y: 0)) && shown.height >= field.frame.height
            && shown.width >= field.frame.width
    }

    var lines: Int { Int((field.visibleRect.height / TextStyle.chat.lineHeight).rounded()) }
}

@MainActor
@Test func whatWasWrittenStaysOnShowWhenTheTextWraps() async throws {
    let foot = try Foot()
    try await foot.settle()
    let none = NSRange(location: NSNotFound, length: 0)
    for word in "a text that is so long that it has to go on in a second line and a third one"
        .split(separator: " ")
    {
        foot.field.insertText("\(word) ", replacementRange: none)
        try await foot.settle()
        #expect(foot.showsAll, "after “\(word)”, \(foot.field.visibleRect)")
    }
    #expect(foot.lines >= 2)
}

@MainActor
@Test func whatWasWrittenStaysOnShowWhileAnInputMethodComposes() async throws {
    let foot = try Foot()
    try await foot.settle()
    let none = NSRange(location: NSNotFound, length: 0)
    var composed = ""
    for syllable in Array(repeating: "ながいぶんしょう", count: 6) {
        composed += syllable
        foot.field.setMarkedText(
            composed, selectedRange: NSRange(location: composed.utf16.count, length: 0),
            replacementRange: none)
        try await foot.settle()
        #expect(foot.showsAll, "\(composed.count) characters, \(foot.field.visibleRect)")
    }
    #expect(foot.lines >= 2)
    // The desk has heard nothing of it.
    #expect(foot.said.text.isEmpty)
}

@MainActor
@Test func whatWasWrittenPastTheLimitShowsItsEndWhileAnInputMethodComposes() async throws {
    let foot = try Foot()
    try await foot.settle()
    let none = NSRange(location: NSNotFound, length: 0)
    var composed = ""
    var tallest: CGFloat = 0
    for _ in 0..<12 {
        composed += String(repeating: "ながいぶんしょう", count: 6)
        foot.field.setMarkedText(
            composed, selectedRange: NSRange(location: composed.utf16.count, length: 0),
            replacementRange: none)
        try await foot.settle()
        let shown = foot.field.visibleRect
        #expect(shown.maxY >= foot.field.height(for: shown.width), "\(shown)")
        tallest = max(tallest, shown.height)
    }
    #expect(foot.field.visibleRect.minY > 0)
    #expect(foot.field.visibleRect.height == tallest && tallest < 240)
    #expect(foot.said.text.isEmpty)

    // Taken back, it is as low as its text again.
    foot.field.setMarkedText(
        "な", selectedRange: NSRange(location: 1, length: 0), replacementRange: none)
    try await foot.settle()
    #expect(foot.lines == 1 && foot.showsAll, "\(foot.field.visibleRect)")
}

@MainActor
@Test(arguments: [true, false])
func aDraftStaysWhereItWasScrolledUntilItChanges(insert: Bool) async throws {
    let foot = try Foot()
    let text = (0..<40).map { "line \($0)" }.joined(separator: "\n")
    foot.said.insert = insert
    (foot.said.text, foot.said.revision) = (text, 2)
    foot.said.cursor = UInt32(text.unicodeScalars.count - 1)
    try await foot.settle()
    #expect(foot.field.visibleRect.minY > 0)

    foot.field.scroll(.zero)
    #expect(foot.field.visibleRect.minY == 0)
    // What the agent says of itself, below the text.
    foot.said.about = "omp · 12 %"
    try await foot.settle()
    #expect(foot.field.visibleRect.minY == 0)

    foot.said.cursor -= 1
    try await foot.settle()
    #expect(foot.field.visibleRect.minY > 0)
}

@MainActor
@Test func anAnswerTheAgentRecommendsIsToldApart() {
    #expect(ChoiceRow.read("Postgres (Recommended)") == ("Postgres", true))
    #expect(ChoiceRow.read("1M context (recommended) for this") == ("1M context  for this", true))
    #expect(ChoiceRow.read("Yes, and don't ask again") == ("Yes, and don't ask again", false))
}

/// SwiftUI hides what a sheet covers, and may leave it so when the sheet is gone.
@MainActor
@Test func theFieldIsFoundByVoiceOver() {
    let scroll = ComposerScroll()
    scroll.setAccessibilityChildren(nil)
    #expect(scroll.accessibilityChildren()?.first as? ComposerText === scroll.text)
}
