import Testing

@testable import ConnectionRules

@Test(arguments: [CheckAdvice.sameNetwork, .tailscaleOn])
func localNetworkComesFirstForASilentMachineElsewhere(where place: CheckAdvice) {
    #expect(
        CheckAdvice.advice(hints: [.hubAwake, place], localNetworkAllowed: false)
            == [.localNetwork, .hubAwake, place])
    #expect(
        CheckAdvice.advice(hints: [.hubAwake, place], localNetworkAllowed: true)
            == [.hubAwake, place])
}

@Test(arguments: [CheckAdvice.revoked, .outdated, .otherHub, .hubAwake])
func thePermissionIsNotBlamedForAnythingElse(hint: CheckAdvice) {
    #expect(CheckAdvice.advice(hints: [hint], localNetworkAllowed: false) == [hint])
}
