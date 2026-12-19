import AppKit
import SwiftUI
import WebKit

/// How a table column's text sits under its header.
enum TableAlignment: Equatable, Sendable {
    case leading
    case center
    case trailing
}

/// The Markdown a bot writes, cut into blocks. Foundation renders the inline
/// markup (bold, italic, code, links); blocks are laid out here, because
/// SwiftUI's own Markdown support stops at inline text.
enum Markdown {
    enum Block: Equatable, Sendable {
        case paragraph(String)
        case heading(level: Int, text: String)
        /// A fenced code block, with the language it was tagged as.
        case code(language: String?, text: String)
        /// A GFM pipe table with its header, column alignments and rows.
        case table(headers: [String], alignments: [TableAlignment], rows: [[String]])
        /// A raw or fenced SVG document.
        case svg(String)
        /// A Markdown or HTML image.
        case image(alt: String, source: String)
        /// A task list item; `depth` counts levels of nesting.
        case taskItem(checked: Bool, depth: Int, text: String)
        /// A list item; `depth` counts levels of nesting.
        case item(marker: String, depth: Int, text: String)
        case quote(String)
        case rule

        /// The block's text as it is shown, its markup gone: what a search
        /// of the conversation looks through.
        var shown: String {
            switch self {
            case .paragraph(let text), .quote(let text), .item(_, _, let text),
                .taskItem(_, _, let text):
                String(Markdown.inline(text).characters)
            case .heading(_, let text):
                String(Markdown.inline(text).characters)
            case .code(_, let code): code
            case .table(let headers, _, let rows):
                (headers + rows.flatMap { $0 }).joined(separator: " ")
            case .svg: ""
            case .image(let alt, _): alt
            case .rule: ""
            }
        }
    }

