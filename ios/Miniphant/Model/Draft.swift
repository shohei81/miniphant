import Foundation
import HubSession
import ImageIO
import MphantFFI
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
    /// Where it is on the machine, once it is there.
    var path: String? { if case .sent(let path) = state { path } else { nil } }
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

/// What the user is writing to a session, and what of it is on its way. It
/// outlives the session's screen, so going back to the list loses nothing, and
/// as a `KeptDraft` the end of the app.
@MainActor
@Observable
final class Draft {
    /// Puts a file on the machine and returns its path there.
    typealias Upload = @MainActor (_ name: String, _ data: Data) async throws -> String

    var text = ""
    private(set) var attachments: [Attachment] = []
    /// The messages sent that the conversation does not have yet, in order.
    private(set) var outgoing: [Outgoing] = []
    /// Why messages came back, until the user has seen it.
    var problem: String?
    /// What is written was sent, and came back by itself: it is not to be lost
    /// with its session.
    private var cameBack = false

    init() {}

    /// What was kept: what waited is written in the composer again.
    init(_ kept: KeptDraft) {
        text = Self.joined(kept.waiting + [kept.text])
        cameBack = kept.cameBack == true
        if kept.unsure { problem = Unsent.unknown.sentence }
    }

    var kept: KeptDraft {
        let waiting = outgoing.filter { !$0.isAnswered }
        return KeptDraft(
            text: text, waiting: waiting.map(\.message), unsure: waiting.first?.progress == .sent,
            cameBack: cameBack || !waiting.isEmpty ? true : nil)
    }

    /// It can go to another session once its own has ended.
    var isHomeless: Bool {
        cameBack
            && !(text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                && attachments.isEmpty)
    }

    /// Whether there is anything to send, and all of it is on the machine.
    var isReady: Bool {
        let written = !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        return (written || !attachments.isEmpty) && paths.count == attachments.count
    }

    var paths: [String] { attachments.compactMap(\.path) }

    var message: String { Self.message(text, paths: paths) }

    /// The files' paths, one a line, then the text: agents read a file they
    /// are given the path of.
    static func message(_ text: String, paths: [String]) -> String {
        (paths + [text.trimmingCharacters(in: .whitespacesAndNewlines)])
            .filter { !$0.isEmpty }.joined(separator: "\n")
    }

    private static func joined(_ texts: [String]) -> String {
        texts.filter { !$0.isEmpty }.joined(separator: "\n\n")
    }

    /// Writes a command into the composer, unless something is written there.
    func begin(with command: String) -> Bool {
        guard text.isEmpty, attachments.isEmpty else { return false }
        text = command
        return true
    }

    /// Everything in the composer went on its way, as the prompt `key`.
    func sent(as key: UInt64) {
        outgoing.append(Outgoing(id: key, text: text, files: attachments))
        text = ""
        attachments = []
        problem = nil
        cameBack = false
    }

    /// What the hub has not answered yet; `last` is the user's last message
    /// in the conversation.
    func hear(_ prompts: [WaitingPrompt], after last: UInt64) {
        for index in outgoing.indices { outgoing[index].hear(prompts, after: last) }
    }

    /// These are not sent any more: they are in the composer again, above
    /// what was written since.
    func putBack(_ keys: Set<UInt64>, why: Unsent? = nil) {
        let back = outgoing.filter { keys.contains($0.id) }
        outgoing.removeAll { keys.contains($0.id) }
        text = Self.joined(back.map(\.text) + [text])
        attachments = back.flatMap(\.files) + attachments
        if let why { (problem, cameBack) = (why.sentence, true) }
    }

    /// Puts what was written to a session on the machine `old` above what is
    /// written here. Its files are there: another machine gets them, too.
    func takeOver(_ other: Draft, from old: UUID, to machine: UUID, upload: @escaping Upload) {
        text = Self.joined([other.text, text])
        guard old != machine else {
            attachments = other.attachments + attachments
            return
        }
        for file in other.attachments {
            let kept = file.path.flatMap {
                SentFiles.shared.data(SentFiles.Key(machine: old, path: $0, size: file.size))
            }
            if let data = file.data ?? kept {
                attach(
                    PickedFile(name: file.name, data: data, picture: file.picture), to: machine,
                    upload: upload)
            } else {
                problem = String(localized: "Choose \(file.name) again. It could not be read.")
            }
        }
    }

    /// Forgets the messages that were answered once the conversation has all
    /// that went out.
    func settle(in messages: [ChatMessage], working: Bool) {
        guard outgoing.contains(where: \.isAnswered) else { return }
        let missing = Outgoing.missing(outgoing, in: messages, working: working)
        if !missing.contains(where: \.wentOut) {
            outgoing = missing
        }
    }

    func attach(_ file: PickedFile, to machine: UUID, upload: @escaping Upload) {
        let attachment = Attachment(name: file.name, data: file.data, picture: file.picture)
        attachments.append(attachment)
        send(attachment, to: machine, upload: upload)
    }

    /// Attaches what was chosen, or says what to do when that cannot be.
    func take(
        _ result: Result<PickedFile, PickedFile.Failure>, named name: String,
        to machine: HubSession
    ) -> String? {
        switch result {
        case .success(let file): attach(file, to: machine.id, upload: machine.upload)
        case .failure(.unreadable):
            return String(localized: "Choose \(name) again. It could not be read.")
        case .failure(.tooLarge):
            return String(localized: "Choose a file of up to 32 MB. \(name) is larger.")
        }
        return nil
    }

    /// The same for what was dragged in, in its order.
    func take(_ files: [DroppedFile], to machine: HubSession) async -> String? {
        var problem: String?
        for file in files {
            let name = file.name ?? String(localized: "Photo") + " \(attachments.count + 1)"
            problem = take(await file.read(name), named: name, to: machine) ?? problem
        }
        return problem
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

    /// Under another name, with the ending it has.
    func named(_ name: String) -> PickedFile {
        let ending = (self.name as NSString).pathExtension
        let hasIt = ending.isEmpty || (name as NSString).pathExtension.lowercased() == ending.lowercased()
        return PickedFile(name: hasIt ? name : "\(name).\(ending)", data: data, picture: picture)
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
