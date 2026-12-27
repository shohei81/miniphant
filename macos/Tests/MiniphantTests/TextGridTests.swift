import AppKit
import MphantFFI
import Testing

@testable import Miniphant

@MainActor
private func grid(_ text: String) -> LineGrid { LineGrid(text, face: .regular) }

@MainActor
@Test func wideCharactersTakeTwoCells() {
    let line = grid("a日本é")
    #expect(line.count == 4)
    #expect(line.width == 6)
    #expect(line.cells(of: 1) == 1..<3)
    #expect(line.cells(of: 3) == 5..<6)
    // Both halves of a character are that character.
    #expect(line.column(at: 3) == 2)
    #expect(line.column(at: 4) == 2)
    // Halfwidth katakana stand in one cell, their voice mark in another.
    #expect(grid("ｱ").width == 1)
    #expect(grid("ｶﾞ").count == 1 && grid("ｶﾞ").width == 2)
    #expect(grid("👩‍💻🇯🇵❤️1️⃣").count == 4 && grid("👩‍💻🇯🇵❤️1️⃣").width == 8)
}

@MainActor
@Test func tabsReachToTheNextStop() {
    let line = grid("\ta\tb")
    #expect(line.cells(of: 0) == 0..<4)
    #expect(line.cells(of: 1) == 4..<5)
    #expect(line.cells(of: 2) == 5..<8)
    #expect(line.column(at: 6) == 2)
}

@MainActor
@Test func cursorAndSelectionShowWhereThereIsNoText() {
    #expect(grid("").cells(of: 0) == 0..<1)
    #expect(grid("").cells(from: 0, to: 0) == 0..<1)
    #expect(grid("日本").cells(of: 2) == 4..<5)
    // A selection to beyond the end stops there.
    #expect(grid("日本").cells(from: 1, to: 9) == 2..<4)
    #expect(grid("ab").column(at: 7) == 2)
}

/// Glyphs of a line stand in their own cells, wherever the line is cut into
/// stretches and whatever font they come from.
@MainActor
@Test func glyphsStandInTheirCells() {
    let cell = TextFace.regular.cell
    let line = grid(String(repeating: "漢a", count: 600))
    let far = line.glyphs(in: line.cells(of: 1100))
    let places = far.flatMap(\.positions).map(\.x)
    // The stretch that holds column 1100 begins at column 1024.
    let first = CGFloat(line.cells(of: 1024).lowerBound) * cell
    #expect(places.min()! >= first && places.min()! < first + 2 * cell)
    let letters = far.first { CFEqual($0.font, TextFace.regular.font) }!
    #expect(
        letters.positions.allSatisfy { x in
            let cells = x.x / cell
            return abs(cells - cells.rounded()) < 0.01
        })
}

/// A character the text's font has is drawn with it, as large as all others,
/// also beside Japanese; what it has not comes from one font, at one size.
@MainActor
@Test(arguments: [nil, "Menlo", "Courier"])
func lettersBesideJapaneseKeepTheirFont(family: String?) {
    let text = "作業ツリーとHEADの差分 · 2ファイル、「a」を—3回。"
    for weight in [NSFont.Weight.regular, .semibold] {
        let face = TextFace(MonoFont(family: family), weight)
        let line = LineGrid(text, face: face)
        var own: [CGFloat] = []
        var others: Set<String> = []
        for run in line.glyphs(in: 0..<line.width) {
            #expect(run.positions.allSatisfy { $0.y == 0 })
            if CFEqual(run.font, face.font) {
                own += run.positions.map { $0.x / face.cell }
            } else {
                others.insert("\(CTFontCopyPostScriptName(run.font)) \(CTFontGetSize(run.font))")
            }
        }
        let cells = text.enumerated().filter { "HEAD · 2a—3".contains($1) }.map {
            CGFloat(line.cells(of: $0.offset).lowerBound)
        }
        #expect(own.count == cells.count)
        #expect(zip(own.sorted(), cells).allSatisfy { abs($0 - $1) < 0.01 })
        #expect(others.count == 1, "\(others)")
    }
}

@MainActor
private func geometry(lines: Int, gutter: Int = 0) -> TextGeometry {
    TextGeometry(
        size: CGSize(width: 40 * 10 + Space.x12 * 2, height: 210), cell: 10,
        count: lines, gutter: gutter)
}

@MainActor
@Test func onlyLinesOnShowAreAskedFor() {
    var view = geometry(lines: 50_000)
    #expect(view.rows == 10)
    #expect(view.visible == 0..<11)
    view.position = 20_000.5
    #expect(view.visible == 20_000..<20_011)
    #expect(view.top == 20_001)
    view.position = 49_995
    #expect(view.visible == 49_995..<50_000)
    #expect(geometry(lines: 0).visible.isEmpty)
}

