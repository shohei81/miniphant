import AppKit

/// The links of others, in conversations, texts and terminals, that may leave
/// the app: web pages and mail. Any other scheme starts a program with what
/// a machine or an agent wrote.
enum WebLink {
    static func allows(_ url: URL) -> Bool {
        ["http", "https", "mailto"].contains(url.scheme?.lowercased())
    }

    /// Any other link is for the user to open where they want it.
    @MainActor
    static func copy(_ url: URL) -> String {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(url.absoluteString, forType: .string)
        return L10n.now.t(
            "Copied: web pages and mail open here, this link is for another app",
            "コピーしました。ここではWebページとメールを開けます。このリンクは別のアプリ用です")
    }
}
