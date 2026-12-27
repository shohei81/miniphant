import AppKit
import HubSession
import MphantFFI
import Network
import SwiftUI
import Testing

@testable import Miniphant

/// A picture of one colour, as a file.
func picture(width: Int, height: Int, _ color: NSColor = .red) throws -> Data {
    let bitmap = try #require(
        NSBitmapImageRep(
            bitmapDataPlanes: nil, pixelsWide: width, pixelsHigh: height, bitsPerSample: 8,
            samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB,
            bytesPerRow: 0, bitsPerPixel: 0))
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)
    color.setFill()
    NSRect(x: 0, y: 0, width: width, height: height).fill()
    NSGraphicsContext.restoreGraphicsState()
    return try #require(bitmap.representation(using: .png, properties: [:]))
}

@MainActor
@Test func theTileOfAFileShowsNoOtherFilesPicture() async throws {
    let machine = HubSession(
        id: UUID(), customName: nil, login: nil, device: Device(noHandle: .init()),
        delegate: MacSession())
    func file(_ path: String, _ width: Int, _ color: NSColor) async throws -> TileFile {
        let data = try picture(width: width, height: 56, color)
        await Pictures.keep(data, machine: machine.id.uuidString, path: path)
        return TileFile(name: path, path: path, picture: true, size: UInt64(data.count))
    }
    let red = try await file("a.png", 56, .red)
    let blue = try await file("b.png", 56, .blue)
    // Written over the first since, on the machine.
    let green = try await file("a.png", 90, .green)
    func tiles(_ files: [TileFile]) -> some View {
        FileTiles(
            files: files, onOpen: { _ in }
        )
        .frame(width: 300, height: 56)
        .environment(\.pictures, Pictures(machine: machine, session: "1"))
        .environment(\.theme, .light)
    }
    let host = NSHostingView(rootView: tiles([]))
    let window = NSWindow(
        contentRect: NSRect(x: 0, y: 0, width: 300, height: 56), styleMask: .borderless,
        backing: .buffered, defer: true)
    window.contentView = host
    func first() async throws -> NSColor {
        try await Task.sleep(for: .milliseconds(50))
        host.layoutSubtreeIfNeeded()
        let bitmap = try #require(host.bitmapImageRepForCachingDisplay(in: host.bounds))
        host.cacheDisplay(in: host.bounds, to: bitmap)
        let share = bitmap.pixelsWide / 300
        return try #require(bitmap.colorAt(x: 28 * share, y: 28 * share))
    }
    // Nothing is drawn before it was laid out in a window.
    _ = try await first()
    // The first is taken out of the message, and another one put in.
    let parts = [\NSColor.redComponent, \.greenComponent, \.blueComponent]
    for (files, shown) in [
        ([red, blue], \NSColor.redComponent), ([blue], \.blueComponent),
        ([green, blue], \.greenComponent), ([red], \.redComponent),
    ] {
        host.rootView = tiles(files)
        let color = try #require(try await first().usingColorSpace(.sRGB))
        // Each display draws a shade of its own.
        for part in parts where part != shown {
            #expect(color[keyPath: shown] - color[keyPath: part] > 0.3, "\(color)")
        }
    }
}

/// Sends this many bytes to whoever asks, and says so before or does not.
private func serve(_ count: Int, says: Bool) async throws -> (NWListener, URL) {
    let listener = try NWListener(using: .tcp, on: .any)
    listener.newConnectionHandler = { connection in
        connection.start(queue: .global())
        connection.receive(minimumIncompleteLength: 1, maximumLength: 4096) { _, _, _, _ in
            let length = says ? "Content-Length: \(count)\r\n" : ""
            let head = "HTTP/1.1 200 OK\r\n\(length)Connection: close\r\n\r\n"
            connection.send(
                content: Data(head.utf8) + Data(count: count), contentContext: .finalMessage,
                completion: .contentProcessed { _ in })
        }
    }
    let port = try await withCheckedThrowingContinuation { ready in
        listener.stateUpdateHandler = { state in
            switch state {
            case .ready: ready.resume(returning: listener.port!)
            case .failed(let error): ready.resume(throwing: error)
            default: return
            }
            listener.stateUpdateHandler = nil
        }
        listener.start(queue: .global())
    }
    return (listener, try #require(URL(string: "http://127.0.0.1:\(port)/a.png")))
}

@Test(arguments: [true, false])
func aPictureFromTheNetworkHasALargestSize(says: Bool) async throws {
    let (listener, url) = try await serve(5000, says: says)
    defer { listener.cancel() }
    #expect(await MarkdownImages.fetch(url, most: 5000)?.count == 5000)
    #expect(await MarkdownImages.fetch(url, most: 4999) == nil)
}
