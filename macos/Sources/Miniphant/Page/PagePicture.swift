import AppKit
import CoreGraphics

/// The picture of a page for an agent: as large as is of use to it.
enum PagePicture {
    /// The longest side, in pixels: agents make larger ones smaller themselves.
    static let side = 2000
    /// A PNG of more bytes than this is made a JPEG.
    static let most = 1_500_000

    static func file(of image: CGImage) -> ComposerDrop? {
        guard let image = fitted(image) else { return nil }
        let picture = NSBitmapImageRep(cgImage: image)
        let png = picture.representation(using: .png, properties: [:])
        if let png, png.count <= most { return .data(png, name: "page.png") }
        let jpeg = picture.representation(using: .jpeg, properties: [.compressionFactor: 0.85])
        return jpeg.map { .data($0, name: "page.jpg") }
    }

    static func fitted(_ image: CGImage) -> CGImage? {
        let longest = max(image.width, image.height)
        guard longest > side else { return image }
        let share = Double(side) / Double(longest)
        let (width, height) = (
            Int((Double(image.width) * share).rounded()),
            Int((Double(image.height) * share).rounded())
        )
        guard
            let context = CGContext(
                data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
                space: CGColorSpace(name: CGColorSpace.sRGB)!,
                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
        else { return nil }
        context.interpolationQuality = .high
        context.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
        return context.makeImage()
    }
}
