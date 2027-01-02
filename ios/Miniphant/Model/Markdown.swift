import Foundation

/// The Markdown an agent writes in a conversation, as a tree.
///
/// Deliberately not all of CommonMark. A reply is parsed again whenever it
/// grows, so whatever is unfinished (an open code fence, a `**` without its
/// partner) is shown as far as it goes instead of being rejected. HTML other
/// than a picture stays as written.
struct Markdown: Equatable, Sendable {
    indirect enum Block: Equatable, Sendable {
        case paragraph([Inline])
        case heading(Int, [Inline])
        case code(String, language: String?)
        case table(headers: [[Inline]], rows: [[[Inline]]])
        /// From a `svg` fence or a raw `<svg>` element.
        case svg(String)
        case image(alt: String, source: String)
        /// Mathematics on lines of its own.
        case math(String)
        /// `first` is the number of an ordered list's first item, `nil` for bullets. `done`
        /// has the items with a box, by their place, and whether it is ticked.
        case list(first: Int?, items: [[Block]], done: [Int: Bool] = [:])
        case quote([Block])
        case rule
    }

    indirect enum Inline: Equatable, Sendable {
        case text(String)
        case code(String)
        case strong([Inline])
        case emphasis([Inline])
        case strike([Inline])
        case link([Inline], URL)
        case math(String)
        /// A line break the author asked for.
        case lineBreak
    }

    /// Text and mathematics in the order written, as the bindings' `pieces` find it.
    enum Piece: Equatable, Sendable {
        case text(String)
        case math(String, display: Bool)
    }

    let blocks: [Block]

    init(_ pieces: [Piece]) {
        // Mathematics may hold any mark Markdown knows. It goes through the
        // parser as one private character each, which stands for it.
        var parser = Parser()
        var source = ""
        for piece in pieces {
            switch piece {
            case .text(let text): source += text
            case .math(let latex, let display):
                guard let mark = Unicode.Scalar(Parser.firstMark + UInt32(parser.formulas.count)),
                    parser.formulas.count < 0xFFFD
                else {
                    source += latex
                    continue
                }
                parser.formulas.append(latex)
                // On a line of its own, whatever surrounds it.
                source += display ? "\n\n\(mark)\n\n" : String(mark)
                if display { parser.displayed.insert(parser.formulas.count - 1) }
            }
        }
        blocks = parser.blocks(
            source.replacing("\r\n", with: "\n").split(
                separator: "\n", omittingEmptySubsequences: false
            ).map(String.init))
    }

    init(_ source: String) {
        self.init([.text(source)])
    }

    /// The words alone, on one line, cut at `limit` characters.
    static func plainText(_ source: String, limit: Int) -> String {
        let text = Markdown(source).blocks.map(plain).joined(separator: " ")
            .split(whereSeparator: \.isWhitespace).joined(separator: " ")
        return text.count > limit ? text.prefix(limit) + "…" : text
    }

    static func plain(_ block: Block) -> String {
        switch block {
        case .paragraph(let text), .heading(_, let text): plain(text)
        case .code(let text, _), .math(let text): text
        case .table(let headers, let rows):
            ([headers] + rows).map { $0.map(plain).joined(separator: " | ") }
                .joined(separator: "\n")
        case .svg: "[SVG]"
        case .image(let alt, let source): alt.isEmpty ? source : alt
        case .list(_, let items, _):
            items.map { $0.map(plain).joined(separator: " ") }.joined(separator: "\n")
        case .quote(let blocks): blocks.map(plain).joined(separator: "\n")
        case .rule: ""
        }
    }

    static func plain(_ inlines: [Inline]) -> String {
        inlines.map { inline in
            switch inline {
            case .text(let text), .code(let text), .math(let text): text
            case .strong(let inner), .emphasis(let inner), .strike(let inner), .link(let inner, _):
                plain(inner)
            case .lineBreak: "\n"
            }
        }.joined()
    }
}

private struct Parser {
    /// A private-use plane nothing an agent writes comes from.
    static let firstMark: UInt32 = 0xF0000
    var formulas: [String] = []
    var displayed: Set<Int> = []

    // MARK: - Blocks

