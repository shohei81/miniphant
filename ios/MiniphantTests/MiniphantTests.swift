import Foundation
import NotificationRules
import Testing

@testable import Miniphant

@Suite(.serialized)
struct PairingStoreTests {
    @Test func aLinkIsKeptReplacedAndForgotten() throws {
        let machine = UUID()
        defer { PairingStore.remove(for: machine) }
        #expect(PairingStore.link(for: machine) == nil)
        try PairingStore.save("mphant://192.168.1.20:4747/mph1.a.b", for: machine)
        #expect(PairingStore.link(for: machine) == "mphant://192.168.1.20:4747/mph1.a.b")
        try PairingStore.save("mphant://192.168.1.20:4747/mph1.c.d", for: machine)
        #expect(PairingStore.link(for: machine) == "mphant://192.168.1.20:4747/mph1.c.d")
        PairingStore.remove(for: machine)
        #expect(PairingStore.link(for: machine) == nil)
    }

    @Test func thePhoneKeepsLinksUnderItsOwnService() {
        // The Mac app's service is `<its bundle id>.pairing-link`.
        #expect(PairingStore.service == "dev.miniphant.ios.pairing-link")
    }
}

@MainActor
struct NotificationTargetTests {
    @Test(arguments: [
        NotificationTarget.session(machine: UUID(), session: "w1:p2"),
        .bot(machine: UUID(), bot: "mail"),
        .approval(machine: UUID(), id: 42),
    ])
    func aTappedNotificationOpensWhatItIsAbout(target: NotificationTarget) {
        let info: [AnyHashable: Any] = Notifier.userInfo(for: target)
        #expect(Notifier.target(of: info) == target)
    }

    @Test func aNotificationAboutNothingOpensNothing() {
        #expect(Notifier.target(of: Notifier.userInfo(for: nil)) == nil)
    }
}

struct MarkdownTests {
    @Test func fencedCodeIsABlockOfItsOwn() {
        let blocks = Markdown.blocks("Run this:\n\n```sh\njust check\n```\nThen look.")
        #expect(blocks == [.text("Run this:"), .code("just check"), .text("Then look.")])
    }

    @Test func anUnclosedFenceShowsAsCodeWhileTheReplyStreams() {
        #expect(Markdown.blocks("```\nlet a = 1") == [.code("let a = 1")])
    }

    @Test func plainTextDropsMarksAndCuts() {
        #expect(Markdown.plainText("**Done**: see `x`", limit: 240) == "Done: see x")
        #expect(Markdown.plainText("abcdef", limit: 3) == "abc…")
    }
}
