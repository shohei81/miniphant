import Foundation
import MphantFFI
import Testing

@testable import Miniphant

private func blocks(_ source: String) -> [Markdown.Block] {
    Markdown.document(pieces: [.text(text: source)]).blocks
}

private func bullet(_ text: String, _ more: Markdown.Block...) -> Markdown.Item {
    .init(marker: .bullet, blocks: [.paragraph(text)] + more)
}

@Test func tablesKeepAlignmentAndBarsInCells() {
    let source = """
        Before
        | Name | Count | `a \\| b` |
        | :--- | ---: | :---: |
        | Files | 2 |
        | Escaped \\* | 3 | x | extra |

        After
        """
    #expect(
        blocks(source) == [
            .paragraph("Before"),
            .table(
                headers: ["Name", "Count", "`a | b`"], alignments: [.leading, .trailing, .center],
                rows: [["Files", "2", ""], ["Escaped \\*", "3", "x"]]),
            .paragraph("After"),
        ])
    // A bar alone makes no table.
    #expect(blocks("a | b\nc") == [.paragraph("a | b\nc")])
}

@Test func listsHoldWhatIsIndentedUnderThem() {
    let source = """
        1. First
           goes on
        2. With code:

           ```sh
           ls -l

             two
           ```
           - nested
             - deeper
        - [x] done
        - [ ] open
        """
    #expect(
        blocks(source) == [
            .list([
                .init(marker: .number("1."), blocks: [.paragraph("First\ngoes on")]),
                .init(
                    marker: .number("2."),
                    blocks: [
                        .paragraph("With code:"),
                        .code(language: "sh", text: "ls -l\n\n  two"),
                        .list([bullet("nested", .list([bullet("deeper")]))]),
                    ]),
                .init(marker: .task(done: true), blocks: [.paragraph("done")]),
                .init(marker: .task(done: false), blocks: [.paragraph("open")]),
            ])
        ])
    // Two blanks are enough under a number, as agents write it.
    #expect(
        blocks("1. one\n  - under\n2. two") == [
            .list([
                .init(
                    marker: .number("1."), blocks: [.paragraph("one"), .list([bullet("under")])]),
                .init(marker: .number("2."), blocks: [.paragraph("two")]),
            ])
        ])
    #expect(blocks("- a\n\nAfter") == [.list([bullet("a")]), .paragraph("After")])
}

@Test func signsInTextAreNoBlocks() {
    #expect(blocks("It began in\n1986. A year") == [.paragraph("It began in\n1986. A year")])
    #expect(blocks("#5 and -1 and *a*") == [.paragraph("#5 and -1 and *a*")])
    #expect(blocks("Title\n---") == [.heading(level: 2, text: "Title")])
    #expect(blocks("Text\n\n---") == [.paragraph("Text"), .rule])
    #expect(blocks("## C# ##") == [.heading(level: 2, text: "C#")])
}

@Test func codeEndsOnlyAtItsOwnFence() {
    #expect(
        blocks("~~~~md\n```js\nx\n```\n~~~~\nafter") == [
            .code(language: "md", text: "```js\nx\n```"), .paragraph("after"),
        ])
    // A reply still being written.
    #expect(blocks("```rust\nfn main") == [.code(language: "rust", text: "fn main")])
    #expect(
        blocks("text\n\n    $ make\n    ok\n") == [
            .paragraph("text"), .code(language: nil, text: "$ make\nok"),
        ])
}

@Test func quotesHoldBlocks() {
    #expect(
        blocks("> said\n> - one\n>\n> ## Two\nnot quoted") == [
            .quote([.paragraph("said"), .list([bullet("one")]), .heading(level: 2, text: "Two")]),
            .paragraph("not quoted"),
        ])
    #expect(blocks("> long\ngoes on") == [.quote([.paragraph("long\ngoes on")])])
}

@Test func drawingsShowOnceComplete() {
    let svg = "<svg><circle r=\"3\"/>\n</svg>"
    #expect(blocks("```svg\n\(svg)\n```") == [.svg(svg)])
    #expect(blocks(svg + "\ntext") == [.svg(svg), .paragraph("text")])
    #expect(blocks("```svg\n<svg><cir") == [.code(language: "svg", text: "<svg><cir")])
    #expect(blocks("```xml\n<a/>\n```") == [.code(language: "xml", text: "<a/>")])
}