    static func blocks(_ source: String) -> [Block] {
        var blocks: [Block] = []
        var paragraph: [String] = []
        func endParagraph() {
            if !paragraph.isEmpty { blocks.append(.paragraph(paragraph.joined(separator: "\n"))) }
            paragraph = []
        }
        func appendLine(_ line: String) {
            let images = imageMatches(in: line)
            guard !images.isEmpty else {
                paragraph.append(line)
                return
            }
            var cursor = line.startIndex
            for image in images {
                let before = String(line[cursor..<image.range.lowerBound])
                    .trimmingCharacters(in: .whitespaces)
                if !before.isEmpty {
                    paragraph.append(before)
                }
                endParagraph()
                blocks.append(.image(alt: image.alt, source: image.source))
                cursor = image.range.upperBound
            }
            let after = String(line[cursor...]).trimmingCharacters(in: .whitespaces)
            if !after.isEmpty {
                paragraph.append(after)
            }
        }

        let lines = source.components(separatedBy: "\n")
        var index = 0
        while index < lines.count {
            let line = lines[index]
            let trimmed = line.trimmingCharacters(in: .whitespaces)

            if trimmed.hasPrefix("```") || trimmed.hasPrefix("~~~") {
                endParagraph()
                let fence = String(trimmed.prefix(3))
                let info = String(trimmed.dropFirst(3)).trimmingCharacters(in: .whitespaces)
                let language = info.split(whereSeparator: \.isWhitespace).first.map(String.init)
                var code: [String] = []
                var cursor = index + 1
                while cursor < lines.count {
                    if lines[cursor].trimmingCharacters(in: .whitespaces).hasPrefix(fence) {
                        cursor += 1
                        break
                    }
                    code.append(lines[cursor])
                    cursor += 1
                }
                let text = code.joined(separator: "\n")
                if let language, ["svg", "xml"].contains(language.lowercased()),
                    text.range(of: "<svg", options: .caseInsensitive) != nil
                {
                    blocks.append(.svg(text))
                } else {
                    blocks.append(.code(language: language, text: text))
                }
                index = cursor
                continue
            }

            if trimmed.isEmpty {
                endParagraph()
                index += 1
                continue
            }

            if let heading = trimmed.firstMatch(of: /^(#{1,6})\s+(.*)$/) {
                endParagraph()
                blocks.append(.heading(level: heading.1.count, text: String(heading.2)))
                index += 1
                continue
            }

            if trimmed.wholeMatch(of: /(-{3,}|\*{3,}|_{3,})/) != nil {
                endParagraph()
                blocks.append(.rule)
                index += 1
                continue
            }

            if tableStart(in: lines, at: index) {
                endParagraph()
                let headers = tableCells(lines[index])
                let alignments = tableAlignments(from: lines[index + 1], count: headers.count)
                var rows: [[String]] = []
                var cursor = index + 2
                while cursor < lines.count {
                    let row = lines[cursor].trimmingCharacters(in: .whitespaces)
                    guard !row.isEmpty, row.contains("|") else { break }
                    rows.append(normalized(tableCells(row), count: headers.count))
                    cursor += 1
                }
                blocks.append(.table(headers: headers, alignments: alignments, rows: rows))
                index = cursor
                continue
            }

            if trimmed.lowercased().hasPrefix("<svg") {
                endParagraph()
                var svg = line
                var cursor = index
                while svg.range(of: "</svg>", options: .caseInsensitive) == nil,
                    cursor + 1 < lines.count
                {
                    cursor += 1
                    svg += "\n" + lines[cursor]
                }
                blocks.append(.svg(svg))
                index = cursor + 1
                continue
            }

            if let task = line.firstMatch(of: /^(\s*)[-*+]\s+\[([ xX])\]\s+(.*)$/) {
                endParagraph()
                let checked = task.2.lowercased() == "x"
                blocks.append(
                    .taskItem(checked: checked, depth: task.1.count / 2, text: String(task.3)))
                index += 1
                continue
            }

            if let item = line.firstMatch(of: /^(\s*)([-*+]|\d+[.)])\s+(.*)$/) {
                endParagraph()
                let bullet = item.2.first?.isNumber == true ? String(item.2) : "•"
                blocks.append(.item(marker: bullet, depth: item.1.count / 2, text: String(item.3)))
                index += 1
                continue
            }

            if trimmed.hasPrefix(">") {
                endParagraph()
                let text = trimmed.dropFirst().trimmingCharacters(in: .whitespaces)
                if case .quote(let earlier) = blocks.last {
                    blocks[blocks.count - 1] = .quote(earlier + "\n" + text)
                } else {
                    blocks.append(.quote(text))
                }
                index += 1
                continue
            }

            if paragraph.isEmpty, case .item(let marker, let depth, let text) = blocks.last,
                line.hasPrefix(" ")
            {
                // An indented line right after a list item continues it.
                blocks[blocks.count - 1] = .item(
                    marker: marker, depth: depth, text: text + "\n" + trimmed)
                index += 1
                continue
            }

            if paragraph.isEmpty, case .taskItem(let checked, let depth, let text) = blocks.last,
                line.hasPrefix(" ")
            {
                blocks[blocks.count - 1] = .taskItem(
                    checked: checked, depth: depth, text: text + "\n" + trimmed)
                index += 1
                continue
            }

            appendLine(line)
            index += 1
        }
        endParagraph()
        return blocks
    }

    /// Inline markup as styled text; the source itself if it does not parse.
    /// Links are underlined and take the theme's accent; inline code is set
    /// in a monospace face on the code fill.
    static func inline(_ text: String) -> AttributedString {
        inline(text, theme: nil)
    }

    static func inline(_ text: String, theme: Theme?) -> AttributedString {
        let options = AttributedString.MarkdownParsingOptions(
            interpretedSyntax: .inlineOnlyPreservingWhitespace)
        guard var styled = try? AttributedString(markdown: text, options: options) else {
            return AttributedString(text)
        }
        for run in styled.runs {
            if run.inlinePresentationIntent?.contains(.code) == true {
                styled[run.range].font = .system(size: TextStyle.chat.size, design: .monospaced)
                if let theme { styled[run.range].backgroundColor = theme.codeBackground }
            }
            if run.link != nil {
                styled[run.range].underlineStyle = .single
                if let theme { styled[run.range].foregroundColor = theme.accent }
            }
        }
        return styled
    }

