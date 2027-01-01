import AppKit
import MphantFFI
import SwiftUI
import Testing

@testable import Miniphant

/// A conversation in a window, with a composer below it that can grow.
@MainActor
private final class Talk {
    @Observable final class Said {
        var entries: [Entry] = []
        var sent: [DeskOutgoing] = []
        var move: DeskModel.ConversationMove?
        var cursor = ConversationCursor()
        var composer: CGFloat = 60
        var session = SessionRef(machine: UUID(), session: "one")
    }

    private struct Shown: View {
        let said: Said
        let selection: TalkSelection
        let selected: (String, UInt64) -> Void
        let scrolled: (UInt64) -> Void
        let arrival: () -> UInt64?
        let picture: (String) async -> Data?

        var body: some View {
            VStack(spacing: 0) {
                ConversationColumn(
                    entries: said.entries, sent: said.sent, cursor: said.cursor, move: said.move,
                    talk: selection,
                    actions: ConversationActions(
                        click: { _ in }, selected: selected, scrolled: scrolled, arrival: arrival,
                        detail: { _ in nil }, picture: picture)
                )
                .of(said.session)
                Color.clear.frame(height: said.composer)
            }
            .environment(\.theme, .light)
        }
    }

    let said = Said()
    let selection = TalkSelection()
    /// What the desk was told is selected.
    private(set) var selected: [String] = []
    /// What the desk was told is in the middle.
    private(set) var middle: UInt64?
    /// Where the next conversation is to begin.
    var arrival: UInt64?
    /// The files its messages had read, and what each of them is.
    private(set) var read: [String] = []
    private let file: Data
    private var messages: [ChatMessage] = []
    private let window: NSWindow
    var view: NSScrollView {
        func find(in view: NSView) -> NSScrollView? {
            view as? NSScrollView ?? view.subviews.lazy.compactMap(find).first
        }
        return window.contentView.flatMap(find) ?? NSScrollView()
    }

