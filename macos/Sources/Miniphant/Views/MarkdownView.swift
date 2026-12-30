import AppKit
import MphantFFI
import SwiftUI

/// How a table column's text sits under its header.
enum TableAlignment: Equatable, Sendable {
    case leading
    case center
    case trailing
}

/// The Markdown an agent writes, cut into blocks. Foundation renders the inline
/// markup (bold, italic, code, links); blocks are found here, because
/// SwiftUI's own Markdown support stops at inline text. Formulas are taken out
/// first, as their signs would read as markup, and marks left in their places.
enum Markdown {
    indirect enum Block: Equatable, Sendable {
        case paragraph(String)
        case heading(level: Int, text: String)
        /// A code block, with the language it was tagged as.
        case code(language: String?, text: String)
        /// A GFM pipe table with its header, column alignments and rows.
        case table(headers: [String], alignments: [TableAlignment], rows: [[String]])
        /// A raw or fenced SVG document, once it is complete.
        case svg(String)
        /// A formula on a line of its own, as LaTeX.
        case math(String)
        /// A Markdown or HTML image.
        case image(alt: String, source: String)
        case list([Item])
        case quote([Block])
        case rule
    }

    struct Item: Equatable, Sendable {
        enum Marker: Equatable, Sendable {
            case bullet
            /// As written, e.g. `3.`.
            case number(String)
            case task(done: Bool)
        }

        let marker: Marker
        let blocks: [Block]
    }

    struct Formula: Equatable, Sendable {
        let latex: String
        let display: Bool

        /// As Markdown, for the clipboard and for what cannot be drawn.
        var source: String { display ? "$$\(latex)$$" : "$\(latex)$" }
    }

    struct Document: Equatable, Sendable {
        var blocks: [Block] = []
        /// What the marks in the text stand for, by their numbers (`parts`).
        var formulas: [Formula] = []

        /// The code in it, also in its lists and quotes, in order: code blocks,
        /// drawings and formulas on lines of their own.
        var code: [String] { Markdown.code(in: blocks) }
    }

    static func document(_ source: String) -> Document {
        document(pieces: markdownPieces(markdown: source))
    }

    private static func code(in blocks: [Block]) -> [String] {
        blocks.flatMap { block -> [String] in
            switch block {
            case .code(_, let text), .svg(let text), .math(let text): [text]
            case .list(let items): items.flatMap { code(in: $0.blocks) }
            case .quote(let blocks): code(in: blocks)
            case .paragraph, .heading, .table, .image, .rule: []
            }
        }
    }

    static func document(pieces: [MarkdownPiece]) -> Document {
        var formulas: [Formula] = []
        var text = ""
        for piece in pieces {
            switch piece {
            case .text(let part): text += part
            case .math(let latex, let display):
                text += "\(markStart)\(formulas.count)\(markEnd)"
                formulas.append(Formula(latex: latex, display: display))
            }
        }
        let lines = text.replacingOccurrences(of: "\r\n", with: "\n")
            .components(separatedBy: "\n")
        return Document(blocks: blocks(lines, formulas: formulas), formulas: formulas)
    }

    // MARK: - Marks of formulas

    /// Characters for private use around a formula's number.
    private static let markStart: Character = "\u{E0F0}"
    private static let markEnd: Character = "\u{E0F1}"

    static func hasFormula(_ text: String) -> Bool { text.contains(markStart) }

    /// Those that stand in a text, under their numbers: a formula the message
    /// got since is none of an earlier paragraph's.
    static func formulas(in text: String, of all: [Formula]) -> ArraySlice<Formula> {
        guard !all.isEmpty, hasFormula(text) else { return [] }
        let numbers = text.split(separator: markStart)
            .compactMap { part in part.firstIndex(of: markEnd).flatMap { Int(part[..<$0]) } }
            .filter(all.indices.contains)
        guard let first = numbers.min(), let last = numbers.max() else { return [] }
        return all[first...last]
    }

    /// A text cut where formulas stand in it.
    enum Part<Text> {
        case text(Text)
        case formula(Formula)
    }

    static func parts(
        _ text: AttributedString, formulas: ArraySlice<Formula>
    ) -> [Part<AttributedString>] {
        var parts: [Part<AttributedString>] = []
        var rest = text[text.startIndex...]
        while let start = rest.characters.firstIndex(of: markStart),
            let end = rest.characters[start...].firstIndex(of: markEnd)
        {
            let digits = String(rest.characters[rest.characters.index(after: start)..<end])
            if start > rest.startIndex {
                parts.append(.text(AttributedString(rest[rest.startIndex..<start])))
            }
            if let number = Int(digits), formulas.indices.contains(number) {
                parts.append(.formula(formulas[number]))
            }
            rest = rest[rest.characters.index(after: end)...]
        }
        if !rest.characters.isEmpty { parts.append(.text(AttributedString(rest))) }
        return parts
    }

    /// The formula a line consists of, when it is one for display.
    private static func formula(alone line: Substring, _ formulas: [Formula]) -> Formula? {
        guard line.first == markStart, line.last == markEnd,
            let number = Int(line.dropFirst().dropLast()), formulas.indices.contains(number),
            formulas[number].display
        else { return nil }
        return formulas[number]
    }

    // MARK: - Blocks

    /// A line without the blanks around it, and how far it is indented.
    private struct Trimmed {
        let indent: Int
        let text: Substring

        init(_ line: String) {
            var indent = 0
            var from = line.startIndex
            while from < line.endIndex {
                if line[from] == " " {
                    indent += 1
                } else if line[from] == "\t" {
                    indent += 4 - indent % 4
                } else {
                    break
                }
                from = line.index(after: from)
            }
            var to = line.endIndex
            while to > from, line[line.index(before: to)].isWhitespace {
                to = line.index(before: to)
            }
            self.indent = indent
            text = line[from..<to]
        }
    }

    private static func dropIndent(_ line: String, _ count: Int) -> String {
        var left = count
        var from = line.startIndex
        while left > 0, from < line.endIndex {
            if line[from] == " " {
                left -= 1
            } else if line[from] == "\t" {
                left -= 4
            } else {
                break
            }
            from = line.index(after: from)
        }
        return String(repeating: " ", count: max(0, -left)) + line[from...]
    }

