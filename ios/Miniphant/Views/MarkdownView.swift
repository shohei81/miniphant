import MphantFFI
import SwiftUI
import UIKit

typealias FileReader = @MainActor @Sendable (String) async throws -> Data

private struct FileReaderKey: EnvironmentKey {
    static let defaultValue: FileReader? = nil
}

extension EnvironmentValues {
    /// Reads a picture a message names by its path on the machine; `nil`
    /// where there is no session to read it from.
    var readsFile: FileReader? {
        get { self[FileReaderKey.self] }
        set { self[FileReaderKey.self] = newValue }
    }
}

/// What an agent wrote, with its headings, lists, tables, code, mathematics
/// and pictures.
struct MarkdownView: View {
    let source: String
    /// More of it is still being written.
    var grows = false

    var body: some View {
        BlocksView(blocks: ParsedMarkdown.of(source, grows: grows).blocks, grows: grows)
    }
}

/// Replies are drawn again whenever one of them grows; those that did not are
/// not read again.
@MainActor
private enum ParsedMarkdown {
    private final class Entry {
        let markdown: Markdown
        init(_ markdown: Markdown) { self.markdown = markdown }
    }

    private static let cache: NSCache<NSString, Entry> = {
        let cache = NSCache<NSString, Entry>()
        cache.countLimit = 300
        return cache
    }()

    /// The last one that was still growing. Each of its lengths is looked at
    /// once or twice, and in the cache they would soon push out the others.
    private static var growing: (source: String, markdown: Markdown)?

    static func of(_ source: String, grows: Bool) -> Markdown {
        if let known = cache.object(forKey: source as NSString) { return known.markdown }
        if let growing, growing.source == source { return growing.markdown }
        let markdown = Markdown(
            markdownPieces(markdown: source).map { piece in
                switch piece {
                case .text(let text): .text(text)
                case .math(let latex, let display): .math(latex, display: display)
                }
            })
        if grows {
            growing = (source, markdown)
        } else {
            cache.setObject(Entry(markdown), forKey: source as NSString)
        }
        return markdown
    }
}

private struct BlocksView: View {
    let blocks: [Markdown.Block]
    /// The last one is still being written.
    var grows = false

