import AppKit
import LayoutRules
import SwiftUI

/// What a conversation scrolls, for the places of its rows; outside of any
/// view, as the code that reads it runs off the main actor.
let conversationDocument = "conversation"

/// Where a conversation is scrolled to. While its end is on show it stays
/// there, whatever grows; else what is read stays where it is.
///
/// It moves the AppKit scroll view once that is laid out, and has SwiftUI lay
/// nothing out for it. A list that scrolls because its height changed, and
/// changes its height because it scrolled, may never come to rest.
@MainActor
final class ConversationScroll {
    struct Row {
        let seq: UInt64
        /// A step, and not the block that begins with it.
        var step = false
    }

    /// A row to bring on show, as soon as it is drawn.
    struct Goal {
        let row: Row
        /// From its first line on, else in the middle; nowhere when all of it
        /// is on show already.
        var top = false
    }

    /// The end is on show, or will be once it is laid out.
    private(set) var atEnd = true
    /// Something is selected: nobody wants it to move away from under the
    /// pointer as more is said. After that the end is followed again, if it was
    /// before and nobody scrolled since.
    var stays = false {
        didSet {
            guard stays != oldValue else { return }
            if stays {
                resumes = atEnd
                atEnd = false
                keep(reading)
            } else if resumes {
                toEnd()
            } else {
                noticeEnd()
            }
        }
    }
    private var resumes = false
    /// The user scrolled, or a key did.
    fileprivate var onScroll: (() -> Void)?

    /// Where the blocks and the steps are, from the top of the document, by
    /// their numbers.
    private var blocks: [UInt64: CGRect] = [:]
    private var steps: [UInt64: CGRect] = [:]
    fileprivate weak var view: NSScrollView? { didSet { laidOut() } }
    private var goal: Goal?
    /// What was last given to be drawn.
    private var drawing = DrawnRows()
    /// The row that stays where it is, whatever is drawn or grows above it,
    /// and how far it is from the top of what is on show.
    private var held: (row: Row, down: CGFloat)?
    /// Other rows are drawn, and where they are is not known yet.
    private var settles = false
    /// It scrolls to stay where it is.
    private var holds = false
    /// How much further a key scrolls once more is drawn there.
    private var rest: CGFloat = 0

    // MARK: - Where it is

    /// The part of the document on show.
    var shown: CGRect { view?.contentView.bounds ?? .zero }
    private var height: CGFloat { view?.documentView?.frame.height ?? 0 }
    /// How much more there is above and below.
    var above: CGFloat { shown.minY }
    var below: CGFloat { height + (view?.contentInsets.bottom ?? 0) - shown.maxY }

    /// The step in the middle, or else the block.
    var middle: UInt64? {
        let middle = shown.midY
        func nearest(_ frames: [UInt64: CGRect], within distance: CGFloat) -> UInt64? {
            func away(_ frame: CGRect) -> CGFloat { abs(frame.midY - middle) - frame.height / 2 }
            return frames.min { away($0.value) < away($1.value) }
                .flatMap { away($0.value) <= distance ? $0.key : nil }
        }
        return nearest(steps, within: 0) ?? nearest(blocks, within: .infinity)
    }

    /// What is read: the last row that begins above the middle.
    private var reading: Row? {
        let middle = shown.midY
        func last(_ frames: [UInt64: CGRect]) -> (seq: UInt64, top: CGFloat)? {
            frames.lazy.filter { $0.value.minY <= middle }.max { $0.value.minY < $1.value.minY }
                .map { ($0.key, $0.value.minY) }
        }
        let block = last(blocks)
        // A block of steps begins where its first one does.
        if let step = last(steps), step.top >= block?.top ?? step.top {
            return Row(seq: step.seq, step: true)
        }
        return block.map { Row(seq: $0.seq) }
    }

    /// What is drawn is to be around this row.
    var centre: UInt64? { (held?.row ?? reading)?.seq }

    private func frame(of row: Row) -> CGRect? { (row.step ? steps : blocks)[row.seq] }

    /// A row was laid out there; nowhere once it is gone.
    func put(block seq: UInt64, at frame: CGRect?) {
        blocks[seq] = frame
        arrived(seq)
    }

    func put(step seq: UInt64, at frame: CGRect?) {
        steps[seq] = frame
        arrived(seq)
    }

    private func arrived(_ seq: UInt64) {
        if held?.row.seq == seq { hold() }
        guard goal?.row.seq == seq else { return }
        // The rows around it are laid out in the same pass.
        DispatchQueue.main.async { [weak self] in self?.settle() }
    }