@MainActor
@Test func wheelStopsAtBothEnds() {
    var view = geometry(lines: 100)
    view.scroll(by: -3)
    #expect(view.position == 0)
    view.scroll(by: 1_000)
    #expect(view.visible.upperBound == 100)
    // Where the desk puts it: a whole line at the top.
    #expect(view.position == 90)
    // The desk may put the last line higher; the wheel does not pull it back.
    view.position = 98
    view.scroll(by: 1)
    #expect(view.position == 98)
    view.scroll(by: -1)
    #expect(view.position == 97)
    var short = geometry(lines: 3)
    short.scroll(by: 5)
    #expect(short.position == 0)
}

@MainActor
@Test func pointsNameLinesAndCells() {
    var view = geometry(lines: 100, gutter: 4)
    view.position = 10.5
    #expect(view.line(at: 0) == 10)
    #expect(view.line(at: 10) == 11)
    // A drag past the edges reaches lines out of sight, and never beyond the text.
    #expect(view.line(at: -45) == 8)
    #expect(view.line(at: 1e6) == 99)
    #expect(view.cell(at: view.left + 25) == 2)
    #expect(view.cell(at: 3) == 0)
    view.shift = 7
    #expect(view.cell(at: view.left + 25) == 9)
    #expect(view.cell(at: 3) == 7)
    #expect(view.x(of: 9) == view.left + 20)
}

@MainActor
@Test func textMovesSidewaysOnlyForTheCursor() {
    var view = geometry(lines: 1)
    #expect(view.columns == 40)
    // The end of a line that fits, as a terminal's rows do.
    view.reveal(39..<40, of: 40)
    #expect(view.shift == 0)
    view.reveal(100..<102, of: 200)
    #expect(view.shift == 66)
    // Still in view: nothing moves.
    view.reveal(90..<91, of: 200)
    #expect(view.shift == 66)
    view.reveal(50..<51, of: 200)
    #expect(view.shift == 46)
    view.reveal(0..<1, of: 200)
    #expect(view.shift == 0)
}

private func line(
    _ text: String, _ kind: DeskLineKind = .plain, gutter: String = "", icon: String? = nil,
    added: UInt32? = nil
) -> DeskLine {
    DeskLine(
        text: text, gutter: gutter, kind: kind, selected: nil, found: [], icon: icon, detail: "",
        added: added, removed: nil)
}

/// The heading of a file's changes begins over the line numbers: a click finds
/// its letters there, and those of the code where the code is.
@MainActor
@Test func aHeadingIsFoundWhereItStands() throws {
    let canvas = TextCanvas()
    let all = [
        line("src/a.rs", .heading, icon: "file-code", added: 3),
        line("let a = 1", .added, gutter: "100 100 +"),
    ]
    canvas.lines = { Array(all[$0]) }
    canvas.setFrameSize(NSSize(width: 400, height: 100))
    canvas.show(.init(count: 2, top: 0, focused: true, revision: 0), theme: .light)
    let cell = canvas.geometry.cell
    let heading = Space.x12 + Size.icon + Space.x8
    #expect(canvas.geometry.left > heading + cell)
    let inHeading = try #require(canvas.place(at: CGPoint(x: heading + 4 * cell + 1, y: 13)))
    #expect(inHeading == (0, 4))
    let inCode = try #require(
        canvas.place(at: CGPoint(x: canvas.geometry.left + 4 * cell + 1, y: 33)))
    #expect(inCode == (1, 4))
}

/// A shell's text takes the place of its terminal without anything moving:
/// as many rows and columns, each where it was.
@MainActor
@Test func terminalTextStandsWhereTheTerminalStood() async throws {
    let font = CTFontCreateWithName("Menlo" as CFString, 13, nil)
    // 80 × 24 cells with insets rounded to half points.
    let face = TerminalFace(
        font: font, cell: CGSize(width: 8, height: 17), inset: CGPoint(x: 5.5, y: 7.5))
    let canvas = TextCanvas()
    var told: [[Int]] = []
    canvas.onView = { told.append([$0, $1]) }
    canvas.lines = { range in
        range.map { _ in
            line(String(repeating: "x", count: 80))
        }
    }
    canvas.setFrameSize(NSSize(width: 80 * 8 + 10.8, height: 24 * 17 + 14.8))
    canvas.show(
        .init(
            count: 100, top: 76, cursor: DeskPosition(line: 99, column: 79), focused: true,
            revision: 0), theme: .light, face: face)
    #expect(canvas.geometry.rows == 24 && canvas.geometry.columns == 80)
    #expect(canvas.geometry.shift == 0)
    #expect(canvas.geometry.y(of: 76) == 7.5 && canvas.geometry.x(of: 0) == 5.5)
    let last = try #require(canvas.place(at: CGPoint(x: 5.5 + 79 * 8 + 1, y: 7.5 + 23 * 17 + 1)))
    #expect(last == (99, 79))
    for _ in 0..<20 where told.isEmpty { await Task.yield() }
    #expect(told == [[76, 24]])

    // Another text in the same window has the app's look again.
    canvas.show(.init(count: 100, top: 0, focused: true, revision: 1), theme: .light)
    #expect(canvas.geometry.lineHeight == 20 && canvas.geometry.cell == TextFace.regular.cell)
    #expect(canvas.geometry.y(of: 0) == 8)
}