    var body: some View {
        VStack(alignment: .leading, spacing: Space.x10) {
            ForEach(Array(blocks.enumerated()), id: \.offset) { index, block in
                if grows, index == blocks.count - 1, case .svg(let source) = block {
                    // Half a drawing is none, and would be tried at each
                    // length.
                    CodeBlock(code: source, language: "SVG")
                } else {
                    BlockView(block: block)
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

private struct BlockView: View {
    let block: Markdown.Block

    var body: some View {
        switch block {
        case .paragraph(let text):
            InlineText(text: text)
        case .heading(let level, let text):
            InlineText(text: text, points: level == 1 ? 20 : level == 2 ? 18 : 16, weight: .semibold)
                .padding(.top, Space.x4)
                .accessibilityAddTraits(.isHeader)
        case .code(let code, let language):
            CodeBlock(code: code, language: language)
        case .table(let headers, let rows):
            TableView(headers: headers, rows: rows)
        case .svg(let source):
            SvgBlock(source: source)
        case .image(let alt, let source):
            ImageBlock(alt: alt, source: source)
        case .math(let latex):
            MathBlock(latex: latex)
        case .list(let first, let items, let done):
            VStack(alignment: .leading, spacing: Space.x6) {
                ForEach(Array(items.enumerated()), id: \.offset) { index, item in
                    HStack(alignment: .firstTextBaseline, spacing: Space.x8) {
                        // The selector keeps the sign from being drawn as a coloured picture.
                        Text(
                            verbatim: done[index].map { $0 ? "☑\u{FE0E}" : "☐\u{FE0E}" }
                                ?? first.map { "\($0 + index)." } ?? "•"
                        )
                        .type(.content).monospacedDigit()
                        .foregroundStyle(Theme.secondary)
                        BlocksView(blocks: item)
                    }
                }
            }
        case .quote(let blocks):
            BlocksView(blocks: blocks)
                .opacity(0.8)
                .padding(.leading, Space.x12)
                .overlay(alignment: .leading) {
                    Rectangle().fill(Theme.line).frame(width: 2)
                }
        case .rule:
            Hairline().padding(.vertical, Space.x4)
        }
    }
}

/// Words with their marks, links and formulas in one flowing text.
private struct InlineText: View {
    let text: [Markdown.Inline]
    var points: CGFloat = 16
    var weight = Font.Weight.regular
    @Environment(\.dynamicTypeSize) private var type
    @Environment(\.textScale) private var textScale
    @Environment(\.ground) private var ground
    @Environment(\.displayScale) private var scale
    /// Counts the formulas drawn since this appeared, to put them in.
    @ViewState private var drawn = 0

    /// As large as the text around it.
    private var size: CGFloat { TextRole.scaled(points, type) * textScale }

    private struct Style {
        var bold = false
        var italic = false
        var strike = false
        var link: URL?
    }

    var body: some View {
        let formulas = Self.formulas(in: text)
        flowing(text, Style())
            .foregroundStyle(Theme.ink)
            .tint(Color(hex: ground.palette.accent))
            .lineSpacing(size / 4)
            .frame(maxWidth: .infinity, alignment: .leading)
            .fixedSize(horizontal: false, vertical: true)
            .task(id: Request(formulas: formulas, ground: ground, size: size)) {
                for latex in formulas {
                    if await formula(latex).draw() { drawn += 1 }
                }
            }
    }

    private struct Request: Equatable {
        let formulas: [String]
        let ground: Ground
        let size: CGFloat
    }

    private func formula(_ latex: String) -> Drawing {
        .math(latex, display: false, size: size, ground: ground, scale: scale)
    }

    private func flowing(_ inlines: [Markdown.Inline], _ style: Style) -> Text {
        // Read here so that a formula drawn later comes in.
        _ = drawn
        return inlines.reduce(Text(verbatim: "")) { text, inline in
            var inner = style
            switch inline {
            case .text(let words):
                return text + self.text(words, style)
            case .code(let code):
                var words = AttributedString(code)
                words.font = .system(size: size - 2, design: .monospaced)
                words.backgroundColor = Color(hex: ground.palette.code)
                if let link = style.link { words.link = link }
                return text + Text(words)
            case .strong(let children):
                inner.bold = true
                return text + flowing(children, inner)
            case .emphasis(let children):
                inner.italic = true
                return text + flowing(children, inner)
            case .strike(let children):
                inner.strike = true
                return text + flowing(children, inner)
            case .link(let children, let url):
                inner.link = url
                return text + flowing(children, inner)
            case .math(let latex):
                guard let picture = formula(latex).picture else {
                    return text
                        + Text(verbatim: latex).font(.system(size: size - 2, design: .monospaced))
                }
                // A picture stands on the line; its own baseline goes there.
                return text
                    + Text(Image(uiImage: picture.image))
                    .baselineOffset(picture.baseline - picture.image.size.height)
            case .lineBreak:
                return text + Text(verbatim: "\n")
            }
        }
    }

    private func text(_ words: String, _ style: Style) -> Text {
        var words = AttributedString(words)
        var font = Font.system(size: size, weight: style.bold ? .semibold : weight)
        if style.italic { font = font.italic() }
        words.font = font
        if style.strike { words.strikethroughStyle = .single }
        if let link = style.link {
            words.link = link
            words.underlineStyle = .single
        }
        return Text(words)
    }

    private static func formulas(in inlines: [Markdown.Inline]) -> [String] {
        inlines.flatMap { inline -> [String] in
            switch inline {
            case .math(let latex): [latex]
            case .strong(let inner), .emphasis(let inner), .strike(let inner), .link(let inner, _):
                formulas(in: inner)
            case .text, .code, .lineBreak: []
            }
        }
    }
}

/// A block of code, its language and Copy above it; long lines scroll.
private struct CodeBlock: View {
    let code: String
    let language: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                if let language {
                    Text(verbatim: language)
                } else {
                    Text("Code")
                }
                Spacer()
                CopyButton(text: code)
            }
            .type(.caption)
            .foregroundStyle(Theme.secondary)
            .padding(.horizontal, Space.x12)
            .padding(.top, Space.x4)
            ScrollView(.horizontal, showsIndicators: false) {
                Text(verbatim: code)
                    .type(.code)
                    .foregroundStyle(Theme.ink)
                    .fixedSize()
                    .padding(.horizontal, Space.x12)
                    .padding(.bottom, Space.x10)
            }
        }
        .background(Theme.code, in: RoundedRectangle(cornerRadius: Radius.control))
    }
}

private struct TableView: View {
    let headers: [[Markdown.Inline]]
    let rows: [[[Markdown.Inline]]]

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            Grid(alignment: .topLeading, horizontalSpacing: 0, verticalSpacing: 0) {
                row(headers, header: true)
                ForEach(Array(rows.enumerated()), id: \.offset) { _, cells in
                    Hairline().gridCellUnsizedAxes(.horizontal)
                    row(cells, header: false)
                }
            }
            .overlay(
                RoundedRectangle(cornerRadius: Radius.control).stroke(
                    Theme.line, lineWidth: Size.hairline))
        }
    }

