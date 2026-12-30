import AppKit
import MphantFFI
import SwiftUI
import Testing

@testable import Miniphant

/// A view in a window that is clicked, as with a mouse.
@MainActor
private struct Clicked {
    let window: NSWindow
    let host: NSView

    init(_ view: some View, width: CGFloat, height: CGFloat) async throws {
        host = NSHostingView(rootView: view.environment(\.appLanguage, .en))
        window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: width, height: height), styleMask: .borderless,
            backing: .buffered, defer: true)
        window.contentView = host
        // SwiftUI takes clicks only in a window that is there; nobody sees this one.
        window.isReleasedWhenClosed = false
        window.alphaValue = 0
        window.setFrameOrigin(NSPoint(x: -20_000, y: -20_000))
        window.orderBack(nil)
        host.layoutSubtreeIfNeeded()
        try await rest()
    }

    func close() { window.close() }

    private func rest() async throws { try await Task.sleep(for: .milliseconds(60)) }

    func press(_ characters: String, code: UInt16) async throws {
        let event = try #require(
            NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: [],
                timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
                context: nil, characters: characters, charactersIgnoringModifiers: characters,
                isARepeat: false, keyCode: code))
        window.firstResponder?.keyDown(with: event)
        try await rest()
    }

    /// `y` from the top.
    func click(_ x: CGFloat, _ y: CGFloat) async throws {
        for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
            let event = try #require(
                NSEvent.mouseEvent(
                    with: type, location: NSPoint(x: x, y: host.bounds.height - y),
                    modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                    windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1,
                    pressure: 1))
            window.sendEvent(event)
            try await rest()
        }
    }
}

/// A click beside the words of a setting does what the setting is for, but it
/// never turns to the next of several.
@MainActor
@Test func aSettingIsClickedAnywhereOnItsRow() async throws {
    var (on, side, opened) = (false, "left", 0)
    let page = RowPage {
        [
            RowSection(
                id: "one",
                rows: [
                    PageRow(id: "on", icon: "", title: "On", control: .toggle(on) { on = $0 }),
                    PageRow(
                        id: "side", icon: "", title: "Side",
                        control: .choice(
                            side, among: ["left", "right"].map { RowChoice(value: $0, title: $0) }
                        ) { side = $0 }),
                    PageRow(
                        id: "open", icon: "", title: "Open",
                        control: .button("Open") { opened += 1 }),
                ])
        ]
    }
    let view = try await Clicked(
        RowPageView(page: page, active: true), width: 600, height: 400)
    defer { view.close() }
    for y in stride(from: 4.0, to: 260, by: 8) { try await view.click(300, y) }
    #expect(opened > 0)
    #expect(side == "left")
    let turned = on
    let before = opened
    try await view.click(300, 40)
    #expect(on != turned || opened != before)
}

/// Without a key one gets to changes, to a second window and to everything else.
@MainActor
@Test func theStatusLineLeadsOnByPointer() async throws {
    var ran: [String] = []
    let status = DeskStatusLine(
        mode: "", agent: nil, icon: nil, machine: nil, name: "site", number: "1", detail: "", branch: "main",
        added: 2, removed: 1, pending: "", ruler: "", waiting: 0, waitingKey: "", moment: [],
        message: nil)
    let line = DeskStatusView(
        status: status, mode: .insert, prompt: nil, detailIcon: nil, onType: { _ in },
        onRun: { ran.append($0) })
    let view = try await Clicked(line, width: 600, height: DeskStatusView.height)
    defer { view.close() }
    try await view.click(600 - 6 - 12, 14)
    try await view.click(600 - 6 - 36, 14)
    #expect(ran == ["help.commands", "window.vsplit"])
    try await view.click(90, 14)
    #expect(ran.last == "diff.show")
}

/// The way to the agent's own screen is no word one can only read.
@MainActor
@Test func theAgentsOwnDialogOpensByPointer() async throws {
    var opened = 0
    let card = DeskQuestionCard(
        agent: "Claude Code", agentIcon: "claude", kind: .approval, icon: "shield",
        title: "Bash command", text: "", code: "ls",
        choices: [DeskCardChoice(label: "Yes", detail: nil, kind: .allow, writes: false)],
        chosen: 0, writing: false, scrollKeys: DeskScrollKeys(down: "⌃d", up: "⌃u"))
    let question = DeskQuestionView(
        card: card, focused: true, room: .init(usual: 400, most: 400), move: nil,
        onChoice: { _ in }, onWhole: { opened += 1 }
    ) { EmptyView() }
    let view = try await Clicked(
        question.fixedSize(horizontal: false, vertical: true)
            .frame(width: 500, height: 400, alignment: .bottom),
        width: 500, height: 400)
    defer { view.close() }
    try await view.click(500 - 60, 400 - 24)
    #expect(opened == 1)
}

/// The line of what an agent did is lit from edge to edge, and opens there too.
@MainActor
@Test func whatAnAgentDidOpensBesideItsWords() async throws {
    var folds: [Bool] = []
    let step = Step(kind: .run, title: "Bash", target: "ls", added: nil, removed: nil, tookMs: 12)
    let said = [(ChatRole.user, "go"), (.action, ""), (.agent, "done")].enumerated().map {
        ChatMessage(
            seq: UInt64($0.offset), at: 1, role: $0.element.0, text: $0.element.1, done: true,
            failed: false, step: $0.element.0 == .action ? step : nil, files: [])
    }
    let column = ConversationColumn(
        entries: Entry.grouping(said, running: false), cursor: ConversationCursor(), move: nil,
        talk: TalkSelection(),
        actions: ConversationActions(
            click: { if case .block(_, 1, let fold) = $0 { folds.append(fold) } },
            scrolled: { _ in }, detail: { _ in nil }, picture: { _ in nil }))
    let view = try await Clicked(column, width: 900, height: 400)
    defer { view.close() }
    for y in stride(from: 400.0 - 8, to: 200, by: -12) { try await view.click(600, y) }
    #expect(folds.contains(true), "\(folds)")
}

/// Return never ends anything at once: it takes *Cancel* until one has gone on to
/// the red button.
@MainActor
@Test func returnTakesCancelWhereSomethingEnds() async throws {
    #expect(SheetAnswers.first(of: [.danger]) == 0)
    #expect(SheetAnswers.first(of: [.normal, .danger]) == 0)
    #expect(SheetAnswers.first(of: [.primary]) == 1)
    var ended = 0
    let view = try await Clicked(
        ConfirmSheet(title: "End?", message: "", confirm: "End", destructive: true) { ended += 1 },
        width: 500, height: 300)
    defer { view.close() }
    try await view.press("\r", code: 36)
    #expect(ended == 0)
    try await view.press("\t", code: 48)
    try await view.press("\r", code: 36)
    #expect(ended == 1)
}
