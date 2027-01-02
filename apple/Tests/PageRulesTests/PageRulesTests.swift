import CoreGraphics
import Foundation
import Testing

@testable import PageRules

private let led = "http://localhost:5173"
private let known: Set = [led, "http://localhost:3000"]

private func way(
    _ address: String, isWhole: Bool = true, method: String = "GET", isBack: Bool = false
) -> PageWay {
    PageWay.to(
        URL(string: address)!, isWhole: isWhole, method: method, isBack: isBack, led: led,
        known: known)
}

@Test func aPageStaysWhereItWasLed() {
    #expect(way("http://localhost:5173/about?x=1#y") == .here)
    #expect(way("blob:http://localhost:5173/7f") == .here)
    for other in [
        "http://localhost:3000/", "https://localhost:5173/", "http://127.0.0.1:5173/",
        "https://example.com/", "http://localhost:5173@example.com/",
        "http://localhost.example.com:5173/",
    ] { #expect(way(other) == .asked, "\(other)") }
}

@Test func itGoesBackToWhereItWasAndNowhereElse() {
    #expect(way("http://localhost:3000/", isBack: true) == .here)
    #expect(way("http://localhost:4000/", isBack: true) == .asked)
}

@Test func aFormIsSentToTheMachineAlone() {
    #expect(way("http://localhost:3000/login", method: "POST") == .here)
    #expect(way("https://example.com/login", method: "POST") == .asked)
}

@Test func aFrameHasTheWebInItAndNoOtherApp() {
    #expect(way("https://example.com/map", isWhole: false) == .here)
    for other in ["mphant://pair/x", "tel:110", "file:///etc/hosts", "itms-apps://x"] {
        #expect(way(other, isWhole: false) == .nowhere, "\(other)")
        #expect(way(other) == .asked, "\(other)")
    }
}

@Test func thePictureOfAPageIsAsLargeAsAnAgentCanUse() throws {
    func image(_ width: Int, _ height: Int, noise: Bool = false) throws -> CGImage {
        let context = try #require(
            CGContext(
                data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
                space: CGColorSpaceCreateDeviceRGB(),
                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        if noise, let data = context.data {
            arc4random_buf(data, context.bytesPerRow * height)
        }
        return try #require(context.makeImage())
    }
    let wide = try #require(PagePicture.fitted(try image(3000, 1500)))
    #expect(wide.width == 2000 && wide.height == 1000)
    #expect(PagePicture.fitted(try image(780, 1600))?.height == 1600)
    #expect(PagePicture.file(of: try image(780, 1600))?.name == "page.png")
    #expect(PagePicture.file(of: try image(1200, 1200, noise: true))?.name == "page.jpg")
}
