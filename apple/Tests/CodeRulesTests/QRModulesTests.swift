import CoreImage
import Testing

@testable import CodeRules

/// Draws the modules as the pairing sheet does: dark on light, with four
/// modules of quiet zone, `scale` pixels to a module.
private func render(_ modules: [[Bool]], scale: Int = 4) -> CIImage {
    let quiet = 4
    let side = (modules.count + 2 * quiet) * scale
    var pixels = [UInt8](repeating: 255, count: side * side)
    for (y, row) in modules.enumerated() {
        for (x, dark) in row.enumerated() where dark {
            for dy in 0..<scale {
                let start = ((y + quiet) * scale + dy) * side + (x + quiet) * scale
                pixels.replaceSubrange(start..<start + scale, with: repeatElement(0, count: scale))
            }
        }
    }
    let image = CGImage(
        width: side, height: side, bitsPerComponent: 8, bitsPerPixel: 8, bytesPerRow: side,
        space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGBitmapInfo(rawValue: 0),
        provider: CGDataProvider(data: Data(pixels) as CFData)!, decode: nil,
        shouldInterpolate: false, intent: .defaultIntent)!
    return CIImage(cgImage: image)
}

private func decoded(_ image: CIImage) -> [String] {
    let detector = CIDetector(
        ofType: CIDetectorTypeQRCode, context: nil,
        options: [CIDetectorAccuracy: CIDetectorAccuracyHigh])!
    return detector.features(in: image).compactMap { ($0 as? CIQRCodeFeature)?.messageString }
}

private let fingerprint = String(repeating: "0123456789abcdef", count: 4)
private let secret = String(repeating: "fedcba9876543210", count: 4)

@Test(arguments: [
    "mphant://100.64.0.7:4747/mph1.\(fingerprint).\(secret)",
    "mphant://192.168.1.20:4747/mph1.\(fingerprint).\(secret)?relay=relay.example:8443",
    "mphant:///mph1.\(fingerprint).\(secret)?relay=relay.example",
])
func theCodeReadsBackAsTheExactPairingLink(link: String) {
    let modules = qrModules(of: link)
    #expect(!modules.isEmpty)
    // Square, with the finder pattern's dark corner where a scanner looks for it.
    #expect(modules.allSatisfy { $0.count == modules.count })
    #expect(modules[0][0] && modules[0].last! && modules.last![0])
    #expect(decoded(render(modules)) == [link])
}

@Test func textTooLongForACodeHasNoModules() {
    #expect(qrModules(of: String(repeating: "x", count: 4000)).isEmpty)
}
