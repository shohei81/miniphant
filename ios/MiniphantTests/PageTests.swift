import Foundation
import HubSession
import MphantFFI
import Testing

@testable import Miniphant

@MainActor
struct PageTests {
    private func links(_ folder: String? = "/src/web", names: Bool = true) -> PageLinks {
        PageLinks(folder: folder, names: names) { _ in }
    }

    // MARK: - What opens here

    @Test(arguments: [
        ("http://localhost:5173", "http://localhost:5173"),
        ("http://0.0.0.0:8000/docs", "http://localhost:8000/docs"),
        ("https://127.0.0.1:3000/", "https://127.0.0.1:3000"),
        ("5173", "http://localhost:5173"),
        ("localhost:3000/pricing", "http://localhost:3000/pricing"),
        ("slides/index.html#/3", "slides/index.html#/3"),
        ("/src/web/out/%E8%B3%87%E6%96%99.html", "out/資料.html"),
        ("a#b.html", "a#b.html"),
    ])
    func thePagesOfTheMachineOpenHere(_ link: String, _ address: String) {
        #expect(links().place(of: link)?.address == address)
    }

    @Test(arguments: [
        "https://example.com/index.html", "http://localhost.example.com:80/",
        "http://localhost:80@example.com/", "http://192.168.0.7:5173/", "mphant://pair/x",
        "file:///etc/hosts.html", "../other.html", "src/main.rs", "mailto:a@example.com",
    ])
    func allElseDoesNot(_ link: String) {
        #expect(links().place(of: link) == nil)
    }

    /// A machine that is too old says what helps; the name of a file there is just a name.
    @Test func withoutPagesOnlyALinkToTheMachineItselfLeadsHere() {
        #expect(links(names: false).place(of: "http://localhost:5173/") != nil)
        #expect(links(names: false).place(of: "slides.html") == nil)
        #expect(links(names: false).named(in: "localhost:5173", code: true).isEmpty)
    }

    @Test func aLinkToAnHtmlFileStaysOne() {
        let file = URL(string: "out/a.html#/3")!
        #expect(
            Markdown("[the deck](out/a.html#/3)").blocks
                == [.paragraph([.link([.text("the deck")], file)])])
        #expect(Markdown("[x](a.html:12)").blocks == [.paragraph([.text("x")])])
    }

    @Test func anAddressInATerminalIsFoundByItsCells() {
        func line(_ text: String, cells: Int) -> ScreenLine {
            ScreenLine(runs: [
                ScreenRun(
                    text: text, cells: UInt32(cells), fg: nil, bg: nil, inverse: false, bold: false,
                    dim: false, italic: false, underline: false, strike: false)
            ])
        }
        func found(_ rows: [ScreenLine], _ cols: Int) -> [TerminalLink] {
            TerminalLink.all(in: rows, cols: cols) { links().named(in: $0, code: false) }
        }
        let address = URL(string: "http://localhost:5173/")!
        // What stands before it is two cells wide each.
        #expect(
            found([line("開発: localhost:5173", cells: 20)], 40)
                == [TerminalLink(row: 0, cols: 6..<20, link: address)])
        // It goes on in the next row, where the first is full.
        let (first, second) = (line("at http://localhost", cells: 19), line(":5173/ ok", cells: 9))
        #expect(
            found([first, second], 19) == [
                TerminalLink(row: 0, cols: 3..<19, link: address),
                TerminalLink(row: 1, cols: 0..<6, link: address),
            ])
        #expect(found([first, second], 40).isEmpty)
    }

    // MARK: - What a page is called

    @Test func aFileIsCalledByItsPathAndNeverByItsKey() {
        let leads = [
            "http://127.0.0.1:50001": "", "http://localhost:50002": "http://localhost:5173",
        ]
        func place(_ url: String) -> PagePlace? { PagePlace(URL(string: url)!, leads: leads) }
        let first = place("http://127.0.0.1:50001/out/a%20b.html?miniphant-key=7f3a#/3")
        #expect(first == .file("out/a b.html", at: "#/3"))
        #expect(first?.address == "out/a b.html#/3")
        #expect(place("http://127.0.0.1:50001/dist/") == .file("dist/index.html"))
        // At another port than at the machine, where that one is taken here.
        #expect(place("http://localhost:50002/a?b=c")?.address == "http://localhost:5173/a?b=c")
        #expect(place("http://localhost:3000/")?.short == "localhost:3000")
        #expect(place("https://example.com/") == nil)
    }

    // MARK: - What a page may not do

    @Test func aPageOpensNoOtherApp() {
        for link in ["https://example.com/", "mailto:a@example.com"] {
            #expect(PageLinks.isForBrowser(URL(string: link)!))
        }
        for link in ["mphant://pair/x", "tel:110", "itms-apps://x", "file:///a", "shortcuts://x"] {
            #expect(!PageLinks.isForBrowser(URL(string: link)!), "\(link)")
        }
    }

    // MARK: - What is written to the agent

    @Test func whatWasWrittenStaysBeforeThePage() {
        let address = "http://localhost:5173"
        #expect(PageWords.telling("", of: address, selected: "") == "\(address) ")
        #expect(
            PageWords.telling("Make it red ", of: address, selected: " one\ntwo\n")
                == "Make it red\n\n> one\n> two\n\n\(address) ")
        // A second picture of the same page.
        #expect(
            PageWords.telling("\(address) too tall", of: address, selected: " ")
                == "\(address) too tall ")
        #expect(
            PageWords.adding("Start it again.", to: "Make it red ")
                == "Make it red\n\nStart it again.")
    }
}
