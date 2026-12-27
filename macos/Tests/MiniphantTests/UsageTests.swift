import Foundation
import MphantFFI
import Testing
import UsageRules

@testable import HubSession
@testable import Miniphant

/// A hub that counts how often it is asked for its usage.
private final class CountingHub: Hub, @unchecked Sendable {
    private let count = Guarded(0)

    var asked: Int { count.withLock { $0 } }

    override func usageAnswer(zone: String?) async throws -> UsageAnswer {
        count.withLock { $0 += 1 }
        return UsageAnswer()
    }

    override func route() -> Route? { nil }
    override func devices() async throws -> [DeviceInfo] { [] }
}

private let now: UInt64 = 1_800_000_000

private func quota(
    windows: [QuotaWindow], extra: [QuotaExtra] = [], account: String? = nil, age: UInt64 = 180
) -> Quota {
    Quota(
        id: "a", provider: "anthropic", name: "Claude", mark: "claude", account: account,
        plan: "Max 5x", windows: windows, extra: extra,
        seen: [
            UsageSeen(machine: "a", harness: "omp", asOf: now - age),
            UsageSeen(machine: "b", harness: "claude", asOf: now - age - 60),
        ], asOf: now - age)
}

private func window(_ minutes: UInt32, _ left: UInt8, models: String? = nil) -> QuotaWindow {
    QuotaWindow(minutes: minutes, models: models, leftPercent: left, asOf: now)
}

private func rows(_ quotas: [Quota], _ spent: [Spent] = []) -> [UsageRow] {
    UsageRow.all(
        of: UsageOverview(quotas: quotas, spent: spent), names: ["a": "Air", "b": "mini"],
        text: UsageText(), now: Date(timeIntervalSince1970: TimeInterval(now)))
}

@Test func aQuotaIsOneRowThatSaysWhoReadItAndWhoElseSpendsIt() throws {
    let windows = [window(300, 72), window(10_080, 0), window(10_080, 40, models: "Opus")]
    let row = try #require(rows([quota(windows: windows)]).first)
    #expect(row.meters.map(\.label) == ["5h · 72 %", "Week · 0 %"])
    #expect(row.meters.map(\.left) == [72, 0] && row.account == nil && row.age == nil)
    #expect(
        row.says == """
            Claude Max 5x
            5h: 72 % left
            Week: 0 % left
            Opus week: 40 % left
            Read 3 min ago by Oh My Pi on Air. Also: Claude Code on mini
            """)
    // Of single models only where nothing else is known.
    let alone = rows([quota(windows: [window(43_200, 40, models: "Gemini")])])
    #expect(alone.first?.meters.map(\.label) == ["Gemini month · 40 %"])
}

@Test func numbersOlderThanTwoHoursSaySo() {
    let ages = [7_200, 3 * 3600 + 59].map { age in
        rows([quota(windows: [window(300, 5)], age: age)])[0].age
    }
    #expect(ages == [nil, "3 h ago"])
}

@Test func moneyHasABarOnlyWithALimit() {
    let extra = [
        QuotaExtra(kind: .extra, used: 12.5, limit: 50, unit: "USD"),
        // Spent beyond it.
        QuotaExtra(kind: .extra, used: 60, limit: 50, unit: "USD"),
        QuotaExtra(kind: .extra, used: 3, unit: "USD"),
        QuotaExtra(kind: .credits, left: 1234, unit: "credits"),
        QuotaExtra(kind: .unknown, used: 1, unit: "USD"),
    ]
    let money = rows([quota(windows: [], extra: extra)]).first?.money
    #expect(money?.map(\.left) == [0.75, 0, nil, nil])
    #expect(money?.last?.text == "Credits 1,234 left")
    // Nothing to show is no row.
    #expect(rows([quota(windows: [])]) == [])
}

@Test func whatIsPaidByKeySaysThatItIsAnEstimate() {
    func spent(_ today: SpentSum, _ month: SpentSum) -> Spent {
        Spent(
            provider: "anthropic", name: "Anthropic API", mark: "claude", today: today,
            month: month, seen: [UsageSeen(machine: "a", harness: "omp", asOf: now)])
    }
    let nothing = SpentSum(tokens: 0)
    let shown = rows(
        [],
        [
            spent(
                SpentSum(cost: 3.2, tokens: 9), SpentSum(cost: 41, tokens: 99, unpriced: 1_200_000)),
            spent(nothing, SpentSum(tokens: 34_600, unpriced: 34_600)), spent(nothing, nothing),
        ])
    let line = "Anthropic API · $3.20 today · $41 this month"
    #expect(
        shown.map(\.money) == [
            [.init(text: line)], [.init(text: "Anthropic API · 35K tokens this month")],
        ])
    #expect(
        shown.first?.says == """
            \(line)
            Counted by the agents from list prices; the bill may differ
            1.2M tokens without a known price come on top
            Oh My Pi on Air
            """)
    #expect(shown.last?.says.contains("prices") == false)
}

/// A machine that is connected to such a hub.
@MainActor
private func connected() async throws -> (CountingHub, HubSession) {
    let hub = CountingHub(noHandle: .init())
    let machine = HubSession(
        id: UUID(), customName: nil, login: nil, device: Device(noHandle: .init()),
        delegate: MacSession())
    let code = String(repeating: "00", count: 32)
    var observer: (any HubObserver)?
    try machine.connect(login: "mphant://127.0.0.1:1/mph1.\(code).\(code)", host: nil) {
        throw HubError.Closed(message: "Not checked here.")
    } dial: {
        observer = $0
        return hub
    }
    observer?.statusChanged(status: .connected)
    try await wait { machine.state == .connected }
    return (hub, machine)
}

/// Returns once it is so, or gives up after a few seconds.
@MainActor
private func wait(until isSo: () -> Bool) async throws {
    for _ in 0..<200 where !isSo() { try await Task.sleep(for: .milliseconds(10)) }
}

@MainActor
@Test func aMachineIsAskedForItsUsageOnceAnIntervalHoweverOftenThatBegins() async throws {
    let desk = try await connected()
    let rounds = UsageRounds(every: .seconds(600))
    // The second machine is asked once the first has answered.
    for _ in 0..<2 {
        let next = try await connected()
        let shown = Task { await rounds.watch([desk.1, next.1]) }
        try await wait { next.0.asked == 1 }
        shown.cancel()
        await shown.value
        #expect(desk.0.asked == 1 && next.0.asked == 1)
    }
}

@MainActor
@Test func aMachineIsAskedForItsUsageAgainWhenItIsOld() async throws {
    let (hub, machine) = try await connected()
    let rounds = UsageRounds(every: .milliseconds(20))
    let shown = Task { await rounds.watch([machine]) }
    try await wait { hub.asked >= 3 }
    shown.cancel()
    await shown.value
    let asked = hub.asked
    #expect(asked >= 3)

    // Nobody sees it, until it is seen again.
    try await Task.sleep(for: .milliseconds(100))
    #expect(hub.asked == asked)
    let again = Task { await rounds.watch([machine]) }
    try await wait { hub.asked > asked }
    again.cancel()
    #expect(hub.asked > asked)
}
