import HubSession
import MphantFFI
import QuickLook
import SwiftUI

/// Where the files of a conversation are: the session they were sent to.
struct SessionFiles {
    let machine: HubSession
    let session: String
    /// When the message on show was written. The pictures it names are kept
    /// for it alone: a later one may name the same file, drawn anew.
    var message: Int64?
    /// Where the text on show is, which names pictures from there.
    var folder = ""

    private struct Named: Hashable {
        let machine: UUID
        let session: String
        let message: Int64
        let source: String
    }

    @MainActor private static let pictures = Kept<Named, NamedPicture>(bytes: 64 * 1024 * 1024)

    @MainActor
    private func named(_ source: String) -> Named? {
        message.map { Named(machine: machine.id, session: session, message: $0, source: source) }
    }

    /// The picture a message names, when it was shown before.
    @MainActor
    func known(_ source: String) -> NamedPicture? { named(source).flatMap { Self.pictures[$0] } }

    @MainActor
    func keep(_ picture: NamedPicture, for source: String) {
        guard let named = named(source) else { return }
        Self.pictures.keep(picture, for: named, bytes: picture.bytes)
    }

    /// The bytes of a picture a text names by its path.
    @MainActor
    func read(_ source: String) async throws -> Data {
        try await download(path(of: source))()
    }

    /// Where on the machine a file is that a text names: relative to the
    /// session's folder, or absolute.
    func path(of source: String) -> String {
        let named = source.hasPrefix("file://") ? String(source.dropFirst(7)) : source
        let path = named.removingPercentEncoding ?? named
        return path.hasPrefix("/") || folder.isEmpty ? path : "\(folder)/\(path)"
    }

    @MainActor
    func key(_ file: MessageFile) -> SentFiles.Key? {
        file.size.map { SentFiles.Key(machine: machine.id, path: file.path, size: $0) }
    }

    /// The bytes of a file on the machine.
    @MainActor
    func download(_ path: String) -> @MainActor () async throws -> Data {
        { try await machine.download(session: session, path: path) }
    }
}

private struct SessionFilesKey: EnvironmentKey {
    static let defaultValue: SessionFiles? = nil
}

extension EnvironmentValues {
    var sessionFiles: SessionFiles? {
        get { self[SessionFilesKey.self] }
        set { self[SessionFilesKey.self] = newValue }
    }
}

// MARK: - Tiles

private enum Tile {
    static let height: CGFloat = 56
    static let picture: ClosedRange<CGFloat> = 40...96
    static let widest: CGFloat = 220
}

/// Tiles side by side, those that do not fit on a line of their own.
struct TileRows: Layout {
    /// The lines end at the right.
    var trailing = false

    private struct Line {
        var tiles: [(tile: LayoutSubview, size: CGSize)] = []
        var width: CGFloat = 0
        var height: CGFloat = 0
    }

    private func lines(_ tiles: Subviews, in width: CGFloat) -> [Line] {
        var lines: [Line] = []
        for tile in tiles {
            let ideal = tile.sizeThatFits(.unspecified).width
            let size = tile.sizeThatFits(
                ProposedViewSize(width: min(ideal, Tile.widest, width), height: nil))
            let wider = (lines.last?.width ?? 0) + Space.x8 + size.width
            if lines.isEmpty || wider > width { lines.append(Line()) }
            let last = lines.count - 1
            lines[last].width += size.width + (lines[last].tiles.isEmpty ? 0 : Space.x8)
            lines[last].height = max(lines[last].height, size.height)
            lines[last].tiles.append((tile, size))
        }
        return lines
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let lines = lines(subviews, in: proposal.width ?? .infinity)
        return CGSize(
            width: proposal.width ?? lines.map(\.width).max() ?? 0,
            height: lines.map(\.height).reduce(0, +) + Space.x8 * CGFloat(max(lines.count - 1, 0)))
    }

    func placeSubviews(
        in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
    ) {
        var y = bounds.minY
        for line in lines(subviews, in: bounds.width) {
            var x = trailing ? bounds.maxX - line.width : bounds.minX
            for (tile, size) in line.tiles {
                tile.place(at: CGPoint(x: x, y: y), proposal: ProposedViewSize(size))
                x += size.width + Space.x8
            }
            y += line.height + Space.x8
        }
    }
}

/// A picture in its own proportions, as far as those make a tile.
private struct PictureTile: View {
    let picture: UIImage

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: Radius.control)
        let width = Tile.height * picture.size.width / max(picture.size.height, 1)
        Image(uiImage: picture).resizable().scaledToFill()
            .frame(
                width: min(max(width, Tile.picture.lowerBound), Tile.picture.upperBound),
                height: Tile.height
            )
            .clipShape(shape)
            .overlay(shape.strokeBorder(Theme.line, lineWidth: Size.hairline))
            .contentShape(shape)
    }
}

