import Foundation
import Testing

@testable import UsageRules

private func clock(_ date: Date) -> String {
    "@\(Int(date.timeIntervalSince1970))"
}

@Test func eachWindowSaysWhatIsLeftOfIt() {
    let line = usageLine(
        [
            UsageMeter(minutes: 300, usedPercent: 76, resetsAt: 1_000),
            UsageMeter(minutes: 10_080, usedPercent: 28, resetsAt: 2_000),
            UsageMeter(minutes: 10_080, models: "Opus", usedPercent: 0),
        ], time: clock)
    #expect(line == "5h 24% left · Week 72% left · Opus week 100% left")
}

@Test func aWindowNearlyGoneSaysWhenItStartsOver() {
    let line = usageLine(
        [
            UsageMeter(minutes: 300, usedPercent: 85, resetsAt: 1_797_000_000),
            UsageMeter(minutes: 10_080, usedPercent: 100),
        ], time: clock)
    #expect(line == "5h 15% left until @1797000000 · Week 0% left")
}

@Test func theLineReadsInJapaneseToo() {
    let meters = [
        UsageMeter(minutes: 300, usedPercent: 85, resetsAt: 1_797_000_000),
        UsageMeter(minutes: 10_080, models: "Opus", usedPercent: 40),
    ]
    #expect(
        usageLine(meters, words: .japanese, time: clock)
            == "5時間 残り15%（@1797000000まで） · Opus 週 残り60%")
}

@Test func enginesAndOddWindowsHaveNames() {
    #expect(usageEngineName("claude") == "Claude")
    #expect(usageEngineName("gemini") == "Gemini")
    #expect(usageWindowName(UsageMeter(minutes: 1_440, usedPercent: 0)) == "Day")
    #expect(usageWindowName(UsageMeter(minutes: 45, usedPercent: 0)) == "45m")
}
