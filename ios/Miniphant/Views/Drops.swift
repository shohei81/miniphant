import SwiftUI
import UIKit
import UniformTypeIdentifiers

/// A picture or a file on its way in from another app.
struct DroppedFile {
    /// What that app calls it; a picture may have no name.
    let name: String?
    private let arrived: AsyncStream<Read>

    private typealias Read = Result<PickedFile, PickedFile.Failure>

    /// What goes as a photo does, in a format every agent reads.
    private static let pictures: [UTType] = [.heic, .heif, .jpeg, .png, .tiff, .webP]

    /// The app that has it gives it only if it is asked at once.
    private init(_ provider: NSItemProvider) {
        let types = provider.registeredTypeIdentifiers.compactMap { UTType($0) }
        let picture = types.first { type in Self.pictures.contains { type.conforms(to: $0) } }
        name = provider.suggestedName.map { picture == nil ? $0 : Self.bare($0) }
        let (arrived, continuation) = AsyncStream<Read>.makeStream()
        self.arrived = arrived
        guard let type = picture ?? types.first(where: { $0.conforms(to: .data) }) else {
            continuation.finish()
            return
        }
        let isPicture = picture != nil
        _ = provider.loadFileRepresentation(forTypeIdentifier: type.identifier) { url, _ in
            // Gone as soon as this returns.
            let read: Read = Result { () throws(PickedFile.Failure) in
                guard let url else { throw .unreadable }
                let file = try PickedFile.file(at: url)
                return isPicture ? try PickedFile.photo(file.data, name: "") : file
            }
            continuation.yield(read)
            continuation.finish()
        }
    }

    /// The file as `name`.
    func read(_ name: String) async -> Result<PickedFile, PickedFile.Failure> {
        for await read in arrived { return read.map { $0.named(name) } }
        return .failure(.unreadable)
    }

    private static func bare(_ name: String) -> String {
        (name as NSString).deletingPathExtension
    }

    /// Those of `providers` that are files: what was selected in a text has no
    /// name, and a link is none.
    static func reading(_ providers: [NSItemProvider]) -> [DroppedFile] {
        providers.filter(isFile).map(DroppedFile.init)
    }

    static func isOne(of providers: [NSItemProvider]) -> Bool { providers.contains(where: isFile) }

    private static func isFile(_ provider: NSItemProvider) -> Bool {
        let types = provider.registeredTypeIdentifiers.compactMap { UTType($0) }
        if types.contains(where: { $0.conforms(to: .image) }) { return true }
        return provider.suggestedName != nil && types.contains { $0.conforms(to: .data) }
            && !types.contains { $0.conforms(to: .url) && !$0.conforms(to: .fileURL) }
    }
}

private struct TakesFiles: ViewModifier {
    let allowed: Bool
    let take: ([DroppedFile]) -> Void
    @ViewState private var isOver = false

    func body(content: Content) -> some View {
        content
            .onDrop(of: allowed ? [.data] : [], isTargeted: $isOver) { providers in
                let files = DroppedFile.reading(providers)
                if !files.isEmpty { take(files) }
                return !files.isEmpty
            }
            .overlay {
                if isOver {
                    RoundedRectangle(cornerRadius: Radius.panel)
                        .strokeBorder(Theme.accent, lineWidth: 2)
                        .padding(Space.x4)
                        .allowsHitTesting(false)
                }
            }
    }
}

extension View {
    /// Takes pictures and files that are dragged in from other apps.
    func takesFiles(when allowed: Bool, _ take: @escaping ([DroppedFile]) -> Void) -> some View {
        modifier(TakesFiles(allowed: allowed, take: take))
    }
}