/// Another file: what it is, its name and its size.
private struct FileTile<Mark: View>: View {
    let name: String
    let size: UInt64?
    /// What the button that takes it out needs at the right.
    var room: CGFloat = Space.x14
    @ViewBuilder let mark: Mark

    private var detail: String {
        let kind = (name as NSString).pathExtension.uppercased()
        let size = size.map { Int64($0).formatted(.byteCount(style: .file)) }
        return [kind.isEmpty ? nil : kind, size].compactMap { $0 }.joined(separator: " · ")
    }

    var body: some View {
        HStack(spacing: Space.x10) {
            mark
            VStack(alignment: .leading, spacing: 0) {
                Text(verbatim: name).foregroundStyle(Theme.ink).truncationMode(.middle)
                if !detail.isEmpty { Text(verbatim: detail).foregroundStyle(Theme.secondary) }
            }
            .type(.caption).lineSpacing(0).lineLimit(1)
        }
        .padding(.leading, Space.x12)
        .padding(.trailing, room)
        .frame(minHeight: Tile.height)
        .background(Theme.fill, in: RoundedRectangle(cornerRadius: Radius.control))
        .contentShape(Rectangle())
    }
}

/// What was sent along with a message, above its text.
struct MessageFiles: View {
    let files: [MessageFile]
    @ViewState private var opener = FileOpener()

    var body: some View {
        VStack(alignment: .trailing, spacing: Space.x6) {
            TileRows(trailing: true) {
                ForEach(files, id: \.self) { MessageFileTile(file: $0, opener: opener) }
            }
            if let failure = opener.failure { ErrorLine(text: failure) }
        }
        .opensFiles(opener)
    }
}

private struct MessageFileTile: View {
    let file: MessageFile
    let opener: FileOpener
    @Environment(\.sessionFiles) private var files
    @ViewState private var picture: UIImage?

    private var key: SentFiles.Key? { files?.key(file) }

    var body: some View {
        Button {
            if let files, let key { opener.open(key, download: files.download(file.path)) }
        } label: {
            if let picture = picture ?? key.flatMap(SentFiles.shared.picture) {
                PictureTile(picture: picture)
                    .overlay { if opener.opening == key { Spinner(size: 20) } }
            } else {
                FileTile(name: file.name, size: file.size) {
                    if key != nil, opener.opening == key {
                        Spinner(size: 20)
                    } else {
                        Icon(.file(file.name)).foregroundStyle(Theme.secondary)
                    }
                }
            }
        }
        .buttonStyle(.plain)
        // Gone from the machine since.
        .disabled(key == nil)
        .opacity(key == nil ? 0.5 : 1)
        .accessibilityLabel(Text(verbatim: file.name))
        // Again when the machine is back.
        .task(id: files?.machine.state == .connected) {
            guard file.picture, picture == nil, let files, let key,
                key.size <= SentFiles.largestUnasked
            else { return }
            picture = try? await SentFiles.shared.makePicture(
                key, download: files.download(file.path))
        }
    }
}

/// What goes along with the message being written: a tap opens it, or sends
/// it again after a failure; the cross takes it out.
struct AttachmentTiles: View {
    let draft: Draft
    let machine: HubSession
    @Environment(\.sessionFiles) private var files
    @ViewState private var opener = FileOpener()

    var body: some View {
        VStack(alignment: .leading, spacing: Space.x6) {
            TileRows {
                ForEach(draft.attachments) { attachment in
                    AttachmentTile(attachment: attachment) {
                        switch attachment.state {
                        case .sending: break
                        case .failed: draft.send(attachment, to: machine.id, upload: machine.upload)
                        case .sent(let path):
                            guard let files else { break }
                            opener.open(
                                SentFiles.Key(
                                    machine: machine.id, path: path, size: attachment.size),
                                download: files.download(path))
                        }
                    } remove: {
                        draft.remove(attachment)
                    }
                }
            }
            if let failure = opener.failure { ErrorLine(text: failure) }
        }
        .opensFiles(opener)
    }
}

private struct AttachmentTile: View {
    let attachment: Attachment
    let tap: () -> Void
    let remove: () -> Void