    /// The text without its markup on one line, for a notification body.
    static func plainText(_ source: String, limit: Int) -> String {
        let text = String(inline(source).characters)
            .split(whereSeparator: \.isWhitespace)
            .joined(separator: " ")
        return text.count > limit ? text.prefix(limit) + "…" : text
    }

    // MARK: - Images in a line

    private struct ImageMatch {
        let alt: String
        let source: String
        let range: Range<String.Index>
    }

    private static func imageMatches(in line: String) -> [ImageMatch] {
        var found: [ImageMatch] = []
        for match in line.matches(of: /!\[([^\]]*)\]\(([^)\s]+)(?:\s+"[^"]*")?\)/) {
            var source = String(match.2)
            if source.hasPrefix("<"), source.hasSuffix(">") {
                source = String(source.dropFirst().dropLast())
            }
            found.append(ImageMatch(alt: String(match.1), source: source, range: match.range))
        }
        for match in line.matches(of: /(?i)<img\b[^>]*>/) {
            let tag = String(match.0)
            guard let src = attribute("src", in: tag), !src.isEmpty else { continue }
            found.append(
                ImageMatch(alt: attribute("alt", in: tag) ?? "", source: src, range: match.range))
        }
        found.sort { $0.range.lowerBound < $1.range.lowerBound }
        return found
    }

    private static func attribute(_ name: String, in tag: String) -> String? {
        let pattern =
            "(?is)\\b" + NSRegularExpression.escapedPattern(for: name)
            + "\\s*=\\s*(\"([^\"]*)\"|'([^']*)'|([^\\s>]+))"
        guard let regex = try? NSRegularExpression(pattern: pattern) else { return nil }
        let range = NSRange(tag.startIndex..<tag.endIndex, in: tag)
        guard let match = regex.firstMatch(in: tag, range: range) else { return nil }
        for group in [2, 3, 4] {
            if let value = Range(match.range(at: group), in: tag), !value.isEmpty {
                return String(tag[value])
            }
        }
        return nil
    }

    // MARK: - Tables

    private static func tableStart(in lines: [String], at index: Int) -> Bool {
        guard index + 1 < lines.count else { return false }
        let header = lines[index].trimmingCharacters(in: .whitespaces)
        guard header.contains("|") else { return false }
        let separator = tableCells(lines[index + 1])
        let headers = tableCells(header)
        guard !headers.isEmpty, separator.count == headers.count else { return false }
        return separator.allSatisfy(isAlignmentCell)
    }

    private static func isAlignmentCell(_ cell: String) -> Bool {
        let trimmed = cell.trimmingCharacters(in: .whitespaces)
        guard !trimmed.isEmpty else { return false }
        var core = trimmed
        if core.hasPrefix(":") { core.removeFirst() }
        if core.hasSuffix(":") { core.removeLast() }
        return !core.isEmpty && core.allSatisfy { $0 == "-" }
    }

    private static func tableCells(_ line: String) -> [String] {
        var text = line.trimmingCharacters(in: .whitespaces)
        if text.hasPrefix("|") { text.removeFirst() }
        if text.hasSuffix("|") { text.removeLast() }
        var cells: [String] = []
        var current = ""
        var escaped = false
        for character in text {
            if escaped {
                current.append(character)
                escaped = false
            } else if character == "\\" {
                escaped = true
            } else if character == "|" {
                cells.append(current.trimmingCharacters(in: .whitespaces))
                current = ""
            } else {
                current.append(character)
            }
        }
        cells.append(current.trimmingCharacters(in: .whitespaces))
        return cells
    }

    private static func tableAlignments(from line: String, count: Int) -> [TableAlignment] {
        var result = tableCells(line).map { cell -> TableAlignment in
            let trimmed = cell.trimmingCharacters(in: .whitespaces)
            if trimmed.hasPrefix(":"), trimmed.hasSuffix(":") { return .center }
            if trimmed.hasSuffix(":") { return .trailing }
            return .leading
        }
        while result.count < count { result.append(.leading) }
        if result.count > count { result = Array(result.prefix(count)) }
        return result
    }

    private static func normalized(_ cells: [String], count: Int) -> [String] {
        var result = cells
        if result.count < count {
            result.append(contentsOf: repeatElement("", count: count - result.count))
        }
        if result.count > count { result = Array(result.prefix(count)) }
        return result
    }
}

