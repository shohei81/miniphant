import Foundation

/// The links of others, in conversations, texts and terminals, that may leave
/// the app: web pages and mail. Any other scheme starts a program with what
/// a machine or an agent wrote.
enum WebLink {
    static func allows(_ url: URL) -> Bool {
        ["http", "https", "mailto"].contains(url.scheme?.lowercased())
    }

    static func refusal(of url: URL) -> String {
        L10n.now.t(
            "Links here open web pages and mail only, not \(url.scheme ?? "this")",
            "ここから開けるリンクは、Webページとメールだけです（\(url.scheme ?? "")は開けません）")
    }
}
