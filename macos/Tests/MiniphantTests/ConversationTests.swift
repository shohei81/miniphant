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
    }

    private struct Shown: View {
        let said: Said
        let scrolled: (UInt64) -> Void

        var body: some View {
            VStack(spacing: 0) {
                ConversationColumn(
                    entries: said.entries, cursor: said.cursor, move: said.move,
                    actions: ConversationActions(
                        click: { _ in }, scrolled: scrolled, detail: { _ in nil })
                )
                .equatable()
                Color.clear.frame(height: said.composer)
            }
            .environment(\.theme, .light)
        }
    }

    let said = Said()
    /// What the desk was told is in the middle.
    private(set) var middle: UInt64?
    private var messages: [ChatMessage] = []
    private let window: NSWindow
    private(set) var view = NSScrollView()

    init(_ count: Int) async throws {
        window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 900, height: 700), styleMask: .borderless,
            backing: .buffered, defer: true)
        add(count)
        let host = NSHostingView(
            rootView: Shown(said: said) { [weak self] in self?.middle = $0 })
        window.contentView = host
        try await rest()
        func find(in view: NSView) -> NSScrollView? {
            view as? NSScrollView ?? view.subviews.lazy.compactMap(find).first
        }
        view = try #require(find(in: host))
    }

    /// More is said: a turn of texts and steps, that still runs.
    func add(_ count: Int) {
        for _ in 0..<count {
            let seq = UInt64(messages.count)
            let isStep = seq % 23 != 0 && seq > 0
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
        said.entries = Entry.grouping(messages, running: true)
    }

    /// Until SwiftUI has laid out what changed, and what that led to.
    func rest() async throws {
        for _ in 0..<4 {
            try await Task.sleep(for: .milliseconds(10))
            window.contentView?.layoutSubtreeIfNeeded()
        }
    }

    func resize(_ width: CGFloat, _ height: CGFloat) {
        window.setContentSize(NSSize(width: width, height: height))
    }

    func scroll(to y: CGFloat) {
        view.contentView.scroll(to: CGPoint(x: 0, y: y))
        view.reflectScrolledClipView(view.contentView)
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
@Test func whatIsReadStaysWhereItIsWhileMoreIsSaidOrDrawn() async throws {
    let talk = try await Talk(1000)
    talk.scroll(to: (talk.height / 2).rounded())
    try await talk.rest()
    let (offset, height) = (talk.offset, talk.height)
    talk.add(40)
    try await talk.rest()
    #expect(talk.offset == offset && talk.height > height)

    // Close to the beginning of what is drawn there comes more, above.
    for _ in 0..<3 {
        let (middle, below, height) = (talk.middle, talk.below, talk.height)
        talk.scroll(to: 200)
        let under = talk.height - 200
        try await talk.rest()
        #expect(talk.height > height)
        #expect(abs(talk.height - talk.offset - under) < 1)
        #expect(talk.middle != nil && talk.middle != middle && below > 0)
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
    // Further down there comes more, until the end.
    for _ in 0..<40 where talk.below > 1 {
        talk.scroll(to: talk.height - talk.view.contentView.bounds.height)
        try await talk.rest()
    }
    talk.add(5)
    try await talk.rest()
    #expect(abs(talk.below) < 1)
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
    #expect(around.has(800) && around.from == 720 && around.to == 880)
    #expect(around.earlier(in: rows)?.from == 560)
    #expect(around.later(in: rows)?.to == 1040)

    var part = DrawnPart.start(of: rows)
    #expect(part.earlier(in: rows) == nil && part.has(0) && !part.has(1000))
    while let next = part.later(in: rows) { part = next }
    #expect(part == DrawnPart(from: 0))
}
