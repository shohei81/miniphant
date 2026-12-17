import CoreImage

/// The modules of a QR code that holds `text`: rows of them, true where one
/// is dark, without the quiet zone a scanner wants around them. Empty if the
/// text does not fit in a code.
///
/// The platform draws the code one pixel per module, with a margin of its
/// own that is cut off here.
public func qrModules(of text: String) -> [[Bool]] {
    guard let filter = CIFilter(name: "CIQRCodeGenerator") else { return [] }
    filter.setValue(Data(text.utf8), forKey: "inputMessage")
    filter.setValue("M", forKey: "inputCorrectionLevel")
    guard let image = filter.outputImage else { return [] }
    let (width, height) = (Int(image.extent.width), Int(image.extent.height))
    // Drawn on the CPU, so the modules do not depend on a GPU, which a CI
    // virtual machine lacks. Light to start with, so a drawing that does not
    // happen reads as no code rather than as an all-dark one.
    var pixels = [UInt8](repeating: 255, count: width * height)
    CIContext(options: [.useSoftwareRenderer: true]).render(
        image, toBitmap: &pixels, rowBytes: width, bounds: image.extent, format: .L8,
        colorSpace: CGColorSpaceCreateDeviceGray())
    let rows = (0..<height).map { y in (0..<width).map { x in pixels[y * width + x] < 128 } }
    let used = rows.indices.filter { rows[$0].contains(true) }
    guard let top = used.first, let bottom = used.last,
        let left = rows.compactMap({ $0.firstIndex(of: true) }).min(),
        let right = rows.compactMap({ $0.lastIndex(of: true) }).max()
    else { return [] }
    return rows[top...bottom].map { Array($0[left...right]) }
}