    func blocks(_ lines: [String]) -> [Markdown.Block] {
        var blocks: [Markdown.Block] = []
        var at = 0
        while at < lines.count {
            let line = lines[at]
            if isBlank(line) {
                at += 1
            } else if let index = displayedFormula(line) {
                blocks.append(.math(formulas[index]))
                at += 1
            } else if let (marker, info) = fence(line) {
                // Runs to the end while the agent has not closed it yet.
                let end = lines[(at + 1)...].firstIndex { closes($0, marker) } ?? lines.count
                let body = restored(lines[(at + 1)..<end].joined(separator: "\n"))
                let language = info.prefix { $0 != " " && $0 != "{" }.lowercased()
                blocks.append(
                    language == "svg"
                        ? .svg(body) : .code(body, language: language.isEmpty ? nil : language))
                at = end + 1
            } else if startsSvg(line) {
                let end =
                    lines[at...].firstIndex { $0.localizedCaseInsensitiveContains("</svg>") }
                    ?? lines.count - 1
                blocks.append(.svg(restored(lines[at...end].joined(separator: "\n"))))
                at = end + 1
            } else if let image = image(line) {
                blocks.append(image)
                at += 1
            } else if startsTable(lines, at) {
                let headers = cells(line)
                var rows: [[[Markdown.Inline]]] = []
                at += 2
                while at < lines.count, !isBlank(lines[at]), lines[at].contains("|") {
                    rows.append(cells(lines[at]))
                    at += 1
                }
                blocks.append(.table(headers: headers, rows: rows))
            } else if isRule(line) {
                blocks.append(.rule)
                at += 1
            } else if let (level, title) = heading(line) {
                blocks.append(.heading(level, inline(title)))
                at += 1
            } else if quoted(line) != nil {
                var inner: [String] = []
                while at < lines.count, let text = quoted(lines[at]) {
                    inner.append(text)
                    at += 1
                }
                blocks.append(.quote(self.blocks(inner)))
            } else if let first = item(line) {
                blocks.append(list(first, lines, &at))
            } else {
                let start = at
                at += 1
                while at < lines.count, !isBlank(lines[at]), !startsBlock(lines[at]),
                    !startsTable(lines, at)
                {
                    at += 1
                }
                let text = lines[start..<at].map { $0.trimmedStart }.joined(separator: "\n")
                blocks.append(.paragraph(inline(text)))
            }
        }
        return blocks
    }

    private struct Item {
        let number: Int?
        /// Where its text starts: what is indented this far belongs to it.
        let indent: Int
        let text: String
    }

    private func list(_ first: Item, _ lines: [String], _ at: inout Int) -> Markdown.Block {
        var items: [[Markdown.Block]] = []
        var done: [Int: Bool] = [:]
        while at < lines.count, let start = item(lines[at]),
            (start.number == nil) == (first.number == nil)
        {
            var text = start.text
            if let box = text.prefixMatch(of: /\[([ xX])\] +(?=\S)/) {
                done[items.count] = box.output.1 != " "
                text.removeSubrange(box.range)
            }
            var body = [text]
            at += 1
            while at < lines.count {
                let next = lines[at]
                let continues: Bool
                if isBlank(next) {
                    // A blank line stays in the item if what follows is still indented.
                    continues =
                        at + 1 < lines.count && !isBlank(lines[at + 1])
                        && lines[at + 1].indentation >= start.indent
                } else if next.indentation >= start.indent {
                    continues = true
                } else {
                    // A paragraph may go on without its indentation.
                    continues = !isBlank(body[body.count - 1]) && !startsBlock(next)
                }
                guard continues else { break }
                body.append(
                    next.indentation >= start.indent
                        ? String(next.dropFirst(start.indent)) : next.trimmedStart)
                at += 1
            }
            items.append(blocks(body))
            while at < lines.count, isBlank(lines[at]) { at += 1 }
        }
        return .list(first: first.number, items: items, done: done)
    }

    private func isBlank(_ line: String) -> Bool { line.allSatisfy(\.isWhitespace) }

    private func displayedFormula(_ line: String) -> Int? {
        let text = line.trimmingCharacters(in: .whitespaces)
        guard text.unicodeScalars.count == 1, let scalar = text.unicodeScalars.first,
            let index = formula(scalar), displayed.contains(index)
        else { return nil }
        return index
    }

