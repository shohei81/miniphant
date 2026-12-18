import Testing

@testable import ImportRules

@Test func aTitleBecomesANameTheHubAllows() {
    #expect(botName(for: "Pal") == "pal")
    #expect(botName(for: "  Mail & Calendar! ") == "mail-calendar")
    #expect(botName(for: "Zoë's helper") == "zoe-s-helper")
    #expect(botName(for: "-x-") == "x")
    #expect(botName(for: String(repeating: "ab ", count: 20))?.count == 32)
    #expect(
        botName(for: String(repeating: "a", count: 31) + " b") == String(repeating: "a", count: 31))
}

@Test func aTitleWithNothingAllowedLeavesTheNameToTheHub() {
    #expect(botName(for: "ポチ") == nil)
    #expect(botNameProblem("ポチ", taken: ["assistant"]) == nil)
}

@Test func aMadeBotIsTheOneTheHubLists() {
    // Listed as sent: that is the bot, whatever else is new.
    #expect(madeBotName(sent: "pal", before: ["mail"], after: ["mail", "pal", "news"]) == "pal")
    // Listed under another name: the one bot that is new.
    #expect(madeBotName(sent: "Pal ", before: ["mail"], after: ["mail", "pal"]) == "pal")
    // Not listed yet, or several new ones: the name sent.
    #expect(madeBotName(sent: "pal", before: ["mail"], after: ["mail"]) == "pal")
    #expect(madeBotName(sent: "pal", before: [], after: ["a", "b"]) == "pal")
}

@Test func aTakenOrEmptyNameIsRefusedBeforeStart() {
    #expect(botNameProblem("  ", taken: []) == "Give it a name.")
    #expect(botNameProblem("Pal", taken: ["pal"])?.contains("“pal”") == true)
    #expect(botNameProblem("Pal", taken: ["mail"]) == nil)
}