    private func row(_ cells: [[Markdown.Inline]], header: Bool) -> some View {
        GridRow {
            ForEach(0..<max(headers.count, 1), id: \.self) { index in
                InlineText(
                    text: index < cells.count ? cells[index] : [], points: 14,
                    weight: header ? .semibold : .regular
                )
                .frame(minWidth: 48, maxWidth: 240, alignment: .leading)
                .padding(.horizontal, Space.x12)
                .padding(.vertical, Space.x8)
            }
        }
    }
}

/// Mathematics on lines of its own; its source where it cannot be set.
private struct MathBlock: View {
    let latex: String
    @Environment(\.ground) private var ground
    @Environment(\.displayScale) private var scale

    var body: some View {
        DrawnBlock(
            drawing: .math(latex, display: true, size: 18, ground: ground, scale: scale)
        ) {
            CodeBlock(code: latex, language: "LaTeX")
        }
        .accessibilityLabel("Formula: \(latex)")
    }
}

/// An SVG as a picture, or as its source when the user asks or it is none.
private struct SvgBlock: View {
    let source: String
    @Environment(\.ground) private var ground
    @Environment(\.displayScale) private var scale
    @ViewState private var showsSource = false

    var body: some View {
        VStack(alignment: .leading, spacing: Space.x4) {
            if showsSource {
                CodeBlock(code: source, language: "SVG")
            } else {
                DrawnBlock(drawing: .svg(source, ground: ground, scale: scale), opens: true)
                {
                    CodeBlock(code: source, language: "SVG")
                }
                .accessibilityLabel(Text(verbatim: "SVG"))
            }
            Button(showsSource ? "Preview" : "Source") { showsSource.toggle() }
                .buttonStyle(.plain)
                .type(.caption)
                .foregroundStyle(Theme.secondary)
                .frame(minHeight: Size.control)
        }
    }
}

/// A drawing once it is made, and what stands for it when it cannot be.
private struct DrawnBlock<Fallback: View>: View {
    let drawing: Drawing
    /// Whether a tap shows it on the whole screen.
    var opens = false
    @ViewBuilder let fallback: Fallback
    @ViewState private var tried: Drawing?

    var body: some View {
        Group {
            if let picture = drawing.picture {
                if opens {
                    TappablePicture(image: picture.image)
                } else {
                    ScrollView(.horizontal, showsIndicators: false) {
                        Image(uiImage: picture.image).padding(.vertical, Space.x4)
                    }
                }
            } else if tried == drawing {
                fallback
            } else {
                Spinner().padding(Space.x8)
            }
        }
        .task(id: drawing) {
            _ = await drawing.draw()
            tried = drawing
        }
    }
}

/// A picture a message names: a file on the machine, read from there, or one
/// on the web, which is only asked for once the user wants it. Whoever wrote
/// the message would otherwise learn that it was read, and from where.
private struct ImageBlock: View {
    let alt: String
    let source: String
    @Environment(\.readsFile) private var readsFile
    @ViewState private var image: UIImage?
    @ViewState private var failed = false
    @ViewState private var wanted = false

