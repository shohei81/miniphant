import CryptoKit
import Foundation
import HubSession
import MphantFFI
import UIKit

/// The files that go with messages, as this phone has them: those it sent
/// itself, and those it asked a machine for. They are in the cache folder,
/// which the system may empty; then they are asked for again.
@MainActor
final class SentFiles {
    /// One file as it was at the time: with another size it is another.
    struct Key: Hashable {
        let machine: UUID
        let path: String
        let size: UInt64

        fileprivate var place: String {
            let digest = SHA256.hash(data: Data("\(path)\n\(size)".utf8))
            return "\(machine.uuidString)/" + digest.map { String(format: "%02x", $0) }.joined()
                + "/" + (path as NSString).lastPathComponent
        }
    }

    static let shared = SentFiles(
        in: URL.cachesDirectory.appending(path: "files", directoryHint: .isDirectory))

    /// The largest picture that is fetched without a tap.
    static let largestUnasked: UInt64 = 20 * 1024 * 1024
    /// The longest side of a picture on a tile, in pixels.
    nonisolated static let tileSide = 480
    /// How much of it stays from one start to the next, in bytes.
    private nonisolated static let most = 200 * 1024 * 1024

    private let folder: URL
    /// The tiles; one that had to go is made again of its file.
    private let pictures: Kept<Key, UIImage>
    private var fetches: [Key: Task<URL, any Error>] = [:]
    /// Ends with the last fetch asked for: they go one after the other, so
    /// that they do not hold up what the conversation needs.
    private var lastFetch: Task<Void, Never>?

    init(in folder: URL, tiles: Kept<Key, UIImage>.Cache = .init()) {
        self.folder = folder
        pictures = Kept(bytes: 32 * 1024 * 1024, in: tiles)
        Task.detached(priority: .background) { Self.tidy(folder) }
    }

    /// A picture's tile, when it was made before.
    func picture(_ key: Key) -> UIImage? { pictures[key] }

    /// Keeps a file that was just put on a machine.
    func keep(_ data: Data, picture: UIImage?, for key: Key) {
        if let picture { pictures.keep(picture, for: key, bytes: picture.bytes) }
        let url = url(key)
        Task.detached { try? Self.write(data, to: url) }
    }

    /// A file as it is here, if it still is.
    func data(_ key: Key) -> Data? { try? Data(contentsOf: url(key)) }

    /// Makes the tile of a picture, of what is here or else of what
    /// `download` brings.
    func makePicture(_ key: Key, download: @escaping @MainActor () async throws -> Data)
        async throws -> UIImage?
    {
        if let known = pictures[key] { return known }
        let url = try await file(key, download: download)
        let made = await Task.detached { Self.picture(at: url, side: Self.tileSide) }.value
        if let made { pictures.keep(made, for: key, bytes: made.bytes) }
        return made
    }

    /// The file on this phone, fetched when it is not here.
    func file(_ key: Key, download: @escaping @MainActor () async throws -> Data) async throws
        -> URL
    {
        if let running = fetches[key] { return try await running.value }
        let url = url(key)
        if FileManager.default.fileExists(atPath: url.path) { return url }
        let before = lastFetch
        let fetch = Task {
            await before?.value
            let data = try await download()
            try await Task.detached { try Self.write(data, to: url) }.value
            return url
        }
        fetches[key] = fetch
        lastFetch = Task { _ = try? await fetch.value }
        defer { fetches[key] = nil }
        return try await fetch.value
    }

    /// Drops what came from a machine that is removed.
    func forget(_ machine: UUID) {
        pictures.removeAll()
        let folder = folder.appending(path: machine.uuidString)
        Task.detached { try? FileManager.default.removeItem(at: folder) }
    }

    /// The picture in a file, upright, its longest side at most `side`
    /// pixels.
    nonisolated static func picture(at url: URL, side: Int) -> UIImage? {
        guard let data = try? Data(contentsOf: url, options: .mappedIfSafe) else { return nil }
        return PickedFile.scaled(data, to: side).map { UIImage(cgImage: $0) }
    }

    private func url(_ key: Key) -> URL { folder.appending(path: key.place) }

    private nonisolated static func write(_ data: Data, to url: URL) throws {
        try FileManager.default.createDirectory(
            at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        try data.write(to: url, options: [.atomic, .completeFileProtection])
    }

    /// Drops the oldest of what is more than `most`.
    private nonisolated static func tidy(_ folder: URL) {
        let keys: Set<URLResourceKey> = [
            .isRegularFileKey, .fileSizeKey, .contentModificationDateKey,
        ]
        guard
            let all = FileManager.default.enumerator(
                at: folder, includingPropertiesForKeys: Array(keys))
        else { return }
        var files: [(url: URL, size: Int, at: Date)] = []
        for case let url as URL in all {
            guard let values = try? url.resourceValues(forKeys: keys), values.isRegularFile == true
            else { continue }
            files.append(
                (url, values.fileSize ?? 0, values.contentModificationDate ?? .distantPast))
        }
        var kept = 0
        for file in files.sorted(by: { $0.at > $1.at }) {
            kept += file.size
            if kept > most {
                try? FileManager.default.removeItem(at: file.url.deletingLastPathComponent())
            }
        }
    }
}
