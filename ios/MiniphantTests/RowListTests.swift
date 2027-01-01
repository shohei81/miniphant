import SwiftUI
import Testing
import UIKit

@testable import Miniphant

/// One row, whose second line is there only sometimes.
private struct Line: Identifiable, Equatable {
    let id: Int
    var words: Int
    var isOpen = false
}

private struct LineView: View {
    let line: Line

    var body: some View {
        VStack(alignment: .leading) {
            Text(verbatim: "\(line.id)")
            if line.words > 0 {
                Text(verbatim: Array(repeating: "word", count: line.words).joined(separator: " "))
                    .fixedSize(horizontal: false, vertical: true)
            }
            if line.isOpen { Color.red.frame(height: 200) }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

@MainActor
struct RowListTests {
    private let source = RowSource<Line, LineView>()
    private var view: RowsView { source.view }

    init() {
        view.frame = CGRect(x: 0, y: 0, width: 390, height: 700)
        view.keepsEnd = true
    }

    /// Short ones among some that are taller than the screen.
    private func lines(_ range: Range<Int>) -> [Line] {
        range.map { Line(id: $0, words: $0 % 7 == 0 ? 900 : $0 % 3 == 0 ? 40 : $0 % 2) }
    }

    private func show(_ lines: [Line]) {
        source.show(lines, in: EnvironmentValues()) { LineView(line: $0) }
        settle()
    }

    private func settle() { for _ in 0..<8 { view.layoutIfNeeded() } }

    private func scroll(by way: CGFloat) {
        let most = max(view.contentSize.height - view.bounds.height, 0)
        view.contentOffset.y = min(max(view.contentOffset.y + way, 0), most)
    }

    private var isAtEnd: Bool {
        abs(view.contentSize.height - view.bounds.height - view.contentOffset.y) < 1
    }

    /// Where the row is on the screen.
    private func place(of id: Int) -> CGFloat? {
        view.rowLayout.frame(of: id).map { $0.minY - view.contentOffset.y }
    }

    @Test func itBeginsAtItsEndAndStaysThereWhileItGrows() {
        var all = lines(0..<300)
        show(all)
        #expect(isAtEnd)
        #expect(view.visibleCells.count < 40)
        for words in [10, 200, 1200] {
            all[299].words = words
            show(all)
            #expect(isAtEnd, "\(words) words")
        }
        show(lines(0..<305))
        #expect(isAtEnd)
        // The keyboard comes.
        view.frame.size.height = 400
        settle()
        #expect(isAtEnd)
    }

    @Test func whatOneReadsStaysWhereItIs() throws {
        var all = lines(0..<200)
        show(all)
        scroll(by: -3000)
        settle()
        let read = try #require(view.indexPathsForVisibleItems.min()).item + 1
        let before = try #require(place(of: read))
        // An answer goes on far below, and a row above is another one now.
        all[199].words = 2000
        all[read - 20].isOpen = true
        show(all + lines(200..<210))
        #expect(abs(try #require(place(of: read)) - before) < 1)
        // One that is opened grows downwards.
        all[read].isOpen = true
        show(all + lines(200..<210))
        #expect(abs(try #require(place(of: read)) - before) < 1)
    }

    /// What comes in from above was only guessed: it must not push away what is
    /// read, and the beginning is reached.
    @Test func itScrollsToTheBeginningAndBackWithoutAJump() throws {
        show(lines(0..<500))
        var steps = 0
        while view.contentOffset.y > 0.5, steps < 2000 {
            let read = try #require(view.indexPathsForVisibleItems.max()).item
            let before = try #require(place(of: read))
            let from = view.contentOffset.y
            scroll(by: -300)
            let way = from - view.contentOffset.y
            settle()
            let off = try #require(place(of: read)) - before - way
            #expect(abs(off) < 1, "row \(read) is off by \(off)")
            steps += 1
        }
        #expect(view.contentOffset.y < 1)
        #expect(steps < 2000)
        while !isAtEnd, steps < 4000 {
            scroll(by: 300)
            settle()
            steps += 1
        }
        #expect(isAtEnd)
    }

    @Test func aFoundRowComesIntoTheMiddle() throws {
        show(lines(0..<500))
        view.bringToMiddle(123)
        settle()
        let frame = try #require(view.rowLayout.frame(of: 123))
        #expect(abs(frame.midY - view.contentOffset.y - 350) < 1)
        // It is looked at now, and what comes at the end does not move it.
        show(lines(0..<510))
        #expect(abs(frame.midY - view.contentOffset.y - 350) < 1)
    }

    /// Each letter one looks for finds another one, and what is known of the
    /// heights may be from before the text was made smaller.
    @Test func oneFoundAfterAnotherComesIntoTheMiddle() throws {
        show(lines(0..<300).map { Line(id: $0.id, words: $0.words * 3 + 30) })
        while view.contentOffset.y > 0 {
            scroll(by: -2000)
            settle()
        }
        show(lines(0..<300))
        for index in [290, 296, 220, 208, 200, 7, 299, 0, 150] {
            view.bringToMiddle(index)
            view.layoutIfNeeded()
            let frame = try #require(view.rowLayout.frame(of: index))
            let end = max(view.contentSize.height - 700, 0)
            let wanted = min(max(frame.midY - 350, 0), end)
            #expect(abs(wanted - view.contentOffset.y) < 1, "row \(index)")
            #expect(view.indexPathsForVisibleItems.contains(IndexPath(item: index, section: 0)))
        }
    }

    @Test func turnedItShowsTheSameRow() throws {
        show(lines(0..<200))
        scroll(by: -2500)
        settle()
        let first = try #require(view.indexPathsForVisibleItems.min())
        view.frame.size = CGSize(width: 700, height: 390)
        settle()
        #expect(view.indexPathsForVisibleItems.min() == first)
        #expect(try #require(view.rowLayout.frame(of: 0)).width == 700)
    }

    /// In the middle of a long answer, while the edge of the window is dragged.
    @Test func narrowedBitByBitItShowsTheSameWords() throws {
        view.frame = CGRect(x: 0, y: 0, width: 813, height: 500)
        show([Line(id: 0, words: 5), Line(id: 1, words: 6000), Line(id: 2, words: 2000)])
        func read() throws -> CGFloat {
            let frame = try #require(view.rowLayout.frame(of: 1))
            return (view.contentOffset.y - frame.minY) / frame.height
        }
        for _ in 0..<5 {
            let frame = try #require(view.rowLayout.frame(of: 1))
            view.contentOffset.y = frame.minY + 0.3 * frame.height
            settle()
        }
        let before = try read()
        #expect(abs(before - 0.3) < 0.02)
        for width in stride(from: 800, to: 400, by: -13) {
            view.frame.size.width = CGFloat(width)
            view.layoutIfNeeded()
            // As the system does for its own animation of the change.
            view.contentOffset.y -= 64
            view.layoutIfNeeded()
        }
        settle()
        #expect(abs(try read() - before) < 0.02)
    }

    /// Also when its rows are as high as before.
    @Test(arguments: [(3, 813.0, 566.0), (3, 566, 813), (200, 813, 566), (200, 566, 813)])
    func atItsEndItStaysThereWhenItGetsAnotherWidth(_ count: Int, _ from: Double, _ to: Double) {
        view.frame = CGRect(x: 0, y: 0, width: from, height: 400)
        show(count == 3 ? (0..<3).map { Line(id: $0, words: 0, isOpen: true) } : lines(0..<200))
        #expect(isAtEnd)
        view.frame.size.width = to
        settle()
        #expect(isAtEnd)
    }

    /// Its page is made anew in a column of another width, where the rows come
    /// only once they were read.
    @Test func madeAnewItGoesOnWhereItWas() throws {
        let place = RowPlace()
        view.place = place
        show(lines(0..<200))
        scroll(by: -2500)
        settle()
        let first = try #require(view.indexPathsForVisibleItems.min())
        let other = RowSource<Line, LineView>()
        other.view.frame = CGRect(x: 0, y: 0, width: 560, height: 500)
        other.view.keepsEnd = true
        other.view.place = place
        for lines in [lines(900..<901), lines(0..<200)] {
            other.show(lines, in: EnvironmentValues()) { LineView(line: $0) }
            for _ in 0..<8 { other.view.layoutIfNeeded() }
        }
        #expect(other.view.indexPathsForVisibleItems.min() == first)
    }

    @Test func leftAtItsEndItIsAtItsEndAgain() {
        let place = RowPlace()
        view.place = place
        show(lines(0..<200))
        #expect(place.row == nil)
        scroll(by: -900)
        settle()
        #expect(place.row != nil)
        scroll(by: 900)
        settle()
        #expect(place.row == nil)
    }
}
