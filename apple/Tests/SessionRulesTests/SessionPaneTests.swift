import Testing

@testable import SessionRules

@Test func thePaneOffersEveryTabWithOrWithoutAConversation() {
    #expect(PaneTab.offered(chat: true) == [.terminal, .files, .diff])
    #expect(PaneTab.offered(chat: false) == [.terminal, .files, .diff])
    var pane = SessionPaneState()
    #expect(pane.shown(chat: true) == .terminal)
    #expect(pane.shown(chat: false) == .terminal)
    pane.tab = .diff
    #expect(pane.shown(chat: false) == .diff)
}