    private static func blocks(_ lines: [String], formulas: [Formula]) -> [Block] {
        var blocks: [Block] = []
        var paragraph: [String] = []
        func endParagraph() {
            guard !paragraph.isEmpty else { return }
            blocks += cutImages(paragraph.joined(separator: "\n"))
            paragraph = []
        }

        var index = 0
        while index < lines.count {
            let line = lines[index]
            let trimmed = Trimmed(line)
            let text = trimmed.text

            if text.isEmpty {
                endParagraph()
                index += 1
                continue
            }

            if paragraph.isEmpty, trimmed.indent >= 4 {
                var code: [String] = []
                while index < lines.count {
                    let next = Trimmed(lines[index])
                    guard next.text.isEmpty || next.indent >= 4 else { break }
                    code.append(dropIndent(lines[index], 4))
                    index += 1
                }
                while code.last?.allSatisfy(\.isWhitespace) == true { code.removeLast() }
                blocks.append(.code(language: nil, text: code.joined(separator: "\n")))
                continue
            }

            if let fence = Fence(text) {
                endParagraph()
                var code: [String] = []
                index += 1
                while index < lines.count {
                    let next = Trimmed(lines[index])
                    index += 1
                    if fence.isClosed(by: next.text) { break }
                    code.append(dropIndent(lines[index - 1], trimmed.indent))
                }
                let body = code.joined(separator: "\n")
                blocks.append(
                    isSVG(body, language: fence.language)
                        ? .svg(body) : .code(language: fence.language, text: body))
                continue
            }

            if let formula = formula(alone: text, formulas) {
                endParagraph()
                blocks.append(.math(formula.latex))
                index += 1
                continue
            }

            if let heading = heading(text) {
                endParagraph()
                blocks.append(heading)
                index += 1
                continue
            }

            // A line under a single line of text makes it a heading.
            if paragraph.count == 1, text.count >= 3,
                text.allSatisfy({ $0 == "=" }) || text.allSatisfy({ $0 == "-" })
            {
                blocks.append(.heading(level: text.first == "=" ? 1 : 2, text: paragraph[0]))
                paragraph = []
                index += 1
                continue
            }

            if isRule(text) {
                endParagraph()
                blocks.append(.rule)
                index += 1
                continue
            }

            if let alignments = tableStart(lines, at: index) {
                endParagraph()
                let headers = tableCells(text)
                index += 2
                var rows: [[String]] = []
                while index < lines.count {
                    let row = Trimmed(lines[index]).text
                    guard row.contains("|") else { break }
                    let cells = tableCells(row).prefix(headers.count)
                    rows.append(
                        Array(cells) + repeatElement("", count: headers.count - cells.count))
                    index += 1
                }
                blocks.append(.table(headers: headers, alignments: alignments, rows: rows))
                continue
            }

            if text.prefix(4).lowercased() == "<svg",
                let end = lines[index...].firstIndex(where: {
                    $0.range(of: "</svg>", options: .caseInsensitive) != nil
                })
            {
                endParagraph()
                blocks.append(.svg(lines[index...end].joined(separator: "\n")))
                index = end + 1
                continue
            }

            if let marker = ListMarker(trimmed), paragraph.isEmpty || marker.interrupts {
                endParagraph()
                let item = item(marker, lines: lines, at: &index, formulas: formulas)
                if case .list(let items) = blocks.last {
                    blocks[blocks.count - 1] = .list(items + [item])
                } else {
                    blocks.append(.list([item]))
                }
                continue
            }

            if text.first == ">" {
                endParagraph()
                var quoted: [String] = []
                while index < lines.count {
                    let next = Trimmed(lines[index])
                    if next.text.first == ">" {
                        let inner = next.text.dropFirst()
                        quoted.append(String(inner.first == " " ? inner.dropFirst() : inner))
                    } else if goesOn(next, after: quoted) {
                        quoted.append(String(next.text))
                    } else {
                        break
                    }
                    index += 1
                }
                blocks.append(.quote(self.blocks(quoted, formulas: formulas)))
                continue
            }

            paragraph.append(String(text))
            index += 1
        }
        endParagraph()
        return blocks
    }

    private struct Fence {
        let sign: Character
        let length: Int
        let language: String?

        init?(_ line: Substring) {
            guard let sign = line.first, sign == "`" || sign == "~" else { return nil }
            let rest = line.drop { $0 == sign }
            length = line.count - rest.count
            guard length >= 3, sign == "~" || !rest.contains("`") else { return nil }
            self.sign = sign
            language = rest.split(whereSeparator: \.isWhitespace).first.map(String.init)
        }

        func isClosed(by line: Substring) -> Bool {
            line.count >= length && line.allSatisfy { $0 == sign }
        }
    }

    private static func isSVG(_ code: String, language: String?) -> Bool {
        guard let language = language?.lowercased(), ["svg", "xml", "html"].contains(language)
        else { return false }
        let text = code.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        return text.hasSuffix("</svg>") && (text.hasPrefix("<svg") || text.hasPrefix("<?xml"))
    }

    private static func heading(_ line: Substring) -> Block? {
        let rest = line.drop { $0 == "#" }
        let level = line.count - rest.count
        guard (1...6).contains(level), rest.isEmpty || rest.first!.isWhitespace else { return nil }
        var text = rest.trimmingCharacters(in: .whitespaces)
        // Signs may close it too: `## Title ##`.
        let open = text.reversed().drop { $0 == "#" }
        if open.isEmpty || open.first == " " {
            text = String(open.reversed()).trimmingCharacters(in: .whitespaces)
        }
        return .heading(level: level, text: text)
    }

    private static func isRule(_ line: Substring) -> Bool {
        guard let sign = line.first, "-*_".contains(sign) else { return false }
        return line.allSatisfy { $0 == sign || $0 == " " } && line.filter { $0 == sign }.count >= 3
    }

    // MARK: - Lists

    private struct ListMarker {
        let marker: Item.Marker
        let indent: Int
        /// Where the item's text begins.
        let content: Int
        let text: String
        /// Whether it ends a paragraph above it: `1986. A year` does not.
        let interrupts: Bool

        init?(_ line: Trimmed) {
            guard let first = line.text.first else { return nil }
            let rest: Substring
            var marker: Item.Marker
            if "-*+•".contains(first) {
                rest = line.text.dropFirst()
                marker = .bullet
            } else {
                let digits = line.text.prefix { ("0"..."9").contains($0) }
                let after = line.text.dropFirst(digits.count)
                guard (1...9).contains(digits.count), after.first == "." || after.first == ")"
                else { return nil }
                rest = after.dropFirst()
                marker = .number(String(line.text[..<rest.startIndex]))
            }
            guard rest.isEmpty || rest.first!.isWhitespace else { return nil }
            var text = rest.drop(while: \.isWhitespace)
            let blanks = rest.count - text.count
            let width = line.text.count - rest.count
            interrupts =
                !text.isEmpty
                && (width == 1 || line.text.hasPrefix("1.") || line.text.hasPrefix("1)"))
            if text.first == "[", let state = text.dropFirst().first, " xX".contains(state),
                text.dropFirst(2).first == "]", text.dropFirst(3).first?.isWhitespace ?? true
            {
                marker = .task(done: state != " ")
                text = text.dropFirst(3).drop(while: \.isWhitespace)
            }
            self.marker = marker
            indent = line.indent
            content = line.indent + width + (blanks == 0 || blanks > 4 ? 1 : blanks)
            self.text = String(text)
        }
    }

    /// Reads an item with everything indented under it.
    private static func item(
        _ marker: ListMarker, lines: [String], at index: inout Int, formulas: [Formula]
    ) -> Item {
        var inner = [marker.text]
        // Agents indent what is under `1.` by two as often as by three.
        var strip: Int?
        index += 1
        while index < lines.count {
            let next = Trimmed(lines[index])
            if next.text.isEmpty {
                // Blank lines are the item's when something of it follows.
                guard
                    let after = lines[index...].lazy.map(Trimmed.init).first(where: {
                        !$0.text.isEmpty
                    }),
                    after.indent >= min(marker.content, marker.indent + 2)
                else { break }
                inner.append("")
            } else if next.indent >= min(marker.content, marker.indent + 2) {
                let drop = strip ?? min(next.indent, marker.content)
                strip = drop
                inner.append(dropIndent(lines[index], drop))
            } else if goesOn(next, after: inner) {
                inner.append(String(next.text))
            } else {
                break
            }
            index += 1
        }
        return Item(marker: marker.marker, blocks: blocks(inner, formulas: formulas))
    }

    /// Whether a line that is not marked as part of an item or a quote still
    /// goes on with its paragraph.
    private static func goesOn(_ line: Trimmed, after lines: [String]) -> Bool {
        guard let last = lines.last.map(Trimmed.init), !last.text.isEmpty, !line.text.isEmpty else {
            return false
        }
        func isText(_ line: Trimmed) -> Bool {
            Fence(line.text) == nil && heading(line.text) == nil && !isRule(line.text)
                && line.text.first != ">" && line.text.first != "|"
        }
        // Nothing goes on inside an open code block.
        let fences = lines.count { Fence(Trimmed($0).text) != nil }
        return fences % 2 == 0 && isText(last) && isText(line) && ListMarker(line) == nil
    }