/// Renders a bot's Markdown message: text, headings, code, tables, SVG and
/// images, each in the piece that suits it.
struct MarkdownView: View {
    let source: String
    /// The message this is, by its place in the conversation. With the
    /// number of a block it names that block, for a search to scroll to.
    let message: UInt64
    @Environment(\.theme) private var theme

    var body: some View {
        let blocks = Markdown.blocks(source)
        VStack(alignment: .leading, spacing: Space.x8) {
            ForEach(Array(blocks.enumerated()), id: \.offset) { index, block in
                view(for: block, part: index)
                    .id(MessagePart(seq: message, part: index))
            }
        }
        .textSelection(.enabled)
    }

    @ViewBuilder
    private func view(for block: Markdown.Block, part: Int) -> some View {
        switch block {
        case .paragraph(let text):
            MarkedText(Markdown.inline(text, theme: theme), part: part)
                .text(.chat)
        case .heading(let level, let text):
            MarkedText(Markdown.inline(text, theme: theme), part: part)
                .font(.system(size: headingSize(level), weight: .semibold))
                .padding(.top, level <= 2 ? Space.x4 : 0)
        case .code(let language, let text):
            CodeBlockView(language: language, code: text, part: part)
        case .table(let headers, let alignments, let rows):
            TableBlockView(headers: headers, alignments: alignments, rows: rows, part: part)
        case .svg(let svg):
            SVGBlockView(source: svg)
        case .image(let alt, let source):
            ChatImageView(alt: alt, source: source)
        case .taskItem(let checked, let depth, let text):
            HStack(alignment: .firstTextBaseline, spacing: Space.x8) {
                Image(systemName: checked ? "checkmark.square.fill" : "square")
                    .font(.system(size: TextStyle.body.size))
                    .foregroundStyle(checked ? theme.accent : theme.tertiary)
                MarkedText(Markdown.inline(text, theme: theme), part: part)
                    .foregroundStyle(checked ? theme.secondary : theme.ink)
            }
            .text(.chat)
            .padding(.leading, CGFloat(depth) * Space.x16)
        case .item(let marker, let depth, let text):
            HStack(alignment: .firstTextBaseline, spacing: Space.x8) {
                Text(marker)
                    .foregroundStyle(theme.secondary)
                    .monospacedDigit()
                MarkedText(Markdown.inline(text, theme: theme), part: part)
            }
            .text(.chat)
            .padding(.leading, CGFloat(depth) * Space.x16)
        case .quote(let text):
            MarkedText(Markdown.inline(text, theme: theme), part: part)
                .text(.chat)
                .foregroundStyle(theme.secondary)
                .padding(.leading, Space.x12)
                .overlay(alignment: .leading) { Line(vertical: true) }
        case .rule:
            Line()
        }
    }

    private func headingSize(_ level: Int) -> CGFloat {
        switch level {
        case 1: 18
        case 2: 16
        case 3: 15
        default: 14
        }
    }
}

// MARK: - Code

private struct CodeBlockView: View {
    @Environment(\.appLanguage) private var lang
    let language: String?
    let code: String
    let part: Int
    @Environment(\.theme) private var theme
    @ViewState private var copied = false

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: Space.x8) {
                Text(language?.uppercased() ?? lang.localized("CODE"))
                    .text(.label, .semibold)
                    .foregroundStyle(theme.secondary)
                Spacer(minLength: 0)
                Button {
                    copy()
                } label: {
                    Label(
                        copied ? lang.localized("Copied") : lang.localized("Copy"),
                        systemImage: copied ? "checkmark" : "doc.on.doc"
                    )
                    .labelStyle(.titleAndIcon)
                    .font(TextStyle.detail.font(.medium))
                }
                .buttonStyle(.plain)
                .foregroundStyle(theme.secondary)
                .help(lang.localized("Copy"))
            }
            .padding(.horizontal, Space.x12)
            .padding(.vertical, Space.x8)
            .background(theme.tabTray)
            Line()
            ScrollView(.horizontal, showsIndicators: true) {
                MarkedText(code, part: part)
                    .text(.mono)
                    .textSelection(.enabled)
                    .fixedSize(horizontal: true, vertical: false)
                    .padding(.horizontal, Space.x12)
                    .padding(.vertical, Space.x10)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
        .background(theme.codeBackground)
        .clipShape(RoundedRectangle(cornerRadius: Radius.control))
        .overlay(
            RoundedRectangle(cornerRadius: Radius.control)
                .strokeBorder(theme.line, lineWidth: Size.cardLine))
    }

    private func copy() {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(code, forType: .string)
        copied = true
        Task { @MainActor in
            try? await Task.sleep(nanoseconds: 1_500_000_000)
            copied = false
        }
    }
}

