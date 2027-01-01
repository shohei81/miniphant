import SwiftUI
import UIKit

/// Notes how far down the scroll view around it is, and goes back there when
/// its page was made anew in another column.
private struct PlaceKeeper: UIViewRepresentable {
    let place: ScrollPlace

    func makeUIView(context: Context) -> Keeper { Keeper(place) }
    func updateUIView(_ view: Keeper, context: Context) {}

    final class Keeper: UIView {
        private let place: ScrollPlace
        private weak var scroll: UIScrollView?
        private var heard: [NSKeyValueObservation] = []
        /// For its first second, or until the user scrolls: SwiftUI, too, sets
        /// where a new scroll view begins.
        private var resumes: Bool

        init(_ place: ScrollPlace) {
            self.place = place
            resumes = place.above > 0 || place.left > 0
            super.init(frame: .zero)
            isUserInteractionEnabled = false
        }

        @available(*, unavailable)
        required init?(coder: NSCoder) { fatalError("not from a nib") }

        override func didMoveToWindow() {
            super.didMoveToWindow()
            guard window != nil, scroll == nil else { return }
            var above = superview
            while let view = above, !(view is UIScrollView) { above = view.superview }
            guard let scroll = above as? UIScrollView else { return }
            self.scroll = scroll
            heard = [
                scroll.observe(\.contentSize) { [weak self] _, _ in
                    MainActor.assumeIsolated { self?.resume() }
                },
                scroll.observe(\.contentOffset) { [weak self] _, _ in
                    MainActor.assumeIsolated { self?.note() }
                },
            ]
            resume()
            DispatchQueue.main.asyncAfter(deadline: .now() + 1) { [weak self] in
                self?.resumes = false
            }
        }

        /// Content that is made as one scrolls grows on the way there.
        private func resume() {
            guard resumes, let scroll, scroll.bounds.height > 0 else { return }
            let inset = scroll.adjustedContentInset
            let most = scroll.contentSize.height + inset.bottom - scroll.bounds.height
            let wanted = place.above * scroll.contentSize.height - inset.top
            guard most > -inset.top else { return }
            let reached = CGPoint(x: place.left - inset.left, y: min(wanted, most))
            if scroll.contentOffset != reached { scroll.contentOffset = reached }
        }

        private func note() {
            guard let scroll, scroll.window != nil, scroll.contentSize.height > 0 else { return }
            if scroll.isTracking { resumes = false }
            guard !resumes else { return resume() }
            let inset = scroll.adjustedContentInset
            place.above = max(scroll.contentOffset.y + inset.top, 0) / scroll.contentSize.height
            place.left = max(scroll.contentOffset.x + inset.left, 0)
        }
    }
}

extension View {
    /// For what is in a scroll view: keeps how far down it is in `place`.
    func keepsPlace(_ place: ScrollPlace) -> some View {
        background { PlaceKeeper(place: place).accessibilityHidden(true) }
    }
}
