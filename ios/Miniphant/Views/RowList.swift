import SwiftUI
import UIKit

/// Rows of any height, one under the other, of which only those near the
/// screen are made.
///
/// A collection view, and never a `LazyVStack`: on a page that was pushed, that
/// one begins its layout again and again (iOS 26) once a part of a row is there
/// only sometimes, and the app hangs.
struct RowList<Row: Identifiable, Content: View>: View where Row.ID: Sendable {
    let rows: [Row]
    /// It begins at its end, and stays there while it grows or gets less room,
    /// as long as the user has it there.
    var keepsEnd = false
    /// The row to go to, once it is another one.
    var found: Row.ID?
    /// Around all of the rows.
    var margins = UIEdgeInsets(top: 0, left: Space.x16, bottom: Space.x24, right: Space.x16)
    /// How wide the rows get in a window with columns, in the middle.
    var most = CGFloat.infinity
    /// Where one is in it, for when its page is made anew in another column.
    var place: RowPlace?
    var dismissesKeyboard = UIScrollView.KeyboardDismissMode.onDrag
    @ViewBuilder let content: (Row) -> Content

    var body: some View {
        Representable(list: self).ignoresSafeArea(.container, edges: .bottom)
    }

    private struct Representable: UIViewRepresentable {
        let list: RowList

        func makeCoordinator() -> RowSource<Row, Content> { RowSource() }

        func makeUIView(context: Context) -> RowsView { context.coordinator.view }

        func updateUIView(_ view: RowsView, context: Context) {
            view.keepsEnd = list.keepsEnd
            view.place = list.place
            view.rowLayout.margins = list.margins
            view.rowLayout.most =
                context.environment.column?.isWide == true ? list.most : .infinity
            view.keyboardDismissMode = list.dismissesKeyboard
            context.coordinator.refreshes(with: context.environment.refresh)
            context.coordinator.show(list.rows, in: context.environment, list.content)
            context.coordinator.go(to: list.found)
        }
    }
}

/// Fills the cells of a `RowList` with what SwiftUI draws.
@MainActor
final class RowSource<Row: Identifiable, Content: View> where Row.ID: Sendable {
    let view = RowsView()
    private var rows: [Row.ID: Row] = [:]
    private var ids: [Row.ID] = []
    private var content: ((Row) -> Content)?
    private var environment = EnvironmentValues()
    private var found: Row.ID?
    private var refresh: RefreshAction?
    private var source: UICollectionViewDiffableDataSource<Int, Row.ID>!

    init() {
        let cells = UICollectionView.CellRegistration<RowCell, Row.ID> { [weak self] cell, _, id in
            self?.fill(cell, with: id)
        }
        source = UICollectionViewDiffableDataSource(collectionView: view) {
            collection, place, id in
            collection.dequeueConfiguredReusableCell(using: cells, for: place, item: id)
        }
    }

    func show(
        _ rows: [Row], in environment: EnvironmentValues,
        _ content: @escaping (Row) -> Content
    ) {
        self.content = content
        self.environment = environment
        self.rows = Dictionary(rows.map { ($0.id, $0) }) { _, last in last }
        let now = rows.map(\.id)
        if now != ids {
            ids = now
            view.keepingPlace {
                view.rowLayout.ids = now
                var snapshot = NSDiffableDataSourceSnapshot<Int, Row.ID>()
                snapshot.appendSections([0])
                snapshot.appendItems(now)
                source.apply(snapshot, animatingDifferences: false)
            }
        }
        for place in view.indexPathsForVisibleItems {
            if let cell = view.cellForItem(at: place) as? RowCell,
                let id = source.itemIdentifier(for: place)
            {
                fill(cell, with: id)
            }
        }
    }

    private func fill(_ cell: RowCell, with id: Row.ID) {
        guard let row = rows[id], let content else { return }
        cell.contentConfiguration = UIHostingConfiguration {
            // Used again for another row, a cell begins anew.
            content(row).id(id).environment(\.self, environment)
        }
        .margins(.all, 0)
        .minSize(width: 0, height: 0)
    }

    func go(to id: Row.ID?) {
        guard id != found else { return }
        found = id
        guard let id, let index = ids.firstIndex(of: id) else { return }
        // Its cells are drawn by then.
        DispatchQueue.main.async { [view] in view.bringToMiddle(index) }
    }

    /// Pulled down, it does what `refreshable` says.
    func refreshes(with refresh: RefreshAction?) {
        self.refresh = refresh
        guard (refresh == nil) != (view.refreshControl == nil) else { return }
        guard refresh != nil else {
            view.refreshControl = nil
            return
        }
        let control = UIRefreshControl()
        control.addAction(
            UIAction { [weak self, weak control] _ in
                Task {
                    await self?.refresh?()
                    control?.endRefreshing()
                }
            }, for: .valueChanged)
        view.refreshControl = control
    }
}

