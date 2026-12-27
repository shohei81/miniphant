import AppKit
import CoreText

/// How many cells of the grid a character takes: two for Chinese, Japanese
/// and Korean and for emoji, one for everything else.
enum CellWidth {
    /// Characters that Unicode calls wide or fullwidth, apart from those drawn
    /// as emoji by default, which Swift knows.
    private static let wide: [ClosedRange<UInt32>] = [
        0x1100...0x115F, 0x2329...0x232A, 0x2E80...0x303E, 0x3041...0x4DBF, 0x4E00...0xA4CF,
        0xA960...0xA97F, 0xAC00...0xD7A3, 0xF900...0xFAFF, 0xFE10...0xFE19, 0xFE30...0xFE6F,
        0xFF01...0xFF60, 0xFFE0...0xFFE6, 0x16FE0...0x18DFF, 0x1AFF0...0x1B2FF,
        0x1F200...0x1F265, 0x20000...0x3FFFD,
    ]

    /// `start` is the cell it begins in: a tab reaches to the next stop.
    static func cells(of character: Character, from start: Int) -> Int {
        if character == "\t" { return tab - start % tab }
        guard let first = character.unicodeScalars.first, first.value >= 0x1100 else {
            // `1️⃣` begins with a plain digit.
            return character.utf8.count > 3 && character.unicodeScalars.contains("\u{FE0F}") ? 2 : 1
        }
        if first.properties.isEmojiPresentation { return 2 }
        if wide.contains(where: { $0.contains(first.value) }) { return 2 }
        // The marks of halfwidth katakana (`ｶﾞ`) stand beside their letter.
        return character.unicodeScalars.dropFirst().contains {
            $0 == "\u{FE0F}" || $0 == "\u{FF9E}" || $0 == "\u{FF9F}"
        } ? 2 : 1
    }

    static let tab = 4
}

/// How a terminal draws, for a text that takes its place: drawn like this,
/// the rows of its screen stand where they stood.
struct TerminalFace: Equatable {
    let font: CTFont
    let cell: CGSize
    /// The first cell, from the view's top left.
    let inset: CGPoint
}

/// The font of a text and the size of its cells.
@MainActor
struct TextFace {
    let font: CTFont
    /// The fonts of its weight for the characters `font` has not: for those two
    /// cells wide one that has kana and kanji alike, or the system would take
    /// them from two on some Macs; for the rest what the system finds.
    private let wide: CTFont
    private let other: CTFont
    let cell: CGFloat
    /// From the top of a line to the feet of its letters.
    let baseline: CGFloat

    init(_ mono: MonoFont, _ weight: NSFont.Weight = .regular) {
        let font = mono.font(weight)
        self.font = font
        (wide, other) = Self.others(for: font)
        cell = font.advancement(forCGGlyph: CTFontGetGlyphWithName(font, "zero" as CFString)).width
        baseline =
            ((mono.lineHeight + font.ascender + font.descender) / 2).rounded()
    }

    /// The letters in the middle of their cells, on whole device pixels
    /// counted from below, as the terminal sets them.
    init(_ terminal: TerminalFace) {
        font = terminal.font
        (wide, other) = Self.others(for: font)
        cell = terminal.cell.width
        let height = terminal.cell.height
        let below = (height - CTFontGetAscent(font) + CTFontGetDescent(font)) / 2
        baseline = height - (below / Size.line).rounded() * Size.line
    }

    static let regular = TextFace(MonoFont())

    /// Beside the system's font Core Text takes a Japanese one that is made for
    /// labels, whose signs are half as wide; beside this one a text's.
    private static func others(for font: CTFont) -> (wide: CTFont, other: CTFont) {
        let traits = CTFontCopyTraits(font) as NSDictionary
        let weight = traits[kCTFontWeightTrait] as? CGFloat ?? 0
        let heavy = weight >= NSFont.Weight.semibold.rawValue
        let other = CTFontCreateWithName(
            (heavy ? "Menlo-Bold" : "Menlo-Regular") as CFString, CTFontGetSize(font), nil)
        // One with kana has kanji; Chinese ones have kana, too.
        let sample = language.hasPrefix("ja") ? "あ" : "漢"
        let wide = CTFontCreateForStringWithLanguage(
            other, sample as CFString, CFRange(location: 0, length: 1), language as CFString)
        return (wide, other)
    }

    /// Whose forms of the characters that Chinese and Japanese share.
    private static let language =
        Locale.preferredLanguages.first { $0.hasPrefix("ja") || $0.hasPrefix("zh") } ?? "ja"

