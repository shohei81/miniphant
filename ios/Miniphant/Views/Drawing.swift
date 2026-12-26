import MphantFFI
import UIKit

/// A formula or an SVG to be drawn by the client core, which is remembered
/// once it is.
struct Drawing: Hashable, Sendable {
    private enum Kind: Hashable {
        case math(display: Bool, size: CGFloat)
        case svg
    }

    struct Picture: Sendable {
        let image: UIImage
        /// From the top edge down to the line the text around it sits on.
        let baseline: CGFloat
    }

    private let source: String
    private let kind: Kind
    private let ground: Ground
    private let scale: CGFloat

    static func math(_ latex: String, display: Bool, size: CGFloat, ground: Ground, scale: CGFloat)
        -> Drawing
    {
        Drawing(source: latex, kind: .math(display: display, size: size), ground: ground, scale: scale)
    }

    static func svg(_ source: String, ground: Ground, scale: CGFloat) -> Drawing {
        Drawing(source: source, kind: .svg, ground: ground, scale: scale)
    }

    /// The widest an SVG is drawn: a phone's column of text.
    private static let widest: Float = 360

    private final class Entry: Sendable {
        /// `nil` for what cannot be drawn.
        let picture: Picture?
        init(_ picture: Picture?) { self.picture = picture }
    }

    private final class Key: NSObject {
        let drawing: Drawing
        init(_ drawing: Drawing) { self.drawing = drawing }
        override var hash: Int { drawing.hashValue }
        override func isEqual(_ other: Any?) -> Bool { (other as? Key)?.drawing == drawing }
    }

    @MainActor private static let cache: NSCache<Key, Entry> = {
        let cache = NSCache<Key, Entry>()
        cache.countLimit = 400
        return cache
    }()

    /// The picture, if it was drawn before.
    @MainActor var picture: Picture? { Self.cache.object(forKey: Key(self))?.picture }

    /// Draws it away from the main thread unless that was done before; says
    /// whether there is a picture now that was not.
    @MainActor func draw() async -> Bool {
        let key = Key(self)
        guard Self.cache.object(forKey: key) == nil else { return false }
        let picture = await Task.detached(priority: .userInitiated) { render() }.value
        Self.cache.setObject(Entry(picture), forKey: key)
        return picture != nil
    }

    private func render() -> Picture? {
        let palette = Theme.drawing(on: ground)
        let drawn =
            switch kind {
            case .math(let display, let size):
                renderMath(
                    latex: source, display: display, size: Float(size), color: palette.fg,
                    scale: Float(scale))
            case .svg:
                renderSvg(
                    source: source, maxWidth: Self.widest, scale: Float(scale), palette: palette)
            }
        guard let drawn, let image = UIImage(data: drawn.png, scale: scale) else { return nil }
        return Picture(image: image, baseline: CGFloat(drawn.baseline))
    }
}