final class RowCell: UICollectionViewCell {
    /// As high as what is in it, at the width of the list.
    override func preferredLayoutAttributesFitting(
        _ attributes: UICollectionViewLayoutAttributes
    ) -> UICollectionViewLayoutAttributes {
        let size = contentView.systemLayoutSizeFitting(
            CGSize(width: attributes.size.width, height: UIView.layoutFittingCompressedSize.height),
            withHorizontalFittingPriority: .required, verticalFittingPriority: .fittingSizeLevel)
        let scale = max(traitCollection.displayScale, 1)
        attributes.size.height = (size.height * scale).rounded(.up) / scale
        return attributes
    }
}

/// The scroll view of a `RowList`: it knows whether its end is to stay in sight.
final class RowsView: UICollectionView {
    let rowLayout = RowLayout()
    var keepsEnd = false
    private var isAtEnd = true
    /// Where one is, for the list that is made in this one's place.
    var place: RowPlace?
    /// Whether it is still to go to where the list before it was left.
    private var resumes = true
    private var held: Held?
    /// The size of the rows and of the room for them.
    private var settled = (content: CGSize.zero, room: CGSize.zero)
    /// As near as counts as the end.
    private static let near: CGFloat = 24

    /// What is read while the width changes, which may take several steps. The
    /// system moves the rows then, too, in steps of its own.
    private struct Held {
        /// `nil` is the end.
        let row: AnyHashable?
        /// How much of it is above.
        let part: CGFloat
        let until = CACurrentMediaTime() + 0.5
    }

    init() {
        super.init(frame: .zero, collectionViewLayout: rowLayout)
        backgroundColor = .clear
        allowsSelection = false
        // One made ahead would not hear what changed meanwhile.
        isPrefetchingEnabled = false
        selfSizingInvalidation = .enabledIncludingConstraints
        alwaysBounceVertical = true
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not from a nib") }

    private var start: CGFloat { -adjustedContentInset.top }

    private var end: CGFloat {
        let room = bounds.height - adjustedContentInset.bottom
        return max(contentSize.height - room, start)
    }

    override func layoutSubviews() {
        if rowLayout.width != bounds.width {
            if rowLayout.width > 0 { held = reading.map { Held(row: $0.row, part: $0.part) } }
            rowLayout.width = bounds.width
        }
        super.layoutSubviews()
        guard bounds.height > 0 else { return }
        resume()
        if isTracking { held = nil }
        if let held {
            UIView.performWithoutAnimation { stay(at: held) }
            // Only now: while an edge is dragged the app may stand still.
            if CACurrentMediaTime() > held.until { self.held = nil }
        }
        rowLayout.first = rowLayout.row(endingAfter: contentOffset.y)
        let now = (content: contentSize, room: bounds.size)
        if now == settled {
            isAtEnd = end - contentOffset.y <= Self.near
        } else {
            settled = now
            // Under a finger it stays where that is.
            if keepsEnd, isAtEnd, !isTracking { contentOffset.y = end }
        }
        if let place, !resumes, let reading { (place.row, place.read) = reading }
    }

    /// The first row in sight and how much of it is above; no row at the end of
    /// a list that keeps that in sight.
    private var reading: (row: AnyHashable?, part: CGFloat)? {
        if let held { return (held.row, held.part) }
        if keepsEnd, isAtEnd { return (nil, 0) }
        let first = rowLayout.first
        guard let frame = rowLayout.frame(of: first), frame.height > 0 else { return nil }
        return (rowLayout.ids[first], (contentOffset.y - frame.minY) / frame.height)
    }

    private func stay(at held: Held) {
        guard let row = held.row else {
            isAtEnd = true
            return contentOffset.y = end
        }
        guard let index = rowLayout.ids.firstIndex(of: row) else { return }
        isAtEnd = false
        // How high it and the rows after it are is known once they were there.
        for _ in 0..<4 {
            guard let frame = rowLayout.frame(of: index) else { return }
            rowLayout.first = index
            let there = max(min(frame.minY + held.part * frame.height, end), start)
            if abs(contentOffset.y - there) < 0.5 { return }
            contentOffset.y = there
            super.layoutSubviews()
        }
    }

    /// Goes back to where the list before this one was left, once that row is
    /// there; not when the user has moved on meanwhile.
    private func resume() {
        guard resumes, !isTracking, let row = place?.row else { return resumes = false }
        guard rowLayout.ids.contains(row), let read = place?.read else { return }
        resumes = false
        held = Held(row: row, part: read)
    }

    /// Changes the rows; the first one in sight stays where it is, unless the
    /// end does.
    func keepingPlace(_ change: () -> Void) {
        let first = rowLayout.first
        guard !(keepsEnd && isAtEnd), rowLayout.ids.indices.contains(first),
            let top = rowLayout.frame(of: first)?.minY
        else { return change() }
        let id = rowLayout.ids[first]
        change()
        guard let now = rowLayout.ids.firstIndex(of: id), let frame = rowLayout.frame(of: now)
        else { return }
        rowLayout.first = now
        contentOffset.y = max(min(contentOffset.y + frame.minY - top, end), start)
    }

    func bringToMiddle(_ index: Int) {
        held = nil
        isAtEnd = false
        rowLayout.first = index
        // How high the rows around it are is known once they were there.
        for _ in 0..<4 {
            guard let frame = rowLayout.frame(of: index) else { return }
            contentOffset.y = max(min(frame.midY - bounds.height / 2, end), start)
            layoutIfNeeded()
            rowLayout.first = index
        }
    }
}

/// One row under the other. The height of one that was never in sight is a
/// guess; when it turns out to be another, what one reads stays in its place.
final class RowLayout: UICollectionViewLayout {
    var ids: [AnyHashable] = [] { didSet { arrange() } }
    var margins = UIEdgeInsets.zero {
        didSet { if margins != oldValue { arrange() } }
    }
    /// How wide the rows get.
    var most = CGFloat.infinity {
        didSet { if most != oldValue { arrange() } }
    }
    var width: CGFloat = 0 {
        didSet { if width != oldValue { arrange() } }
    }
    /// As they were last, maybe in another width: nearer than a guess.
    private var heights: [AnyHashable: CGFloat] = [:]
    /// Where each row begins, and where the last one ends.
    private var tops: [CGFloat] = [0]
    /// The first row the user has seen: those above it grow upwards.
    var first = 0