    init(_ count: Int, file: Data = Data()) async throws {
        self.file = file
        window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 900, height: 700), styleMask: .borderless,
            backing: .buffered, defer: true)
        add(count)
        let host = NSHostingView(
            rootView: Shown(said: said, selection: selection) { [weak self] text, _ in
                self?.selected.append(text)
                self?.said.cursor.selects = true
            } scrolled: { [weak self] in
                self?.middle = $0
            } arrival: { [weak self] in
                defer { self?.arrival = nil }
                return self?.arrival
            } picture: { [weak self] in
                self?.give($0)
            })
        window.contentView = host
        try await rest()
    }

    private func give(_ path: String) -> Data? {
        read.append("\(said.session.session) \(path)")
        return file
    }

    /// Another session, that said this much.
    func open(_ count: Int) {
        messages = []
        said.session = SessionRef(machine: said.session.machine, session: "another")
        add(count)
    }

    /// More is said: a turn of texts and steps, that still runs, with all of
    /// its steps on show. `text`: every so many of them, there is a text.
    func add(_ count: Int, text: UInt64 = 23) {
        for _ in 0..<count {
            let seq = UInt64(messages.count)
            let isStep = seq % text != 0 && seq > 0
            messages.append(
                ChatMessage(
                    seq: seq, at: Int64(seq), role: seq == 0 ? .user : isStep ? .action : .agent,
                    text: isStep ? "" : "What came of it, in number \(seq). " * Int(seq % 9 + 1),
                    done: true, failed: false,
                    step: isStep
                        ? Step(
                            kind: .run, title: "Bash", target: "cargo test \(seq)", added: nil,
                            removed: nil, tookMs: 12)
                        : nil, files: []))
        }
        group()
    }

    /// The agent says this, or as much of it by now.
    func say(_ text: String, more: Bool = false) {
        let seq = UInt64(more ? messages.count - 1 : messages.count)
        let message = ChatMessage(
            seq: seq, at: Int64(seq), role: .agent, text: text, done: true, failed: false,
            step: nil, files: [])
        if more { messages.removeLast() }
        messages.append(message)
        group()
    }

    /// One of its messages gets longer, as with a picture that was read.
    func lengthen(_ seq: UInt64) {
        let old = messages[Int(seq)]
        messages[Int(seq)] = ChatMessage(
            seq: seq, at: old.at, role: old.role, text: old.text * 20, done: true, failed: false,
            step: nil, files: [])
        group()
    }

    private func group() {
        said.entries = Entry.grouping(messages, running: true)
        said.cursor.unfolded = said.entries.filter(\.block.folds).map(\.id)
    }

    /// The turn is over, and its steps are one line.
    func end() {
        said.entries = Entry.grouping(messages, running: false)
        said.cursor.unfolded = []
    }

    /// A click on what a step went by: shows it, or hides it again.
    func turn(_ step: UInt64) {
        said.cursor.step = step
        if said.cursor.opened.contains(step) {
            said.cursor.opened = []
        } else {
            said.cursor.opened = [step]
        }
    }

    /// The text on show with these words in it, and where they are in the window.
    func find(_ words: String) throws -> (view: ProseView, frame: CGRect) {
        func all(in view: NSView) -> [ProseView] {
            (view as? ProseView).map { [$0] } ?? view.subviews.flatMap(all)
        }
        let all = all(in: view)
        let view = try #require(
            all.first { $0.styled.string == words }
                ?? all.first { $0.styled.string.contains(words) })
        let range = (view.styled.string as NSString).range(of: words)
        return (view, view.convert(try #require(view.frames(of: range).first), to: nil))
    }

    /// Presses the button on a point of the window, drags to others, and lets go.
    func drag(_ points: [CGPoint], clicks: Int = 1, _ flags: NSEvent.ModifierFlags = []) throws {
        window.isReleasedWhenClosed = false
        window.alphaValue = 0
        window.setFrameOrigin(NSPoint(x: -20_000, y: -20_000))
        window.orderBack(nil)
        func event(_ type: NSEvent.EventType, _ point: CGPoint) throws -> NSEvent {
            try #require(
                NSEvent.mouseEvent(
                    with: type, location: point, modifierFlags: flags,
                    timestamp: ProcessInfo.processInfo.systemUptime,
                    windowNumber: window.windowNumber, context: nil, eventNumber: 0,
                    clickCount: clicks, pressure: 1))
        }
        window.sendEvent(try event(.leftMouseDown, points[0]))
        for point in points.dropFirst() {
            window.sendEvent(try event(.leftMouseDragged, point))
        }
        window.sendEvent(try event(.leftMouseUp, points.last!))
    }

    /// From before some words to behind others.
    func select(_ from: String, to: String) throws {
        let (start, end) = (try find(from).frame, try find(to).frame)
        try drag([
            CGPoint(x: start.minX + 1, y: start.midY), CGPoint(x: end.midX, y: end.midY),
            CGPoint(x: end.maxX - 1, y: end.midY),
        ])
    }

    /// Everything on show, as it is drawn.
    func picture() throws -> Data {
        let bitmap = try #require(view.bitmapImageRepForCachingDisplay(in: view.bounds))
        view.cacheDisplay(in: view.bounds, to: bitmap)
        return try #require(bitmap.tiffRepresentation)
    }

    /// Until SwiftUI has laid out what changed, and what that led to.
    func rest() async throws {
        for _ in 0..<4 {
            try await Task.sleep(for: .milliseconds(10))
            window.contentView?.layoutSubtreeIfNeeded()
        }
    }

    /// Until it is so, or a few seconds have passed.
    func until(_ isSo: () -> Bool) async throws {
        for _ in 0..<100 where !isSo() { try await rest() }
    }

    func resize(_ width: CGFloat, _ height: CGFloat) {
        window.setContentSize(NSSize(width: width, height: height))
    }

    func scroll(to y: CGFloat) {
        view.contentView.scroll(to: CGPoint(x: 0, y: y))
        NotificationCenter.default.post(
            name: NSScrollView.didLiveScrollNotification, object: view)
    }

    var offset: CGFloat { view.contentView.bounds.minY }
    var height: CGFloat { view.documentView?.frame.height ?? 0 }
    /// How much lies below what is on show.
    var below: CGFloat { height - view.contentView.bounds.maxY }
}

extension String {
    fileprivate static func * (text: String, times: Int) -> String {
        String(repeating: text, count: times)
    }
}