@MainActor
@Test func doubleClickTakesAWord() {
    #expect(TextCanvas.word(in: "let snake_case = 1", at: 6) == 4..<14)
    #expect(TextCanvas.word(in: "a  += b", at: 4) == 3..<5)
    #expect(TextCanvas.word(in: "", at: 0).isEmpty)
}

/// The view as the app uses it: what it asks for, tells, and makes of a click.
@MainActor
@Test func canvasAsksForWhatItShows() async throws {
    let canvas = TextCanvas()
    var asked: [Range<Int>] = []
    var told: [[Int]] = []
    var clicks: [[Int]] = []
    canvas.lines = { range in
        asked.append(range)
        return range.map {
            line("日本 \($0)", gutter: "\($0 + 1)")
        }
    }
    canvas.onView = { told.append([$0, $1]) }
    canvas.onClick = { clicks.append([$0, $1, $2 ? 1 : 0]) }
    canvas.setFrameSize(NSSize(width: 400, height: 226))
    canvas.show(
        .init(
            count: 50_000, top: 12_000, cursor: DeskPosition(line: 12_003, column: 1),
            focused: true, revision: 0), theme: .light)
    #expect(asked.allSatisfy { $0.count <= 11 })
    #expect(canvas.geometry.visible == 12_000..<12_011)
    // Room for the last line's number, so that nothing moves on the way to it.
    #expect(canvas.geometry.gutter == 5)
    for _ in 0..<20 where told.isEmpty { await Task.yield() }
    #expect(told == [[12_000, 10]])

    let second = CGPoint(
        x: canvas.geometry.left + 3 * canvas.geometry.cell + 1,
        y: canvas.geometry.y(of: 12_002) + 1)
    let place = try #require(canvas.place(at: second))
    #expect(place == (12_002, 1))

    // A press, then a drag to the end of the line below, past its text.
    let window = NSWindow(
        contentRect: canvas.frame, styleMask: .borderless, backing: .buffered, defer: true)
    window.contentView = canvas
    func event(_ type: NSEvent.EventType, _ point: CGPoint) throws -> NSEvent {
        try #require(
            NSEvent.mouseEvent(
                with: type, location: canvas.convert(point, to: nil), modifierFlags: [],
                timestamp: 0, windowNumber: window.windowNumber, context: nil, eventNumber: 0,
                clickCount: 1, pressure: 1))
    }
    canvas.mouseDown(with: try event(.leftMouseDown, second))
    canvas.mouseDragged(with: try event(.leftMouseDragged, CGPoint(x: second.x + 1, y: second.y)))
    canvas.mouseDragged(
        with: try event(
            .leftMouseDragged, CGPoint(x: 390, y: second.y + canvas.geometry.lineHeight)))
    canvas.mouseUp(with: try event(.leftMouseUp, second))
    #expect(clicks == [[12_002, 1, 0], [12_003, 7, 1]])

    // VoiceOver reads the lines on show, with the cursor in them.
    #expect(canvas.accessibilitySelectedTextRange().location == 3 * "日本 12000\n".utf16.count + 1)
    #expect(canvas.accessibilityLine(for: canvas.accessibilitySelectedTextRange().location) == 3)
    #expect(canvas.accessibilityString(for: canvas.accessibilityRange(forLine: 2)) == "日本 12002")

    // The wheel moves the text at once and tells the desk; its answer with
    // the same line leaves the text between two lines.
    let wheel = try #require(
        CGEvent(
            scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 1, wheel1: -50, wheel2: 0,
            wheel3: 0))
    canvas.scrollWheel(with: try #require(NSEvent(cgEvent: wheel)))
    #expect(canvas.geometry.position == 12_002.5)
    for _ in 0..<20 where told.count < 2 { await Task.yield() }
    #expect(told.last == [12_003, 10])
    canvas.show(
        .init(
            count: 50_000, top: 12_003, cursor: DeskPosition(line: 12_003, column: 1),
            focused: true, revision: 1), theme: .light)
    #expect(canvas.geometry.position == 12_002.5)
    canvas.show(
        .init(
            count: 50_000, top: 0, cursor: DeskPosition(line: 0, column: 0),
            focused: true, revision: 2), theme: .light)
    #expect(canvas.geometry.position == 0)
}

