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

@Test func aTakenOrEmptyNameIsRefusedBeforeStart() {
    #expect(botNameProblem("  ", taken: []) == "Give it a name.")
    #expect(botNameProblem("Pal", taken: ["pal"])?.contains("“pal”") == true)
    #expect(botNameProblem("Pal", taken: ["mail"]) == nil)
}
