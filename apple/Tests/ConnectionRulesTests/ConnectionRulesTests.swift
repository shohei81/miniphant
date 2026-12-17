import Testing

@testable import ConnectionRules

@Test func loopbackAddresses() {
    #expect(HubAddress.isLoopback("127.0.0.1:7878"))
    #expect(HubAddress.isLoopback("127.4.5.6:7878"))
    #expect(HubAddress.isLoopback("localhost:7878"))
    #expect(HubAddress.isLoopback("[::1]:7878"))
    #expect(!HubAddress.isLoopback("192.168.1.4:7878"))
    #expect(!HubAddress.isLoopback("[fe80::1]:7878"))
    #expect(!HubAddress.isLoopback("mac.example.net:7878"))
}

@Test func addressesThatMayBeLocal() {
    for address in [
        "10.0.0.2:7878", "172.16.0.1:7878", "172.31.255.1:7878", "192.168.1.4:7878",
        "169.254.3.3:7878", "[fe80::1]:7878", "[fd12:3456::1]:7878", "studio.local:7878",
    ] {
        #expect(HubAddress.mayBeLocal(address), "\(address)")
    }
    for address in ["8.8.8.8:7878", "172.32.0.1:7878", "100.64.0.1:7878", "[2001:db8::1]:7878", ""] {
        #expect(!HubAddress.mayBeLocal(address), "\(address)")
    }
}

@Test func localNetworkComesFirstWhenTheAddressDidNotAnswer() {
    let advice = CheckAdvice.advice(
        hints: [.hubAwake, .noRelay], directUnanswered: true, localNetworkAllowed: nil,
        address: "192.168.1.4:7878")
    #expect(advice == [.localNetwork, .hubAwake, .noRelay])
}

@Test func noLocalNetworkAdviceForAPublicAddressOrAnAllowedApp() {
    #expect(
        CheckAdvice.advice(
            hints: [.hubAwake], directUnanswered: true, localNetworkAllowed: nil,
            address: "8.8.8.8:7878") == [.hubAwake])
    #expect(
        CheckAdvice.advice(
            hints: [.hubAwake], directUnanswered: true, localNetworkAllowed: true,
            address: "192.168.1.4:7878") == [.hubAwake])
    #expect(
        CheckAdvice.advice(
            hints: [.hubAwake], directUnanswered: false, localNetworkAllowed: false,
            address: "192.168.1.4:7878") == [.hubAwake])
}

@Test func aRevokedDeviceIsToldOnlyThat() {
    #expect(
        CheckAdvice.advice(
            hints: [.hubAwake, .revoked], directUnanswered: true, localNetworkAllowed: nil,
            address: "192.168.1.4:7878") == [.revoked])
}
