import Testing

@testable import SessionRules

@Test func thePaneOffersTheTerminalOnlyBesideAConversation() {
    #expect(PaneTab.offered(chat: true) == [.terminal, .files, .diff])
    #expect(PaneTab.offered(chat: false) == [.files, .diff])
    var pane = SessionPaneState()
    #expect(pane.shown(chat: true) == .terminal)
    #expect(pane.shown(chat: false) == .files)
    pane.tab = .diff
    #expect(pane.shown(chat: false) == .diff)
}
