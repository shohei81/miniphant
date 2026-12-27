import Foundation
import MphantFFI
import Testing
import UsageRules

@testable import Miniphant

/// What the machines page makes of what the client core put together.
struct UsageTests {
    private let now = Date(timeIntervalSince1970: 1_800_000_000)
    private var at: UInt64 { UInt64(now.timeIntervalSince1970) }

    private func quota(
        windows: [QuotaWindow] = [], extra: [QuotaExtra] = [], age: UInt64 = 180
    ) -> Quota {
        Quota(
            id: "1", provider: "anthropic", name: "Claude", mark: "claude", account: nil,
            plan: "Max 5x", windows: windows, extra: extra,
            seen: [
                UsageSeen(machine: "a", harness: "omp", asOf: at - age),
                UsageSeen(machine: "b", harness: "claude", asOf: at - age),
            ], asOf: at - age)
    }

    private func cards(_ quotas: [Quota] = [], spent: [Spent] = []) -> [UsageCard] {
        UsageCard.all(
            of: UsageOverview(quotas: quotas, spent: spent), names: ["a": "studio", "b": "mini"],
            text: UsageText(), now: now)
    }

    private func spent(cost: Double?, tokens: UInt64, unpriced: UInt64 = 0) -> Spent {
        let sum = SpentSum(cost: cost, tokens: tokens, unpriced: unpriced)
        return Spent(
            provider: "anthropic", name: "Anthropic API", mark: "claude", today: sum, month: sum,
            seen: [UsageSeen(machine: "a", harness: "pi", asOf: at)])
    }

    @Test func aCardSaysWhatIsLeftAndWhoReadItOnWhichMachine() throws {
        let window = QuotaWindow(
            minutes: 300, models: nil, leftPercent: 72, resetsAt: at + 3600, asOf: at - 180)
        let card = try #require(cards([quota(windows: [window])]).first)
        #expect(card.lines.map(\.name) == ["5h"])
        #expect(card.lines[0].left == 0.72)
        #expect(card.age == nil)
        for part in ["Claude Max 5x", "72 % left", "Oh My Pi on studio", "Claude Code on mini"] {
            #expect(card.says.contains(part), "\(part)")
        }
    }

    @Test func onlyMoneyWithALimitHasABar() throws {
        let card = try #require(
            cards([
                quota(extra: [
                    QuotaExtra(kind: .extra, used: 12.5, limit: 50, unit: "USD"),
                    QuotaExtra(kind: .extra, used: 60, limit: 50, unit: "USD"),
                    QuotaExtra(kind: .extra, used: 12.5, unit: "USD"),
                    QuotaExtra(kind: .credits, left: 1234, unit: "credits"),
                    QuotaExtra(kind: .unknown, used: 1, unit: "USD"),
                ])
            ]).first)
        #expect(card.lines.map(\.left) == [0.75, 0, nil, nil])
    }

    @Test func anAccountOfWhichNothingIsKnownHasNoCard() {
        #expect(cards([quota(), quota(extra: [QuotaExtra(kind: .unknown, unit: "USD")])]).isEmpty)
        #expect(cards(spent: [spent(cost: nil, tokens: 0)]).isEmpty)
    }

    @Test func numbersOlderThanTwoHoursSayHowOldTheyAre() {
        let credits = [QuotaExtra(kind: .credits, left: 5, unit: "credits")]
        #expect(cards([quota(extra: credits, age: 7200)])[0].age == nil)
        #expect(cards([quota(extra: credits, age: 3 * 3600)])[0].age == "3 h ago")
    }

    @Test func onlyMoneyIsAnEstimate() {
        let words = UsageText()
        let (priced, part, tokens) = (
            cards(spent: [spent(cost: 3.2, tokens: 9)])[0],
            cards(spent: [spent(cost: 3.2, tokens: 9, unpriced: 4)])[0],
            cards(spent: [spent(cost: nil, tokens: 1_200_000)])[0]
        )
        #expect(priced.notes == [words.estimate, "Pi on studio"])
        #expect(part.notes == [words.estimate, words.unpriced(4), "Pi on studio"])
        #expect(tokens.notes == ["Pi on studio"])
        #expect(tokens.title.contains("1.2M tokens today"))
    }
}