    // MARK: - Tables

    private static func tableStart(_ lines: [String], at index: Int) -> [TableAlignment]? {
        guard index + 1 < lines.count, lines[index].contains("|"),
            lines[index + 1].contains("-")
        else { return nil }
        let cells = tableCells(Trimmed(lines[index + 1]).text)
        guard cells.count == tableCells(Trimmed(lines[index]).text).count else { return nil }
        var alignments: [TableAlignment] = []
        for cell in cells {
            let left = cell.hasPrefix(":")
            let right = cell.count > 1 && cell.hasSuffix(":")
            let dashes = cell.dropFirst(left ? 1 : 0).dropLast(right ? 1 : 0)
            guard !dashes.isEmpty, dashes.allSatisfy({ $0 == "-" }) else { return nil }
            alignments.append(right ? (left ? .center : .trailing) : .leading)
        }
        return alignments
    }

    /// A row's cells. `\|` is a bar in a cell, in inline code too.
    private static func tableCells(_ line: Substring) -> [String] {
        var cells: [String] = []
        var cell = ""
        var escaped = false
        for character in line.first == "|" ? line.dropFirst() : line {
            if character == "|", !escaped {
                cells.append(cell.trimmingCharacters(in: .whitespaces))
                cell = ""
            } else {
                if character == "|" { cell.removeLast() }
                cell.append(character)
            }
            escaped = character == "\\" && !escaped
        }
        let last = cell.trimmingCharacters(in: .whitespaces)
        if !last.isEmpty || cells.isEmpty { cells.append(last) }
        return cells
    }

    // MARK: - Images

    /// A paragraph, cut where images stand in it: they are blocks here.
    private static func cutImages(_ text: String) -> [Block] {
        guard text.contains("![") || text.range(of: "<img", options: .caseInsensitive) != nil
        else { return [.paragraph(text)] }
        let code = codeSpans(in: text)
        var blocks: [Block] = []
        var from = text.startIndex
        func addText(upTo end: String.Index) {
            let part = text[from..<end].trimmingCharacters(in: .whitespacesAndNewlines)
            if !part.isEmpty { blocks.append(.paragraph(part)) }
        }
        // A picture alone, one that is a link, or a tag.
        let images =
            /\[!\[([^\]]*)\]\(([^)\s]+)[^)]*\)\]\([^)]*\)|!\[([^\]]*)\]\((<[^>]+>|[^)\s]+)(?:\s+["'][^)]*)?\)|<[iI][mM][gG]\b[^>]*>/
        for match in text.matches(of: images) {
            guard !code.contains(where: { $0.overlaps(match.range) }) else { continue }
            var alt = String(match.1 ?? match.3 ?? "")
            var source = (match.2 ?? match.4).map(String.init)
            if let path = source, path.first == "<", path.last == ">" {
                // A path with blanks in it.
                source = String(path.dropFirst().dropLast())
            } else if source == nil {
                let tag = String(match.0)
                source = attribute("src", in: tag)
                alt = attribute("alt", in: tag) ?? ""
            }
            guard let source else { continue }
            addText(upTo: match.range.lowerBound)
            blocks.append(.image(alt: alt, source: source))
            from = match.range.upperBound
        }
        addText(upTo: text.endIndex)
        return blocks
    }

    private static func codeSpans(in text: String) -> [Range<String.Index>] {
        text.matches(of: /(`+)[^`]+\1/).map(\.range)
    }

    private static func attribute(_ name: String, in tag: String) -> String? {
        let pattern = "(?i)\\b\(name)\\s*=\\s*(?:\"([^\"]*)\"|'([^']*)'|([^\\s>]+))"
        guard let regex = try? NSRegularExpression(pattern: pattern),
            let match = regex.firstMatch(
                in: tag, range: NSRange(tag.startIndex..<tag.endIndex, in: tag))
        else { return nil }
        for group in 1...3 {
            if let value = Range(match.range(at: group), in: tag), !value.isEmpty {
                return String(tag[value])
            }
        }
        return nil
    }

    // MARK: - Inline text

    /// Inline markup as styled text; the source itself if it does not parse.
    static func inline(_ text: String) -> AttributedString {
        let options = AttributedString.MarkdownParsingOptions(
            interpretedSyntax: .inlineOnlyPreservingWhitespace)
        let source = loosened(
            text.replacing(/<[bB][rR]\s*\/?>/, with: "\n"))
        guard var styled = try? AttributedString(markdown: source, options: options) else {
            return AttributedString(text)
        }
        while let blank = styled.characters.firstIndex(of: wedge) {
            styled.removeSubrange(blank..<styled.characters.index(after: blank))
        }
        linkAddresses(in: &styled)
        linkPages(in: &styled)
        return styled
    }

    /// What names a page of the session's machine is a link: `localhost:5173` without
    /// more, and in code an address or an HTML file, as agents write them.
    private static func linkPages(in text: inout AttributedString) {
        let runs = text.runs.filter { $0.link == nil }
        for run in runs {
            let code = run.inlinePresentationIntent?.contains(.code) == true
            linkPages(in: &text, run.range, code: code)
        }
    }

    /// The same in a piece of it, or in output that is no Markdown.
    static func linkPages(
        in text: inout AttributedString, _ range: Range<AttributedString.Index>, code: Bool
    ) {
        let plain = String(text[range].characters)
        // Most say nothing of the kind.
        guard ["localhost:", "0.0.", "[::", ".htm"].contains(where: plain.contains) else { return }
        for span in deskPageSpans(text: plain, code: code) {
            let link =
                URL(string: span.link)
                ?? span.link.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed)
                .flatMap(URL.init(string:))
            let start = text.characters.index(range.lowerBound, offsetBy: Int(span.start))
            let end = text.characters.index(start, offsetBy: Int(span.end - span.start))
            text[start..<end].link = link
        }
    }

    /// A blank nobody writes, for `loosened`.
    private static let wedge: Character = "\u{205F}"

    /// Markdown's rules for `**` count on blanks between words: in
    /// `**「強調」**です` they see no end of the bold text. A blank beside such a
    /// sign, taken out again after parsing, makes it one.
    private static func loosened(_ text: String) -> String {
        guard text.contains("**"), !text.utf8.allSatisfy({ $0 < 0x80 }) else { return text }
        let characters = Array(text)
        func isLoose(_ character: Character?) -> Bool {
            guard let character else { return true }
            return character.isWhitespace || character.isPunctuation || character.isSymbol
        }
        var result = ""
        var inCode = false
        var open = false
        var index = 0
        while index < characters.count {
            let character = characters[index]
            let isBold =
                !inCode && character == "*" && index + 1 < characters.count
                && characters[index + 1] == "*"
            guard isBold else {
                if character == "`" { inCode.toggle() }
                result.append(character)
                index += 1
                continue
            }
            let before = index > 0 ? characters[index - 1] : nil
            let after = index + 2 < characters.count ? characters[index + 2] : nil
            if open {
                result += "**"
                if isLoose(before), !isLoose(after) { result.append(wedge) }
            } else {
                if isLoose(after), !isLoose(before) { result.append(wedge) }
                result += "**"
            }
            open.toggle()
            index += 2
        }
        return result
    }

    /// Addresses written without markup are links too, up to where they end.
    private static func linkAddresses(in text: inout AttributedString) {
        let plain = String(text.characters)
        guard plain.contains("://") else { return }
        // Foundation finds most itself, but not where one ends in Japanese,
        // which has no blanks between words: `https://a.b/c。次の文`.
        for run in text.runs where run.link != nil {
            let shown = String(text[run.range].characters)
            if shown.hasPrefix("http"), shown.contains(where: { "、。，．「」『』（）【】".contains($0) }) {
                text[run.range].link = nil
            }
        }
        for match in plain.matches(of: /https?:\/\/[^\s<>"'`、。，．「」『』（）【】\u{E0F0}]+/) {
            var address = plain[match.range]
            // What ends the sentence around it is not part of it.
            while let last = address.last,
                ".,:;!?*".contains(last)
                    || (last == ")"
                        && address.count(where: { $0 == ")" })
                            > address.count(where: { $0 == "(" }))
            { address.removeLast() }
            guard let url = URL(string: String(address)) else { continue }
            let start = text.characters.index(
                text.startIndex,
                offsetBy: plain.distance(from: plain.startIndex, to: address.startIndex))
            let end = text.characters.index(start, offsetBy: address.count)
            let known = text[start..<end].runs.contains {
                $0.link != nil || $0.inlinePresentationIntent?.contains(.code) == true
            }
            if !known { text[start..<end].link = url }
        }
    }

    /// The text without its markup on one line, for a notification's body.
    static func plainText(_ source: String, limit: Int) -> String {
        let text = String(inline(source).characters)
            .split(whereSeparator: \.isWhitespace)
            .joined(separator: " ")
        return text.count > limit ? text.prefix(limit) + "…" : text
    }
}

