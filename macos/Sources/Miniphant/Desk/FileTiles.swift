import AppKit
import HubSession
import MphantFFI
import PDFKit
import SwiftUI

/// A file that goes with a message, as its tile shows it.
struct TileFile: Hashable {
    let name: String
    /// On the machine of the session.
    let path: String
    let picture: Bool
    /// None when it is not known, or the file is gone.
    let size: UInt64?

    init(name: String, path: String, picture: Bool, size: UInt64?) {
        self.name = name
        self.path = path
        self.picture = picture
        self.size = size
    }

    init(_ file: DeskAttachment) {
        self.init(name: file.name, path: file.path, picture: file.picture, size: file.size)
    }

    init(_ file: MessageFile) {
        self.init(name: file.name, path: file.path, picture: file.picture, size: file.size)
    }

    /// `PDF · 1.2 MB`
    var facts: String {
        let kind = (name as NSString).pathExtension.uppercased()
        let size = size.map {
            ByteCountFormatter.string(fromByteCount: Int64(clamping: $0), countStyle: .file)
        }
        return [kind.isEmpty ? nil : kind, size].compactMap { $0 }.joined(separator: " · ")
    }
}

/// The files of one session's machine, as far as they are pictures: small ones
/// are kept, so that scrolling reads none twice.
@MainActor
struct Pictures: Equatable {
    let machine: HubSession
    let session: String

    private static let kept: NSCache<NSString, NSImage> = {
        let cache = NSCache<NSString, NSImage>()
        cache.countLimit = 200
        return cache
    }()

    nonisolated static func == (one: Self, other: Self) -> Bool {
        one.machine === other.machine && one.session == other.session
    }

    /// With its size: another picture may be written to the same path.
    private static func key(_ machine: String, _ path: String, _ size: UInt64?) -> NSString {
        "\(machine):\(size ?? 0):\(path)" as NSString
    }

    private func key(_ file: TileFile) -> NSString {
        Self.key(machine.id.uuidString, file.path, file.size)
    }

    func known(_ file: TileFile) -> NSImage? { Self.kept.object(forKey: key(file)) }

    func small(_ file: TileFile) async -> NSImage? {
        if let known = known(file) { return known }
        guard let data = await whole(file.path) else { return nil }
        return await Self.keep(data, as: key(file))
    }

    func whole(_ path: String) async -> Data? {
        try? await machine.download(session: session, path: path)
    }

    /// One that was just brought there needs not to come back for its tile.
    static func keep(_ data: Data, machine: String, path: String) async {
        _ = await keep(data, as: key(machine, path, UInt64(data.count)))
    }

    private static func keep(_ data: Data, as key: NSString) async -> NSImage? {
        // Twice the tile, and room for one that is wide or tall.
        let small = await Task.detached { CGImage.read(data, most: 384) }.value
        guard let small else { return nil }
        let picture = NSImage(cgImage: small, size: .zero)
        kept.setObject(picture, forKey: key)
        return picture
    }
}

extension CGImage {
    /// The picture in a file, its longer side at most `most` pixels. All of it
    /// is read here: AppKit does that as it first draws one, on the main thread.
    static func read(_ data: Data, most: Int) -> CGImage? {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil) else { return nil }
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceShouldCacheImmediately: true,
            kCGImageSourceThumbnailMaxPixelSize: most,
        ]
        return CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary)
    }
}

private struct PicturesKey: EnvironmentKey {
    static let defaultValue: Pictures? = nil
}

extension EnvironmentValues {
    /// Where the tiles under here find the pictures of their session.
    var pictures: Pictures? {
        get { self[PicturesKey.self] }
        set { self[PicturesKey.self] = newValue }
    }
}

/// The files of a message beside each other, going on in the next line when one
/// is full.
struct FileTiles: View {
    let files: [TileFile]
    /// At the right, as the message under them.
    var trailing = false
    let onOpen: (TileFile) -> Void
    /// Takes one back; nil where they were sent.
    var onRemove: ((Int) -> Void)?

    var body: some View {
        TileFlow(trailing: trailing) {
            ForEach(files.indices, id: \.self) { index in
                FileTile(
                    file: files[index], onOpen: { onOpen(files[index]) },
                    onRemove: onRemove.map { remove in { remove(index) } }
                )
                // Once one is taken out, the next has its place but not its picture.
                .id(files[index])
            }
        }
    }
}

private struct FileTile: View {
    let file: TileFile
    let onOpen: () -> Void
    let onRemove: (() -> Void)?
    @Environment(\.pictures) private var pictures
    @Environment(\.appLanguage) private var lang
    @Environment(\.theme) private var theme
    @ViewState private var picture: NSImage?