@MainActor
@Test func aConversationStaysAtItsEndAndComesToRest() async throws {
    let talk = try await Talk(300)
    #expect(abs(talk.below) < 1)
    for round in 0..<12 {
        talk.add(7)
        if round == 4 { talk.said.composer = 200 }
        if round == 8 { talk.resize(620, 500) }
        try await talk.rest()
        #expect(abs(talk.below) < 1, "round \(round): \(talk.below) below")
    }
    // Nothing is laid out any more once nothing changes.
    let (offset, height) = (talk.offset, talk.height)
    for _ in 0..<10 {
        try await talk.rest()
        #expect(talk.offset == offset && talk.height == height)
    }
}

@MainActor
@Test func aConversationOneComesBackToBeginsWhereOneWas() async throws {
    let talk = try await Talk(10)
    talk.arrival = 100
    talk.open(0)
    try await talk.rest()
    // What it said comes a moment later.
    talk.add(400)
    try await talk.until { talk.below > 1000 }
    #expect(talk.below > 1000 && talk.offset > 1000)
    #expect(talk.arrival == nil)
}

@MainActor
@Test func whatIsReadStaysWhereItIsWhileMoreIsSaidOrDrawn() async throws {
    let talk = try await Talk(1000)
    talk.scroll(to: (talk.height / 2).rounded())
    try await talk.rest()
    let (offset, height) = (talk.offset, talk.height)
    talk.add(40)
    try await talk.rest()
    #expect(talk.offset == offset && talk.height > height)

    // So it does when something above it gets longer, however one came there.
    for step in 0..<2 {
        let (middle, picture, height) = (try #require(talk.middle), try talk.picture(), talk.height)
        talk.lengthen(middle / 23 * 23 - 23)
        try await talk.rest()
        #expect(talk.height > height)
        #expect(try talk.picture() == picture)
        if step == 0 {
            talk.scroll(to: talk.offset - 700)
            try await talk.rest()
            // A selection that is drawn out of the window scrolls in silence.
            talk.view.contentView.scroll(to: CGPoint(x: 0, y: talk.offset + 30))
        }
    }

    talk.said.move = .init(goal: .by(.bottom), count: 1)
    try await talk.rest()
    #expect(abs(talk.below) < 1)
}

@MainActor
@Test func aRowThatIsNotDrawnIsBroughtOnShow() async throws {
    let talk = try await Talk(1000)
    // The text number 230, far above the end.
    talk.said.move = .init(goal: .reveal(230), count: 1)
    try await talk.rest()
    talk.scroll(to: talk.offset)
    #expect(
        talk.middle.map { (225...235).contains($0) } == true, "\(String(describing: talk.middle))")

    talk.said.move = .init(goal: .by(.top), count: 2)
    try await talk.rest()
    #expect(talk.offset <= 0)
    // Further down there comes more, row by row, until the end.
    var last: UInt64 = 0
    for _ in 0..<60 where last < 980 {
        talk.scroll(to: talk.height - talk.view.contentView.bounds.height)
        let middle = try #require(talk.middle)
        // Nothing is left out: a window and what was drawn below it at most.
        #expect(middle > last && middle - last < 130, "\(last) to \(middle)")
        last = middle
        try await talk.rest()
    }
    #expect(last >= 980 && abs(talk.below) < 1, "\(last), \(talk.below) below")
    talk.add(5)
    try await talk.rest()
    #expect(abs(talk.below) < 1)
}

/// As AppKit does to every scroll view when WebKit begins and a mouse is attached.
@MainActor
@Test func aScrollerTakesNoRoomFromAConversation() async throws {
    let talk = try await Talk(100)
    let width = talk.view.contentView.frame.width
    talk.view.scrollerStyle = .legacy
    #expect(talk.view.scrollerStyle == .overlay && talk.view.contentView.frame.width == width)
}

@MainActor
@Test func anotherSessionIsShownFromItsEnd() async throws {
    let talk = try await Talk(1000)
    talk.scroll(to: 300)
    try await talk.rest()
    talk.open(300)
    try await talk.rest()
    #expect(talk.height > 2000 && abs(talk.below) < 1, "\(talk.height), \(talk.below) below")
    talk.add(5)
    try await talk.rest()
    #expect(abs(talk.below) < 1)
}