    /// The one that draws a character: the text's own wherever it can.
    func font(for character: Character) -> CTFont {
        if character.isASCII { return font }
        let units = Array(character.utf16)
        var glyphs = [CGGlyph](repeating: 0, count: units.count)
        func has(_ font: CTFont) -> Bool {
            CTFontGetGlyphsForCharacters(font, units, &glyphs, units.count)
        }
        if has(font) { return font }
        return CellWidth.cells(of: character, from: 0) == 2 && has(wide) ? wide : other
    }
}

/// The characters of one line on the grid. Letters are shaped in stretches
/// and only when drawn, so a file of one endless line opens as fast as any.
@MainActor
final class LineGrid {
    let text: String
    /// In characters (grapheme clusters), as the desk counts columns.
    let count: Int
    /// In cells.
    let width: Int
    /// The first cell of each character, then `width`. Nil for plain ASCII,
    /// where column and cell are the same.
    private let starts: [Int32]?
    /// Where each stretch begins in `text`.
    private let stretches: [String.Index]
    private var shaped: [Int: [GlyphRun]] = [:]
    private let face: TextFace

    private static let stretch = 512

    /// Glyphs of one font, `positions` from the left edge of the line.
    struct GlyphRun {
        let font: CTFont
        var glyphs: [CGGlyph] = []
        var positions: [CGPoint] = []
    }

    init(_ text: String, face: TextFace) {
        self.text = text
        self.face = face
        if text.utf8.allSatisfy({ $0 >= 0x20 && $0 < 0x7F }) {
            count = text.utf8.count
            width = count
            starts = nil
            stretches = stride(from: 0, to: count, by: Self.stretch).map {
                text.utf8.index(text.startIndex, offsetBy: $0)
            }
            return
        }
        var starts: [Int32] = []
        var stretches: [String.Index] = []
        var cell = 0
        for index in text.indices {
            if starts.count % Self.stretch == 0 { stretches.append(index) }
            starts.append(Int32(cell))
            cell += CellWidth.cells(of: text[index], from: cell)
        }
        count = starts.count
        width = cell
        starts.append(Int32(cell))
        self.starts = starts
        self.stretches = stretches
    }

    /// The cells of a character; past the end, the one cell a cursor there takes.
    func cells(of column: Int) -> Range<Int> {
        guard column < count else {
            let past = width + max(0, column - count)
            return past..<past + 1
        }
        return cell(of: column)..<cell(of: column + 1)
    }

    /// The cells from one column up to another; one cell when there is
    /// nothing between them, so that a selected empty line shows.
    func cells(from: Int, to: Int) -> Range<Int> {
        let start = cell(of: min(from, count))
        return start..<max(start + 1, cell(of: min(to, count)))
    }

    /// The character that covers a cell; the one after the last beyond them.
    func column(at cell: Int) -> Int {
        guard cell > 0 else { return 0 }
        guard cell < width else { return count }
        guard let starts else { return cell }
        var low = 0
        var high = count
        while high - low > 1 {
            let middle = (low + high) / 2
            if Int(starts[middle]) <= cell { low = middle } else { high = middle }
        }
        return low
    }

    /// The cells its rows begin at when each has room for so many: a character
    /// that takes two stands in one row.
    func starts(every columns: Int) -> [Int] {
        var starts = [0]
        while let last = starts.last, width - last > columns {
            let next = cell(of: column(at: last + columns))
            starts.append(next > last ? next : last + columns)
        }
        return starts
    }

    private func cell(of column: Int) -> Int {
        starts.map { Int($0[column]) } ?? column
    }

    /// The glyphs of the stretches that reach into `cells`.
    func glyphs(in cells: Range<Int>) -> [GlyphRun] {
        guard count > 0, cells.lowerBound < width else { return [] }
        let first = column(at: cells.lowerBound) / Self.stretch
        let last = min(column(at: cells.upperBound), count - 1) / Self.stretch
        guard first <= last else { return [] }
        return (first...last).flatMap(stretch)
    }

    private func stretch(_ number: Int) -> [GlyphRun] {
        if let known = shaped[number] { return known }
        let end = number + 1 < stretches.count ? stretches[number + 1] : text.endIndex
        let runs = shape(text[stretches[number]..<end], from: number * Self.stretch)
        shaped[number] = runs
        return runs
    }