// MARK: - Tables

private struct TableBlockView: View {
    let headers: [String]
    let alignments: [TableAlignment]
    let rows: [[String]]
    let part: Int
    @Environment(\.theme) private var theme

    var body: some View {
        ScrollView(.horizontal, showsIndicators: true) {
            Grid(alignment: .topLeading, horizontalSpacing: 0, verticalSpacing: 0) {
                GridRow {
                    ForEach(headers.indices, id: \.self) { column in
                        cell(headers[column], column: column, header: true)
                    }
                }
                ForEach(rows.indices, id: \.self) { row in
                    GridRow {
                        ForEach(headers.indices, id: \.self) { column in
                            cell(value(row: row, column: column), column: column, header: false)
                        }
                    }
                }
            }
            .background(theme.cardFill)
            .clipShape(RoundedRectangle(cornerRadius: Radius.control))
            .overlay(
                RoundedRectangle(cornerRadius: Radius.control)
                    .strokeBorder(theme.line, lineWidth: Size.cardLine))
        }
    }

    private func value(row: Int, column: Int) -> String {
        guard row < rows.count, column < rows[row].count else { return "" }
        return rows[row][column]
    }

    private func cell(_ text: String, column: Int, header: Bool) -> some View {
        MarkedText(Markdown.inline(text, theme: theme), part: part)
            .font(TextStyle.chat.font(header ? .semibold : .regular))
            .foregroundStyle(header ? theme.ink : theme.secondary)
            .gridColumnAlignment(columnAlignment(column))
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: cellAlignment(column))
            .padding(.horizontal, Space.x12)
            .padding(.vertical, Space.x8)
            .background(header ? theme.tabTray : Color.clear)
            .overlay(alignment: .bottom) { Line() }
    }

    private func columnAlignment(_ column: Int) -> HorizontalAlignment {
        switch alignment(column) {
        case .leading: .leading
        case .center: .center
        case .trailing: .trailing
        }
    }

    private func cellAlignment(_ column: Int) -> Alignment {
        switch alignment(column) {
        case .leading: .topLeading
        case .center: .top
        case .trailing: .topTrailing
        }
    }

    private func alignment(_ column: Int) -> TableAlignment {
        column < alignments.count ? alignments[column] : .leading
    }
}

// MARK: - SVG

struct SVGBlockView: View {
    @Environment(\.appLanguage) private var lang
    let source: String
    @Environment(\.theme) private var theme
    @ViewState private var showSource = false
    @ViewState private var copied = false

