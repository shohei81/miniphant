import CoreGraphics
import Testing

@testable import Miniphant

struct TerminalGridTests {
    private let grid = TerminalGrid(cell: CGSize(width: 7.2, height: 15))

    @Test func aWidthOfWholeCellsKeepsItsLast() {
        let size = grid.content(cols: 53, lines: 40)
        #expect(grid.fitting(size) == (53, 40))
        #expect(grid.fitting(CGSize(width: size.width - 1, height: size.height)).cols == 52)
    }

    @Test func aSizeIsNeverTooSmallToDrawIn() {
        #expect(grid.fitting(.zero) == (20, 5))
    }

    @Test func onlyTheLinesInSightAreDrawn() {
        let visible = CGRect(x: 0, y: grid.top(of: 10) + 1, width: 100, height: 30)
        #expect(grid.lines(in: visible, of: 100) == 10..<13)
        #expect(grid.lines(in: visible, of: 11) == 10..<11)
        #expect(grid.lines(in: visible, of: 4).isEmpty)
        // Pulled past the top.
        let pulled = CGRect(x: 0, y: -60, width: 9, height: grid.top(of: 3) + 59)
        #expect(grid.lines(in: pulled, of: 9) == 0..<3)
    }

    @Test func theEndIsFollowedButNotPastTheCursor() {
        let content = grid.content(cols: 80, lines: 40).height
        // A prompt at the top of an empty screen, half of it under the keyboard.
        #expect(grid.following(cursor: 0, content: content, height: 300) == 0)
        #expect(grid.following(cursor: 39, content: content, height: 300) == content - 300)
        #expect(grid.following(cursor: nil, content: 100, height: 300) == 0)
    }
}

struct CellWidthTests {
    @Test func wideCharactersTakeTwoCells() {
        #expect(cellWidths(of: Array("abc"), cells: 3) == [1, 1, 1])
        #expect(cellWidths(of: Array("日本"), cells: 4) == [2, 2])
        #expect(cellWidths(of: Array("a日b🚀"), cells: 6) == [1, 2, 1, 2])
    }
}
