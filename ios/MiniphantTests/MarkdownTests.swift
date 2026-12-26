import Foundation
import Testing

@testable import Miniphant

struct MarkdownTests {
    private func blocks(_ source: String) -> [Markdown.Block] { Markdown(source).blocks }

    @Test func fencedCodeIsABlockOfItsOwn() {
        #expect(
            blocks("Run this:\n```sh\njust check\n```\nThen look.") == [
                .paragraph([.text("Run this:")]), .code("just check", language: "sh"),
                .paragraph([.text("Then look.")]),
            ])
    }

    @Test func whatIsUnfinishedShowsWhileTheReplyGrows() {
        #expect(blocks("```\nlet a = 1") == [.code("let a = 1", language: nil)])
        #expect(blocks("a **b") == [.paragraph([.text("a **b")])])
        #expect(blocks("a `b") == [.paragraph([.text("a `b")])])
        #expect(blocks("[a](https://b.example") != [])
    }

    @Test func marksNest() {
        #expect(
            blocks("**a *b*** and ~~c~~") == [
                .paragraph([
                    .strong([.text("a "), .emphasis([.text("b")])]), .text(" and "),
                    .strike([.text("c")]),
                ])
            ])
    }

    @Test func namesKeepTheirUnderscoresAndCodeItsStars() {
        #expect(
            blocks("snake_case_name and `a * b * c`") == [
                .paragraph([.text("snake_case_name and "), .code("a * b * c")])
            ])
    }

    @Test func listsNestAndNumbersGoOn() {
        #expect(
            blocks("3. one\n   - inner\n4. two") == [
                .list(
                    first: 3,
                    items: [
                        [
                            .paragraph([.text("one")]),
                            .list(first: nil, items: [[.paragraph([.text("inner")])]]),
                        ],
                        [.paragraph([.text("two")])],
                    ])
            ])
    }

    @Test func itemsWithABoxAreTickedOrNot() {
        #expect(
            blocks("- [x] clean\n- [ ] test\n- [x]y") == [
                .list(
                    first: nil,
                    items: [
                        [.paragraph([.text("clean")])], [.paragraph([.text("test")])],
                        [.paragraph([.text("[x]y")])],
                    ],
                    done: [0: true, 1: false])
            ])
    }

    @Test func tablesHaveTheirCells() {
        #expect(
            blocks("| a | b |\n|---|:-:|\n| 1 | `x\\|y` |") == [
                .table(
                    headers: [[.text("a")], [.text("b")]],
                    rows: [[[.text("1")], [.code("x|y")]]])
            ])
    }

    @Test func onlyWebAndMailLinksCanBeTapped() throws {
        let url = try #require(URL(string: "https://a.example/b_(c)"))
        #expect(blocks("[x](https://a.example/b_(c))") == [.paragraph([.link([.text("x")], url)])])
        #expect(
            blocks("[x](javascript:alert)") == [.paragraph([.text("[x](javascript:alert)")])])
    }

    @Test(arguments: ["src/relay.rs:12", "relay.rs:12", "/a/relay.rs", "file:///a/relay.rs"])
    func aFileOfTheMachineIsCalledByItsName(address: String) {
        #expect(blocks("[relay.rs](\(address))") == [.paragraph([.text("relay.rs")])])
    }

    @Test func aBareAddressEndsBeforeWhatFollowsIt() throws {
        let url = try #require(URL(string: "https://a.example/b"))
        let link = Markdown.Inline.link([.text("https://a.example/b")], url)
        #expect(
            blocks("see https://a.example/b.") == [.paragraph([.text("see "), link, .text(".")])])
        #expect(blocks("https://a.example/b。次") == [.paragraph([link, .text("。次")])])
    }

    @Test func picturesAreBlocks() {
        #expect(
            blocks("![a chart](out/chart.png)") == [.image(alt: "a chart", source: "out/chart.png")]
        )
        #expect(blocks("```svg\n<svg/>\n```") == [.svg("<svg/>")])
        #expect(blocks("<svg width=\"1\">\n</svg>\nend").first == .svg("<svg width=\"1\">\n</svg>"))
    }

    @Test func mathematicsIsNotReadAsMarkdown() {
        let markdown = Markdown([
            .text("So **"), .math("a_1 * b_1", display: false), .text("** holds:"),
            .math("x^{*} < y", display: true), .text("- "), .math("z", display: false),
        ])
        #expect(
            markdown.blocks == [
                .paragraph([.text("So "), .strong([.math("a_1 * b_1")]), .text(" holds:")]),
                .math("x^{*} < y"),
                .list(first: nil, items: [[.paragraph([.math("z")])]]),
            ])
    }

    @Test func plainTextDropsMarksAndCuts() {
        #expect(Markdown.plainText("**Done**: see `x`\n\n- a", limit: 240) == "Done: see x a")
        #expect(Markdown.plainText("abcdef", limit: 3) == "abc…")
    }
}