extension AttributedString {
    /// Draws the pages of the session's machine that code or an output names as links.
    @MainActor
    mutating func linkPages(in theme: Theme) {
        Markdown.linkPages(in: &self, startIndex..<endIndex, code: false)
        for run in runs where run.link != nil {
            self[run.range].underlineStyle = .single
            self[run.range].foregroundColor = theme.accent
        }
    }
}

// MARK: - The message

/// Renders a message's Markdown: text, headings, lists, code, tables,
/// formulas, SVG and images, each in the piece that suits it. Links go to the
/// environment's `openURL`; pictures of the session come from its
/// `markdownImages`.
struct MarkdownView: View {
    let document: Markdown.Document

    var body: some View {
        BlocksView(blocks: document.blocks, formulas: document.formulas)
            .textSelection(.enabled)
    }
}

private struct BlocksView: View {
    let blocks: [Markdown.Block]
    let formulas: [Markdown.Formula]
    var quiet = false
    var spacing = Space.x8
    @Environment(\.theme) private var theme

    var body: some View {
        VStack(alignment: .leading, spacing: spacing) {
            ForEach(Array(blocks.enumerated()), id: \.offset) { index, block in
                view(for: block, first: index == 0)
            }
        }
    }

    @ViewBuilder
    private func view(for block: Markdown.Block, first: Bool) -> some View {
        switch block {
        case .paragraph(let text):
            InlineText(text: text, formulas: formulas, quiet: quiet)
        case .heading(let level, let text):
            InlineText(
                text: text, formulas: formulas, size: Self.headingSize(level), heavy: true,
                quiet: quiet
            )
            .padding(.top, first ? 0 : level <= 2 ? Space.x8 : Space.x4)
            .accessibilityAddTraits(.isHeader)
        case .code(let language, let text):
            CodeBlockView(language: language, code: text)
        case .table(let headers, let alignments, let rows):
            TableBlockView(
                headers: headers, alignments: alignments, rows: rows, formulas: formulas)
        case .svg(let svg):
            SVGBlockView(source: svg)
        case .math(let latex):
            MathBlockView(formula: .init(latex: latex, display: true))
        case .image(let alt, let source):
            ImageBlockView(alt: alt, source: source)
        case .list(let items):
            VStack(alignment: .leading, spacing: Space.x4) {
                ForEach(Array(items.enumerated()), id: \.offset) { _, item in
                    ItemView(item: item, formulas: formulas, quiet: quiet)
                }
            }
        case .quote(let blocks):
            BlocksView(blocks: blocks, formulas: formulas, quiet: true)
                .padding(.leading, Space.x14)
                .overlay(alignment: .leading) {
                    Rectangle().fill(theme.line).frame(width: Space.x2)
                }
        case .rule:
            Line().padding(.vertical, Space.x8)
        }
    }

    private static func headingSize(_ level: Int) -> CGFloat {
        switch level {
        case 1: 18
        case 2: 16
        case 3: 15
        default: TextStyle.chat.size
        }
    }
}

private struct ItemView: View {
    let item: Markdown.Item
    let formulas: [Markdown.Formula]
    let quiet: Bool
    @Environment(\.theme) private var theme
    @Environment(\.appLanguage) private var lang

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: Space.x8) {
            marker
                .frame(minWidth: Space.x16, alignment: .trailing)
            BlocksView(
                blocks: item.blocks, formulas: formulas,
                quiet: quiet || item.marker == .task(done: true), spacing: Space.x4)
        }
    }

    @ViewBuilder private var marker: some View {
        switch item.marker {
        case .bullet:
            Text("•").text(.chat).foregroundStyle(theme.secondary)
        case .number(let number):
            Text(number).monospacedDigit().text(.chat).foregroundStyle(theme.secondary)
        case .task(let done):
            Icon(
                done ? .circleCheck : .circle, size: TextStyle.chat.size,
                label: done ? lang.t("done", "完了") : lang.t("to do", "未完了")
            )
            .foregroundStyle(done ? theme.ink : theme.tertiary)
            // It stands on the line as a letter does.
            .alignmentGuide(.firstTextBaseline) { $0[.bottom] - 2 }
        }
    }
}

// MARK: - Inline text

/// A paragraph, a heading, a cell: text with inline markup, and with formulas
/// on its baseline. SwiftUI leaves it alone while others are written, as it can
/// compare all it holds; an object made with each would always be another.
private struct InlineText: View {
    private let text: String
    private let formulas: ArraySlice<Markdown.Formula>
    private let size: CGFloat
    private let heavy: Bool
    private let quiet: Bool
    @Environment(\.theme) private var theme

    /// `formulas`: those of the whole message.
    init(
        text: String, formulas: [Markdown.Formula], size: CGFloat = TextStyle.chat.size,
        heavy: Bool = false, quiet: Bool = false
    ) {
        self.text = text
        self.formulas = Markdown.formulas(in: text, of: formulas)
        self.size = size
        self.heavy = heavy
        self.quiet = quiet
    }

