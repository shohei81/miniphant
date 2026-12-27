import MphantFFI
import Testing

@testable import Miniphant

struct ContextTests {
    private func filled(_ tokens: UInt64, of window: UInt64?) -> ContextUse {
        ContextUse(tokens: tokens, window: window, compact: "/compact")
    }

    @Test func tokensAreCountedShortly() {
        let counts: [(UInt64, String)] = [
            (0, "0"), (999, "999"), (1000, "1k"), (84_499, "84k"), (84_500, "85k"),
            (999_499, "999k"), (999_500, "1M"), (1_240_000, "1.2M"), (2_000_000, "2M"),
        ]
        for (tokens, text) in counts { #expect(ContextUse.count(tokens) == text) }
    }

    @Test func withoutAWindowTheTokensStandAlone() {
        #expect(filled(84_000, of: 200_000).figure == "42 %")
        #expect(filled(84_000, of: nil).figure == "84k")
        #expect(!filled(9_000_000, of: nil).isNearlyFull)
    }

    @Test func itIsNearlyFullFromEightyPercentOn() {
        #expect(!filled(158_000, of: 200_000).isNearlyFull)
        #expect(filled(160_000, of: 200_000).isNearlyFull)
    }

    @Test @MainActor func aCommandNeverTakesThePlaceOfAMessage() {
        let draft = Draft()
        #expect(draft.begin(with: "/compact") && draft.text == "/compact")
        #expect(!draft.begin(with: "/compact"))
        draft.text = "look"
        #expect(!draft.begin(with: "/compact") && draft.text == "look")
    }
}
