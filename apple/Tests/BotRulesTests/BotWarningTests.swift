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

    @Test func warningsOfDifferentBotsStandApart() {
        var warnings = BotWarnings<Int>()
        warnings.record("a", bot: "pal", on: 1)
        warnings.record("b", bot: "mail", on: 1)
        warnings.record("c", bot: "pal", on: 2)
        #expect(warnings[bot: "pal", on: 1] == "a")
        #expect(warnings[bot: "mail", on: 1] == "b")
        #expect(warnings[bot: "pal", on: 2] == "c")
    }

    @Test func aCleanChangeOrRemovalClearsOnlyThatBot() {
        var warnings = BotWarnings<Int>()
        warnings.record("a", bot: "pal", on: 1)
        warnings.record("b", bot: "mail", on: 1)
        warnings.record(nil, bot: "pal", on: 1)
        #expect(warnings[bot: "pal", on: 1] == nil)
        warnings.clear(bot: "mail", on: 1)
        #expect(warnings == BotWarnings<Int>())
    }

    @Test func pruningDropsOnlyUnlistedBotsOfThatMachine() {
        var warnings = BotWarnings<Int>()
        warnings.record("a", bot: "pal", on: 1)
        warnings.record("b", bot: "mail", on: 1)
        warnings.record("c", bot: "gone", on: 2)
        warnings.prune(after: ["mail"], of: 1)
        #expect(warnings[bot: "pal", on: 1] == nil)
        #expect(warnings[bot: "mail", on: 1] == "b")
        #expect(warnings[bot: "gone", on: 2] == "c")
    }
}