    private var sanitized: String { SVGSanitizer.sanitize(source) }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: Space.x8) {
                Text("SVG")
                    .text(.label, .semibold)
                    .foregroundStyle(theme.secondary)
                Spacer(minLength: 0)
                Button(showSource ? lang.localized("Preview") : lang.localized("Source")) {
                    showSource.toggle()
                }
                .buttonStyle(.plain)
                .font(TextStyle.detail.font(.medium))
                .foregroundStyle(theme.secondary)
                .help(showSource ? lang.localized("Show preview") : lang.localized("Show source"))
                Button {
                    copy()
                } label: {
                    Label(
                        copied ? lang.localized("Copied") : lang.localized("Copy"),
                        systemImage: copied ? "checkmark" : "doc.on.doc"
                    )
                    .labelStyle(.titleAndIcon)
                    .font(TextStyle.detail.font(.medium))
                }
                .buttonStyle(.plain)
                .foregroundStyle(theme.secondary)
                .help(lang.localized("Copy"))
            }
            .padding(.horizontal, Space.x12)
            .padding(.vertical, Space.x8)
            .background(theme.tabTray)
            Line()
            if showSource {
                ScrollView(.horizontal, showsIndicators: true) {
                    MarkedText(sanitized)
                        .text(.mono)
                        .textSelection(.enabled)
                        .fixedSize(horizontal: true, vertical: false)
                        .padding(.horizontal, Space.x12)
                        .padding(.vertical, Space.x10)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            } else {
                SVGWebView(svg: sanitized, isDark: theme.isDark)
                    .frame(maxWidth: .infinity)
                    .padding(Space.x8)
            }
        }
        .background(theme.codeBackground)
        .clipShape(RoundedRectangle(cornerRadius: Radius.control))
        .overlay(
            RoundedRectangle(cornerRadius: Radius.control)
                .strokeBorder(theme.line, lineWidth: Size.cardLine))
    }

    private func copy() {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(source, forType: .string)
        copied = true
        Task { @MainActor in
            try? await Task.sleep(nanoseconds: 1_500_000_000)
            copied = false
        }
    }
}

/// A sandboxed, script-free web view for an SVG document. It is transparent,
/// non-scrolling and sized to the drawing's aspect ratio up to a sane height.
private struct SVGWebView: NSViewRepresentable {
    let svg: String
    let isDark: Bool

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeNSView(context: Context) -> WKWebView {
        let configuration = WKWebViewConfiguration()
        configuration.defaultWebpagePreferences.allowsContentJavaScript = false
        configuration.preferences.javaScriptCanOpenWindowsAutomatically = false
        configuration.websiteDataStore = .nonPersistent()
        let view = WKWebView(frame: .zero, configuration: configuration)
        view.underPageBackgroundColor = .clear
        view.wantsLayer = true
        view.layer?.backgroundColor = NSColor.clear.cgColor
        return view
    }

    func updateNSView(_ view: WKWebView, context: Context) {
        let html = page
        guard context.coordinator.lastHTML != html else { return }
        context.coordinator.lastHTML = html
        view.loadHTMLString(html, baseURL: nil)
    }

    func sizeThatFits(
        _ proposal: ProposedViewSize, nsView: WKWebView, context: Context
    ) -> CGSize? {
        guard let width = proposal.width, width > 0 else { return nil }
        let ratio = SVGMetrics.aspectRatio(of: svg)
        let height = min(420, max(80, width / max(ratio, 0.1)))
        return CGSize(width: width, height: height)
    }

    private var page: String {
        let ink = isDark ? "#F5F7FA" : "#0F1115"
        return """
            <!doctype html>
            <html><head>
            <meta charset="utf-8">
            <meta name="viewport" content="width=device-width, initial-scale=1">
            <style>
            html, body { margin: 0; padding: 0; background: transparent;
                         overflow: hidden; pointer-events: none; user-select: none; }
            body { display: flex; align-items: center; justify-content: center;
                   min-height: 100vh; color: \(ink); }
            svg { max-width: 100%; max-height: 100vh; height: auto; width: auto; }
            </style>
            </head><body>\(svg)</body></html>
            """
    }

    final class Coordinator {
        var lastHTML: String?
    }
}

private enum SVGMetrics {
    static func aspectRatio(of svg: String) -> CGFloat {
        if let match = svg.firstMatch(of: /(?i)viewBox\s*=\s*["']([^"']+)["']/) {
            let parts = match.1.split(whereSeparator: { $0 == " " || $0 == "," })
                .compactMap { Double($0) }
            if parts.count == 4, parts[2] > 0, parts[3] > 0 {
                return CGFloat(parts[2] / parts[3])
            }
        }
        let width = number(named: "width", in: svg)
        let height = number(named: "height", in: svg)
        if let width, let height, width > 0, height > 0 {
            return CGFloat(width / height)
        }
        return 16 / 9
    }