    var body: some View {
        Button(action: tap) {
            if let picture = attachment.picture {
                PictureTile(picture: picture)
                    .opacity(isThere ? 1 : 0.4)
                    .overlay { if !isThere { mark } }
            } else {
                FileTile(name: attachment.name, size: attachment.size, room: 32) { mark }
            }
        }
        .buttonStyle(.plain)
        .accessibilityLabel(label)
        .overlay(alignment: .topTrailing) {
            Button(action: remove) {
                Icon(.x, size: 12)
                    .foregroundStyle(Theme.secondary)
                    .frame(width: 18, height: 18)
                    .background(Theme.raised, in: Circle())
                    .overlay(Circle().stroke(Theme.line, lineWidth: Size.hairline))
                    .padding(Space.x4)
                    // As much as a finger needs of so small a tile.
                    .padding([.leading, .bottom], Space.x8)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Remove \(attachment.name)")
        }
    }

    private var isThere: Bool { if case .sent = attachment.state { true } else { false } }

    @ViewBuilder
    private var mark: some View {
        switch attachment.state {
        case .sending: Spinner(size: 20)
        case .sent: Icon(.file(attachment.name)).foregroundStyle(Theme.secondary)
        case .failed: Icon(.refresh).foregroundStyle(Theme.danger)
        }
    }

    private var label: Text {
        switch attachment.state {
        case .sending: Text("Sending \(attachment.name)")
        case .sent: Text(verbatim: attachment.name)
        case .failed: Text("\(attachment.name) did not reach the machine. Tap it to try again.")
        }
    }
}

// MARK: - Opening one

/// Opens a file: a picture on the whole screen, a text on a sheet, another
/// one as the system shows it.
@MainActor
@Observable
final class FileOpener {
    struct Picture: Identifiable {
        let image: UIImage
        let file: URL
        var id: URL { file }
    }

    struct Read: Identifiable {
        let text: FileText
        let file: URL
        var id: URL { file }
    }

    fileprivate var picture: Picture?
    fileprivate var read: Read?
    fileprivate var other: URL?
    /// The one that is on its way.
    private(set) var opening: SentFiles.Key?
    private(set) var failure: String?

    /// The longest side of a picture that is looked at closely, in pixels.
    private nonisolated static let side = 4096
    /// Longer texts are not laid out.
    private nonisolated static let longest = 2 * 1024 * 1024

    private enum Content: Sendable {
        case picture(UIImage)
        case text(FileText)
        case other
    }

    func open(_ key: SentFiles.Key, download: @escaping @MainActor () async throws -> Data) {
        guard opening == nil else { return }
        opening = key
        failure = nil
        Task {
            defer { opening = nil }
            do {
                let file = try await SentFiles.shared.file(key, download: download)
                switch await Task.detached(operation: { Self.content(of: file, key.path) }).value {
                case .picture(let image): picture = Picture(image: image, file: file)
                case .text(let text): read = Read(text: text, file: file)
                case .other: other = file
                }
            } catch {
                failure = error.userMessage
            }
        }
    }

    private nonisolated static func content(of file: URL, _ path: String) -> Content {
        if let image = SentFiles.picture(at: file, side: side) { return .picture(image) }
        guard let data = try? Data(contentsOf: file, options: .mappedIfSafe),
            data.count <= longest, !data.contains(0), let text = String(data: data, encoding: .utf8)
        else { return .other }
        return .text(
            FileText(path: path, size: UInt64(data.count), body: .text(text: text)))
    }
}

private struct OpensFiles: ViewModifier {
    @Bindable var opener: FileOpener

    func body(content: Content) -> some View {
        content
            .fullScreenCover(item: $opener.picture) { picture in
                PictureScreen(image: picture.image, file: picture.file)
            }
            .sheet(item: $opener.read) { FileSheet(text: $0.text, file: $0.file) }
            .quickLookPreview($opener.other)
    }
}

extension View {
    /// Shows what `opener` opens.
    fileprivate func opensFiles(_ opener: FileOpener) -> some View {
        modifier(OpensFiles(opener: opener))
    }
}

/// A text that went with a message, to read and to pass on.
private struct FileSheet: View {
    let text: FileText
    let file: URL
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(spacing: Space.x8) {
            SheetHeader(title: file.lastPathComponent, close: { dismiss() }) {
                Icon(.file(file.lastPathComponent)).foregroundStyle(Theme.secondary)
            } trailing: {
                ShareLink(item: file) { IconSpot(symbol: .share, size: 20) }
                    .accessibilityLabel("Share")
            }
            FileTextView(file: text, path: text.path)
        }
        .sheetPage(detents: [.large])
    }
}

/// A picture on the whole screen, to be looked at closely and passed on.
struct PictureScreen: View {
    let image: UIImage
    /// Where it is one: that is what is passed on, as it is.
    var file: URL?
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        ZoomablePicture(image: image)
            .ignoresSafeArea()
            .background { Rectangle().fill(Theme.background).ignoresSafeArea() }
            .overlay(alignment: .topTrailing) {
                HStack(spacing: Space.x8) {
                    Group {
                        if let file {
                            ShareLink(item: file) { spot(.share) }
                        } else {
                            let picture = Image(uiImage: image)
                            ShareLink(
                                item: picture,
                                preview: SharePreview(Text("Picture"), image: picture)
                            ) { spot(.share) }
                        }
                    }
                    .accessibilityLabel("Share")
                    Button {
                        dismiss()
                    } label: {
                        spot(.x)
                    }
                    .accessibilityLabel("Close")
                }
                .buttonStyle(.plain)
                .padding(Space.x16)
            }
    }

    private func spot(_ symbol: Symbol) -> some View {
        IconSpot(symbol: symbol, size: 20).background(Theme.raised, in: Circle())
    }
}