    static let height: CGFloat = 56

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: Radius.row)
        Button(action: onOpen) {
            if let picture = picture ?? pictures?.known(file), file.picture {
                Image(nsImage: picture)
                    .resizable()
                    .scaledToFill()
                    .frame(width: width(of: picture), height: Self.height)
                    .clipShape(shape)
                    .overlay(shape.strokeBorder(theme.line, lineWidth: Size.line))
            } else {
                HStack(spacing: Space.x10) {
                    Icon(fileIcon(path: file.name), size: 20).foregroundStyle(theme.secondary)
                    VStack(alignment: .leading, spacing: 0) {
                        Text(file.name)
                            .text(.body)
                            .lineLimit(1)
                            .truncationMode(.middle)
                        if !file.facts.isEmpty { DetailText(file.facts).lineLimit(1) }
                    }
                }
                .padding(.leading, Space.x12)
                .padding(.trailing, onRemove == nil ? Space.x14 : Size.row)
                .frame(height: Self.height)
                .background(theme.fill, in: shape)
            }
        }
        .buttonStyle(.plain)
        .focusable(false)
        .contentShape(shape)
        .overlay(alignment: .topTrailing) {
            if let onRemove {
                Button(action: onRemove) {
                    Icon(.x, size: 12)
                        .foregroundStyle(theme.secondary)
                        .frame(width: Space.x18, height: Space.x18)
                        .background(theme.raised, in: Circle())
                        .overlay(Circle().strokeBorder(theme.line, lineWidth: Size.line))
                }
                .buttonStyle(.plain)
                .focusable(false)
                .padding(Space.x4)
                .help(lang.t("Remove \(file.name)", "\(file.name)を外す"))
                .accessibilityLabel(lang.t("Remove \(file.name)", "\(file.name)を外す"))
            }
        }
        .help(file.name)
        .accessibilityLabel(file.name)
        .task {
            // One that is gone, or cannot be read, stays a tile with its name.
            if file.picture { picture = await pictures?.small(file) }
        }
    }

    /// In its own proportions, neither a stripe nor a banner.
    private func width(of picture: NSImage) -> CGFloat {
        guard picture.size.height > 0 else { return Self.height }
        return min(96, max(40, Self.height * picture.size.width / picture.size.height))
    }
}

private struct TileFlow: Layout {
    let trailing: Bool

    private func lines(_ subviews: Subviews, width: CGFloat) -> [(
        items: Range<Int>, width: CGFloat
    )] {
        var lines: [(items: Range<Int>, width: CGFloat)] = []
        for (index, subview) in subviews.enumerated() {
            let own = subview.sizeThatFits(.init(width: min(220, width), height: nil)).width
            if let last = lines.last, last.width + Space.x8 + own <= width {
                lines[lines.count - 1] = (
                    last.items.lowerBound..<index + 1, last.width + Space.x8 + own
                )
            } else {
                lines.append((index..<index + 1, own))
            }
        }
        return lines
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let width = proposal.width ?? 600
        let count = CGFloat(lines(subviews, width: width).count)
        return CGSize(
            width: width, height: max(0, count * FileTile.height + (count - 1) * Space.x8))
    }

    func placeSubviews(
        in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
    ) {
        var y = bounds.minY
        for line in lines(subviews, width: bounds.width) {
            var x = trailing ? bounds.maxX - line.width : bounds.minX
            for index in line.items {
                let proposal = ProposedViewSize(width: min(220, bounds.width), height: nil)
                subviews[index].place(at: CGPoint(x: x, y: y), proposal: proposal)
                x += subviews[index].sizeThatFits(proposal).width + Space.x8
            }
            y += FileTile.height + Space.x8
        }
    }
}

/// A picture or a PDF of the session's machine in a window of its own, beside
/// the conversation it was sent in.
struct PictureWindow: View {
    let path: String
    let pictures: Pictures
    /// Puts it into the user's downloads.
    let save: () -> Void
    @Environment(\.appLanguage) private var lang
    @ViewState private var shown: Shown?

    /// Whether a file is shown so and not as text.
    static func shows(_ path: String) -> Bool {
        fileIcon(path: path) == "file-image" || path.lowercased().hasSuffix(".pdf")
    }

    private struct Place: Equatable {
        let path: String
        let pictures: Pictures
    }

    private enum Shown {
        case picture(NSImage)
        case document(PDFDocument)
        case nothing
    }

    var body: some View {
        Group {
            switch shown {
            case .picture(let image):
                Image(nsImage: image)
                    .resizable()
                    .scaledToFit()
                    // Never larger than it is.
                    .frame(maxWidth: image.size.width, maxHeight: image.size.height)
                    .padding(Space.x24)
                    .accessibilityLabel((path as NSString).lastPathComponent)
            case .document(let document): DocumentView(document: document)
            case .nothing:
                EmptyNote(
                    text: lang.t(
                        "Open it with another app?", "ほかのアプリで開きますか？")
                ) {
                    Button(lang.t("Save to Downloads", "ダウンロードに保存"), action: save)
                        .buttonStyle(.pill)
                }
            case nil:
                LoadingLine(text: lang.t("Reading it", "読み込み中"))
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .task(id: Place(path: path, pictures: pictures)) {
            shown = nil
            let data = await pictures.whole(path)
            guard !Task.isCancelled else { return }
            if let document = data.flatMap({ PDFDocument(data: $0) }) {
                shown = .document(document)
            } else if let data, let image = await Self.image(data) {
                if !Task.isCancelled { shown = .picture(image) }
            } else {
                shown = .nothing
            }
        }
    }

    private static func image(_ data: Data) async -> NSImage? {
        // A drawing has no pixels of its own.
        guard let image = NSImage(data: data), image.isValid else { return nil }
        guard let pixels = image.representations.first as? NSBitmapImageRep else { return image }
        let most = max(pixels.pixelsWide, pixels.pixelsHigh)
        let read = await Task.detached { CGImage.read(data, most: most) }.value
        return read.map { NSImage(cgImage: $0, size: image.size) }
    }

    private struct DocumentView: NSViewRepresentable {
        let document: PDFDocument

        func makeNSView(context: Context) -> PDFView {
            let view = PDFView()
            view.autoScales = true
            view.backgroundColor = .clear
            return view
        }

        func updateNSView(_ view: PDFView, context: Context) {
            if view.document !== document { view.document = document }
        }
    }
}
