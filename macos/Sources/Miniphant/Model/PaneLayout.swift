import CoreGraphics
import Foundation
import SessionRules

/// How the Sessions pane is divided: a tree of splits, side by side or one
/// above the other, whose leaves are panes that each show one session of any
/// paired machine. One pane has the focus; the sidebar selects into it.
///
/// The panes are the app's own. herdr has panes inside a session too, and
/// those stay what the session's terminal shows.
struct PaneLayout: Equatable {
    private(set) var root: Node
    /// The pane the sidebar selects into and the keyboard goes to.
    private(set) var focused: UUID

    struct Pane: Codable, Equatable, Identifiable {
        let id: UUID
        var session: SessionRef? {
            // Another session opens as sessions do.
            didSet { if session != oldValue { view = nil } }
        }
        /// What the pane shows of its session, once switched in the pane.
        var view: SessionView?
    }

    struct Split: Codable, Equatable, Identifiable {
        let id: UUID
        let axis: Axis
        /// The share of the first child, between 0 and 1.
        var ratio: Double
        var first: Node
        var second: Node
    }

    enum Axis: String, Codable {
        /// The children side by side, the first on the left.
        case horizontal
        /// The children one above the other, the first on top.
        case vertical
    }

    indirect enum Node: Codable, Equatable {
        case pane(Pane)
        case split(Split)
    }

    /// Where the panes and the lines between them are in a given size.
    struct Frames {
        var panes: [UUID: CGRect] = [:]
        var dividers: [Divider] = []
    }

    /// The line between the two children of a split.
    struct Divider: Identifiable {
        let id: UUID
        let axis: Axis
        let ratio: Double
        /// The line itself.
        let line: CGRect
        /// The area both children share, which a drag moves the line across.
        let area: CGRect
    }

    /// The narrowest a pane gets by dragging or resizing, in points.
    static let minimum: CGFloat = 48

    init() {
        let pane = Pane(id: UUID())
        root = .pane(pane)
        focused = pane.id
    }

    /// The panes from the top left to the bottom right.
    var panes: [Pane] { root.panes }

    var count: Int { panes.count }

    /// The session of the focused pane.
    var session: SessionRef? {
        get { pane(focused)?.session }
        set { update(focused) { $0.session = newValue } }
    }

    func pane(_ id: UUID) -> Pane? {
        panes.first { $0.id == id }
    }

    mutating func focus(_ id: UUID) {
        if pane(id) != nil { focused = id }
    }

    /// Switches what a pane shows of its session.
    mutating func show(_ view: SessionView, in id: UUID) {
        update(id) { $0.view = view }
    }

    /// Splits the focused pane in two; the new, empty half gets the focus.
    mutating func split(_ direction: PaneDirection) {
        let fresh = Pane(id: UUID())
        let id = focused
        root = root.replacing(pane: id) { old in
            let (first, second): (Node, Node) =
                switch direction {
                case .left, .up: (.pane(fresh), old)
                case .right, .down: (old, .pane(fresh))
                }
            return .split(
                Split(
                    id: UUID(), axis: direction.axis, ratio: 0.5, first: first, second: second))
        }
        focused = fresh.id
    }

    /// Takes a pane away; its neighbour takes its place. The last pane stays.
    mutating func close(_ id: UUID) {
        guard count > 1, let (rest, neighbour) = root.removing(pane: id) else { return }
        root = rest
        if focused == id { focused = neighbour }
    }

    /// The pane a move of the focus goes to, if there is one.
    func target(_ move: PaneFocus) -> UUID? {
        let order = panes.map(\.id)
        guard order.count > 1, let index = order.firstIndex(of: focused) else { return nil }
        switch move {
        case .previous:
            return order[(index + order.count - 1) % order.count]
        case .next:
            return order[(index + 1) % order.count]
        case .toward(let direction):
            // In unit space, so a window too small to lay out still has an answer.
            let rects = frames(in: CGSize(width: 1, height: 1), divider: 0).panes
            guard let from = rects[focused] else { return nil }
            let epsilon = 0.0001
            return
                rects
                .filter { id, rect in
                    guard id != focused else { return false }
                    switch direction {
                    case .left:
                        return rect.maxX <= from.minX + epsilon && overlaps(rect, from, .vertical)
                    case .right:
                        return rect.minX >= from.maxX - epsilon && overlaps(rect, from, .vertical)
                    case .up:
                        return rect.maxY <= from.minY + epsilon && overlaps(rect, from, .horizontal)
                    case .down:
                        return rect.minY >= from.maxY - epsilon && overlaps(rect, from, .horizontal)
                    }
                }
                // Equally near: the upper, then the left one.
                .min { a, b in
                    let (da, db) = (
                        distance(a.value, from, direction), distance(b.value, from, direction)
                    )
                    if abs(da - db) > epsilon { return da < db }
                    return (a.value.minY, a.value.minX) < (b.value.minY, b.value.minX)
                }?
                .key
        }
    }

