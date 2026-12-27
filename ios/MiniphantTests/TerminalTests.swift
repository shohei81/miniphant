import MphantFFI
import Testing
import UIKit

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

@MainActor
struct TerminalCanvasTests {
    @Test(arguments: [CursorShape.block, .bar, .underline])
    func aCursorOutsideTheRowsIsNotDrawn(shape: CursorShape) {
        let canvas = TerminalCanvas(frame: CGRect(x: 0, y: 0, width: 100, height: 60))
        canvas.rows = [line("one"), line("two")]
        // Room above the rows, so that a cursor over them would be seen.
        canvas.origin.y = canvas.font.cell.height
        func drawn(cursorAt row: Int?) -> Data {
            canvas.cursor = row.map { TerminalCanvas.Cursor(row: $0, col: 0, shape: shape) }
            return self.drawn(canvas)
        }
        let without = drawn(cursorAt: nil)
        #expect(drawn(cursorAt: 1) != without)
        #expect(drawn(cursorAt: -1) == without)
        #expect(drawn(cursorAt: 2) == without)
        canvas.rows = []
        #expect(drawn(cursorAt: 0) == drawn(cursorAt: nil))
    }

    @Test func whatWasDrawnBeforeIsNotTypesetAgain() {
        let canvas = TerminalCanvas(frame: CGRect(x: 0, y: 0, width: 200, height: 60))
        var typeset = 0
        canvas.typeset = {
            typeset += 1
            return CTLineCreateWithAttributedString($0)
        }
        canvas.rows = [line("╭──────╮"), line("│ done │"), line("╰──────╯")]
        _ = drawn(canvas)
        // The six signs of the box, and four letters.
        #expect(typeset == 10)
        _ = drawn(canvas)
        #expect(typeset == 10)
        canvas.rows[1] = line("│ gone │")
        _ = drawn(canvas)
        #expect(typeset == 11)
    }

    @Test func aSignDrawnBeforeTakesTheColourAndTheFontOfItsPlace() {
        let frame = CGRect(x: 0, y: 0, width: 200, height: 60)
        let used = TerminalCanvas(frame: frame)
        used.rows = [line("─│ ab"), line("ab")]
        _ = drawn(used)
        func isAsNew(_ rows: [ScreenLine], size: CGFloat = TerminalView.defaultSize) -> Bool {
            let new = TerminalCanvas(frame: frame)
            for canvas in [used, new] {
                canvas.font = TerminalFont(size: size)
                canvas.rows = rows
            }
            return drawn(used) == drawn(new)
        }
        var other = line("─│ ab")
        other.runs[0].fg = 0xE06C75
        #expect(isAsNew([other, line("ab")]))
        other.runs[0].bold = true
        #expect(isAsNew([other, line("ab")]))
        #expect(isAsNew([other, line("ab")], size: 18))
    }

    @Test func aSignOfAProgramIsDrawnAsALetter() {
        let canvas = TerminalCanvas(frame: CGRect(x: 0, y: 0, width: 200, height: 60))
        var typeset: [String] = []
        canvas.typeset = {
            typeset.append($0.string)
            return CTLineCreateWithAttributedString($0)
        }
        canvas.rows = [line("✳ ⏸1é")]
        _ = drawn(canvas)
        #expect(typeset == ["✳\u{FE0E}", "⏸\u{FE0E}", "1", "é"])
        // Those that are pictures to everybody stay.
        #expect("🚀⚠️日".map(asLetter) == ["🚀", "⚠️", "日"])
    }

    @Test func whatIsInSightIsThereToHear() async {
        let live = LiveTerminal()
        await live.open({ _, _ in ShrinkingScreen(noHandle: .init()) }, failed: { "\($0)" })
        let view = TerminalScroll(live: live)
        view.frame = CGRect(x: 0, y: 0, width: 200, height: 200)
        view.show(area: nil, fontSize: TerminalView.defaultSize, ground: .white)
        #expect(view.accessibilityValue == "one")
    }

    private func drawn(_ canvas: TerminalCanvas) -> Data {
        UIGraphicsImageRenderer(bounds: canvas.bounds).pngData { _ in canvas.draw(canvas.bounds) }
    }

    @Test func aScreenThatShrinksWhileItIsReadIsDrawn() async throws {
        let live = LiveTerminal()
        await live.open({ _, _ in ShrinkingScreen(noHandle: .init()) }, failed: { "\($0)" })
        let view = TerminalScroll(live: live)
        view.frame = CGRect(x: 0, y: 0, width: 200, height: 200)
        view.show(area: nil, fontSize: TerminalView.defaultSize, ground: .white)
        let canvas = try #require(view.subviews.lazy.compactMap { $0 as? TerminalCanvas }.first)
        #expect(canvas.rows.count == 1)
        #expect(canvas.cursor == nil)
        _ = UIGraphicsImageRenderer(bounds: canvas.bounds).image { _ in canvas.draw(canvas.bounds) }
    }
}

@MainActor
struct LiveTerminalTests {
    @Test func behindAConversationTheTerminalIsNotAsNarrowAsThePhone() async {
        let live = LiveTerminal()
        let screen = SizedScreen(noHandle: .init())
        live.measured(ScreenSize(cols: 50, rows: 43))
        await live.open({ _, _ in screen }, failed: { "\($0)" })
        live.fitUnseen()
        #expect(screen.size.cols >= 80)
        #expect(screen.size.rows >= 43)
        // Shown again, it has the phone's.
        live.fit(true)
        #expect(screen.size == ScreenSize(cols: 50, rows: 43))
    }
}

/// Has the size it was given last.
private final class SizedScreen: LiveScreen, @unchecked Sendable {
    var size = ScreenSize(cols: 50, rows: 43)

    override func fit(size: ScreenSize?) { if let size { self.size = size } }
    override func state() -> TerminalState? {
        TerminalState(cols: size.cols, rows: size.rows, typing: .plain, input: nil, agent: nil)
    }
}

/// Has three lines when asked how many, and only the first when they are read.
private final class ShrinkingScreen: LiveScreen, @unchecked Sendable {
    override func total() -> UInt32 { 3 }
    override func rows(first: UInt32, count: UInt32) -> [ScreenLine] { [line("one")] }
    override func cursor() -> ScreenCursor? { ScreenCursor(row: 2, col: 0, shape: .block) }
    override func state() -> TerminalState? {
        TerminalState(cols: 20, rows: 3, typing: .shell, input: nil, agent: nil)
    }
}

private func line(_ text: String) -> ScreenLine {
    ScreenLine(runs: [
        ScreenRun(
            text: text, cells: UInt32(text.count), fg: nil, bg: nil, inverse: false, bold: false,
            dim: false, italic: false, underline: false, strike: false)
    ])
}

@MainActor
struct ScreenLightTests {
    @Test func theScreenStaysOnUntilTheLastTerminalIsGone() {
        var isOn = false
        let light = ScreenLight { isOn = $0 }
        let (first, second) = (UUID(), UUID())
        light.keep(true, for: first)
        #expect(isOn)
        light.keep(true, for: second)
        light.keep(false, for: first)
        #expect(isOn)
        light.keep(false, for: second)
        #expect(!isOn)
    }
}

struct CellWidthTests {
    @Test func wideCharactersTakeTwoCells() {
        #expect(cellWidths(of: Array("abc"), cells: 3) == [1, 1, 1])
        #expect(cellWidths(of: Array("日本"), cells: 4) == [2, 2])
        #expect(cellWidths(of: Array("a日b🚀"), cells: 6) == [1, 2, 1, 2])
    }
}