    /// Core Text picks the glyphs, also from other fonts; the grid says where
    /// they stand. A character narrower than its cells is centred in them, a
    /// wide one also set a little larger, as kanji look thin and lost beside
    /// the letters otherwise. One wider than its cells, such as `※` from a
    /// Japanese font, is set smaller. How wide one is its font says: in the line
    /// the last letter before a Japanese one has a space with it.
    private func shape(_ part: Substring, from first: Int) -> [GlyphRun] {
        var units: [Int] = []
        let plain = NSMutableAttributedString()
        var piece = ""
        var worn = face.font
        func wear(_ font: CTFont) {
            plain.append(
                NSAttributedString(string: piece, attributes: [.font: worn, .ligature: 0]))
            piece = ""
            worn = font
        }
        for (offset, character) in part.enumerated() {
            let drawn =
                character.unicodeScalars.first!.properties.generalCategory == .control
                ? " " : character
            let font = face.font(for: drawn)
            if font !== worn { wear(font) }
            piece.append(drawn)
            units.append(contentsOf: repeatElement(offset, count: drawn.utf16.count))
        }
        wear(face.font)
        let line = CTLineCreateWithAttributedString(plain)
        struct Glyph {
            let glyph: CGGlyph
            let font: CTFont
            let at: CGPoint
            let character: Int
        }
        var glyphs: [Glyph] = []
        var left = [CGFloat](repeating: .infinity, count: units.last.map { $0 + 1 } ?? 0)
        var right = [CGFloat](repeating: -.infinity, count: left.count)
        for run in CTLineGetGlyphRuns(line) as! [CTRun] {
            let count = CTRunGetGlyphCount(run)
            let all = CFRange(location: 0, length: count)
            var ids = [CGGlyph](repeating: 0, count: count)
            var points = [CGPoint](repeating: .zero, count: count)
            var advances = [CGSize](repeating: .zero, count: count)
            var indices = [CFIndex](repeating: 0, count: count)
            CTRunGetGlyphs(run, all, &ids)
            CTRunGetPositions(run, all, &points)
            CTRunGetStringIndices(run, all, &indices)
            let attributes = CTRunGetAttributes(run) as NSDictionary
            let font = attributes[kCTFontAttributeName] as! CTFont
            CTFontGetAdvancesForGlyphs(font, .horizontal, ids, &advances, count)
            for index in 0..<count {
                let character = units[indices[index]]
                left[character] = min(left[character], points[index].x)
                right[character] = max(right[character], points[index].x + advances[index].width)
                glyphs.append(
                    Glyph(glyph: ids[index], font: font, at: points[index], character: character))
            }
        }
        var runs: [GlyphRun] = []
        for glyph in glyphs {
            let cells = cells(of: first + glyph.character)
            let room = CGFloat(cells.count) * face.cell
            let taken = right[glyph.character] - left[glyph.character]
            let wide = cells.count == 2 && taken > face.cell * 1.02
            let scale =
                taken > room * 1.02 ? room / taken : wide ? max(1, min(1.1, room / taken)) : 1
            let font =
                scale == 1
                ? glyph.font
                : CTFontCreateCopyWithAttributes(
                    glyph.font, CTFontGetSize(glyph.font) * scale, nil, nil)
            let point = CGPoint(
                x: CGFloat(cells.lowerBound) * face.cell + (room - taken * scale) / 2
                    + (glyph.at.x - left[glyph.character]) * scale,
                y: glyph.at.y * scale)
            if let last = runs.last, CFEqual(last.font, font) {
                runs[runs.count - 1].glyphs.append(glyph.glyph)
                runs[runs.count - 1].positions.append(point)
            } else {
                runs.append(GlyphRun(font: font, glyphs: [glyph.glyph], positions: [point]))
            }
        }
        return runs
    }
}

/// Where the lines and cells of a text stand in its view.
struct TextGeometry: Equatable {
    var size = CGSize.zero
    var cell: CGFloat
    var lineHeight = MonoFont().lineHeight
    /// Kept free at both sides, and above and below the lines.
    var inset = CGPoint(x: Space.x12, y: 0)
    /// How many lines the text has.
    var count = 0
    /// The line at the top edge; a fraction while the trackpad scrolls.
    var position = 0.0
    /// How many cells what stands left of the text needs.
    var gutter = 0
    /// Room for icons between the gutter and the text.
    var icons: CGFloat = 0
    /// How many cells of the text are out of sight at the left.
    var shift = 0
    /// How many rows each line on show takes, from the first on, where long ones
    /// go on below; empty where each takes one.
    var tall: [Int] = []

    /// Between the gutter and the text.
    static let gap = Space.x12
    /// What the cursor keeps between itself and the edges when the text is
    /// moved sideways for it.
    static let margin = 4

    /// Where the text begins, right of the gutter.
    var left: CGFloat {
        inset.x + (gutter == 0 ? 0 : CGFloat(gutter) * cell + Self.gap) + icons
    }