    private static func number(named name: String, in svg: String) -> Double? {
        let pattern = "(?i)\\b\(name)\\s*=\\s*[\"']([0-9.]+)"
        guard let regex = try? NSRegularExpression(pattern: pattern) else { return nil }
        let range = NSRange(svg.startIndex..<svg.endIndex, in: svg)
        guard let match = regex.firstMatch(in: svg, range: range),
            let value = Range(match.range(at: 1), in: svg)
        else { return nil }
        return Double(svg[value])
    }
}

private enum SVGSanitizer {
    static func sanitize(_ source: String) -> String {
        var text = source
        for pattern in [
            #"(?is)<script\b[^>]*>.*?</script\s*>"#,
            #"(?is)<script\b[^>]*/\s*>"#,
            #"(?is)<foreignObject\b[^>]*>.*?</foreignObject\s*>"#,
            #"(?is)<iframe\b[^>]*>.*?</iframe\s*>"#,
            #"(?is)\son[a-z]+\s*=\s*(?:"[^"]*"|'[^']*'|[^\s/>]+)"#,
            #"(?is)\bhref\s*=\s*["']\s*javascript:[^"']*["']"#,
        ] {
            text = text.replacingOccurrences(of: pattern, with: "", options: .regularExpression)
        }
        return text
    }
}

// MARK: - Images

private struct ChatImageView: View {
    @Environment(\.appLanguage) private var lang
    let alt: String
    let source: String
    @Environment(\.theme) private var theme
    @ViewState private var loaded: Loaded?
    @ViewState private var loading = false
    @ViewState private var failed = false
    @ViewState private var zoomed = false

    private enum Loaded {
        case image(NSImage)
        case svg(String)
    }

    private static let imageExtensions: Set<String> = [
        "png", "jpg", "jpeg", "gif", "webp", "heic", "tiff", "bmp", "svg",
    ]

    var body: some View {
        VStack(alignment: .leading, spacing: Space.x6) {
            content
            if !alt.isEmpty {
                Text(alt)
                    .text(.detail)
                    .foregroundStyle(theme.secondary)
            }
        }
        .task(id: source) { await load() }
    }

    @ViewBuilder private var content: some View {
        if let loaded {
            switch loaded {
            case .image(let image):
                Image(nsImage: image)
                    .resizable()
                    .aspectRatio(contentMode: .fit)
                    .frame(maxWidth: .infinity, maxHeight: 360)
                    .clipShape(RoundedRectangle(cornerRadius: Radius.control))
                    .overlay(
                        RoundedRectangle(cornerRadius: Radius.control)
                            .strokeBorder(theme.line, lineWidth: Size.cardLine))
                    .contentShape(RoundedRectangle(cornerRadius: Radius.control))
                    .onTapGesture { zoomed = true }
                    .popover(isPresented: $zoomed) {
                        Image(nsImage: image)
                            .resizable()
                            .aspectRatio(contentMode: .fit)
                            .frame(minWidth: 240, maxWidth: 900, maxHeight: 700)
                            .padding(Space.x12)
                            .background(theme.background)
                    }
            case .svg(let svg):
                SVGBlockView(source: svg)
            }
        } else if loading {
            HStack(spacing: Space.x8) {
                Spinner()
                Text(lang.localized("Loading image…"))
                    .text(.detail)
                    .foregroundStyle(theme.secondary)
            }
            .frame(maxWidth: .infinity, minHeight: 80, alignment: .center)
            .background(theme.codeBackground, in: RoundedRectangle(cornerRadius: Radius.control))
            .overlay(
                RoundedRectangle(cornerRadius: Radius.control)
                    .strokeBorder(theme.line, lineWidth: Size.cardLine))
        } else if failed {
            fallback
        }
    }

