import Testing

@testable import BotRules

struct BotWarningTests {
    @Test func aListedBotKeepsItsWarning() {
        #expect(botWarningStands(bot: "pal", on: 1, after: ["mail", "pal"], of: 1))
    }

    @Test func aBotGoneFromItsMachinesListLosesItsWarning() {
        #expect(!botWarningStands(bot: "pal", on: 1, after: ["mail"], of: 1))
        #expect(!botWarningStands(bot: "pal", on: 1, after: [], of: 1))
    }

    @Test func anotherMachinesListLeavesTheWarning() {
        #expect(botWarningStands(bot: "pal", on: 1, after: [], of: 2))
    }
}
