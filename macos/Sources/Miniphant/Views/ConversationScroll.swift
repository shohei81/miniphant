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
    /// A row to bring on show, as soon as it is drawn.
    struct Goal {
        let seq: UInt64
        /// A step, and not the block that begins with it.
        var step = false
        /// From its first line on, else in the middle; nowhere when all of it
        /// is on show already.
        var top = false
    }

    /// The end is on show, or will be once it is laid out.
    private(set) var atEnd = true
    /// The user scrolled, or a key did.
    fileprivate var onScroll: (() -> Void)?

    /// Where the blocks and the steps are, from the top of the document, by
    /// their numbers.
    private var blocks: [UInt64: CGRect] = [:]
    private var steps: [UInt64: CGRect] = [:]
    fileprivate weak var view: NSScrollView? { didSet { laidOut() } }
    /// How high the document was when more was to be drawn above.
    private var before: CGFloat?
    private var goal: Goal?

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
        guard goal?.seq == seq else { return }
        // The rows around it are laid out in the same pass.
        DispatchQueue.main.async { [weak self] in self?.settle() }
    }

    // MARK: - Going somewhere

    func toEnd() {
        (atEnd, goal, before) = (true, nil, nil)
        move(to: .infinity)
    }

    func toTop() {
        (atEnd, goal, before) = (false, nil, nil)
        move(to: -.infinity)
    }

    func reveal(_ goal: Goal) {
        atEnd = false
        self.goal = goal
        settle()
    }

    /// Whether that moved anything: not where nothing is left to scroll.
    func scroll(by distance: CGFloat) -> Bool {
        // A rest of a point or two shows nothing new.
        guard move(to: shown.minY + distance, least: Space.x4) else { return false }
        userScrolled()
        return true
    }

    /// More is about to be drawn above what is on show, which stays in place.
    func holdPlace() { before = height }

    private func settle() {
        guard let goal, let frame = (goal.step ? steps : blocks)[goal.seq] else { return }
        self.goal = nil
        if frame.minY >= shown.minY, frame.maxY <= shown.maxY { return }
        let isTall = frame.height > shown.height
        move(to: goal.top || isTall ? frame.minY : frame.midY - shown.height / 2)
    }

    /// The document or the view around it has another size.
    fileprivate func laidOut() {
        if let before, height != before {
            self.before = nil
            move(to: shown.minY + height - before)
        } else if atEnd {
            move(to: .infinity)
        }
    }

    fileprivate func userScrolled() {
        goal = nil
        // Within a line or two counts as at the end.
        atEnd = below <= Space.x48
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
    let onScroll: () -> Void

    func makeNSView(context: Context) -> Probe { Probe(scroll) }
    func updateNSView(_ probe: Probe, context: Context) { scroll.onScroll = onScroll }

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
            center.addObserver(
                self, selector: #selector(scrolled), name: NSScrollView.didLiveScrollNotification,
                object: view)
            scroll.view = view
        }

        @objc private func laidOut() { scroll.laidOut() }
        @objc private func scrolled() { scroll.userScrolled() }
    }
}

/// The part of a long conversation that is drawn, by the numbers of its first
/// and last message: what is on show and some pages around it. The rest is
/// drawn as one comes near it. Rows are never guessed at, so nothing moves
/// while one reads.
struct DrawnPart: Equatable {
    var from: UInt64
    /// None for up to the end, also as that moves on.
    var to: UInt64?

    /// How many rows are drawn at first, and added at an edge one comes near:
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
        let last = at + page / 2
        return Self(
            from: rows.isEmpty ? 0 : rows[max(0, at - page / 2)],
            to: last < rows.count ? rows[last] : nil)
    }

    func has(_ seq: UInt64) -> Bool { seq >= from && seq <= to ?? .max }

    /// With a page more above; none when there is nothing.
    func earlier(in rows: [UInt64]) -> Self? {
        let at = Self.index(of: from, in: rows)
        return at > 0 ? Self(from: rows[max(0, at - Self.page)], to: to) : nil
    }

    func later(in rows: [UInt64]) -> Self? {
        guard let to else { return nil }
        let last = Self.index(of: to, in: rows) + Self.page
        return Self(from: from, to: last < rows.count ? rows[last] : nil)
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
