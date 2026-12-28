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

@Test func aSilentMachineIsExplainedByWhereThePhoneIs() {
    let home = Net(address: "192.168.1.7", bits: 24)
    let cafe = Net(address: "10.0.3.9", bits: 16)
    let (lan, tailscale) = ("192.168.1.20", "100.101.102.103")
    func why(_ addresses: [String], _ place: Place) -> Silence {
        Silence(addresses: addresses, from: place)
    }
    #expect(why([lan], Place(online: false)) == .offline)
    #expect(why([lan], Place(networks: [home])) == .asleep)
    #expect(why([lan, tailscale], Place(networks: [home])) == .asleep)
    #expect(why([lan], Place(networks: [cafe])) == .homeOnly)
    #expect(why([lan], Place()) == .homeOnly)
    #expect(why([lan, tailscale], Place(networks: [cafe])) == .tailscaleOff)
    #expect(why([lan, tailscale], Place(tailscale: true, networks: [cafe])) == .asleep)
    #expect(why([lan], Place(tailscale: true, networks: [cafe])) == .homeOnly)
    #expect(why(["studio.local"], Place(networks: [cafe])) == .asleep)
    #expect(!isTailscales("100.128.0.1") && !isTailscales("fd00::1"))
}
