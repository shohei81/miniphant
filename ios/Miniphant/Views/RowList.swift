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
            view.rowLayout.margins = list.margins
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
    /// The heights of the rows and of the room for them.
    private var settled = CGSize.zero
    /// As near as counts as the end.
    private static let near: CGFloat = 24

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
        if rowLayout.width != bounds.width { turned() }
        super.layoutSubviews()
        rowLayout.first = rowLayout.row(endingAfter: contentOffset.y)
        let now = CGSize(width: contentSize.height, height: bounds.height)
        guard now != settled else {
            isAtEnd = end - contentOffset.y <= Self.near
            return
        }
        settled = now
        // Under a finger it stays where that is.
        if keepsEnd, isAtEnd, !isTracking { contentOffset.y = end }
    }

    /// Of another width, every row has another height: the first one in sight is
    /// read on at as much of it.
    private func turned() {
        let first = rowLayout.first
        let before = rowLayout.frame(of: first)
        rowLayout.width = bounds.width
        guard !(keepsEnd && isAtEnd), let before, let top = rowLayout.frame(of: first)?.minY
        else { return }
        let read = (contentOffset.y - before.minY) / before.height
        contentOffset.y = top
        super.layoutSubviews()
        guard let now = rowLayout.frame(of: first) else { return }
        contentOffset.y = max(min(now.minY + read * now.height, end), start)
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
    var width: CGFloat = 0 {
        didSet {
            guard width != oldValue else { return }
            heights = [:]
            arrange()
        }
    }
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
        return CGRect(
            x: margins.left, y: tops[index],
            width: max(width - margins.left - margins.right, 0),
            height: tops[index + 1] - tops[index])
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