    var body: some View {
        let color = quiet ? theme.secondary : theme.ink
        if Markdown.hasFormula(text) {
            FormulaLine(
                key: .init(text: text, formulas: formulas, size: size, heavy: heavy, quiet: quiet))
        } else {
            Text(marked(Markdown.inline(text)))
                .font(.system(size: size, weight: heavy ? .semibold : .regular))
                .foregroundStyle(color)
                .lineSpacing(TextStyle.chat.leading)
                .padding(.vertical, TextStyle.chat.leading / 2)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    /// Inline code on a fill, links underlined in the accent.
    private func marked(_ text: AttributedString) -> AttributedString {
        var text = text
        for run in text.runs {
            if run.inlinePresentationIntent?.contains(.code) == true {
                text[run.range].font = Font(theme.mono.sized((size - 1.5).rounded(.down)).font())
                text[run.range].backgroundColor = theme.fill
            }
            if run.link != nil {
                text[run.range].underlineStyle = .single
                text[run.range].foregroundColor = theme.accent
            }
        }
        return text
    }
}

/// Where the first line of a platform view's text stands, which SwiftUI does
/// not ask such a view for: written as it is measured, read as it is placed.
private final class Baseline: @unchecked Sendable {
    var first: CGFloat = 0
}

private struct FormulaLine: View {
    let key: FormulaText.Key
    @ViewState private var baseline = Baseline()

    var body: some View {
        FormulaText(
            parts: Markdown.parts(Markdown.inline(key.text), formulas: key.formulas), key: key,
            baseline: baseline
        )
        .alignmentGuide(.firstTextBaseline) { [baseline] _ in baseline.first }
    }
}

/// Text with formulas in it. SwiftUI's own text can hold a picture but not
/// tell a click on it, so this is the platform's text view, set like the rest.
private struct FormulaText: NSViewRepresentable {
    struct Key: Equatable {
        let text: String
        let formulas: ArraySlice<Markdown.Formula>
        let size: CGFloat
        let heavy: Bool
        let quiet: Bool
    }

    let parts: [Markdown.Part<AttributedString>]
    let key: Key
    let baseline: Baseline
    @Environment(\.theme) private var theme
    @Environment(\.displayScale) private var scale
    @Environment(\.appLanguage) private var lang
    @Environment(\.openURL) private var openURL

    func makeNSView(context: Context) -> FormulaTextView { FormulaTextView() }

    func updateNSView(_ view: FormulaTextView, context: Context) {
        view.open = { openURL($0) }
        view.copiedText = lang.t("Copied", "コピーしました")
        view.copyHint = lang.t("Click to copy the formula", "クリックで数式をコピー")
        view.linkTextAttributes = [
            .foregroundColor: NSColor(theme.accent),
            .underlineStyle: NSUnderlineStyle.single.rawValue, .cursor: NSCursor.pointingHand,
        ]
        guard view.key != key || view.theme != theme || view.scale != scale else { return }
        view.key = key
        view.theme = theme
        view.scale = scale
        view.textStorage?.setAttributedString(styled)
    }

    func sizeThatFits(
        _ proposal: ProposedViewSize, nsView: FormulaTextView, context: Context
    ) -> CGSize? {
        let size = nsView.size(width: proposal.width ?? .infinity)
        baseline.first = nsView.firstBaseline
        return size
    }

    private var styled: NSAttributedString {
        let paragraph = NSMutableParagraphStyle()
        paragraph.lineSpacing = TextStyle.chat.leading
        let color = NSColor(key.quiet ? theme.secondary : theme.ink)
        let font = NSFont.systemFont(ofSize: key.size, weight: key.heavy ? .semibold : .regular)
        let result = NSMutableAttributedString()
        for part in parts {
            switch part {
            case .text(let text):
                for run in text.runs {
                    var attributes: [NSAttributedString.Key: Any] = [.foregroundColor: color]
                    let intent = run.inlinePresentationIntent ?? []
                    var traits: NSFontTraitMask = []
                    if intent.contains(.stronglyEmphasized) { traits.insert(.boldFontMask) }
                    if intent.contains(.emphasized) { traits.insert(.italicFontMask) }
                    attributes[.font] =
                        traits.isEmpty
                        ? font : NSFontManager.shared.convert(font, toHaveTrait: traits)
                    if intent.contains(.code) {
                        attributes[.font] = theme.mono.sized((key.size - 1.5).rounded(.down)).font()
                        attributes[.backgroundColor] = NSColor(theme.fill)
                    }
                    if intent.contains(.strikethrough) {
                        attributes[.strikethroughStyle] = NSUnderlineStyle.single.rawValue
                    }
                    if let link = run.link { attributes[.link] = link }
                    result.append(
                        NSAttributedString(
                            string: String(text[run.range].characters), attributes: attributes))
                }
            case .formula(let formula):
                if let drawing = Drawings.math(
                    formula, size: key.size, color: key.quiet ? theme.secondary : theme.ink,
                    scale: scale)
                {
                    let attachment = NSTextAttachment()
                    attachment.attachmentCell = FormulaCell(drawing, formula: formula)
                    result.append(NSAttributedString(attachment: attachment))
                } else {
                    result.append(
                        NSAttributedString(
                            string: formula.source,
                            attributes: [
                                .font: theme.mono.sized((key.size - 1.5).rounded(.down)).font(),
                                .foregroundColor: color, .backgroundColor: NSColor(theme.fill),
                            ]))
                }
            }
        }
        result.addAttribute(
            .paragraphStyle, value: paragraph, range: NSRange(location: 0, length: result.length))
        return result
    }
}

private final class FormulaTextView: NSTextView, NSTextViewDelegate {
    var key: FormulaText.Key?
    var theme: Theme?
    var scale: CGFloat = 0
    var open: (URL) -> Void = { _ in }
    var copiedText = ""
    var copyHint = "" {
        didSet { toolTip = copyHint }
    }

    init() {
        let storage = NSTextStorage()
        let layout = NSLayoutManager()
        let container = NSTextContainer(size: .zero)
        container.lineFragmentPadding = 0
        layout.addTextContainer(container)
        storage.addLayoutManager(layout)
        super.init(frame: .zero, textContainer: container)
        isEditable = false
        isSelectable = true
        drawsBackground = false
        isVerticallyResizable = false
        isHorizontallyResizable = false
        // The same space above and below as SwiftUI's text has here.
        textContainerInset = NSSize(width: 0, height: TextStyle.chat.leading / 2)
        delegate = self
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not used")
    }

    /// From the top, for the width last asked for.
    var firstBaseline: CGFloat {
        guard let layoutManager, layoutManager.numberOfGlyphs > 0 else { return 0 }
        return textContainerInset.height
            + layoutManager.lineFragmentRect(forGlyphAt: 0, effectiveRange: nil).minY
            + layoutManager.location(forGlyphAt: 0).y
    }

    func size(width: CGFloat) -> CGSize {
        guard let textContainer, let layoutManager else { return .zero }
        textContainer.size = NSSize(
            width: width.isFinite ? width : 100_000, height: .greatestFiniteMagnitude)
        layoutManager.ensureLayout(for: textContainer)
        let used = layoutManager.usedRect(for: textContainer)
        return CGSize(
            width: ceil(used.width), height: ceil(used.height) + textContainerInset.height * 2)
    }

    func textView(_ textView: NSTextView, clickedOnLink link: Any, at index: Int) -> Bool {
        guard let url = link as? URL else { return false }
        open(url)
        return true
    }

    func textView(
        _ textView: NSTextView, clickedOn cell: any NSTextAttachmentCellProtocol,
        in frame: NSRect, at index: Int
    ) {
        guard let cell = cell as? FormulaCell else { return }
        Clipboard.put(cell.formula.source)
        let note = NSHostingView(rootView: Themed { CopiedNote(text: copiedText) })
        note.setFrameSize(note.fittingSize)
        note.setFrameOrigin(
            CGPoint(
                x: max(0, min(frame.midX - note.frame.width / 2, bounds.width - note.frame.width)),
                y: frame.midY - note.frame.height / 2))
        addSubview(note)
        Task {
            try? await Task.sleep(for: .seconds(1))
            note.removeFromSuperview()
        }
    }

    /// A formula is copied as its source, not as a picture's place.
    override func copy(_ sender: Any?) {
        guard let textStorage else { return }
        var text = ""
        for range in selectedRanges.map(\.rangeValue) {
            textStorage.enumerateAttribute(.attachment, in: range) { value, part, _ in
                let cell = (value as? NSTextAttachment)?.attachmentCell as? FormulaCell
                text +=
                    cell?.formula.source ?? (textStorage.string as NSString).substring(with: part)
            }
        }
        if !text.isEmpty { Clipboard.put(text) }
    }
}

private final class FormulaCell: NSTextAttachmentCell {
    let formula: Markdown.Formula
    private let drawing: Drawing

    init(_ drawing: Drawing, formula: Markdown.Formula) {
        self.drawing = drawing
        self.formula = formula
        super.init(imageCell: drawing.image)
        setAccessibilityLabel(formula.latex)
    }

    @available(*, unavailable)
    required init(coder: NSCoder) {
        fatalError("init(coder:) is not used")
    }

    override func cellSize() -> NSSize { drawing.image.size }

    override func cellBaselineOffset() -> NSPoint {
        NSPoint(x: 0, y: drawing.baseline - drawing.image.size.height)
    }

    override func draw(withFrame frame: NSRect, in view: NSView?) {
        drawing.image.draw(
            in: frame, from: .zero, operation: .sourceOver, fraction: 1, respectFlipped: true,
            hints: nil)
    }
}

@MainActor
private enum Clipboard {
    static func put(_ text: String) {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
    }
}

private struct CopiedNote: View {
    let text: String
    @Environment(\.theme) private var theme

    var body: some View {
        Text(text)
            .font(TextStyle.detail.font(.medium))
            .foregroundStyle(theme.background)
            .fixedSize()
            .padding(.horizontal, Space.x8)
            .padding(.vertical, Space.x4)
            .background(theme.ink, in: RoundedRectangle(cornerRadius: Radius.row))
    }
}

/// A picture that copies its source when clicked, and says so.
private struct CopiesSource: ViewModifier {
    let source: String
    let label: String
    @Environment(\.appLanguage) private var lang
    @ViewState private var copied = 0
    @ViewState private var shown = false

    func body(content: Content) -> some View {
        Button {
            Clipboard.put(source)
            copied += 1
        } label: {
            content.contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .overlay {
            if shown { CopiedNote(text: lang.t("Copied", "コピーしました")) }
        }
        .task(id: copied) {
            guard copied > 0 else { return }
            shown = true
            try? await Task.sleep(for: .seconds(1))
            if !Task.isCancelled { shown = false }
        }
        .help(lang.t("Click to copy the source", "クリックでソースをコピー"))
        .accessibilityLabel(label)
        .accessibilityHint(lang.t("Copies the source", "ソースをコピーします"))
    }
}

// MARK: - Drawings

/// A formula or an SVG as a picture for this screen, or a picture as it is.
private final class Drawing: @unchecked Sendable {
    let image: NSImage
    let baseline: CGFloat

    /// What it takes in memory.
    var bytes: Int { image.representations.reduce(0) { $0 + $1.pixelsWide * $1.pixelsHigh * 4 } }

    init?(_ picture: MphantFFI.Picture) {
        guard let rep = NSBitmapImageRep(data: picture.png) else { return nil }
        let size = CGSize(width: CGFloat(picture.width), height: CGFloat(picture.height))
        rep.size = size
        image = NSImage(size: size)
        image.addRepresentation(rep)
        baseline = CGFloat(picture.baseline)
    }

    /// The picture in a file, with no more pixels than it needs in `room`.
    init?(_ data: Data, within room: CGSize) {
        guard let rep = NSBitmapImageRep(data: data) else { return nil }
        let (width, height) = (CGFloat(rep.pixelsWide), CGFloat(rep.pixelsHigh))
        let share = min(1, room.width * 2 / width, room.height * 2 / height)
        guard let pixels = CGImage.read(data, most: Int((max(width, height) * share).rounded(.up)))
        else { return nil }
        image = NSImage(cgImage: pixels, size: rep.size)
        baseline = 0
    }

    /// Reads all of it now: AppKit does that as it first draws one, on the main
    /// thread.
    func read() {
        for case let rep as NSBitmapImageRep in image.representations { _ = rep.bitmapData }
    }
}

@MainActor
private enum Drawings {
    /// The width an SVG is drawn for: the widest reading column.
    nonisolated static let width: Float = 880

    private static let cache: NSCache<NSString, Drawing> = {
        let cache = NSCache<NSString, Drawing>()
        cache.countLimit = 500
        cache.totalCostLimit = 128 << 20
        return cache
    }()

    private static func keep(_ drawing: Drawing?, as key: String) -> Drawing? {
        guard let drawing else { return nil }
        cache.setObject(drawing, forKey: key as NSString, cost: drawing.bytes)
        return drawing
    }

    static func math(
        _ formula: Markdown.Formula, size: CGFloat, color: Color, scale: CGFloat
    ) -> Drawing? {
        let color = color.rgba
        let key = "m\(formula.display)\(size) \(color) \(scale) \(formula.latex)"
        if let known = cache.object(forKey: key as NSString) { return known }
        return keep(
            renderMath(
                latex: formula.latex, display: formula.display, size: Float(size), color: color,
                scale: Float(scale)
            ).flatMap(Drawing.init), as: key)
    }

    private static func key(svg source: String, theme: Theme, scale: CGFloat) -> String {
        "s\(theme.hashValue) \(scale) \(source)"
    }

    static func known(svg source: String, theme: Theme, scale: CGFloat) -> Drawing? {
        cache.object(forKey: key(svg: source, theme: theme, scale: scale) as NSString)
    }

    static func svg(_ source: String, theme: Theme, scale: CGFloat) async -> Drawing? {
        let palette = theme.palette
        let drawing = await Task.detached(priority: .userInitiated) {
            let drawing = renderSvg(
                source: source, maxWidth: width, scale: Float(scale), palette: palette
            ).flatMap(Drawing.init)
            drawing?.read()
            return drawing
        }.value
        return keep(drawing, as: key(svg: source, theme: theme, scale: scale))
    }
}

extension Color {
    /// 0xRRGGBBAA, as the renderer takes colours.
    fileprivate var rgba: UInt32 {
        guard let color = NSColor(self).usingColorSpace(.sRGB) else { return 0xFF }
        return [
            color.redComponent, color.greenComponent, color.blueComponent, color.alphaComponent,
        ].reduce(0) { $0 << 8 | UInt32((max(0, min(1, $1)) * 255).rounded()) }
    }
}

extension Theme {
    /// What a drawing may name: `currentColor`, `var(--accent)`, `var(--c1)`….
    fileprivate var palette: RenderPalette {
        RenderPalette(
            fg: ink.rgba, muted: secondary.rgba, border: line.rgba,
            surface: code.rgba, accent: accent.rgba, success: added.rgba,
            warning: attention.rgba, error: danger.rgba,
            series: [
                accent.rgba, attention.rgba, added.rgba, magenta.rgba, danger.rgba, cyan.rgba,
            ])
    }
}

private struct MathBlockView: View {
    let formula: Markdown.Formula
    @Environment(\.theme) private var theme
    @Environment(\.displayScale) private var scale

    var body: some View {
        if let drawing = Drawings.math(
            formula, size: TextStyle.chat.size + 2, color: theme.ink, scale: scale)
        {
            PictureView(image: drawing.image)
                .modifier(CopiesSource(source: formula.source, label: formula.latex))
                .frame(maxWidth: .infinity)
                .padding(.vertical, Space.x4)
        } else {
            CodeBlockView(language: "latex", code: formula.latex)
        }
    }
}

private struct SVGBlockView: View {
    let source: String
    var label = ""
    @Environment(\.theme) private var theme
    @Environment(\.displayScale) private var scale
    @Environment(\.appLanguage) private var lang
    @ViewState private var drawn: Drawn?

    private struct Key: Equatable {
        let source: String
        let theme: Theme
        let scale: CGFloat
    }

    private struct Drawn {
        let key: Key
        let drawing: Drawing?
    }

    var body: some View {
        let key = Key(source: source, theme: theme, scale: scale)
        let known = Drawings.known(svg: source, theme: theme, scale: scale)
        Group {
            if let drawing = known ?? drawn?.drawing {
                PictureView(image: drawing.image, limit: 480)
                    .modifier(
                        CopiesSource(
                            source: source, label: label.isEmpty ? lang.t("Drawing", "図") : label))
            } else if drawn?.key == key {
                // It cannot be drawn: what was written says more than nothing.
                CodeBlockView(language: "svg", code: source)
            } else {
                Spinner().frame(maxWidth: .infinity, minHeight: 80)
            }
        }
        .task(id: key) {
            guard known == nil else { return }
            let drawing = await Drawings.svg(source, theme: theme, scale: scale)
            if !Task.isCancelled { drawn = Drawn(key: key, drawing: drawing) }
        }
    }
}

/// A picture at its own size, or smaller where there is less room.
private struct PictureView: View {
    let image: NSImage
    /// How tall it may be.
    var limit = CGFloat.infinity

    var body: some View {
        let size = image.size
        Image(nsImage: image)
            .resizable()
            .interpolation(.high)
            .aspectRatio(contentMode: .fit)
            .frame(maxWidth: size.width * min(1, limit / max(1, size.height)))
            // Its height follows from its width alone.
            .fixedSize(horizontal: false, vertical: true)
    }
}

// MARK: - Code

private struct CodeBlockView: View {
    let language: String?
    let code: String
    @Environment(\.appLanguage) private var lang
    @Environment(\.theme) private var theme
    @ViewState private var copied = 0
    @ViewState private var shown = false

    var body: some View {
        Group {
            if let language {
                VStack(alignment: .leading, spacing: 0) {
                    HStack(spacing: Space.x8) {
                        Text(language)
                            .font(TextStyle.detail.font())
                            .foregroundStyle(theme.tertiary)
                            .lineLimit(1)
                        Spacer(minLength: 0)
                        copy
                    }
                    .padding(.leading, Space.x12)
                    .padding(.trailing, Space.x4)
                    .padding(.top, Space.x2)
                    text
                }
            } else {
                HStack(alignment: .top, spacing: 0) {
                    text.padding(.top, Space.x10)
                    copy.padding(.top, Space.x6).padding(.trailing, Space.x4)
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(theme.code, in: RoundedRectangle(cornerRadius: Radius.row))
        .task(id: copied) {
            guard copied > 0 else { return }
            shown = true
            try? await Task.sleep(for: .seconds(1.5))
            if !Task.isCancelled { shown = false }
        }
    }

    private var linked: AttributedString {
        var text = AttributedString(code)
        text.linkPages(in: theme)
        return text
    }

    private var text: some View {
        ScrollView(.horizontal) {
            Text(linked)
                .mono()
                .fixedSize()
                .padding(.horizontal, Space.x12)
                .padding(.bottom, Space.x10)
                .overlayScrollers()
        }
    }

    private var copy: some View {
        Button {
            Clipboard.put(code)
            copied += 1
        } label: {
            Icon(shown ? .check : .copy)
                .foregroundStyle(theme.secondary)
                .frame(width: Size.tab, height: Size.tab)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help(lang.t("Copy", "コピー"))
        .accessibilityLabel(
            shown ? lang.t("Copied", "コピーしました") : lang.t("Copy", "コピー"))
    }
}

// MARK: - Tables

private struct TableBlockView: View {
    let headers: [String]
    let alignments: [TableAlignment]
    let rows: [[String]]
    let formulas: [Markdown.Formula]
    @Environment(\.theme) private var theme
    @ViewState private var room: CGFloat = 0

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: Radius.row)
        ScrollView(.horizontal) {
            TableLayout(columns: headers.count, room: room) {
                ForEach(headers.indices, id: \.self) { column in
                    cell(headers[column], column: column, header: true, last: rows.isEmpty)
                }
                ForEach(rows.indices, id: \.self) { row in
                    ForEach(headers.indices, id: \.self) { column in
                        cell(
                            rows[row][column], column: column, header: false,
                            last: row == rows.count - 1)
                    }
                }
            }
            .clipShape(shape)
            .overlay(shape.strokeBorder(theme.line, lineWidth: Size.cardLine))
            .overlayScrollers()
        }
        .scrollBounceBehavior(.basedOnSize, axes: .horizontal)
        .frame(maxWidth: .infinity, alignment: .leading)
        .onGeometryChange(for: CGFloat.self, of: \.size.width) { room = $0 }
    }

    private func cell(_ text: String, column: Int, header: Bool, last: Bool) -> some View {
        let (side, words): (Alignment, SwiftUI.TextAlignment) =
            switch alignments[column] {
            case .leading: (.topLeading, .leading)
            case .center: (.top, .center)
            case .trailing: (.topTrailing, .trailing)
            }
        return HStack(alignment: .firstTextBaseline, spacing: 0) {
            // Code is set smaller; a row's first lines still stand on one line.
            Text(verbatim: "\u{200B}").text(.body).accessibilityHidden(true)
            InlineText(
                text: text, formulas: formulas, size: TextStyle.body.size, heavy: header)
        }
        .multilineTextAlignment(words)
        .padding(.horizontal, Space.x12)
        .padding(.vertical, Space.x4)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: side)
        .background(header ? theme.fill : .clear)
        .overlay(alignment: .bottom) { if !last { Line() } }
    }
}

/// A table's columns: as wide as their text while there is room, else the
/// widest give way first and wrap; what is still too wide scrolls.
struct TableLayout: Layout {
    let columns: Int
    /// The width of the message; 0 until it is known.
    let room: CGFloat

    /// What a column keeps before the table scrolls sideways.
    static let least: CGFloat = 120

    static func widths(_ ideal: [CGFloat], room: CGFloat) -> [CGFloat] {
        guard room > 0, ideal.reduce(0, +) > room else { return ideal }
        // The columns narrower than an equal share of what is left keep their
        // width; the others share the rest.
        var left = room
        var open = ideal.count
        var share = room / CGFloat(max(1, open))
        for width in ideal.sorted() {
            guard width <= share else { break }
            left -= width
            open -= 1
            share = open > 0 ? left / CGFloat(open) : 0
        }
        return ideal.map { min($0, max(least, share.rounded(.down))) }
    }

    struct Cache {
        var ideal: [CGFloat]
        var room: CGFloat = -1
        var widths: [CGFloat] = []
        var heights: [CGFloat] = []
    }

    func makeCache(subviews: Subviews) -> Cache {
        var ideal = [CGFloat](repeating: 0, count: columns)
        for (index, cell) in subviews.enumerated() {
            let width = ceil(cell.sizeThatFits(.unspecified).width)
            ideal[index % columns] = max(ideal[index % columns], width)
        }
        return Cache(ideal: ideal)
    }

    private func fit(_ subviews: Subviews, _ cache: inout Cache) {
        guard cache.room != room else { return }
        cache.room = room
        cache.widths = Self.widths(cache.ideal, room: room)
        cache.heights = stride(from: 0, to: subviews.count, by: columns).map { row in
            (0..<columns).map { column in
                subviews[row + column].sizeThatFits(
                    .init(width: cache.widths[column], height: nil)
                ).height
            }.max() ?? 0
        }
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout Cache)
        -> CGSize
    {
        fit(subviews, &cache)
        return CGSize(width: cache.widths.reduce(0, +), height: cache.heights.reduce(0, +))
    }

    func placeSubviews(
        in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout Cache
    ) {
        fit(subviews, &cache)
        var y = bounds.minY
        for (row, height) in cache.heights.enumerated() {
            var x = bounds.minX
            for (column, width) in cache.widths.enumerated() {
                subviews[row * columns + column].place(
                    at: CGPoint(x: x, y: y), proposal: .init(width: width, height: height))
                x += width
            }
            y += height
        }
    }
}

// MARK: - Images

/// Where a message finds the pictures it names.
@MainActor
struct MarkdownImages {
    /// How large one is ever shown: looked at closely, over the conversation.
    fileprivate nonisolated static let room = CGSize(width: 1000, height: 760)
    /// The most one from the network may weigh, as much as a machine gives.
    nonisolated static let largest = 32 << 20

    fileprivate enum Found: Sendable {
        case image(Drawing)
        case svg(String)

        nonisolated init?(_ data: Data) {
            if let image = Drawing(data, within: MarkdownImages.room) {
                self = .image(image)
            } else if let text = String(data: data, encoding: .utf8),
                text.range(of: "<svg", options: .caseInsensitive) != nil
            {
                self = .svg(text)
            } else {
                return nil
            }
        }

        var bytes: Int {
            switch self {
            case .image(let drawing): drawing.bytes
            case .svg(let text): text.utf8.count
            }
        }
    }

    /// Those of a conversation, kept while it is shown.
    private final class Kept {
        final class Entry {
            let found: Found
            init(_ found: Found) { self.found = found }
        }

        let load: (String) async -> Data?
        lazy var cache: NSCache<NSString, Entry> = {
            let cache = NSCache<NSString, Entry>()
            cache.totalCostLimit = 128 << 20
            return cache
        }()

        init(load: @escaping (String) async -> Data?) { self.load = load }
    }

    private let kept: Kept
    /// The message: by the time another names the same file, that may hold
    /// another picture.
    private var message = ""

    /// `load` reads a file on the session's machine: an absolute path, or one
    /// from its working folder.
    init(load: @escaping (String) async -> Data?) {
        kept = Kept(load: load)
    }

    func of(_ message: ChatMessage) -> Self {
        var images = self
        images.message = "\(message.seq) \(message.at)"
        return images
    }

    private func key(_ source: String) -> NSString { "\(message) \(source)" as NSString }

    fileprivate func known(_ source: String) -> Found? {
        kept.cache.object(forKey: key(source))?.found
    }

    /// The picture of the message itself, of the session or at `remote`.
    fileprivate func find(_ source: String, remote: URL?) async -> Found? {
        let data: Data? =
            if source.lowercased().hasPrefix("data:") {
                Self.inline(source)
            } else if let remote {
                await Self.fetch(remote)
            } else {
                await kept.load(
                    (source.hasPrefix("file://") ? URL(string: source)?.path : nil)
                        ?? source.removingPercentEncoding ?? source)
            }
        guard let data, let found = await Task.detached(operation: { Found(data) }).value
        else { return nil }
        kept.cache.setObject(Kept.Entry(found), forKey: key(source), cost: found.bytes)
        return found
    }

    /// The bytes at `url`, unless there are more than `most`.
    nonisolated static func fetch(_ url: URL, most: Int = largest) async -> Data? {
        // Nothing the user has elsewhere goes along with the request.
        let session = URLSession(configuration: .ephemeral)
        // Whatever ends this early ends the download, too.
        defer { session.invalidateAndCancel() }
        guard let (bytes, response) = try? await session.bytes(from: url),
            (response as? HTTPURLResponse)?.statusCode == 200,
            response.expectedContentLength <= Int64(most)
        else { return nil }
        var data = Data()
        do {
            for try await byte in bytes {
                guard data.count < most else { return nil }
                data.append(byte)
            }
        } catch {
            return nil
        }
        return data
    }

    /// `data:image/png;base64,…`, or with the text percent-encoded.
    private static func inline(_ source: String) -> Data? {
        guard let comma = source.firstIndex(of: ",") else { return nil }
        let payload = String(source[source.index(after: comma)...])
        return source[..<comma].lowercased().hasSuffix(";base64")
            ? Data(base64Encoded: payload, options: .ignoreUnknownCharacters)
            : payload.removingPercentEncoding.map { Data($0.utf8) }
    }
}

private struct MarkdownImagesKey: EnvironmentKey {
    static let defaultValue: MarkdownImages? = nil
}

extension EnvironmentValues {
    /// Where the messages under here find their session's pictures.
    var markdownImages: MarkdownImages? {
        get { self[MarkdownImagesKey.self] }
        set { self[MarkdownImagesKey.self] = newValue }
    }
}

/// A picture of the message itself or of the session shows at once. One from
/// the network only when asked for: fetching it tells its server that the
/// message was read.
private struct ImageBlockView: View {
    let alt: String
    let source: String
    @Environment(\.appLanguage) private var lang
    @Environment(\.theme) private var theme
    @Environment(\.markdownImages) private var images
    @ViewState private var state = Loading.waiting
    @ViewState private var asked = false
    @ViewState private var zoomed = false

    private enum Loading {
        case waiting
        case loading
        case shown(MarkdownImages.Found)
        case failed
    }

    private struct Request: Equatable {
        let source: String
        let asked: Bool
    }

    private var remote: URL? {
        guard let url = URL(string: source), ["http", "https"].contains(url.scheme?.lowercased())
        else { return nil }
        return url
    }

    var body: some View {
        content
            .task(id: Request(source: source, asked: asked)) { await load() }
    }

    @ViewBuilder private var content: some View {
        switch state {
        case .shown(.image(let drawing)):
            let shape = RoundedRectangle(cornerRadius: Radius.row)
            Button {
                zoomed = true
            } label: {
                PictureView(image: drawing.image, limit: 360)
                    .clipShape(shape)
                    .overlay(shape.strokeBorder(theme.line, lineWidth: Size.line))
            }
            .buttonStyle(.plain)
            .help(alt)
            .accessibilityLabel(alt.isEmpty ? lang.t("Image", "画像") : alt)
            .popover(isPresented: $zoomed) {
                PictureView(image: drawing.image, limit: MarkdownImages.room.height)
                    .frame(minWidth: 240, maxWidth: MarkdownImages.room.width)
                    .padding(Space.x12)
            }
        case .shown(.svg(let svg)):
            SVGBlockView(source: svg, label: alt)
        case .waiting where remote != nil:
            card {
                Button(lang.t("Load image", "画像を読み込む")) { asked = true }
                    .buttonStyle(.pill)
            }
        case .waiting, .loading:
            card { Spinner() }
        case .failed:
            card { EmptyView() }
        }
    }

    /// What the picture is while it is not there.
    private func card(@ViewBuilder _ trailing: () -> some View) -> some View {
        HStack(spacing: Space.x12) {
            VStack(alignment: .leading, spacing: 0) {
                if !alt.isEmpty { Text(alt).text(.body) }
                Text(
                    failed
                        ? lang.t(
                            "Could not load the image: \(source)",
                            "画像を読み込めませんでした: \(source)") : source
                )
                .text(.detail)
                .foregroundStyle(theme.secondary)
                .lineLimit(1)
                .truncationMode(.middle)
            }
            Spacer(minLength: 0)
            trailing()
        }
        .padding(.horizontal, Space.x14)
        .padding(.vertical, Space.x10)
        .background(theme.code, in: RoundedRectangle(cornerRadius: Radius.row))
    }

    private var failed: Bool {
        if case .failed = state { true } else { false }
    }

    private func load() async {
        if let known = images?.known(source) {
            state = .shown(known)
            return
        }
        guard remote == nil || asked else {
            state = .waiting
            return
        }
        state = .loading
        let found = await images?.find(source, remote: remote)
        guard !Task.isCancelled else { return }
        state = found.map(Loading.shown) ?? .failed
    }
}
