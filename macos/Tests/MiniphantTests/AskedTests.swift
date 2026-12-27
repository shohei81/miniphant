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

    init(code: String, choices: [String] = ["Yes", "No"], width: CGFloat, height: CGFloat) {
        let card = DeskQuestionCard(
            agent: "Claude Code", agentIcon: "claude", kind: .approval, icon: "shield",
            title: "Bash command", text: "", code: code,
            choices: choices.map {
                DeskCardChoice(label: $0, detail: nil, kind: .allow, writes: false)
            },
            chosen: 0, writing: false, scrollKeys: DeskScrollKeys(down: "⌃d", up: "⌃u"))
        let view = DeskQuestionView(
            card: card, focused: true, room: .init(usual: height * 0.75, most: height), move: nil,
            onChoice: { _ in }, onWhole: {}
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
    var scrolled: [(shown: CGFloat, whole: CGFloat)] {
        func find(in view: NSView) -> [NSScrollView] {
            (view as? NSScrollView).map { [$0] } ?? view.subviews.flatMap(find)
        }
        return find(in: host).map {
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
