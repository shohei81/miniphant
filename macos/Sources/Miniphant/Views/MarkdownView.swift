import SwiftUI

/// The Markdown a bot writes, cut into blocks. Foundation renders the inline
/// markup (bold, italic, code, links); blocks are laid out here, because
/// SwiftUI's own Markdown support stops at inline text.
enum Markdown {
    enum Block: Equatable {
        case paragraph(String)
        case heading(level: Int, text: String)
        /// A fenced code block, or a table kept as the text it was typed as.
        case code(String)
        /// A list item; `depth` counts levels of nesting.
        case item(marker: String, depth: Int, text: String)
        case quote(String)
        case rule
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
            } else if let heading = trimmed.firstMatch(of: /^(#{1,6})\s+(.*)$/) {
                endParagraph()
                blocks.append(.heading(level: heading.1.count, text: String(heading.2)))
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
    static func inline(_ text: String) -> AttributedString {
        let options = AttributedString.MarkdownParsingOptions(
            interpretedSyntax: .inlineOnlyPreservingWhitespace)
        return (try? AttributedString(markdown: text, options: options)) ?? AttributedString(text)
    }

    /// The text without its markup on one line, for a notification body.
    static func plainText(_ source: String, limit: Int) -> String {
        let text = String(inline(source).characters)
            .split(whereSeparator: \.isWhitespace)
            .joined(separator: " ")
        return text.count > limit ? text.prefix(limit) + "…" : text
    }
}

/// Renders a bot's Markdown message.
struct MarkdownView: View {
    let source: String

    var body: some View {
        let blocks = Markdown.blocks(source)
        VStack(alignment: .leading, spacing: 8) {
            ForEach(Array(blocks.enumerated()), id: \.offset) { _, block in
                view(for: block)
            }
        }
        .textSelection(.enabled)
    }

    @ViewBuilder
    private func view(for block: Markdown.Block) -> some View {
        switch block {
        case .paragraph(let text):
            Text(Markdown.inline(text))
        case .heading(let level, let text):
            Text(Markdown.inline(text))
                .font(
                    level == 1
                        ? .title2.weight(.semibold)
                        : level == 2 ? .title3.weight(.semibold) : .headline
                )
                .padding(.top, 2)
        case .code(let code):
            ScrollView(.horizontal) {
                Text(code)
                    .font(.system(.callout, design: .monospaced))
                    .fixedSize()
                    .padding(10)
            }
            .background(.quaternary.opacity(0.5), in: RoundedRectangle(cornerRadius: 6))
        case .item(let marker, let depth, let text):
            HStack(alignment: .firstTextBaseline, spacing: 6) {
                Text(marker)
                    .foregroundStyle(.secondary)
                    .monospacedDigit()
                Text(Markdown.inline(text))
            }
            .padding(.leading, CGFloat(depth) * 16)
        case .quote(let text):
            Text(Markdown.inline(text))
                .foregroundStyle(.secondary)
                .padding(.leading, 10)
                .overlay(alignment: .leading) {
                    Rectangle().fill(.quaternary).frame(width: 3)
                }
        case .rule:
            Divider()
        }
    }
}