    // MARK: - Going somewhere

    func toEnd() {
        (atEnd, goal, rest, resumes) = (true, nil, 0, false)
        move(to: .infinity)
    }

    func toTop() {
        (atEnd, goal, rest, resumes) = (false, nil, 0, false)
        move(to: -.infinity)
        // Whatever is drawn there now, the top is on show.
        held = nil
    }

    func reveal(_ goal: Goal) {
        (atEnd, held, rest, resumes) = (false, nil, 0, false)
        self.goal = goal
        settle()
    }

    /// Whether that moved anything: not where nothing is left to scroll.
    func scroll(by distance: CGFloat) -> Bool {
        // A rest of a point or two shows nothing new.
        let start = shown.minY
        guard move(to: start + distance, least: Space.x4) else { return false }
        let part = drawing.part
        let left = start + distance - shown.minY
        userScrolled()
        if left > 0 ? part.to != nil : part.from != drawing.rows.first { rest = left }
        return true
    }

    /// Scrolls towards a point of the window that is beyond its edge, the
    /// faster the further away it is. Whether that moved anything.
    func follow(_ point: CGPoint) -> Bool {
        guard let clip = view?.contentView else { return false }
        let at = clip.convert(point, from: nil).y
        let beyond = at < shown.minY ? at - shown.minY : max(0, at - shown.maxY)
        guard beyond != 0 else { return false }
        return scroll(by: max(-Space.x48, min(Space.x48, beyond / 2)).rounded(.awayFromZero))
    }

    /// Where a point of the document is in the window.
    func inWindow(_ point: CGPoint) -> CGPoint? {
        view?.documentView.map { $0.convert(point, to: nil) }
    }

    private func settle() {
        guard let goal, let frame = frame(of: goal.row) else { return }
        self.goal = nil
        if frame.minY < shown.minY || frame.maxY > shown.maxY {
            let isTall = frame.height > shown.height
            move(to: goal.top || isTall ? frame.minY : frame.midY - shown.height / 2)
        }
        keep(goal.row)
    }

    // MARK: - Staying where it is

    /// This is about to be laid out; what is on show is still from before.
    /// `chosen`: the row the cursor is on, `row`: the one a row is in now.
    fileprivate func draws(_ now: DrawnRows, chosen: Row?, row: (Row) -> Row) {
        guard now != drawing else { return }
        if now.open != drawing.open {
            // What the user opens or closes begins where it did.
            if let chosen { keep(chosen) }
        } else {
            noticeEnd()
        }
        drawing = now
        held = held.map { (row($0.row), $0.down) }
        settles = true
        // By then all of it is laid out.
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            settles = false
            noticeEnd()
            if rest != 0 { _ = scroll(by: rest) }
        }
    }

    /// From now on this row stays where it is.
    private func keep(_ row: Row?) {
        guard let row, let frame = frame(of: row) else { return }
        held = (row, frame.minY - shown.minY)
    }

    private func hold() {
        guard !atEnd, let held, let frame = frame(of: held.row) else { return }
        holds = true
        move(to: frame.minY - held.down, least: 0)
        holds = false
    }

    /// Something scrolled it: a key, the wheel, or a selection that is drawn
    /// out of the window.
    fileprivate func moved() {
        if !holds, !settles { keep(reading) }
    }

    /// The end is followed once it is on show, whatever brought it there.
    private func noticeEnd() {
        if !settles, !stays, goal == nil, drawing.part.to == nil, below <= 0 { atEnd = true }
    }

    /// The document or the view around it has another size.
    fileprivate func laidOut() {
        noticeEnd()
        if atEnd { move(to: .infinity) } else { hold() }
    }

    fileprivate func userScrolled() {
        (goal, rest, resumes) = (nil, 0, false)
        keep(reading)
        // Within a line or two counts as at the end.
        atEnd = drawing.part.to == nil && below <= Space.x48
        onScroll?()
    }

    @discardableResult
    private func move(to y: CGFloat, least: CGFloat = 0.5) -> Bool {
        guard let view else { return false }
        let clip = view.contentView
        // The title bar lies over the top of a view that reaches under it.
        let first = -view.contentInsets.top
        let last = max(first, height + view.contentInsets.bottom - clip.bounds.height)
        let y = min(max(first, y), last)
        guard abs(y - clip.bounds.minY) >= least else { return false }
        clip.scroll(to: CGPoint(x: clip.bounds.minX, y: y))
        view.reflectScrolledClipView(clip)
        return true
    }
}