@MainActor
@Test func aPictureIsReadOnceForAMessageWhileItsConversationIsShown() async throws {
    let talk = try await Talk(0, file: picture(width: 1200, height: 800))
    talk.say("![Before](a.png)")
    // At its own proportions, but no taller than this.
    try await talk.until { talk.read.count == 1 && talk.height > 360 }
    talk.add(300, text: 1)
    try await talk.rest()
    for word in 1...5 {
        talk.say(String(repeating: "word ", count: word), more: word > 1)
        talk.said.move = .init(goal: .by(word % 2 == 0 ? .bottom : .top), count: word)
        try await talk.rest()
    }
    #expect(talk.offset <= 0)
    #expect(talk.read == ["one a.png"])

    // By now the agent may have written another picture there.
    talk.say("![After](a.png)")
    talk.said.move = .init(goal: .by(.bottom), count: 6)
    try await talk.until { talk.read.count > 1 }
    #expect(talk.read == ["one a.png", "one a.png"])

    // The other session's folder has a file of the same name.
    talk.open(0)
    talk.say("![Before](a.png)")
    try await talk.until { talk.read.count > 2 }
    #expect(talk.read == ["one a.png", "one a.png", "another a.png"])
}

private let reply = """
    # 調査の結果

    原因は `placeKeyboard()` の**順番**です。

    - 一つ目 with words
      - 入れ子
    1. 最初

    | 名前 | 値 |
    | --- | --- |
    | alpha | 一 |

    ```swift
    let a = 1
    let b = 2
    ```

    数式 $a_1$ を含む文。

    $$
    b_2
    $$

    最後です。
    """

@MainActor
@Test func aDragSelectsFromAnyTextOfAConversationToAnyOther() async throws {
    let talk = try await Talk(0)
    talk.say(reply)
    try await talk.rest()
    try talk.select("調査", to: "最後")
    #expect(
        talk.selected == [
            """
            調査の結果

            原因は placeKeyboard() の順番です。

            • 一つ目 with words
              • 入れ子
            1. 最初

            名前\t値
            alpha\t一

            let a = 1
            let b = 2

            数式 $a_1$ を含む文。

            $$b_2$$

            最後
            """
        ])
    // Upwards, inside one text, and on to the next message.
    try talk.select("alpha", to: "順番")
    #expect(
        talk.selected.last
            == "です。\n\n• 一つ目 with words\n  • 入れ子\n1. 最初\n\n名前\t値")
    try talk.select("with", to: "words")
    #expect(talk.selected.last == "with words")
    talk.say("もう一つ。")
    try await talk.rest()
    try talk.select("最後", to: "もう")
    #expect(talk.selected.last == "最後です。\n\nもう")
    // What is on its way has a key, which may be any number.
    talk.said.sent = [
        DeskOutgoing(key: .max, text: "送信中", files: [], waits: false),
        DeskOutgoing(key: 1, text: "次も", files: [], waits: false),
    ]
    try await talk.rest()
    try talk.select("もう", to: "次も")
    #expect(talk.selected.last == "もう一つ。\n\n送信中\n\n次も")
}

/// Left of the lines, right of them, between them, above and below: from the
/// nearest place in a text on.
@MainActor
@Test func aDragMayBeginBesideTheTexts() async throws {
    let talk = try await Talk(0)
    let all = "First line.\n\nSecond line.\n\nThird line."
    talk.say(all)
    try await talk.rest()
    let (first, second) = (try talk.find("First line.").frame, try talk.find("Second line.").frame)
    let third = try talk.find("Third line.").frame
    for left in [5, 20, 60, first.minX - 2] {
        try talk.drag([
            CGPoint(x: first.minX - left, y: first.midY), CGPoint(x: second.midX, y: second.midY),
            CGPoint(x: second.maxX + 100, y: second.midY),
        ])
        #expect(talk.selected.last == "First line.\n\nSecond line.", "\(left) left of it")
        talk.selection.clear()
    }
    try talk.drag([
        CGPoint(x: 895, y: second.midY), CGPoint(x: 700, y: first.midY),
        CGPoint(x: first.minX - 40, y: first.midY),
    ])
    #expect(talk.selected.last == "First line.\n\nSecond line.")
    // The window's coordinates go upwards.
    let (above, below) = (CGPoint(x: 5, y: first.maxY + 60), CGPoint(x: 890, y: third.minY - 6))
    let between = CGPoint(x: 5, y: second.midY)
    try talk.drag([above, between, below])
    #expect(talk.selected.last == all)
    try talk.drag([below, between, above])
    #expect(talk.selected.last == all)
    let count = talk.selected.count
    try talk.drag([above])
    #expect(talk.selected.count == count && !talk.selection.isTracking)
}

