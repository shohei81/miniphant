import Foundation
import ImageIO
import Observation
import UIKit
import UniformTypeIdentifiers

/// A photo or a file that goes along with a message.
@MainActor
@Observable
final class Attachment: Identifiable {
    enum State: Equatable {
        case sending
        /// It is on the machine, at this path.
        case sent(String)
        case failed
    }

    nonisolated let id = UUID()
    let name: String
    /// In bytes.
    let size: UInt64
    /// Small, for its tile.
    let picture: UIImage?
    fileprivate(set) var state = State.sending
    /// Kept until it arrived, for another try.
    @ObservationIgnored fileprivate var data: Data?
    @ObservationIgnored fileprivate var upload: Task<Void, Never>?

    init(name: String, data: Data, picture: UIImage?) {
        self.name = name
        size = UInt64(data.count)
        self.data = data
        self.picture = picture
    }
}

/// What the user is writing to a session. It outlives the session's screen,
/// so going back to the list loses nothing.
@MainActor
@Observable
final class Draft {
    /// Puts a file on the machine and returns its path there.
    typealias Upload = @MainActor (_ name: String, _ data: Data) async throws -> String

    var text = ""
    private(set) var attachments: [Attachment] = []

    /// Whether there is anything to send, and all of it is on the machine.
    var isReady: Bool {
        let written = !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        return (written || !attachments.isEmpty) && paths.count == attachments.count
    }

    var paths: [String] {
        attachments.compactMap { if case .sent(let path) = $0.state { path } else { nil } }
    }

    var message: String { Self.message(text, paths: paths) }

    /// The files' paths, one a line, then the text: agents read a file they
    /// are given the path of.
    static func message(_ text: String, paths: [String]) -> String {
        (paths + [text.trimmingCharacters(in: .whitespacesAndNewlines)])
            .filter { !$0.isEmpty }.joined(separator: "\n")
    }

    func attach(_ file: PickedFile, to machine: UUID, upload: @escaping Upload) {
        let attachment = Attachment(name: file.name, data: file.data, picture: file.picture)
        attachments.append(attachment)
        send(attachment, to: machine, upload: upload)
    }

    /// Sends the file's bytes to the machine, again after a failure.
    func send(_ attachment: Attachment, to machine: UUID, upload: @escaping Upload) {
        guard let data = attachment.data else { return }
        attachment.state = .sending
        attachment.upload = Task {
            do {
                let path = try await upload(attachment.name, data)
                // Taken out meanwhile, nobody will ask for it.
                guard attachments.contains(where: { $0 === attachment }) else { return }
                SentFiles.shared.keep(
                    data, picture: attachment.picture,
                    for: SentFiles.Key(machine: machine, path: path, size: attachment.size))
                attachment.state = .sent(path)
                attachment.data = nil
            } catch {
                attachment.state = .failed
            }
        }
    }

    func remove(_ attachment: Attachment) {
        attachment.upload?.cancel()
        attachments.removeAll { $0 === attachment }
    }

    /// What was sent leaves the field; what was added meanwhile stays.
    func clear(sent: [Attachment], text: String) {
        attachments.removeAll { attachment in sent.contains { $0 === attachment } }
        if self.text == text { self.text = "" }
    }
}

/// A photo or a file as chosen, read and ready to go.
struct PickedFile: Sendable {
    let name: String
    let data: Data
    /// Small, for its tile.
    let picture: UIImage?

    enum Failure: Error {
        case unreadable, tooLarge
    }

    /// The largest file the hub takes (`MAX_TRANSFER_BYTES`).
    static let largest = 32 * 1024 * 1024

    /// The longest side a photo is sent with: agents scale larger ones down.
    private static let longestSide = 2048

    /// Reads a document the user chose outside the app.
    static func file(at url: URL) throws(Failure) -> PickedFile {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        // Asked first, so a huge file is refused without being read.
        if let size = try? url.resourceValues(forKeys: [.fileSizeKey]).fileSize, size > largest {
            throw .tooLarge
        }
        guard let data = try? Data(contentsOf: url) else { throw .unreadable }
        guard data.count <= largest else { throw .tooLarge }
        let isPicture = UTType(filenameExtension: url.pathExtension)?.conforms(to: .image) == true
        return PickedFile(
            name: url.lastPathComponent, data: data,
            picture: isPicture ? tile(data) : nil)
    }

    /// A photo in a format every agent reads: the camera's HEIC becomes a
    /// JPEG, upright and no larger than agents look at. A small PNG, such as
    /// a screenshot, stays as sharp as it is.
    static func photo(_ data: Data, name: String) throws(Failure) -> PickedFile {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil),
            let image = scaled(data, to: longestSide)
        else { throw .unreadable }
        let picture = tile(data)
        let type = CGImageSourceGetType(source) as String?
        if type == UTType.png.identifier, data.count <= 4 * 1024 * 1024 {
            return PickedFile(name: name + ".png", data: data, picture: picture)
        }
        guard let jpeg = UIImage(cgImage: image).jpegData(compressionQuality: 0.85) else {
            throw .unreadable
        }
        return PickedFile(name: name + ".jpg", data: jpeg, picture: picture)
    }

    private static func tile(_ data: Data) -> UIImage? {
        scaled(data, to: SentFiles.tileSide).map { UIImage(cgImage: $0) }
    }

    /// The picture upright, its longest side at most `side` pixels.
    static func scaled(_ data: Data, to side: Int) -> CGImage? {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil) else { return nil }
        return CGImageSourceCreateThumbnailAtIndex(
            source, 0,
            [
                kCGImageSourceCreateThumbnailFromImageAlways: true,
                kCGImageSourceCreateThumbnailWithTransform: true,
                kCGImageSourceThumbnailMaxPixelSize: side,
            ] as CFDictionary)
    }
}
