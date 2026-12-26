import Testing

@testable import ConnectionRules

@Test func localNetworkComesFirstWhenNothingElseLeadsThere() {
    #expect(
        CheckAdvice.advice(
            hints: [.noRelay, .hubAwake], onlyDirect: true, localNetworkAllowed: nil)
            == [.localNetwork, .noRelay, .hubAwake])
}

@Test func anAppThatIsAllowedOrHasARelayIsNotSentToThePermission() {
    #expect(
        CheckAdvice.advice(hints: [.hubAwake], onlyDirect: true, localNetworkAllowed: true)
            == [.hubAwake])
    #expect(
        CheckAdvice.advice(hints: [.hubAwake], onlyDirect: false, localNetworkAllowed: nil)
            == [.hubAwake])
}