@MainActor
@Test func twoClicksTakeAWordAndThreeATextAndOneTakesNothing() async throws {
    let talk = try await Talk(0)
    talk.say("Some words here.\n\nAnd more of them.")
    try await talk.rest()
    let words = try talk.find("words").frame
    let at = CGPoint(x: words.midX, y: words.midY)
    try talk.drag([at], clicks: 2)
    #expect(talk.selected.last == "words")
    let more = try talk.find("more").frame
    try talk.drag([at, CGPoint(x: more.midX, y: more.midY)], clicks: 2)
    #expect(talk.selected.last == "words here.\n\nAnd more")
    try talk.drag([at], clicks: 3)
    #expect(talk.selected.last == "Some words here.")
    try talk.drag([CGPoint(x: more.midX, y: more.midY)], .shift)
    #expect(talk.selected.last?.hasPrefix("Some words here.\n\nAnd ") == true)
    let count = talk.selected.count
    try talk.drag([at])
    #expect(talk.selected.count == count && talk.selection.range == nil)
}

/// An answer grows many times a second.
@MainActor
@Test func whatIsSelectedStaysWhileMoreIsWritten() async throws {
    let talk = try await Talk(0)
    talk.add(60, text: 1)
    let text = "So $a_1$ holds, see [it](b.c).\n\n"
    talk.say(text + "Then")
    try await talk.rest()
    let paragraph = try talk.find("holds").view
    try talk.select("So", to: "holds")
    let range = try #require(talk.selection.range)
    for word in ["Then we", "Then we take $b_2$", "Then we take $b_2$ too.\n\n- One"] {
        talk.say(text + word, more: true)
        try await talk.rest()
    }
    let place = try talk.find("holds").frame
    talk.add(60, text: 1)
    try await talk.rest()
    #expect(try talk.find("holds").view === paragraph)
    #expect(try talk.find("holds").frame == place, "it does not go away as more is said")
    #expect(talk.selection.range == range && talk.selection.text == "So $a_1$ holds")
    #expect(talk.below > 100)
    // The desk copied it, or the user pressed Esc.
    talk.said.cursor.selects = false
    try await talk.rest()
    #expect(talk.selection.range == nil)
    #expect(abs(talk.below) < 1, "the end is followed again")
    talk.add(60, text: 1)
    try await talk.rest()
    #expect(abs(talk.below) < 1)
}

@MainActor
@Test func aTextAndItsLinksAreThereForVoiceOver() async throws {
    let talk = try await Talk(0)
    talk.say("# Title\n\nSee [the page](https://a.b) and $x$.")
    try await talk.rest()
    let title = try talk.find("Title").view
    #expect(title.accessibilityRole()?.rawValue == "AXHeading")
    let text = try talk.find("See").view
    #expect(text.accessibilityValue() as? String == "See the page and $x$.")
    weak var link = text.accessibilityChildren()?.first as? NSAccessibilityElement
    #expect(link?.accessibilityLabel() == "the page")
}

/// The numbers the texts are drawn with are those they are copied by.
@MainActor
@Test func theTextsOfAMessageAreCountedAsTheyAreDrawn() async throws {
    let talk = try await Talk(0)
    talk.say(reply)
    try await talk.rest()
    let texts = Markdown.texts(of: Markdown.document(reply), seq: 0)
    for (index, text) in texts.enumerated() {
        let words = text.text().string
        guard !words.contains("$$"), !words.contains("\u{FFFC}") else { continue }
        #expect(try talk.find(words).view.part == .init(seq: 0, index: index), "\(words)")
    }
}

/// `count`: more than a window shows, and less.
@MainActor
@Test(arguments: [300, 8])
func afterALookIntoAStepTheEndIsFollowedAgain(count: Int) async throws {
    let talk = try await Talk(count)
    talk.turn(UInt64(count) - 2)
    try await talk.rest()
    talk.turn(UInt64(count) - 2)
    try await talk.rest()
    for _ in 0..<10 {
        talk.add(5)
        try await talk.rest()
        #expect(abs(talk.below) < 1)
    }
}