    /// How many whole lines fit; never none. A terminal's insets are rounded
    /// to pixels, which must not cost its last row or column.
    var rows: Int {
        guard !tall.isEmpty else { return screen }
        let end = size.height - inset.y + 0.5
        return max(1, (top..<visible.upperBound).prefix { y(of: $0 + 1) <= end }.count)
    }

    /// How many rows fit.
    private var screen: Int { max(1, Int((size.height - inset.y * 2 + 0.5) / lineHeight)) }

    /// How many whole cells of a line fit.
    var columns: Int { max(1, Int((size.width - left - inset.x + 0.5) / cell)) }

    /// The lines on show, cut ones included.
    var visible: Range<Int> {
        let first = min(count, max(0, Int(position)))
        if !tall.isEmpty { return first..<min(count, first + tall.count) }
        let last = Int((position + (size.height - inset.y) / lineHeight).rounded(.up))
        return first..<max(first, min(count, last))
    }

    /// The first line that is wholly on show.
    var top: Int {
        let top = Int((position - 0.001).rounded(.up))
        // Of a line that fills all of the view there is no next one.
        return tall.count == 1 ? min(top, visible.lowerBound) : top
    }

    func y(of line: Int) -> CGFloat {
        guard !tall.isEmpty else { return inset.y + (Double(line) - position) * lineHeight }
        let first = visible.lowerBound
        let above = tall.prefix(max(0, line - first)).reduce(0, +)
        let gone = (position - Double(first)) * Double(tall[0])
        let beyond = min(0, line - first) + max(0, line - first - tall.count)
        return inset.y + (Double(above + beyond) - gone) * lineHeight
    }

    /// Leaves out the lines that are below the edge.
    mutating func trim() {
        let first = visible.lowerBound
        if let out = tall.indices.dropFirst().first(where: { y(of: first + $0) >= size.height }) {
            tall.removeSubrange(out...)
        }
    }

    func x(of cell: Int) -> CGFloat {
        left + CGFloat(cell - shift) * self.cell
    }

    /// The line at a height; beyond the edges the lines go on, so that a drag
    /// past them reaches further.
    func line(at y: CGFloat) -> Int {
        if !tall.isEmpty, y >= inset.y {
            let shown = visible
            let line = shown.first { y < self.y(of: $0 + 1) }
            return max(0, line ?? min(count - 1, shown.upperBound))
        }
        return max(0, min(count - 1, Int((position + (y - inset.y) / lineHeight).rounded(.down))))
    }

    /// The cell at a place; the first one on show for the gutter.
    func cell(at x: CGFloat) -> Int {
        max(shift, shift + Int(((x - left) / cell).rounded(.down)))
    }

    /// Scrolls by lines, down when positive. The last line stops at the
    /// bottom, where the desk puts it too, unless it is higher already.
    mutating func scroll(by lines: Double) {
        let last = Double(max(0, count - rows))
        position = max(0, min(max(last, position), position + lines))
    }

    /// The same by rows, where lines take as many as `height` says.
    mutating func scroll(by rows: Double, height: (Int) -> Int) {
        guard count > 0 else { return }
        var line = min(count - 1, max(0, Int(position)))
        var into = (position - Double(line)) * Double(height(line)) + rows
        while into < 0, line > 0 {
            line -= 1
            into += Double(height(line))
        }
        while line < count - 1, case let tall = Double(height(line)), into >= tall {
            line += 1
            into -= tall
        }
        let to = Double(line) + min(max(0, into) / Double(height(line)), 0.999)
        // The last line stops at the bottom.
        guard rows > 0, line + screen >= count else {
            position = to
            return
        }
        var last = count
        var room = screen
        while last > 0, room > 0 {
            let tall = height(last - 1)
            last -= 1
            guard tall <= room else {
                position = max(position, min(to, Double(last) + Double(tall - room) / Double(tall)))
                return
            }
            room -= tall
        }
        position = max(position, min(to, Double(last)))
    }

    /// Moves the text sideways only as far as `cells` need to be seen, in a
    /// line of `width` cells.
    mutating func reveal(_ cells: Range<Int>, of width: Int) {
        // What fits without moving is not moved.
        guard max(width, cells.upperBound) > columns else {
            shift = 0
            return
        }
        let margin = min(Self.margin, columns / 4)
        if cells.lowerBound < shift + margin {
            shift = max(0, cells.lowerBound - margin)
        } else if cells.upperBound > shift + columns - margin {
            shift = cells.upperBound + margin - columns
        }
    }
}
