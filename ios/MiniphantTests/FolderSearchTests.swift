import MphantFFI
import Testing

@testable import Miniphant

struct FolderSearchTests {
    private let folders = [
        "/Users/a/src/miniphant", "/Users/a/src/phantom-docs", "/Users/a/mini", "/Users/a/notes",
    ]

    @Test func nothingTypedKeepsTheMachinesOrder() {
        #expect(FolderSearch.matches(" ", in: folders) == folders)
    }

    @Test func theFoldersOwnNameCountsForMore() {
        #expect(FolderSearch.matches("mini", in: folders).prefix(2).contains("/Users/a/mini"))
        #expect(FolderSearch.matches("phan", in: folders).count == 2)
        #expect(FolderSearch.matches("not", in: folders).first == "/Users/a/notes")
        #expect(FolderSearch.matches("xyz", in: folders).isEmpty)
    }

    @Test func whatTheMachineFoundGoesBeforeLettersSomewhere() {
        let known = folders.map { KnownFolder(path: $0, usedAt: nil) }
        let found = ["/Users/a/deep/docs", "/Users/a/src/phantom-docs"].map {
            KnownFolder(path: $0, usedAt: nil)
        }
        let listed = FolderSearch.listed("docs", known: known, found: found).map(\.path)
        #expect(listed == ["/Users/a/src/phantom-docs", "/Users/a/deep/docs"])
        let far = FolderSearch.listed("dos", known: known, found: found).map(\.path)
        #expect(far.first == "/Users/a/deep/docs")
    }

    @Test func aPathIsToldFromWords() {
        #expect(FolderSearch.isPath("~/src") && FolderSearch.isPath("/") && FolderSearch.isPath("~"))
        #expect(!FolderSearch.isPath("src/a") && !FolderSearch.isPath("~a"))
    }

    @Test func browsingGoesUpAndDown() {
        #expect(FolderSearch.parent(of: "/Users/a") == "/Users")
        #expect(FolderSearch.parent(of: "/Users") == "/")
        #expect(FolderSearch.parent(of: "/") == nil)
        #expect(FolderSearch.child("a", of: "/") == "/a")
        #expect(FolderSearch.child("b", of: "/a") == "/a/b")
    }
}