/// `texts`: what is said after the steps; without, all of it fits the window.
@MainActor
@Test(arguments: [0, 60])
func theStepsOfATurnThatEndsStayOnShowAsOneLine(texts: Int) async throws {
    func said() async throws -> Talk {
        let talk = try await Talk(0)
        talk.add(400, text: 1000)
        talk.add(texts, text: 1)
        try await talk.rest()
        return talk
    }
    let talk = try await said()
    talk.said.move = .init(goal: .reveal(200), count: 1)
    try await talk.rest()
    talk.scroll(to: talk.offset + 1)
    talk.end()
    try await talk.rest()

    // One comes to the beginning from there as in one that was never read.
    let other = try await said()
    other.end()
    try await other.rest()
    for talk in [talk, other] {
        for _ in 0..<20 where talk.offset > 0 {
            talk.scroll(to: max(0, talk.offset - 500))
            try await talk.rest()
        }
    }
    #expect(talk.height == other.height)
    #expect(try talk.picture() == other.picture())
}

@MainActor
@Test func manyPagesAtOnceGoAsFarAsOneByOne() async throws {
    let talk = try await Talk(1000)
    var count = 0
    func go(_ goal: DeskModel.ConversationMove.Goal) async throws {
        count += 1
        talk.said.move = .init(goal: goal, count: count)
        try await talk.rest()
        try await talk.rest()
    }
    var pictures: [Data] = []
    for (times, pages) in [(10, Int32(2)), (1, 20)] {
        try await go(.by(.top))
        for _ in 0..<times { try await go(.by(.halfPages(pages))) }
        pictures.append(try talk.picture())
    }
    #expect(pictures[0] == pictures[1] && talk.middle != nil)
}

@MainActor
@Test func whatIsDrawnOfALongConversationIsBoundAndNothingMovesForIt() async throws {
    let talk = try await Talk(700)
    var highest: CGFloat = 0
    func read(to y: CGFloat) async throws {
        // Short of the edge, where the line along the steps ends for now.
        talk.scroll(to: min(y, talk.offset + talk.below - 20))
        let picture = try talk.picture()
        for step in 0..<4 {
            try await talk.rest()
            #expect(try talk.picture() == picture, "at \(y), \(step)")
        }
        highest = max(highest, talk.height)
    }
    // Up to the beginning, and down again while more is said.
    for _ in 0..<60 where talk.offset > 0 {
        try await read(to: max(0, talk.offset - 1000))
    }
    try await read(to: talk.offset + 1300)
    for _ in 0..<15 {
        talk.add(20)
        try await read(to: talk.offset + 1000)
    }
    #expect(highest < 12_000, "\(highest)")
}

@Test func onlyAPartOfALongConversationIsDrawn() {
    let rows = (0..<1000).map { UInt64($0) * 2 }
    let end = DrawnPart.end(of: rows)
    #expect(end.to == nil && rows.filter(end.has).count == DrawnPart.page)
    // It moves on by half a page, not with every row.
    let more = rows + (1000..<1039).map { UInt64($0) * 2 }
    #expect(DrawnPart.end(of: more) == end)
    #expect(DrawnPart.end(of: more + [5000]) != end)
    #expect(DrawnPart.end(of: Array(rows.prefix(3))) == DrawnPart(from: 0))
    #expect(DrawnPart.end(of: []) == DrawnPart(from: 0))

    // A number between two rows is in the one before it, which is folded.
    let around = DrawnPart.around(801, in: rows)
    #expect(around.has(800) && around.from == 640 && around.to == 960)
    #expect(DrawnPart.around(1998, in: rows) == DrawnPart(from: 1838))
    let start = DrawnPart.start(of: rows)
    #expect(start.has(0) && !start.has(1000))

    // Steps in it are folded into the row that begins with the first of them.
    #expect(around.suits(rows))
    let folded = [0, 600] + rows.filter { $0 > 900 }
    #expect(around.moved(to: folded) == DrawnPart(from: 600, to: 960))
    #expect(!around.moved(to: folded).suits(folded))
    // More and more is said while one reads at its first row.
    #expect(!DrawnPart(from: 0).suits(rows) && DrawnPart(from: 0).suits(Array(rows.prefix(3))))
}
