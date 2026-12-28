import AppKit
import MphantFFI
import SwiftUI
import Testing

@testable import Miniphant

/// A card that asks, in a window of its own.
@MainActor
private struct Asked {
    let window: NSWindow
    let host: NSHostingView<AnyView>

    init(
        code: String, choices: [String] = ["Yes", "No"], width: CGFloat, height: CGFloat,
        onEnd: @escaping (Bool) -> Void = { _ in }
    ) {
        let card = DeskQuestionCard(
            agent: "Claude Code", agentIcon: "claude", kind: .approval, icon: "shield",
            title: "Bash command", text: "", code: code,
            choices: choices.map {
                DeskCardChoice(label: $0, detail: nil, kind: .allow, writes: false)
            },
            chosen: 0, writing: false, scrollKeys: DeskScrollKeys(down: "⌃d", up: "⌃u"))
        let view = DeskQuestionView(
            card: card, focused: true, room: .init(usual: height * 0.75, most: height), move: nil,
            onEnd: onEnd, onChoice: { _ in }, onWhole: {}
        ) { EmptyView() }
        host = NSHostingView(rootView: AnyView(view.frame(width: width)))
        window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: width, height: height), styleMask: .borderless,
            backing: .buffered, defer: true)
        window.contentView = host
        host.layoutSubtreeIfNeeded()
    }

    var height: CGFloat { host.fittingSize.height }

    /// What it is about, and the answers.
    var scrollers: [NSScrollView] {
        func find(in view: NSView) -> [NSScrollView] {
            (view as? NSScrollView).map { [$0] } ?? view.subviews.flatMap(find)
        }
        return find(in: host)
    }

    var scrolled: [(shown: CGFloat, whole: CGFloat)] {
        scrollers.map {
            ($0.contentView.bounds.height, $0.documentView?.frame.height ?? 0)
        }
    }
}

/// Whoever allows a command has all of it to read: it goes on below, also
/// without a space in it, and where it is too long it scrolls.
@MainActor
@Test(arguments: [302.0, 206.0])
func whatIsToBeAllowedIsNeverCut(width: CGFloat) {
    let short = Asked(code: "rm", width: width, height: 640)
    let word = Asked(code: String(repeating: "x", count: 300), width: width, height: 640)
    // What the letters need, whatever the edges take of the width.
    let lines = (300 * TextFace.regular.cell / width).rounded(.down)
    #expect(word.height > short.height + (lines - 1) * MonoFont().lineHeight)

    let long = Asked(code: String(repeating: "echo ", count: 400), width: width, height: 640)
    #expect(long.height <= 640)
    #expect(long.scrolled.count == 2)
    #expect(long.scrolled[0].whole > long.scrolled[0].shown)
    #expect(long.scrolled[0].shown >= 66)
    // The answers are all there meanwhile.
    #expect(long.scrolled[1].whole <= long.scrolled[1].shown)
}

@MainActor
@Test func anAnswerIsNeverCut() {
    let says = "Yes, and don't ask again for these commands in this folder"
    let long = Asked(code: "ls", choices: [says, "No"], width: 206, height: 640)
    let short = Asked(code: "ls", width: 206, height: 640)
    #expect(long.height >= short.height + 2 * TextStyle.name.lineHeight)
}

@Test func theAnswersStayWhileALongCommandScrolls() {
    let room = AskedLayout.Room(usual: 450, most: 560)
    func fit(_ matter: CGFloat, _ answers: CGFloat) -> [CGFloat] {
        let fit = AskedLayout.fit(matter: matter, answers: answers, rest: 80, in: room)
        return [fit.matter, fit.answers]
    }
    // The card grows where that shows all of it, or six lines of it.
    #expect(fit(380, 100) == [380, 100])
    #expect(fit(2000, 100) == [234, 100])
    #expect(fit(2000, 300) == [132, 300])
    // The answers scroll as well before there are less than three, and say so.
    #expect(fit(2000, 900) == [66, 342])
    #expect(fit(44, 900) == [44, 400])
}

/// Return allows nothing before its end was on show: the desk hears of that.
@MainActor
@Test func theDeskHearsWhenAllOfACommandWasRead() async throws {
    var ends: [Bool] = []
    let short = Asked(code: "ls", width: 302, height: 640) { ends.append($0) }
    try await Task.sleep(for: .milliseconds(100))
    #expect(ends == [true])
    ends = []
    let code = String(repeating: "echo ", count: 400)
    let long = Asked(code: code, width: 302, height: 640) { ends.append($0) }
    try await Task.sleep(for: .milliseconds(100))
    #expect(ends == [false])
    let text = try #require(long.scrollers.first)
    text.contentView.scroll(to: NSPoint(x: 0, y: long.scrolled[0].whole))
    text.reflectScrolledClipView(text.contentView)
    try await Task.sleep(for: .milliseconds(200))
    #expect(ends == [false, true])
}

