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

    /// `nil` for what cannot be drawn.
    @MainActor private static let kept = Kept<Drawing, Picture?>(bytes: 64 * 1024 * 1024)

    /// The picture, if it was drawn before.
    @MainActor var picture: Picture? { Self.kept[self] ?? nil }

    /// The picture, drawn away from the main thread unless that was done
    /// before; `nil` when it cannot be.
    @MainActor func draw() async -> Picture? {
        if let known = Self.kept[self] { return known }
        let picture = await Task.detached(priority: .userInitiated) { render() }.value
        Self.kept.keep(
            picture, for: self, bytes: source.utf8.count + (picture?.image.bytes ?? 0))
        return picture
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