    private var fallback: some View {
        HStack(alignment: .top, spacing: Space.x8) {
            Image(systemName: "photo")
                .foregroundStyle(theme.tertiary)
            VStack(alignment: .leading, spacing: Space.x2) {
                Text(alt.isEmpty ? lang.localized("Could not load image") : alt)
                    .text(.body)
                    .foregroundStyle(theme.secondary)
                Text(source)
                    .text(.detail)
                    .foregroundStyle(theme.tertiary)
                    .lineLimit(2)
                    .truncationMode(.middle)
            }
            Spacer(minLength: 0)
        }
        .padding(Space.x12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(theme.codeBackground, in: RoundedRectangle(cornerRadius: Radius.control))
        .overlay(
            RoundedRectangle(cornerRadius: Radius.control)
                .strokeBorder(theme.line, lineWidth: Size.cardLine))
    }

    private func load() async {
        loaded = nil
        failed = false
        loading = false
        let trimmed = source.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.lowercased().hasPrefix("data:") {
            loadDataURI(trimmed)
            return
        }
        if let url = localURL(from: trimmed) {
            await loadLocal(url)
            return
        }
        if let url = URL(string: trimmed),
            let scheme = url.scheme?.lowercased(), scheme == "http" || scheme == "https"
        {
            await loadRemote(url)
            return
        }
        failed = true
    }

    private func loadDataURI(_ source: String) {
        guard let comma = source.firstIndex(of: ",") else {
            failed = true
            return
        }
        let header = source[..<comma].lowercased()
        let payload = String(source[source.index(after: comma)...])
        guard header.contains(";base64"),
            let data = Data(base64Encoded: payload, options: .ignoreUnknownCharacters)
        else {
            failed = true
            return
        }
        if header.contains("svg")
            || String(data: data, encoding: .utf8)?.lowercased().contains("<svg") == true
        {
            if let text = String(data: data, encoding: .utf8) {
                loaded = .svg(text)
            } else {
                failed = true
            }
        } else if let image = NSImage(data: data) {
            loaded = .image(image)
        } else {
            failed = true
        }
    }

    private func loadLocal(_ url: URL) async {
        guard FileManager.default.fileExists(atPath: url.path) else {
            failed = true
            return
        }
        let ext = url.pathExtension.lowercased()
        guard Self.imageExtensions.contains(ext) else {
            failed = true
            return
        }
        loading = true
        do {
            let data = try await Task.detached(priority: .userInitiated) {
                try Data(contentsOf: url)
            }.value
            guard !Task.isCancelled else { return }
            loading = false
            if ext == "svg" {
                if let text = String(data: data, encoding: .utf8) {
                    loaded = .svg(text)
                } else {
                    failed = true
                }
            } else if let image = NSImage(data: data) {
                loaded = .image(image)
            } else {
                failed = true
            }
        } catch {
            guard !Task.isCancelled else { return }
            loading = false
            failed = true
        }
    }

    private func loadRemote(_ url: URL) async {
        let key = url.absoluteString as NSString
        if let cached = ImageCache.shared.image(for: key) {
            loaded = .image(cached)
            return
        }
        loading = true
        do {
            let (data, response) = try await URLSession.shared.data(from: url)
            guard !Task.isCancelled else { return }
            loading = false
            if let http = response as? HTTPURLResponse, !(200..<300).contains(http.statusCode) {
                failed = true
                return
            }
            if url.pathExtension.lowercased() == "svg",
                let text = String(data: data, encoding: .utf8),
                text.range(of: "<svg", options: .caseInsensitive) != nil
            {
                loaded = .svg(text)
                return
            }
            guard let image = NSImage(data: data) else {
                failed = true
                return
            }
            ImageCache.shared.set(image, for: key)
            loaded = .image(image)
        } catch {
            guard !Task.isCancelled else { return }
            loading = false
            failed = true
        }
    }

    private func localURL(from source: String) -> URL? {
        if source.lowercased().hasPrefix("file://") {
            return URL(string: source)
        }
        if source.hasPrefix("/") || source.hasPrefix("~") {
            return URL(fileURLWithPath: (source as NSString).expandingTildeInPath)
        }
        return nil
    }
}

@MainActor
private final class ImageCache {
    static let shared = ImageCache()
    private let cache = NSCache<NSString, NSImage>()

    private init() {
        cache.countLimit = 64
    }

    func image(for key: NSString) -> NSImage? {
        cache.object(forKey: key)
    }

    func set(_ image: NSImage, for key: NSString) {
        cache.setObject(image, forKey: key)
    }
}
