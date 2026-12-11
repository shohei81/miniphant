import AppKit
import Observation

/// Whether a newer Miniphant has been released. The app asks GitHub for the
/// newest release and compares versions; getting the release is left to the
/// user, on its page. Nothing is downloaded or installed by the app.
@MainActor
@Observable
final class Updates {
    enum State: Equatable {
        case unknown
        case checking
        case current
        case available(version: String, page: URL)
        case failed
    }

    private(set) var state = State.unknown
    /// Whether the app asks by itself, once a day.
    var automatic: Bool {
        didSet { defaults.set(automatic, forKey: DefaultsKey.automatic) }
    }

    let version =
        Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0"

    @ObservationIgnored private let defaults = UserDefaults.standard

    private static let repository = "https://github.com/shohei81/miniphant"
    private static let latest = "https://api.github.com/repos/shohei81/miniphant/releases/latest"

    private enum DefaultsKey {
        static let automatic = "updateCheck"
        static let lastCheck = "updateLastCheck"
        /// Not offered in the app: another address to ask instead of
        /// GitHub's, for trying the check before a release exists.
        static let feed = "updateFeed"
    }

    private struct Release: Decodable {
        let tagName: String
        let htmlUrl: URL
    }

    init() {
        automatic = defaults.object(forKey: DefaultsKey.automatic) as? Bool ?? true
    }

    /// Asks if the user lets the app ask and a day has passed since it did.
    func checkIfDue() async {
        let last = defaults.object(forKey: DefaultsKey.lastCheck) as? Date ?? .distantPast
        guard automatic, Date().timeIntervalSince(last) > 24 * 60 * 60 else { return }
        await check()
    }

    func check() async {
        guard state != .checking else { return }
        state = .checking
        let feed =
            defaults.string(forKey: DefaultsKey.feed).flatMap(URL.init) ?? URL(string: Self.latest)!
        do {
            var request = URLRequest(url: feed, cachePolicy: .reloadIgnoringLocalCacheData)
            request.setValue("application/vnd.github+json", forHTTPHeaderField: "Accept")
            let (data, response) = try await URLSession.shared.data(for: request)
            defaults.set(Date(), forKey: DefaultsKey.lastCheck)
            // GitHub answers 404 while nothing has been released.
            if (response as? HTTPURLResponse)?.statusCode == 404 {
                state = .current
                return
            }
            let decoder = JSONDecoder()
            decoder.keyDecodingStrategy = .convertFromSnakeCase
            let release = try decoder.decode(Release.self, from: data)
            let newest =
                release.tagName.hasPrefix("v")
                ? String(release.tagName.dropFirst()) : release.tagName
            // Only a page of this project's releases is ever opened,
            // whatever the answer says.
            if Self.isNewer(newest, than: version),
                release.htmlUrl.absoluteString.hasPrefix("\(Self.repository)/releases/")
            {
                state = .available(version: newest, page: release.htmlUrl)
            } else {
                state = .current
            }
        } catch {
            state = .failed
        }
    }

    /// Opens the page of the newer release in the browser.
    func open() {
        if case .available(_, let page) = state { NSWorkspace.shared.open(page) }
    }

    /// Compares dotted version numbers part by part, as numbers.
    static func isNewer(_ candidate: String, than current: String) -> Bool {
        let parts = { (version: String) in version.split(separator: ".").map { Int($0) ?? 0 } }
        let (new, old) = (parts(candidate), parts(current))
        for index in 0..<max(new.count, old.count) {
            let (a, b) = (index < new.count ? new[index] : 0, index < old.count ? old[index] : 0)
            if a != b { return a > b }
        }
        return false
    }
}