/// Behind what a scroll view scrolls: gives that view to its
/// `ConversationScroll` and tells it of every change.
struct ConversationScrollProbe: NSViewRepresentable {
    let scroll: ConversationScroll
    let drawing: DrawnRows
    /// The row the cursor is on.
    let chosen: ConversationScroll.Row?
    /// The row that one is in now.
    let row: (ConversationScroll.Row) -> ConversationScroll.Row
    let onScroll: () -> Void

    func makeNSView(context: Context) -> Probe { Probe(scroll) }
    func updateNSView(_ probe: Probe, context: Context) {
        scroll.onScroll = onScroll
        scroll.draws(drawing, chosen: chosen, row: row)
    }

    final class Probe: NSView {
        private let scroll: ConversationScroll

        init(_ scroll: ConversationScroll) {
            self.scroll = scroll
            super.init(frame: .zero)
        }

        required init?(coder: NSCoder) { fatalError("made in code only") }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            let center = NotificationCenter.default
            center.removeObserver(self)
            guard window != nil, let view = enclosingScrollView, let document = view.documentView
            else { return }
            for resized in [document, view.contentView] {
                resized.postsFrameChangedNotifications = true
                center.addObserver(
                    self, selector: #selector(laidOut), name: NSView.frameDidChangeNotification,
                    object: resized)
            }
            view.contentView.postsBoundsChangedNotifications = true
            center.addObserver(
                self, selector: #selector(moved), name: NSView.boundsDidChangeNotification,
                object: view.contentView)
            center.addObserver(
                self, selector: #selector(scrolled), name: NSScrollView.didLiveScrollNotification,
                object: view)
            scroll.view = view
        }

        @objc private func laidOut() { scroll.laidOut() }
        @objc private func moved() { scroll.moved() }
        @objc private func scrolled() { scroll.userScrolled() }
    }
}

/// The rows of a conversation, by their numbers, and which are drawn.
struct DrawnRows: Equatable {
    var rows: [UInt64] = []
    var part = DrawnPart(from: 0)
    /// The blocks and steps the user opened.
    var open: [UInt64] = []
}

/// The part of a long conversation that is drawn, by the numbers of its first
/// and last row: what is on show and a page around it, which moves along as
/// one comes near its edge. Rows are never guessed at, so nothing moves while
/// one reads.
struct DrawnPart: Equatable {
    var from: UInt64
    /// None for up to the end, also as that moves on.
    var to: UInt64?

    /// How many rows are drawn at first, and to each side of what is read:
    /// more than a window shows.
    static let page = 80

    /// The end of a conversation of these rows, by their numbers. It begins
    /// at the same row for half a page of new ones.
    static func end(of rows: [UInt64]) -> Self {
        let step = page / 2
        let first = max(0, rows.count - page) / step * step
        return Self(from: rows.isEmpty ? 0 : rows[first])
    }

    static func start(of rows: [UInt64]) -> Self {
        Self(from: rows.first ?? 0, to: rows.count > page ? rows[page] : nil)
    }

    /// The row of this number, or the folded one it is in, and a page around.
    static func around(_ seq: UInt64, in rows: [UInt64]) -> Self {
        let at = Self.index(of: seq, in: rows)
        let last = at + page
        return Self(
            from: rows.isEmpty ? 0 : rows[max(0, at - page)],
            to: last < rows.count - 1 ? rows[last] : nil)
    }

    func has(_ seq: UInt64) -> Bool { seq >= from && seq <= to ?? .max }

    /// From the row its first one is in now: steps fold into one.
    func moved(to rows: [UInt64]) -> Self {
        rows.isEmpty ? self : Self(from: rows[Self.index(of: from, in: rows)], to: to)
    }

    /// As long as it is neither too few of these rows for a window nor many
    /// more than one needs.
    func suits(_ rows: [UInt64]) -> Bool {
        let last = to.map { Self.index(of: $0, in: rows) } ?? rows.count - 1
        let count = last - Self.index(of: from, in: rows) + 1
        return count <= 3 * Self.page && count >= min(rows.count, Self.page)
    }

    private static func index(of seq: UInt64, in rows: [UInt64]) -> Int {
        max(0, rows.partition(after: seq) - 1)
    }
}

extension [UInt64] {
    /// How many of these, which go up, are not after `seq`.
    fileprivate func partition(after seq: UInt64) -> Int {
        var (low, high) = (0, count)
        while low < high {
            let middle = (low + high) / 2
            if self[middle] <= seq { low = middle + 1 } else { high = middle }
        }
        return low
    }
}