    private func formula(_ scalar: Unicode.Scalar) -> Int? {
        guard scalar.value >= Self.firstMark else { return nil }
        let index = Int(scalar.value - Self.firstMark)
        return index < formulas.count ? index : nil
    }

    /// `text` with what the marks in it stand for, for where they mean nothing.
    private func restored(_ text: String) -> String {
        guard text.unicodeScalars.contains(where: { formula($0) != nil }) else { return text }
        return text.unicodeScalars.reduce(into: "") { out, scalar in
            if let index = formula(scalar) {
                out += formulas[index]
            } else {
                out.unicodeScalars.append(scalar)
            }
        }
    }

    private func fence(_ line: String) -> (marker: String, info: String)? {
        guard line.indentation <= 3 else { return nil }
        let text = line.trimmingCharacters(in: .whitespaces)
        guard let mark = text.first, mark == "`" || mark == "~" else { return nil }
        let marker = text.prefix { $0 == mark }
        let info = text.dropFirst(marker.count)
        guard marker.count >= 3, mark == "~" || !info.contains("`") else { return nil }
        return (String(marker), info.trimmingCharacters(in: .whitespaces))
    }

    private func closes(_ line: String, _ marker: String) -> Bool {
        let text = line.trimmingCharacters(in: .whitespaces)
        return text.hasPrefix(marker) && text.allSatisfy { $0 == marker.first }
    }

    private func startsSvg(_ line: String) -> Bool {
        let text = line.trimmedStart.lowercased()
        return text.hasPrefix("<svg ") || text.hasPrefix("<svg>") || text == "<svg"
    }