/// What is asked, and whether the field below rests.
@MainActor
@Observable private final class AskedStage {
    var card: DeskQuestionCard?
    var quiet = false
    var draft: UInt64 = 1
    var text = ""
}

/// Whoever writes as something is asked writes on in the same field: with the word an
/// input method has half done, the cursor, and what can be undone.
@MainActor
@Test func theFieldStaysAsAQuestionComesAndGoes() async throws {
    struct Shown: View {
        let stage: AskedStage
        var body: some View {
            DeskQuestionView(
                card: stage.card, focused: true, room: .init(usual: 400, most: 500), move: nil,
                onChoice: { _ in }, onWhole: {}, quiet: stage.quiet
            ) {
                DeskComposerView(
                    composer: DeskComposer(
                        draft: stage.draft, text: stage.text, revision: 1,
                        cursor: UInt32(stage.text.unicodeScalars.count), selected: nil,
                        insert: true,
                        placeholder: "", attachments: [], strip: [], about: [], working: false,
                        offers: nil),
                    session: nil, icon: nil, focused: !stage.quiet, limit: 200,
                    actions: ComposerActions(
                        written: { text, _ in stage.text = text }, compose: { _, _ in }, ground: {},
                        run: { _ in },
                        compact: {}, offer: { _ in }, send: {}, attach: nil, detach: { _ in },
                        open: { _ in }, drop: { _ in }))
            }
        }
    }
    func card(_ ask: String, writing: Bool = true) -> DeskQuestionCard {
        DeskQuestionCard(
            agent: "Claude Code", agentIcon: "claude", kind: .approval, icon: "shield",
            title: "Bash command", text: ask, code: "ls",
            choices: [DeskCardChoice(label: "Yes", detail: nil, kind: .allow, writes: false)],
            chosen: 0, writing: writing, ask: ask, scrollKeys: DeskScrollKeys(down: "", up: ""))
    }
    let stage = AskedStage()
    let host = NSHostingView(rootView: Shown(stage: stage).environment(\.theme, .light))
    let window = NSWindow(
        contentRect: NSRect(x: 0, y: 0, width: 500, height: 600), styleMask: .borderless,
        backing: .buffered, defer: true)
    window.contentView = host
    func fields(in view: NSView) -> [ComposerText] {
        (view as? ComposerText).map { [$0] } ?? view.subviews.flatMap(fields)
    }
    func settle() async throws {
        host.layoutSubtreeIfNeeded()
        try await Task.sleep(for: .milliseconds(60))
    }
    let nowhere = NSRange(location: NSNotFound, length: 0)
    try await settle()
    let field = try #require(fields(in: host).first)
    #expect(window.firstResponder === field)
    field.insertText("ab", replacementRange: nowhere)
    field.setMarkedText(
        "かん", selectedRange: NSRange(location: 2, length: 0), replacementRange: nowhere)
    let alone = field.enclosingScrollView?.frame.width ?? 0

    for asked in [card("one"), card("two"), nil, card("three")] {
        stage.card = asked
        try await settle()
        #expect(fields(in: host).map(ObjectIdentifier.init) == [ObjectIdentifier(field)])
        #expect(window.firstResponder === field)
        #expect(field.string == "abかん" && field.hasMarkedText())
    }
    #expect(field.enclosingScrollView?.frame.width ?? 0 < alone, "it stands in the card")
    field.insertText("漢", replacementRange: nowhere)
    #expect(field.string == "ab漢")

    // The question has the keyboard, and then the text again.
    stage.card = card("three", writing: false)
    stage.quiet = true
    try await settle()
    let place = field.convert(NSPoint(x: 5, y: 5), to: host.superview)
    let hit = host.hitTest(place)
    #expect(hit == nil || !hit!.isDescendant(of: field), "nobody can press what is out of sight")
    stage.card = card("three")
    stage.quiet = false
    try await settle()
    #expect(fields(in: host).map(ObjectIdentifier.init) == [ObjectIdentifier(field)])
    #expect(window.firstResponder === field && field.string == "ab漢")
    field.insertText("X", replacementRange: nowhere)
    try await settle()
    field.undoManager?.undo()
    #expect(field.string == "ab漢", "only what came after the question is undone")

    // An answer in the user's own words is another text in the same field.
    stage.draft = 2
    stage.text = "No"
    try await settle()
    #expect(field.string == "No")
}
