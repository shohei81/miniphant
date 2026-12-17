import SwiftUI

/// A reply's Markdown as the phone shows it: paragraphs with their inline
/// marks, and fenced code in a well. No syntax colouring.
enum Markdown {
    enum Block: Hashable {
        case text(String)
        case code(String)
    }

    static func blocks(_ source: String) -> [Block] {
        var blocks: [Block] = []
        var text: [Substring] = []
        var code: [Substring]?
        func flushText() {
            let joined = text.joined(separator: "\n").trimmingCharacters(in: .newlines)
            if !joined.isEmpty { blocks.append(.text(joined)) }
            text = []
        }
        for line in source.split(separator: "\n", omittingEmptySubsequences: false) {
            if line.trimmingCharacters(in: .whitespaces).hasPrefix("```") {
                if let lines = code {
                    blocks.append(.code(lines.joined(separator: "\n")))
                    code = nil
                } else {
                    flushText()
                    code = []
                }
            } else if code != nil {
                code?.append(line)
            } else {
                text.append(line)
            }
        }
        // An unclosed fence, as while a reply streams in, shows as code.
        if let lines = code { blocks.append(.code(lines.joined(separator: "\n"))) }
        flushText()
        return blocks
    }

    static func inline(_ source: String) -> AttributedString {
        (try? AttributedString(
            markdown: source,
            options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace)))
            ?? AttributedString(source)
    }

    /// The text without its marks, on one line, cut at `limit` characters.
    static func plainText(_ source: String, limit: Int) -> String {
        let text = String(inline(source).characters)
            .split(whereSeparator: \.isWhitespace)
            .joined(separator: " ")
        return text.count > limit ? text.prefix(limit) + "…" : text
    }
}

struct MarkdownView: View {
    let source: String

    var body: some View {
        VStack(alignment: .leading, spacing: Space.x10) {
            ForEach(Array(Markdown.blocks(source).enumerated()), id: \.offset) { _, block in
                switch block {
                case .text(let text):
                    Text(Markdown.inline(text))
                        .font(.content)
                        .foregroundStyle(Theme.ink)
                        .tint(Theme.ink)
                        .textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                case .code(let code):
                    Well(text: code)
                }
            }
        }
    }
}
