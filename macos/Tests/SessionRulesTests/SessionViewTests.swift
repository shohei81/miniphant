import Testing

@testable import SessionRules

@Test func aSessionOpensInTheChosenSettingUntilThePaneSwitches() {
    #expect(SessionView.shown(chosen: nil, opening: .chat, chat: true) == .chat)
    #expect(SessionView.shown(chosen: .terminal, opening: .chat, chat: true) == .terminal)
    #expect(SessionView.shown(chosen: .chat, opening: .terminal, chat: true) == .chat)
}

@Test func aSessionWhoseConversationTheHubCannotReadShowsItsTerminal() {
    #expect(SessionView.shown(chosen: nil, opening: .chat, chat: false) == .terminal)
    #expect(SessionView.shown(chosen: .chat, opening: .chat, chat: false) == .terminal)
}
