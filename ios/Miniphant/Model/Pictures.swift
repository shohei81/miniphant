import Foundation
import UIKit

/// What was made or fetched last, by what it was made of, as much of it as
/// there is room for.
@MainActor
final class Kept<Key: Hashable, Value> {
    private final class Name: NSObject {
        let key: Key
        init(_ key: Key) { self.key = key }
        override var hash: Int { key.hashValue }
        override func isEqual(_ other: Any?) -> Bool { (other as? Name)?.key == key }
    }

    private final class Entry {
        let value: Value
        init(_ value: Value) { self.value = value }
    }

    /// The system empties it when memory runs low.
    typealias Cache = NSCache<NSObject, AnyObject>

    private let cache: Cache

    init(bytes: Int, in cache: Cache = Cache()) {
        self.cache = cache
        cache.totalCostLimit = bytes
    }

    subscript(key: Key) -> Value? { (cache.object(forKey: Name(key)) as? Entry)?.value }

    func keep(_ value: Value, for key: Key, bytes: Int) {
        cache.setObject(Entry(value), forKey: Name(key), cost: bytes)
    }

    func removeAll() { cache.removeAllObjects() }
}

extension UIImage {
    /// What it takes in memory once it is decoded.
    var bytes: Int { cgImage.map { $0.bytesPerRow * $0.height } ?? 0 }
}

/// A picture a text names: a file on the machine, one on the web, or one in
/// the text itself.
enum NamedPicture: Sendable {
    /// Decoded, and no larger than a screen shows.
    case image(UIImage)
    /// To be drawn in the colours around it.
    case svg(String)

    /// The most one from the web may weigh, as much as a machine gives.
    static let largest = 32 * 1024 * 1024

    /// What `data` shows; `nil` when that is no picture.
    static func of(_ data: Data) async -> NamedPicture? {
        if let image = await image(data, side: 1600) { return .image(image) }
        guard let text = String(data: data, encoding: .utf8), text.contains("<svg") else {
            return nil
        }
        return .svg(text)
    }

    /// The image in `data` decoded, away from the main thread, its longest side
    /// at most `side` pixels.
    static func image(_ data: Data, side: Int) async -> UIImage? {
        PickedFile.scaled(data, to: side).map { UIImage(cgImage: $0) }
    }

    var bytes: Int {
        switch self {
        case .image(let image): image.bytes
        case .svg(let text): text.utf8.count
        }
    }

    /// Where on the web `source` is, if it is there.
    static func web(_ source: String) -> URL? {
        guard let url = URL(string: source), ["https", "http"].contains(url.scheme?.lowercased())
        else { return nil }
        return url
    }

    /// The bytes of a `data:` address: in Base64, or as text with some of its
    /// characters percent-encoded.
    static func inline(_ source: String) -> Data? {
        guard let comma = source.firstIndex(of: ",") else { return nil }
        let written = String(source[source.index(after: comma)...])
        return source[..<comma].lowercased().hasSuffix(";base64")
            ? Data(base64Encoded: written, options: .ignoreUnknownCharacters)
            : written.removingPercentEncoding.map { Data($0.utf8) }
    }

    /// The bytes at `url`, unless there are more than `most`.
    static func fetch(_ url: URL, most: Int = largest) async throws -> Data {
        let (bytes, response) = try await URLSession.shared.bytes(from: url)
        // Whatever ends this early ends the download, too.
        defer { bytes.task.cancel() }
        guard response.expectedContentLength <= Int64(most) else {
            throw URLError(.dataLengthExceedsMaximum)
        }
        var data = Data()
        for try await byte in bytes {
            guard data.count < most else { throw URLError(.dataLengthExceedsMaximum) }
            data.append(byte)
        }
        return data
    }
}
