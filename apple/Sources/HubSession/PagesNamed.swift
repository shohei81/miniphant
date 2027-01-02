import Foundation
import MphantFFI

/// The pages of the session's machine that a text names, each by its characters.
/// `code`: all of it is a name or a command, and no output.
public func pagesNamed(in text: String, code: Bool) -> [(range: Range<Int>, link: URL)] {
    // Most say nothing of the kind.
    guard ["localhost:", "0.0.", "[::", ".htm"].contains(where: text.contains) else {
        return []
    }
    return pageSpans(text: text, code: code).compactMap { span in
        let link =
            URL(string: span.link)
            ?? span.link.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed)
            .flatMap(URL.init(string:))
        return link.map { (Int(span.start)..<Int(span.end), $0) }
    }
}
