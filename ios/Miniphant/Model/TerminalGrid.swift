import CoreGraphics
import Foundation
import MphantFFI

/// Where a terminal's cells are, in points.
struct TerminalGrid: Equatable {
    /// One cell.
    var cell: CGSize
    /// Around the text.
    static let margin: CGFloat = 12

    /// How many cells fit into `size`; never fewer than a program can draw in.
    func fitting(_ size: CGSize) -> (cols: UInt16, rows: UInt16) {
        let cols = (size.width - 2 * Self.margin) / cell.width
        let rows = (size.height - 2 * Self.margin) / cell.height
        // A hair more, so that a width that is a whole number of cells keeps
        // its last one whatever the division rounds to.
        return (
            UInt16(min(max(cols + 0.001, 20), 500)), UInt16(min(max(rows + 0.001, 5), 300))
        )
    }

    /// The size of all of a terminal's `lines`.
    func content(cols: Int, lines: Int) -> CGSize {
        CGSize(
            width: CGFloat(cols) * cell.width + 2 * Self.margin,
            height: CGFloat(lines) * cell.height + 2 * Self.margin)
    }

    func top(of line: Int) -> CGFloat {
        CGFloat(line) * cell.height + Self.margin
    }

    /// The lines of `total` that `visible` touches.
    func lines(in visible: CGRect, of total: Int) -> Range<Int> {
        let first = Int(((visible.minY - Self.margin) / cell.height).rounded(.down))
        let end = Int(((visible.maxY - Self.margin) / cell.height).rounded(.up))
        let from = min(max(first, 0), total)
        return from..<min(max(end, from), total)
    }

    /// How far down to look to follow the program: its last lines, but never
    /// past its cursor, which is far above them on a screen still empty.
    func following(cursor: Int?, content: CGFloat, height: CGFloat) -> CGFloat {
        let end = max(content - height, 0)
        guard let cursor else { return end }
        return min(end, max(top(of: cursor) - Self.margin, 0))
    }
}

/// How many cells each character of a run takes, when the run takes `cells`
/// together: terminals give wide characters, such as Japanese, two.
func cellWidths(of text: [Character], cells: Int) -> [Int] {
    if text.count == cells { return Array(repeating: 1, count: cells) }
    if text.count * 2 == cells { return Array(repeating: 2, count: text.count) }
    // The wide ones take what is left over, told apart by their block.
    var left = cells - text.count
    return text.map { character in
        guard left > 0, isWide(character) else { return 1 }
        left -= 1
        return 2
    }
}

/// What leads to a page in one of a terminal's rows.
struct TerminalLink: Equatable {
    let row: Int
    let cols: Range<Int>
    let link: URL

    /// Those in `rows`, which are `cols` wide, as `named` finds them in a text. An address
    /// that goes on in the next row is one.
    static func all(
        in rows: [ScreenLine], cols: Int, named: (String) -> [(range: Range<Int>, link: URL)]
    ) -> [TerminalLink] {
        var links: [TerminalLink] = []
        var start = 0
        while start < rows.count {
            var end = start + 1
            while end < rows.count, rows[end - 1].isFull(cols) { end += 1 }
            let text = rows[start..<end].map { $0.runs.map(\.text).joined() }.joined()
            let found = named(text)
            if !found.isEmpty {
                let places = (start..<end).flatMap { row in
                    rows[row].places.map { (row: row, cols: $0) }
                }
                for page in found where page.range.upperBound <= places.count {
                    let pieces = Dictionary(grouping: places[page.range], by: \.row)
                    for (row, cells) in pieces.sorted(by: { $0.key < $1.key }) {
                        let cols = cells[0].cols.lowerBound..<cells[cells.count - 1].cols.upperBound
                        links.append(TerminalLink(row: row, cols: cols, link: page.link))
                    }
                }
            }
            start = end
        }
        return links
    }
}

extension ScreenLine {
    /// Its text reaches the edge, so that it may go on in the next one.
    fileprivate func isFull(_ cols: Int) -> Bool {
        runs.reduce(0) { $0 + Int($1.cells) } >= cols && runs.last?.text.last?.isWhitespace == false
    }

    /// The cells of each of its characters.
    fileprivate var places: [Range<Int>] {
        var col = 0
        return runs.flatMap { run in
            cellWidths(of: Array(run.text), cells: Int(run.cells)).map { width in
                defer { col += width }
                return col..<col + width
            }
        }
    }
}

/// A character as terminals mean it: `⏸` and `✳` are letters there, for which
/// iOS would take the coloured pictures of their emoji.
func asLetter(_ character: Character) -> String {
    let scalars = character.unicodeScalars
    guard scalars.count == 1, let one = scalars.first, !one.isASCII, one.properties.isEmoji,
        !one.properties.isEmojiPresentation
    else { return String(character) }
    return String(character) + "\u{FE0E}"
}

private func isWide(_ character: Character) -> Bool {
    guard let scalar = character.unicodeScalars.first else { return false }
    switch scalar.value {
    case 0x1100...0x115F, 0x2E80...0x303E, 0x3041...0x33FF, 0x3400...0x4DBF, 0x4E00...0x9FFF,
        0xA000...0xA4CF, 0xAC00...0xD7A3, 0xF900...0xFAFF, 0xFE30...0xFE6F, 0xFF00...0xFF60,
        0xFFE0...0xFFE6, 0x1F300...0x1FAFF, 0x20000...0x3FFFD:
        return true
    default:
        return scalar.properties.isEmojiPresentation
            || character.unicodeScalars.contains { $0.value == 0xFE0F }
    }
}
