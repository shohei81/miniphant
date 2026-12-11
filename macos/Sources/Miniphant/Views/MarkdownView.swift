import SwiftUI

/// The Markdown a bot writes, cut into blocks. Foundation renders the inline
/// markup (bold, italic, code, links); blocks are laid out here, because
/// SwiftUI's own Markdown support stops at inline text.
enum Markdown {
    enum Block: Equatable {
        case paragraph(String)
        case heading(String)
        /// A fenced code block, or a table kept as the text it was typed as.
        case code(String)
        /// A list item; `depth` counts levels of nesting.
        case item(marker: String, depth: Int, text: String)
        case quote(String)
        case rule

        /// The block's text as it is shown, its markup gone: what a search
        /// of the conversation looks through.
        var shown: String {
            switch self {
            case .paragraph(let text), .heading(let text), .quote(let text),
                .item(_, _, let text):
                String(Markdown.inline(text).characters)
            case .code(let code): code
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

        var lines = source.components(separatedBy: "\n")[...]
        while let line = lines.popFirst() {
            let trimmed = line.trimmingCharacters(in: .whitespaces)
            if trimmed.hasPrefix("```") {
                endParagraph()
                // Still open while the bot is writing: everything so far is code.
                var code: [String] = []
                while let next = lines.popFirst(),
                    !next.trimmingCharacters(in: .whitespaces).hasPrefix("```")
                {
                    code.append(next)
                }
                blocks.append(.code(code.joined(separator: "\n")))
            } else if trimmed.isEmpty {
                endParagraph()
            } else if let heading = trimmed.firstMatch(of: /^#{1,6}\s+(.*)$/) {
                endParagraph()
                blocks.append(.heading(String(heading.1)))
            } else if trimmed.wholeMatch(of: /(-{3,}|\*{3,}|_{3,})/) != nil {
                endParagraph()
                blocks.append(.rule)
            } else if let item = line.firstMatch(of: /^(\s*)([-*+]|\d+[.)])\s+(.*)$/) {
                endParagraph()
                let bullet = item.2.first?.isNumber == true ? String(item.2) : "•"
                blocks.append(.item(marker: bullet, depth: item.1.count / 2, text: String(item.3)))
            } else if trimmed.hasPrefix(">") {
                endParagraph()
                let text = trimmed.dropFirst().trimmingCharacters(in: .whitespaces)
                if case .quote(let earlier) = blocks.last {
                    blocks[blocks.count - 1] = .quote(earlier + "\n" + text)
                } else {
                    blocks.append(.quote(text))
                }
            } else if trimmed.hasPrefix("|") {
                endParagraph()
                if case .code(let earlier) = blocks.last, earlier.hasPrefix("|") {
                    blocks[blocks.count - 1] = .code(earlier + "\n" + trimmed)
                } else {
                    blocks.append(.code(trimmed))
                }
            } else if paragraph.isEmpty, case .item(let marker, let depth, let text) = blocks.last,
                line.hasPrefix(" ")
            {
                // An indented line right after a list item continues it.
                blocks[blocks.count - 1] = .item(
                    marker: marker, depth: depth, text: text + "\n" + trimmed)
            } else {
                paragraph.append(line)
            }
        }
        endParagraph()
        return blocks
    }

    /// Inline markup as styled text; the source itself if it does not parse.
    /// A link is underlined: nothing else tells it from the text around it.
    static func inline(_ text: String) -> AttributedString {
        let options = AttributedString.MarkdownParsingOptions(
            interpretedSyntax: .inlineOnlyPreservingWhitespace)
        guard var styled = try? AttributedString(markdown: text, options: options) else {
            return AttributedString(text)
        }
        for run in styled.runs where run.link != nil {
            styled[run.range].underlineStyle = .single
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
}

/// Renders a bot's Markdown message: plain text on the background, a
/// heading by its weight alone, code in a well.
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
            MarkedText(Markdown.inline(text), part: part)
                .text(.chat)
        case .heading(let text):
            MarkedText(Markdown.inline(text), part: part)
                .text(.chat, .semibold)
        case .code(let code):
            Well(text: code, maxLines: nil, part: part)
        case .item(let marker, let depth, let text):
            HStack(alignment: .firstTextBaseline, spacing: Space.x8) {
                Text(marker)
                    .foregroundStyle(theme.secondary)
                    .monospacedDigit()
                MarkedText(Markdown.inline(text), part: part)
            }
            .text(.chat)
            .padding(.leading, CGFloat(depth) * Space.x16)
        case .quote(let text):
            MarkedText(Markdown.inline(text), part: part)
                .text(.chat)
                .foregroundStyle(theme.secondary)
                .padding(.leading, Space.x12)
                .overlay(alignment: .leading) { Line(vertical: true) }
        case .rule:
            Line()
        }
    }
}
