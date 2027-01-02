import CoreGraphics
import Foundation
import ImageIO
import UniformTypeIdentifiers

/// The picture of a page for an agent: as large as is of use to it.
public enum PagePicture {
    public struct File: Sendable {
        public let data: Data
        public let name: String
    }

    /// The longest side, in pixels: agents make larger ones smaller themselves.
    static let side = 2000
    /// A PNG of more bytes than this is made a JPEG.
    static let most = 1_500_000

    public static func file(of image: CGImage) -> File? {
        guard let image = fitted(image) else { return nil }
        let png = data(of: image, as: .png)
        if let png, png.count <= most { return File(data: png, name: "page.png") }
        return data(of: image, as: .jpeg, quality: 0.85).map { File(data: $0, name: "page.jpg") }
    }

    private static func data(of image: CGImage, as type: UTType, quality: Double = 1) -> Data? {
        let data = NSMutableData()
        guard
            let file = CGImageDestinationCreateWithData(
                data, type.identifier as CFString, 1, nil)
        else { return nil }
        let options = [kCGImageDestinationLossyCompressionQuality: quality]
        CGImageDestinationAddImage(file, image, options as CFDictionary)
        return CGImageDestinationFinalize(file) ? data as Data : nil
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