    private var web: URL? {
        guard let url = URL(string: source), url.scheme == "https" || url.scheme == "http" else {
            return nil
        }
        return url
    }

    var body: some View {
        Group {
            if let image {
                TappablePicture(image: image).accessibilityLabel(Text(verbatim: alt))
            } else if failed {
                VStack(alignment: .leading, spacing: Space.x2) {
                    Text("Image could not be loaded")
                    Text(verbatim: alt.isEmpty ? source : alt).lineLimit(2)
                }
                .type(.caption)
                .foregroundStyle(Theme.secondary)
            } else if let host = web?.host(), !wanted {
                Button("Load the picture from \(host)") { wanted = true }.buttonStyle(.pill)
            } else {
                HStack(spacing: Space.x8) {
                    Spinner()
                    Text("Loading image…").type(.caption).foregroundStyle(Theme.secondary)
                }
            }
        }
        .task(id: wanted) { await load() }
    }

    private func load() async {
        guard image == nil, web == nil || wanted else { return }
        do {
            let data: Data
            if let web {
                data = try await URLSession.shared.data(from: web).0
            } else if source.hasPrefix("data:") {
                guard let comma = source.firstIndex(of: ","),
                    let decoded = Data(base64Encoded: String(source[source.index(after: comma)...]))
                else {
                    failed = true
                    return
                }
                data = decoded
            } else if let readsFile {
                let path = source.hasPrefix("file://") ? String(source.dropFirst(7)) : source
                data = try await readsFile(path.removingPercentEncoding ?? path)
            } else {
                failed = true
                return
            }
            // Decoded away from the main thread, no larger than a screen shows.
            image = await UIImage(data: data)?.byPreparingThumbnail(fitting: 1600)
            failed = image == nil
        } catch is CancellationError {
            // Out of sight; asked again when it comes back.
        } catch {
            failed = !Task.isCancelled
        }
    }
}

extension UIImage {
    /// The image decoded, its longest side at most `side` points.
    func byPreparingThumbnail(fitting side: CGFloat) async -> UIImage? {
        let factor = min(side / max(size.width, size.height, 1), 1)
        return await byPreparingThumbnail(
            ofSize: CGSize(width: size.width * factor, height: size.height * factor))
    }
}

/// A picture as wide as the column at most; a tap shows it on the whole
/// screen, to be looked at closely.
struct TappablePicture: View {
    let image: UIImage
    @ViewState private var open = false

    var body: some View {
        Button {
            open = true
        } label: {
            Image(uiImage: image)
                .resizable()
                .scaledToFit()
                .frame(maxWidth: min(image.size.width, 480), maxHeight: 420, alignment: .leading)
                .clipShape(RoundedRectangle(cornerRadius: Radius.control))
        }
        .buttonStyle(.plain)
        .fullScreenCover(isPresented: $open) { PictureScreen(image: image) }
    }
}

struct ZoomablePicture: UIViewRepresentable {
    let image: UIImage

    func makeUIView(context: Context) -> ZoomScroll { ZoomScroll(image: image) }
    func updateUIView(_ view: ZoomScroll, context: Context) {}

    final class ZoomScroll: UIScrollView, UIScrollViewDelegate {
        private let picture: UIImageView

        init(image: UIImage) {
            picture = UIImageView(image: image)
            super.init(frame: .zero)
            picture.contentMode = .scaleAspectFit
            addSubview(picture)
            delegate = self
            maximumZoomScale = 8
            showsVerticalScrollIndicator = false
            showsHorizontalScrollIndicator = false
        }

        @available(*, unavailable)
        required init?(coder: NSCoder) { fatalError("not from a nib") }

        override func layoutSubviews() {
            super.layoutSubviews()
            if zoomScale == 1, picture.frame.size != bounds.size {
                picture.frame = CGRect(origin: .zero, size: bounds.size)
                contentSize = bounds.size
            }
        }

        func viewForZooming(in scrollView: UIScrollView) -> UIView? { picture }
    }
}
