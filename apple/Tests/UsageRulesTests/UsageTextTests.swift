import Foundation
import Testing

@testable import UsageRules

private let en = UsageText()
private let ja = UsageText(japanese: true)

@Test func windowsHaveNames() {
    #expect(
        [300, 45, 1_440, 10_080].map { en.window(minutes: $0) } == ["5h", "45m", "Day", "Week"])
    #expect(
        [40_320, 43_200, 44_640].map { en.window(minutes: $0) } == ["Month", "Month", "Month"])
    #expect(en.window(minutes: 10_080, models: "Opus") == "Opus week")
    #expect(ja.window(minutes: 10_080, models: "Opus") == "Opus 週")
    #expect([300, 43_200].map { ja.window(minutes: $0) } == ["5時間", "月"])
}

@Test func aWindowSaysWhatIsLeftAndWhenItStartsOver() {
    #expect(en.left(of: "5h", percent: 72) == "5h: 72 % left")
    #expect(
        en.left(of: "Week", percent: 0, startsOver: "starts over Mon 9:00")
            == "Week: 0 % left, starts over Mon 9:00")
    #expect(ja.left(of: "週", percent: 0, startsOver: "9:00にリセット") == "週: 残り0%（9:00にリセット）")
}

@Test func whenAWindowStartsOverHasItsDayUnlessThatIsToday() throws {
    var calendar = Calendar(identifier: .gregorian)
    calendar.timeZone = try #require(TimeZone(identifier: "UTC"))
    let now = Date(timeIntervalSince1970: 1_797_035_400)  // 12 December 2026, 00:30
    func said(_ text: UsageText, in hours: Double) -> String {
        // Before AM stands a space that breaks no line.
        text.startsOver(now.addingTimeInterval(hours * 3600), now: now, calendar: calendar)
            .replacing("\u{202F}", with: " ")
    }
    #expect(said(en, in: 2) == "starts over 2:30 AM")
    #expect(said(ja, in: 2) == "2:30にリセット")
    #expect(said(en, in: 72).contains("Dec 15"))
    #expect(en.left(72) == "72 % left" && ja.left(72) == "残り72%")
}

@Test func moneyHasTheSignOfItsCurrencyAndNoEmptyCents() {
    #expect(en.extraUsage(12.4, of: 50, unit: "USD") == "Extra usage $12.40 of $50")
    #expect(ja.extraUsage(12.4, of: 50, unit: "USD") == "追加利用 $12.40 / $50")
    #expect(en.extraUsage(1234.5, of: nil, unit: "CHF") == "Extra usage 1,234.50 CHF")
    #expect(en.extraUsage(0.999, of: nil, unit: "EUR") == "Extra usage €1")
    #expect(en.credits(1234, unit: "credits") == "Credits 1,234 left")
    #expect(ja.credits(1234, unit: "credits") == "クレジット 残り1,234")
}

@Test func whatIsPaidByKeyIsMoneyOrElseTokens() {
    let money = (en.sum(cost: 3.2, tokens: 9), en.sum(cost: 41, tokens: 99))
    #expect(
        en.spent("Anthropic API", today: money.0, month: money.1)
            == "Anthropic API · $3.20 today · $41 this month")
    #expect(
        ja.spent("Anthropic API", today: money.0, month: money.1)
            == "Anthropic API · 今日 $3.20 · 今月 $41")
    #expect(en.sum(cost: nil, tokens: 0) == nil)
    #expect(en.spent("OpenRouter", today: nil, month: nil) == nil)
    #expect(
        [999, 1_200_000, 34_600, 2_000_000_000].map { en.sum(cost: nil, tokens: $0) }
            == ["999 tokens", "1.2M tokens", "35K tokens", "2B tokens"])
    #expect(ja.sum(cost: nil, tokens: 1_200_000) == "120万トークン")
}

@Test func whoReadItAndWhoElseSpendsItIsSaid() {
    let (omp, claude) = (en.who("omp", on: "MacBook Air"), en.who("claude", on: "Mac mini"))
    #expect(
        en.read(en.ago(180), by: omp, also: [claude])
            == "Read 3 min ago by Oh My Pi on MacBook Air. Also: Claude Code on Mac mini")
    #expect(
        ja.read(ja.ago(180), by: ja.who("omp", on: "MacBook Air"), also: [])
            == "3分前、MacBook AirのOh My Piが確認")
    #expect([59, 3 * 3600 + 59, 50 * 3600].map(en.ago) == ["just now", "3 h ago", "2 d ago"])
}