    /// Whether a line runs across the focused pane's way in that direction.
    func canResize(toward direction: PaneDirection) -> Bool {
        root.splits(around: focused).contains { $0.axis == direction.axis }
    }

    /// Moves the nearest line across the focused pane's way by `points`,
    /// as Ghostty's `resize_split` does. False if no line runs that way.
    @discardableResult
    mutating func resize(toward direction: PaneDirection, by points: CGFloat, in size: CGSize)
        -> Bool
    {
        let frames = frames(in: size, divider: 0)
        guard
            let split = root.splits(around: focused).last(where: { $0.axis == direction.axis }),
            let divider = frames.dividers.first(where: { $0.id == split.id })
        else { return false }
        let extent = direction.axis == .horizontal ? divider.area.width : divider.area.height
        guard extent > 0 else { return false }
        let step = points / extent * (direction == .left || direction == .up ? -1 : 1)
        setRatio(split.ratio + step, of: split.id, extent: extent)
        return true
    }

    /// Sets where a split's line is, keeping both of its sides at least
    /// `minimum` points wide when its `extent` allows.
    mutating func setRatio(_ ratio: Double, of split: UUID, extent: CGFloat) {
        let margin = extent > 2 * Self.minimum ? Self.minimum / extent : 0.5
        let clamped = min(max(ratio, margin), 1 - margin)
        root = root.updatingSplit(split) { $0.ratio = clamped }
    }

    /// Gives every pane along a line the same share, as Ghostty's
    /// `equalize_splits` does.
    mutating func equalize() {
        root = root.equalized()
    }

    /// Empties the panes that show a session of the machine.
    mutating func forget(machine: UUID) {
        for pane in panes where pane.session?.machine == machine {
            update(pane.id) { $0.session = nil }
        }
    }

    func frames(in size: CGSize, divider: CGFloat) -> Frames {
        var frames = Frames()
        root.layout(in: CGRect(origin: .zero, size: size), divider: divider, into: &frames)
        return frames
    }

    private mutating func update(_ id: UUID, _ change: (inout Pane) -> Void) {
        root = root.replacing(pane: id) { node in
            guard case .pane(var pane) = node else { return node }
            change(&pane)
            return .pane(pane)
        }
    }

    private func overlaps(_ a: CGRect, _ b: CGRect, _ axis: Axis) -> Bool {
        switch axis {
        case .horizontal: min(a.maxX, b.maxX) - max(a.minX, b.minX) > 0.0001
        case .vertical: min(a.maxY, b.maxY) - max(a.minY, b.minY) > 0.0001
        }
    }

    /// How far a pane is in a direction: the gap first, then how far its
    /// middle is off the focused pane's.
    private func distance(_ rect: CGRect, _ from: CGRect, _ direction: PaneDirection) -> CGFloat {
        switch direction {
        case .left: (from.minX - rect.maxX) * 10 + abs(rect.midY - from.midY)
        case .right: (rect.minX - from.maxX) * 10 + abs(rect.midY - from.midY)
        case .up: (from.minY - rect.maxY) * 10 + abs(rect.midX - from.midX)
        case .down: (rect.minY - from.maxY) * 10 + abs(rect.midX - from.midX)
        }
    }
}

extension PaneLayout: Codable {
    private enum CodingKeys: String, CodingKey {
        case root, focused
    }

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        root = try container.decode(Node.self, forKey: .root)
        let focused = try container.decode(UUID.self, forKey: .focused)
        let panes = root.panes
        guard let first = panes.first else {
            throw DecodingError.dataCorruptedError(
                forKey: .root, in: container, debugDescription: "no panes")
        }
        self.focused = panes.contains { $0.id == focused } ? focused : first.id
    }
}

extension PaneLayout.Node {
    var panes: [PaneLayout.Pane] {
        switch self {
        case .pane(let pane): [pane]
        case .split(let split): split.first.panes + split.second.panes
        }
    }

    var firstPane: PaneLayout.Pane {
        switch self {
        case .pane(let pane): pane
        case .split(let split): split.first.firstPane
        }
    }