    private func image(_ line: String) -> Markdown.Block? {
        let text = line.trimmingCharacters(in: .whitespaces)
        if let match = text.wholeMatch(of: /!\[([^\]]*)\]\(<?([^)\s>]+)>?(?:\s+["'][^"']*["'])?\)/)
        {
            return .image(alt: String(match.1), source: String(match.2))
        }
        guard text.lowercased().hasPrefix("<img"),
            let source = text.firstMatch(of: /(?i)\ssrc\s*=\s*["']([^"']+)["']/)
        else { return nil }
        let alt = text.firstMatch(of: /(?i)\salt\s*=\s*["']([^"']*)["']/)
        return .image(alt: alt.map { String($0.1) } ?? "", source: String(source.1))
    }

    private func isRule(_ line: String) -> Bool {
        guard line.indentation <= 3 else { return false }
        let marks = line.filter { !$0.isWhitespace }
        guard marks.count >= 3, let mark = marks.first, "-*_".contains(mark) else { return false }
        return marks.allSatisfy { $0 == mark }
    }

    private func heading(_ line: String) -> (Int, String)? {
        guard line.indentation <= 3 else { return nil }
        let text = line.trimmingCharacters(in: .whitespaces)
        let level = text.prefix { $0 == "#" }.count
        let rest = text.dropFirst(level)
        guard (1...6).contains(level), rest.isEmpty || rest.first == " " else { return nil }
        // Closing marks are part of the notation, `C#` is not.
        let title = rest.replacing(/\s+#+$/, with: "")
        return (level, title.trimmingCharacters(in: .whitespaces))
    }

    private func quoted(_ line: String) -> String? {
        guard line.indentation <= 3 else { return nil }
        let text = line.trimmedStart
        guard text.hasPrefix(">") else { return nil }
        let rest = text.dropFirst()
        return String(rest.first == " " ? rest.dropFirst() : rest)
    }

    private func item(_ line: String) -> Item? {
        let indentation = line.indentation
        guard indentation <= 3 else { return nil }
        let text = line.dropFirst(indentation)
        let digits = text.prefix { $0.isASCII && $0.isNumber }
        let marker: Int
        if digits.isEmpty {
            guard let mark = text.first, "-*+".contains(mark) else { return nil }
            marker = 1
        } else {
            guard digits.count <= 9, let mark = text.dropFirst(digits.count).first,
                mark == "." || mark == ")"
            else { return nil }
            marker = digits.count + 1
        }
        let rest = text.dropFirst(marker)
        guard rest.isEmpty || rest.first == " " else { return nil }
        return Item(
            number: Int(digits), indent: indentation + marker + 1,
            text: String(rest.drop { $0 == " " }))
    }

    private func startsBlock(_ line: String) -> Bool {
        displayedFormula(line) != nil || fence(line) != nil || heading(line) != nil || isRule(line)
            || quoted(line) != nil || item(line) != nil || startsSvg(line) || image(line) != nil
    }

    private func startsTable(_ lines: [String], _ at: Int) -> Bool {
        at + 1 < lines.count && lines[at].contains("|") && lines[at + 1].contains("|")
            && lines[at + 1].contains("-")
            && lines[at + 1].allSatisfy { "|-: \t".contains($0) }
    }

    private func cells(_ line: String) -> [[Markdown.Inline]] {
        var text = Substring(line.trimmingCharacters(in: .whitespaces))
        if text.hasPrefix("|") { text = text.dropFirst() }
        if text.hasSuffix("|"), !text.hasSuffix("\\|") { text = text.dropLast() }
        var cells: [String] = [""]
        var escaped = false
        for character in text {
            if character == "|" {
                // `\|` is a bar in a cell, in code too.
                if escaped {
                    cells[cells.count - 1].removeLast()
                    cells[cells.count - 1].append(character)
                } else {
                    cells.append("")
                }
            } else {
                cells[cells.count - 1].append(character)
            }
            escaped = character == "\\" && !escaped
        }
        return cells.map { inline($0.trimmingCharacters(in: .whitespaces)) }
    }

    // MARK: - Inside a paragraph

    func inline(_ source: String) -> [Markdown.Inline] { inline(Array(source)[...]) }

    private func inline(_ text: ArraySlice<Character>) -> [Markdown.Inline] {
        var out: [Markdown.Inline] = []
        var plain = ""
        func flush() {
            if !plain.isEmpty { out.append(.text(plain)) }
            plain = ""
        }
        var at = text.startIndex
        while at < text.endIndex {
            let character = text[at]
            let next = at + 1 < text.endIndex ? text[at + 1] : nil
            if let scalar = character.unicodeScalars.first, let index = formula(scalar) {
                flush()
                out.append(.math(formulas[index]))
                at += 1
            } else if character == "\\", next == "\n" {
                flush()
                out.append(.lineBreak)
                at += 2
            } else if character == "\\", let next, next.isPunctuation || next.isSymbol {
                plain.append(next)
                at += 2
            } else if character == "\n" {
                // Two spaces before the end of a line ask for a break;
                // otherwise the lines of a paragraph flow together.
                if plain.hasSuffix("  ") {
                    while plain.last == " " { plain.removeLast() }
                    flush()
                    out.append(.lineBreak)
                } else {
                    plain.append(" ")
                }
                at += 1
            } else if character == "`" {
                let ticks = text[at...].prefix { $0 == "`" }.count
                let start = at + ticks
                if let close = closing(ticks: ticks, in: text, from: start) {
                    flush()
                    let code = String(text[start..<close]).replacing("\n", with: " ")
                    out.append(.code(restored(code.trimmingCharacters(in: .whitespaces))))
                    at = close + ticks
                } else {
                    plain += String(repeating: "`", count: ticks)
                    at = start
                }
            } else if character == "[", let (link, end) = link(text, at) {
                flush()
                out += link
                at = end
            } else if character == "h" || character == "<", let (link, end) = address(text, at) {
                flush()
                out.append(link)
                at = end
            } else if "*_~".contains(character), let (span, end) = span(text, at) {
                flush()
                out.append(span)
                at = end
            } else {
                plain.append(character)
                at += 1
            }
        }
        flush()
        return out
    }

    /// Where the run of exactly `ticks` backticks that ends the code starts.
    private func closing(ticks: Int, in text: ArraySlice<Character>, from start: Int) -> Int? {
        var at = start
        while at < text.endIndex {
            guard text[at] == "`" else {
                at += 1
                continue
            }
            let run = text[at...].prefix { $0 == "`" }.count
            if run == ticks { return at }
            at += run
        }
        return nil
    }

    /// The emphasis that opens at `at` and the index after it, if it is closed.
    private func span(_ text: ArraySlice<Character>, _ at: Int) -> (Markdown.Inline, Int)? {
        let mark = text[at]
        let double = at + 1 < text.endIndex && text[at + 1] == mark
        if mark == "~", !double { return nil }
        // An underscore inside a word is part of the word: snake_case.
        if mark == "_", at > text.startIndex, text[at - 1].isWord { return nil }
        let width = double ? 2 : 1
        let start = at + width
        guard start < text.endIndex, !text[start].isWhitespace else { return nil }
        var close = start
        while close < text.endIndex {
            if text[close] == "\\" {
                close += 2
                continue
            }
            guard text[close] == mark else {
                close += 1
                continue
            }
            let run = text[close...].prefix { $0 == mark }.count
            // In `**a *b***` the first of the three marks closes the inner emphasis.
            let end = close + run - width
            let fits = double ? run >= 2 : run == 1 || run >= 3
            let after = close + run < text.endIndex ? text[close + run] : nil
            if fits, end > start, !text[close - 1].isWhitespace,
                mark != "_" || after?.isWord != true
            {
                let children = inline(text[start..<end])
                let span: Markdown.Inline =
                    mark == "~"
                    ? .strike(children) : double ? .strong(children) : .emphasis(children)
                return (span, end + width)
            }
            close += run
        }
        return nil
    }

    /// The `[text](address)` that opens at `at` and the index after it.
    private func link(_ text: ArraySlice<Character>, _ at: Int) -> ([Markdown.Inline], Int)? {
        var close = at + 1
        var depth = 0
        while close < text.endIndex, text[close] != "]" || depth > 0 {
            if text[close] == "[" { depth += 1 }
            if text[close] == "]" { depth -= 1 }
            close += 1
        }
        guard close + 1 < text.endIndex, text[close + 1] == "(" else { return nil }
        var end = close + 2
        depth = 0
        while end < text.endIndex, text[end] != ")" || depth > 0 {
            if text[end] == "(" { depth += 1 }
            if text[end] == ")" { depth -= 1 }
            end += 1
        }
        guard end < text.endIndex else { return nil }
        // An address may be followed by a title in quotes; only the address matters.
        let address = String(text[(close + 2)..<end]).trimmingCharacters(in: .whitespaces)
            .prefix { $0 != " " }.trimmingCharacters(in: CharacterSet(charactersIn: "<>"))
        let label = inline(text[(at + 1)..<close])
        // `src/relay.rs:12` has something like a scheme, but no scheme has a dot.
        let scheme = address.prefix { $0 != ":" }.lowercased()
        // A file of the machine, which leads nowhere from here: what it is
        // called is enough. An HTML file may be a page.
        if !address.contains(":") || scheme.contains(where: { "./".contains($0) })
            || scheme == "file"
        {
            guard !address.isEmpty else { return nil }
            let isPage = address.contains(/(?i)\.x?html?([?#].*)?$/)
            if isPage, let url = URL(string: address) { return ([.link(label, url)], end + 1) }
            return (label, end + 1)
        }
        // Nothing but ordinary web and mail links can be tapped.
        guard ["https", "http", "mailto"].contains(scheme), let url = URL(string: address) else {
            return nil
        }
        return ([.link(label, url)], end + 1)
    }

    /// A bare web address, or one in angle brackets.
    private func address(_ text: ArraySlice<Character>, _ at: Int) -> (Markdown.Inline, Int)? {
        let bracketed = text[at] == "<"
        let start = bracketed ? at + 1 : at
        if !bracketed, at > text.startIndex, text[at - 1].isWord { return nil }
        guard text[start...].starts(with: "https://") || text[start...].starts(with: "http://")
        else { return nil }
        // An address ends before the full-width marks Japanese puts after it.
        var end =
            text[start...].firstIndex {
                $0.isWhitespace || "<>「」『』（）、。".contains($0)
            } ?? text.endIndex
        if bracketed {
            guard end < text.endIndex, text[end] == ">" else { return nil }
        } else {
            while end > start, ".,;:!?)]'\"*_`".contains(text[end - 1]) { end -= 1 }
        }
        let address = String(text[start..<end])
        guard let url = URL(string: address), url.host() != nil else { return nil }
        return (.link([.text(address)], url), bracketed ? end + 1 : end)
    }
}

extension String {
    fileprivate var trimmedStart: String { String(drop(while: \.isWhitespace)) }
    fileprivate var indentation: Int { prefix { $0 == " " }.count }
}

extension Character {
    fileprivate var isWord: Bool { isLetter || isNumber }
}