/// Every key counts the revision up, whichever window it was for.
@MainActor
@Test func aTextIsDrawnAgainOnlyWhenItReadsOtherwise() {
    let canvas = TextCanvas()
    var all = [line("one"), line("two")]
    canvas.lines = { Array(all[$0]) }
    canvas.setFrameSize(NSSize(width: 400, height: 100))
    let window = NSWindow(
        contentRect: canvas.frame, styleMask: .borderless, backing: .buffered, defer: false)
    window.contentView = canvas
    func isDrawn(_ revision: Int, focused: Bool = true) -> Bool {
        canvas.displayIfNeeded()
        canvas.show(.init(count: 2, focused: focused, revision: revision), theme: .light)
        return canvas.layer?.needsDisplay() == true
    }
    #expect(isDrawn(0))
    #expect(!isDrawn(1))
    all[1].found = [DeskColumns(start: 0, end: 3)]
    #expect(isDrawn(2))
    #expect(!isDrawn(3))
    all[0] = line("eins")
    #expect(isDrawn(4))
    #expect(canvas.accessibilityString(for: canvas.accessibilityRange(forLine: 0)) == "eins")
    #expect(isDrawn(5, focused: false))
}

@MainActor
@Test func aLongLineGoesOnBelowBetweenCharacters() {
    #expect(grid("").starts(every: 4) == [0])
    #expect(grid("abcd").starts(every: 4) == [0])
    #expect(grid("abcdef").starts(every: 4) == [0, 4])
    // One that takes two cells is not torn apart.
    #expect(grid("漢字漢字").starts(every: 3) == [0, 2, 4, 6])
    #expect(grid("漢字").starts(every: 1).count > 1)
}

@MainActor
@Test func linesOfSeveralRowsStandBelowEachOther() {
    // Ten rows of 21 fit.
    var view = geometry(lines: 100)
    let height = view.lineHeight
    view.tall = [1, 4, 1, 3, 3, 1, 1]
    view.trim()
    #expect(view.visible == 0..<5)
    #expect(view.y(of: 2) - view.y(of: 1) == 4 * height)
    #expect(view.line(at: view.y(of: 1) + 3.5 * height) == 1)
    #expect(view.line(at: view.y(of: 2) + 1) == 2)
    // The fifth line is cut at the edge.
    #expect(view.rows == 4)

    // Half of a line is out of sight: the next one is the first whole one.
    view.position = 1.5
    view.tall = [4, 1, 3]
    #expect(view.top == 2)
    #expect(view.y(of: 2) == view.inset.y + 2 * height)
}

@MainActor
@Test func rowsAreScrolledNotLines() {
    var view = geometry(lines: 50)
    let height = { (line: Int) in line == 1 ? 4 : line == 49 ? 3 : 1 }
    view.scroll(by: 2, height: height)
    #expect(view.position == 1.25)
    view.scroll(by: 4, height: height)
    #expect(view.position == 3)
    view.scroll(by: -3, height: height)
    #expect(view.position == 1.5)
    view.scroll(by: -9, height: height)
    #expect(view.position == 0)
    // The last line, of three rows, stops at the bottom with seven above it.
    view.scroll(by: 1000, height: height)
    #expect(view.position == 42)
}

/// Two clicks open a file of a folder; in a text they take the word.
@MainActor
@Test func twoClicksOpenWhatALineStandsFor() throws {
    let canvas = TextCanvas()
    let all = [line("src/", icon: "folder"), line("a word")]
    canvas.lines = { Array(all[$0]) }
    canvas.setFrameSize(NSSize(width: 400, height: 100))
    canvas.show(
        .init(
            count: 2, top: 0, cursor: DeskPosition(line: 0, column: 0), focused: true, revision: 0),
        theme: .light)
    let window = NSWindow(
        contentRect: canvas.frame, styleMask: .borderless, backing: .buffered, defer: true)
    window.contentView = canvas
    var clicks: [[Int]] = []
    var opened = 0
    canvas.onClick = { clicks.append([$0, $1, $2 ? 1 : 0]) }
    canvas.onOpen = { opened += 1 }
    func twice(_ line: Int) throws {
        let point = CGPoint(
            x: canvas.geometry.left + 2.5 * canvas.geometry.cell,
            y: canvas.geometry.y(of: line) + 1)
        canvas.mouseDown(
            with: try #require(
                NSEvent.mouseEvent(
                    with: .leftMouseDown, location: canvas.convert(point, to: nil),
                    modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber,
                    context: nil, eventNumber: 0, clickCount: 2, pressure: 1)))
    }
    try twice(0)
    #expect(opened == 1 && clicks.count == 1 && clicks[0][0] == 0)
    clicks = []
    try twice(1)
    #expect(opened == 1 && clicks == [[1, 2, 0], [1, 5, 1]])
}