    var lastPane: PaneLayout.Pane {
        switch self {
        case .pane(let pane): pane
        case .split(let split): split.second.lastPane
        }
    }

    func replacing(pane id: UUID, with change: (Self) -> Self) -> Self {
        switch self {
        case .pane(let pane):
            return pane.id == id ? change(self) : self
        case .split(var split):
            split.first = split.first.replacing(pane: id, with: change)
            split.second = split.second.replacing(pane: id, with: change)
            return .split(split)
        }
    }

    /// The tree without the pane, and the pane next to where it was.
    func removing(pane id: UUID) -> (Self, UUID)? {
        guard case .split(var split) = self else { return nil }
        if case .pane(let pane) = split.first, pane.id == id {
            return (split.second, split.second.firstPane.id)
        }
        if case .pane(let pane) = split.second, pane.id == id {
            return (split.first, split.first.lastPane.id)
        }
        if let (first, neighbour) = split.first.removing(pane: id) {
            split.first = first
            return (.split(split), neighbour)
        }
        if let (second, neighbour) = split.second.removing(pane: id) {
            split.second = second
            return (.split(split), neighbour)
        }
        return nil
    }

    /// The splits from the root down to the pane.
    func splits(around id: UUID) -> [PaneLayout.Split] {
        guard case .split(let split) = self else { return [] }
        for child in [split.first, split.second] where child.panes.contains(where: { $0.id == id })
        {
            return [split] + child.splits(around: id)
        }
        return []
    }

    func updatingSplit(_ id: UUID, _ change: (inout PaneLayout.Split) -> Void) -> Self {
        guard case .split(var split) = self else { return self }
        if split.id == id {
            change(&split)
        } else {
            split.first = split.first.updatingSplit(id, change)
            split.second = split.second.updatingSplit(id, change)
        }
        return .split(split)
    }

    func equalized() -> Self {
        guard case .split(var split) = self else { return self }
        split.first = split.first.equalized()
        split.second = split.second.equalized()
        let first = split.first.weight(along: split.axis)
        let second = split.second.weight(along: split.axis)
        split.ratio = first / (first + second)
        return .split(split)
    }

    /// How many panes lie side by side along the axis.
    private func weight(along axis: PaneLayout.Axis) -> Double {
        switch self {
        case .pane:
            return 1
        case .split(let split):
            let first = split.first.weight(along: axis)
            let second = split.second.weight(along: axis)
            return split.axis == axis ? first + second : max(first, second)
        }
    }

    func layout(in rect: CGRect, divider: CGFloat, into frames: inout PaneLayout.Frames) {
        switch self {
        case .pane(let pane):
            frames.panes[pane.id] = rect
        case .split(let split):
            var first = rect
            var second = rect
            var line = rect
            switch split.axis {
            case .horizontal:
                let width = max(rect.width - divider, 0)
                first.size.width = Self.snap(width * split.ratio, divider)
                line.origin.x = rect.minX + first.width
                line.size.width = divider
                second.origin.x = line.maxX
                second.size.width = max(rect.maxX - line.maxX, 0)
            case .vertical:
                let height = max(rect.height - divider, 0)
                first.size.height = Self.snap(height * split.ratio, divider)
                line.origin.y = rect.minY + first.height
                line.size.height = divider
                second.origin.y = line.maxY
                second.size.height = max(rect.maxY - line.maxY, 0)
            }
            frames.dividers.append(
                .init(id: split.id, axis: split.axis, ratio: split.ratio, line: line, area: rect))
            split.first.layout(in: first, divider: divider, into: &frames)
            split.second.layout(in: second, divider: divider, into: &frames)
        }
    }

    /// Whole points on screen, so the lines stay sharp; any size in unit space.
    private static func snap(_ value: CGFloat, _ divider: CGFloat) -> CGFloat {
        divider > 0 ? value.rounded() : value
    }
}

/// Where a pane is split off, a line moves, or the focus goes.
enum PaneDirection: CaseIterable, Hashable {
    case left, right, up, down

    var axis: PaneLayout.Axis {
        switch self {
        case .left, .right: .horizontal
        case .up, .down: .vertical
        }
    }
}

/// Which pane the focus moves to.
enum PaneFocus: Hashable {
    case previous, next
    case toward(PaneDirection)
}

/// What the user can ask of the panes, from a menu or a key.
enum PaneCommand: Hashable {
    case split(PaneDirection)
    case focus(PaneFocus)
    case resize(PaneDirection, points: Int)
    case equalize
    case close
}
