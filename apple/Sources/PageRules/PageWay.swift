import Foundation

/// Where the web view of a page may go. What a page is made of is not trusted: it
/// stays where the app has led it, and the app hears of everything else.
public enum PageWay: Equatable, Sendable {
    /// The web view goes there itself.
    case here
    /// The app says what becomes of it.
    case asked
    /// Nobody goes there.
    case nowhere

    /// Where an address in a page leads. `isWhole`: it takes the page's place, and is no
    /// frame in it. `isBack`: the web view goes back or forward to it. `led` is where the
    /// app has led the page, `known` where it led it before (`origin(of:)`).
    public static func to(
        _ url: URL, isWhole: Bool, method: String = "GET", isBack: Bool = false, led: String?,
        known: Set<String>
    ) -> PageWay {
        let scheme = url.scheme?.lowercased() ?? ""
        guard isWhole else {
            return ["http", "https", "about", "blob", "data"].contains(scheme) ? .here : .nowhere
        }
        let origin = origin(of: url)
        if ["about", "blob"].contains(scheme) || origin != nil && origin == led { return .here }
        if isBack, let origin, known.contains(origin) { return .here }
        // A form for another port goes there as it is: it could not be sent again.
        if method != "GET", let host = url.host(), isLoopback(host) { return .here }
        return .asked
    }

    /// `http://localhost:5173` of an address there.
    public static func origin(of url: URL) -> String? {
        guard let scheme = url.scheme, let host = url.host(percentEncoded: false) else {
            return nil
        }
        let port = url.port ?? (scheme == "https" ? 443 : 80)
        return "\(scheme)://\(host):\(port)"
    }

    public static func isLoopback(_ host: String) -> Bool {
        ["localhost", "127.0.0.1", "::1", "[::1]"].contains(host.lowercased())
    }
}
