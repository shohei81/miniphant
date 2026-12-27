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
        var move: DeskModel.ConversationMove?
        var cursor = ConversationCursor()
        var composer: CGFloat = 60
        var session = SessionRef(machine: UUID(), session: "one")
    }

    private struct Shown: View {
        let said: Said
        let scrolled: (UInt64) -> Void
        let arrival: () -> UInt64?
        let picture: (String) async -> Data?

        var body: some View {
            VStack(spacing: 0) {
                ConversationColumn(
                    entries: said.entries, cursor: said.cursor, move: said.move,
                    actions: ConversationActions(
                        click: { _ in }, scrolled: scrolled, arrival: arrival,
                        detail: { _ in nil }, picture: picture)
                )
                .of(said.session)
                Color.clear.frame(height: said.composer)
            }
            .environment(\.theme, .light)
        }
    }

    let said = Said()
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
            rootView: Shown(said: said) { [weak self] in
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
    #expect(talk.middle.map { (225...235).contains($0) } == true, "\(String(describing: talk.middle))")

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

/// Someone may be selecting it, and an answer grows many times a second.
@MainActor
@Test func aParagraphIsLeftAloneWhileTheNextIsWritten() async throws {
    func find(in view: NSView) -> NSTextView? {
        view as? NSTextView ?? view.subviews.lazy.compactMap(find).first
    }
    let talk = try await Talk(0)
    let text = "So $a_1$ holds, see [it](b.c).\n\n"
    talk.say(text + "Then")
    try await talk.until { find(in: talk.view) != nil }
    let paragraph = try #require(find(in: talk.view))
    paragraph.setSelectedRange(NSRange(location: 0, length: 4))
    for word in ["Then we", "Then we take $b_2$", "Then we take $b_2$ too.\n\n- One"] {
        talk.say(text + word, more: true)
        try await talk.rest()
    }
    #expect(find(in: talk.view) === paragraph)
    #expect(paragraph.selectedRange() == NSRange(location: 0, length: 4))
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
