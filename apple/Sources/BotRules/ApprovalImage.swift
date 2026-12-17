import CoreGraphics
import Foundation
import ImageIO

/// The picture on an approval, drawn from the JPEG the hub sent: `nil` when
/// it cannot be read as an image, and the card then shows no picture.
public func approvalImage(jpeg: Data) -> CGImage? {
    guard !jpeg.isEmpty,
        let source = CGImageSourceCreateWithData(jpeg as CFData, nil),
        CGImageSourceGetCount(source) > 0
    else { return nil }
    return CGImageSourceCreateImageAtIndex(
        source, 0, [kCGImageSourceShouldCacheImmediately: true] as CFDictionary)
}
