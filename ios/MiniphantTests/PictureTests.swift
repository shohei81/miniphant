import Foundation
import HubSession
import MphantFFI
import Testing
import UIKit

@testable import Miniphant

private func image(_ width: CGFloat, _ height: CGFloat) -> UIImage {
    let format = UIGraphicsImageRendererFormat()
    format.scale = 1
    return UIGraphicsImageRenderer(size: CGSize(width: width, height: height), format: format)
        .image { $0.fill(CGRect(x: 0, y: 0, width: 9, height: 9)) }
}

/// Drops the oldest beyond its limit, and nothing else: the system empties one
/// of its own whenever memory runs low.
private final class SteadyCache: NSCache<NSObject, AnyObject>, @unchecked Sendable {
    private var kept: [(key: NSObject, object: AnyObject, cost: Int)] = []

    override func object(forKey key: NSObject) -> AnyObject? {
        kept.first { $0.key == key }?.object
    }

    override func setObject(_ object: AnyObject, forKey key: NSObject, cost: Int) {
        kept.removeAll { $0.key == key }
        kept.append((key, object, cost))
        while kept.reduce(0, { $0 + $1.cost }) > totalCostLimit { kept.removeFirst() }
    }
}

@MainActor
struct KeptPicturesTests {
    @Test(arguments: [true, false])
    func tilesOfPicturesTakeOnlySoMuchMemory(steady: Bool) {
        let files = SentFiles(
            in: URL.temporaryDirectory.appending(path: UUID().uuidString),
            tiles: steady ? SteadyCache() : NSCache())
        let machine = UUID()
        let tile = image(480, 480)
        let keys = (0..<200).map { SentFiles.Key(machine: machine, path: "/u/\($0).png", size: 9) }
        for key in keys { files.keep(Data(), picture: tile, for: key) }
        let kept = keys.count { files.picture($0) != nil }
        #expect(kept * tile.bytes <= 32 * 1024 * 1024)
        if steady { #expect(files.picture(keys[199]) != nil) }
    }

    @Test func aPictureIsKeptForTheMessageThatNamesIt() throws {
        let machine = HubSession(
            id: UUID(), customName: nil, login: nil, device: try Device(key: generateDeviceKey()),
            delegate: PhoneSession(devices: .alone))
        var files = SessionFiles(
            machine: machine, session: "1", message: 10,
            pictures: Kept(bytes: 100, in: SteadyCache()))
        files.keep(.svg("<svg/>"), for: "chart.svg")
        #expect(files.known("chart.svg") != nil)
        #expect(files.known("other.svg") == nil)
        // The agent may have drawn it anew since.
        files.message = 20
        #expect(files.known("chart.svg") == nil)
        files.message = nil
        files.keep(.svg("<svg/>"), for: "chart.svg")
        #expect(files.known("chart.svg") == nil)
    }

    @Test func aTextNamesFilesFromWhereItIs() throws {
        let machine = HubSession(
            id: UUID(), customName: nil, login: nil, device: try Device(key: generateDeviceKey()),
            delegate: PhoneSession(devices: .alone))
        var files = SessionFiles(machine: machine, session: "1")
        #expect(files.path(of: "out/my%20chart.png") == "out/my chart.png")
        #expect(files.path(of: "file:///u/a.png") == "/u/a.png")
        files.folder = "docs"
        #expect(files.path(of: "chart.png") == "docs/chart.png")
        #expect(files.path(of: "/u/a.png") == "/u/a.png")
    }
}

struct NamedPictureTests {
    private let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"8\" height=\"8\"/>"

    @Test func imagesAreMadeAsLargeAsAScreenShowsAndSvgIsLeftToBeDrawn() async throws {
        let png = try #require(image(3200, 1600).pngData())
        guard case .image(let shown) = await NamedPicture.of(png) else {
            Issue.record("no image")
            return
        }
        #expect(shown.size == CGSize(width: 1600, height: 800))
        #expect(shown.bytes >= 1600 * 800)
        guard case .svg(svg) = await NamedPicture.of(Data(svg.utf8)) else {
            Issue.record("no SVG")
            return
        }
        #expect(await NamedPicture.of(Data("Not found".utf8)) == nil)
    }

    @Test func aPictureInTheTextIsBase64OrWritten() {
        let written = Data(svg.utf8)
        #expect(
            NamedPicture.inline("data:image/svg+xml;base64,\(written.base64EncodedString())")
                == written)
        let encoded = svg.addingPercentEncoding(withAllowedCharacters: .alphanumerics)!
        #expect(NamedPicture.inline("data:image/svg+xml,\(encoded)") == written)
        #expect(NamedPicture.inline("data:") == nil)
    }

    @Test func nothingLargerThanAllowedIsFetched() async throws {
        URLProtocol.registerClass(EndlessPicture.self)
        defer { URLProtocol.unregisterClass(EndlessPicture.self) }
        let small = try await NamedPicture.fetch(
            #require(URL(string: "endless://a/1000")), most: 1000)
        #expect(small.count == 1000)
        // One that says how large it is, and one that does not.
        for address in ["endless://a/1001", "endless://a/"] {
            await #expect(throws: URLError.self) {
                try await NamedPicture.fetch(#require(URL(string: address)), most: 1000)
            }
        }
    }
}

/// Answers with as many bytes as the path says, else without an end.
private final class EndlessPicture: URLProtocol, @unchecked Sendable {
    private let stopped = Guarded(false)

    override class func canInit(with request: URLRequest) -> Bool {
        request.url?.scheme == "endless"
    }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }

    override func startLoading() {
        let length = Int(request.url!.lastPathComponent)
        client?.urlProtocol(
            self,
            didReceive: URLResponse(
                url: request.url!, mimeType: nil, expectedContentLength: length ?? -1,
                textEncodingName: nil), cacheStoragePolicy: .notAllowed)
        if let length {
            client?.urlProtocol(self, didLoad: Data(count: length))
            client?.urlProtocolDidFinishLoading(self)
            return
        }
        Thread.detachNewThread { [self] in
            while !stopped.withLock({ $0 }) {
                client?.urlProtocol(self, didLoad: Data(count: 100))
                Thread.sleep(forTimeInterval: 0.001)
            }
        }
    }

    override func stopLoading() { stopped.withLock { $0 = true } }
}