@Test func imagesAreCutOutOfTheirText() {
    #expect(
        blocks("See ![Chart](out/chart.png \"t\") here") == [
            .paragraph("See"), .image(alt: "Chart", source: "out/chart.png"), .paragraph("here"),
        ])
    #expect(blocks("![a](<my file.png>)") == [.image(alt: "a", source: "my file.png")])
    #expect(
        blocks("[![b](https://x.y/b.svg)](https://x.y)") == [
            .image(alt: "b", source: "https://x.y/b.svg")
        ])
    #expect(
        blocks("<img alt='c' src=\"c.png\" width=40>") == [.image(alt: "c", source: "c.png")])
    #expect(blocks("write `![a](b)`") == [.paragraph("write `![a](b)`")])
}

@Test func formulasKeepTheirPlace() throws {
    let source = "| a |\n|---|\n| $x \\| y_1$ |\n\n- so **$a_b$**\n\n  $$\n  x\n  $$\n"
    let document = Markdown.document(source)
    #expect(document.formulas.map(\.latex).count == 3)
    guard case .table(_, _, let rows) = document.blocks[0],
        case .list(let items) = document.blocks[1], items[0].blocks.count == 2,
        case .paragraph(let text) = items[0].blocks[0], case .math(let latex) = items[0].blocks[1]
    else {
        Issue.record("\(document.blocks)")
        return
    }
    #expect(Markdown.hasFormula(rows[0][0]))
    #expect(latex.trimmingCharacters(in: .whitespacesAndNewlines) == "x")
    let parts = Markdown.parts(Markdown.inline(text), formulas: document.formulas[...])
    try #require(parts.count == 2)
    guard case .text(let before) = parts[0], case .formula(let formula) = parts[1] else {
        Issue.record("\(parts)")
        return
    }
    #expect(String(before.characters) == "so ")
    #expect(formula.source == "$a_b$")
    // Its number stays, whatever else the message has.
    #expect(Markdown.formulas(in: text, of: document.formulas).indices == 1..<2)
    #expect(Markdown.formulas(in: "\u{E0F0}-1\u{E0F1} " + text, of: document.formulas).count == 1)
}

@Test func codeOfAMessageIsFoundEverywhere() {
    let source =
        "```sh\nls\n```\n1. x\n   ```\n   nested\n   ```\n> ```\n> quoted\n> ```\n\n`inline`"
    #expect(Markdown.document(source).code == ["ls", "nested", "quoted"])
}

@Test func boldWorksBesideJapanese() {
    let text = Markdown.inline("これは**「強調」**です。`**code**`と**終わり。**次")
    #expect(String(text.characters) == "これは「強調」です。**code**と終わり。次")
    let bold = text.runs.filter {
        $0.inlinePresentationIntent?.contains(.stronglyEmphasized) == true
    }
    #expect(bold.map { String(text[$0.range].characters) } == ["「強調」", "終わり。"])
}

@Test func addressesAreLinks() {
    let text = Markdown.inline(
        "(https://a.b/c_(d)?x=1). `https://no.link` [t](https://e.f)、https://日本.jp/パス。次")
    let links = text.runs.compactMap { run in
        run.link.map { (String(text[run.range].characters), $0.absoluteString) }
    }
    #expect(links.map(\.0) == ["https://a.b/c_(d)?x=1", "t", "https://日本.jp/パス"])
    #expect(links[1].1 == "https://e.f")
}

@Test func wideTablesGiveRoomFairly() {
    #expect(TableLayout.widths([100, 50], room: 400) == [100, 50])
    // The widest wrap; the narrow keep their width.
    #expect(TableLayout.widths([60, 900, 700], room: 660) == [60, 300, 300])
    #expect(TableLayout.widths([60, 900, 200], room: 660) == [60, 400, 200])
    // Too many columns: they scroll rather than shrink to nothing.
    #expect(TableLayout.widths([500, 500, 500], room: 200) == [120, 120, 120])
}

@Test func notificationTextIsPlain() {
    #expect(Markdown.plainText("**Done**:\n\n`make`  ok", limit: 20) == "Done: make ok")
    #expect(Markdown.plainText("一二三四五", limit: 3) == "一二三…")
}

/// Agents write the address of a page as code, mostly.
@Test func whatNamesAPageOfTheMachineIsALink() {
    func links(_ source: String) -> [String] {
        Markdown.inline(source).runs.compactMap { $0.link?.absoluteString }
    }
    #expect(links("Open `http://localhost:5173` now") == ["http://localhost:5173/"])
    #expect(links("It runs at localhost:5173。") == ["http://localhost:5173/"])
    #expect(links("`open out/deck.html` or `slides/a.html`") == ["out/deck.html", "slides/a.html"])
    #expect(links("I changed index.html, port `5173`, `https://no.link`") == [])
}