    private static let guess: CGFloat = 64

    private func arrange() {
        var top = margins.top
        tops = [top]
        tops.reserveCapacity(ids.count + 1)
        for id in ids {
            top += heights[id] ?? Self.guess
            tops.append(top)
        }
        invalidateLayout()
    }

    /// The first row that ends below `y`.
    func row(endingAfter y: CGFloat) -> Int {
        var (low, high) = (0, ids.count)
        while low < high {
            let middle = (low + high) / 2
            if tops[middle + 1] > y { high = middle } else { low = middle + 1 }
        }
        return low
    }

    func frame(of index: Int) -> CGRect? {
        guard ids.indices.contains(index) else { return nil }
        let row = min(max(width - margins.left - margins.right, 0), most)
        return CGRect(
            x: margins.left + (width - margins.left - margins.right - row) / 2, y: tops[index],
            width: row, height: tops[index + 1] - tops[index])
    }

    override var collectionViewContentSize: CGSize {
        CGSize(width: width, height: tops[ids.count] + margins.bottom)
    }

    override func layoutAttributesForItem(at place: IndexPath)
        -> UICollectionViewLayoutAttributes?
    {
        guard let frame = frame(of: place.item) else { return nil }
        let attributes = UICollectionViewLayoutAttributes(forCellWith: place)
        attributes.frame = frame
        return attributes
    }

    override func layoutAttributesForElements(in rect: CGRect)
        -> [UICollectionViewLayoutAttributes]?
    {
        guard width > 0 else { return [] }
        return (row(endingAfter: rect.minY)..<ids.count).lazy
            .prefix { self.tops[$0] < rect.maxY }
            .compactMap { self.layoutAttributesForItem(at: IndexPath(item: $0, section: 0)) }
    }

    override func shouldInvalidateLayout(
        forPreferredLayoutAttributes preferred: UICollectionViewLayoutAttributes,
        withOriginalAttributes original: UICollectionViewLayoutAttributes
    ) -> Bool {
        let index = preferred.indexPath.item
        guard ids.indices.contains(index) else { return false }
        if heights[ids[index]] == nil { heights[ids[index]] = tops[index + 1] - tops[index] }
        return abs(preferred.size.height - (tops[index + 1] - tops[index])) > 0.1
    }

    override func invalidationContext(
        forPreferredLayoutAttributes preferred: UICollectionViewLayoutAttributes,
        withOriginalAttributes original: UICollectionViewLayoutAttributes
    ) -> UICollectionViewLayoutInvalidationContext {
        let context = super.invalidationContext(
            forPreferredLayoutAttributes: preferred, withOriginalAttributes: original)
        let index = preferred.indexPath.item
        let grown = preferred.size.height - (tops[index + 1] - tops[index])
        heights[ids[index]] = preferred.size.height
        for below in index + 1..<tops.count { tops[below] += grown }
        context.contentSizeAdjustment.height = grown
        if index < first { context.contentOffsetAdjustment.y = grown }
        return context
    }
}
