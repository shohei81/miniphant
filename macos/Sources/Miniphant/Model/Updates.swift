import AppKit
import Observation

/// Whether a newer Miniphant has been released. The app asks GitHub for the
/// project's releases and compares versions; getting the release is left to
/// the user, on its page. Nothing is downloaded or installed by the app.
///
/// Someone running a pre-release is offered newer pre-releases as well as
/// newer releases; someone running a release only newer releases. The app
/// runs a pre-release when its version has a suffix (`0.2.0-beta.1`) or when
/// its own release on GitHub is marked as one, as 0.1.0 is.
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

    /// The version of this app.
    static let current =
        Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0"

    @ObservationIgnored private let defaults = UserDefaults.standard

    static let repository = URL(string: "https://github.com/shohei81/miniphant")!
    /// The newest releases first, pre-releases included; drafts are not shown
    /// to an app that does not sign in.
    private static let releases =
        "https://api.github.com/repos/shohei81/miniphant/releases?per_page=30"

    private enum DefaultsKey {
        static let automatic = "updateCheck"
        static let lastCheck = "updateLastCheck"
        /// Not offered in the app: another address to ask instead of
        /// GitHub's, answering a list of releases the way GitHub does, for
        /// trying the check before a release exists.
        static let feed = "updateFeed"
    }

    private struct Release: Decodable {
        let tagName: String
        let htmlUrl: URL
        let prerelease: Bool?
        let draft: Bool?

        var version: String { tagName.hasPrefix("v") ? String(tagName.dropFirst()) : tagName }
    }

    init() {
        automatic = defaults.object(forKey: DefaultsKey.automatic) as? Bool ?? true
    }

    /// Asks if the user lets the app ask and a day has passed since GitHub
    /// last answered.
    func checkIfDue() async {
        let last = defaults.object(forKey: DefaultsKey.lastCheck) as? Date ?? .distantPast
        guard automatic, Date().timeIntervalSince(last) > 24 * 60 * 60 else { return }
        await check()
    }

    func check() async {
        guard state != .checking else { return }
        state = .checking
        let feed =
            defaults.string(forKey: DefaultsKey.feed).flatMap(URL.init)
            ?? URL(string: Self.releases)!
        do {
            var request = URLRequest(url: feed, cachePolicy: .reloadIgnoringLocalCacheData)
            request.setValue("application/vnd.github+json", forHTTPHeaderField: "Accept")
            let (data, _) = try await URLSession.shared.data(for: request)
            let decoder = JSONDecoder()
            decoder.keyDecodingStrategy = .convertFromSnakeCase
            let releases = try decoder.decode([Release].self, from: data)
            defaults.set(Date(), forKey: DefaultsKey.lastCheck)
            // Only a page of this project's releases is ever opened,
            // whatever the answer says.
            if let newer = Self.offer(from: releases, to: Self.current),
                newer.htmlUrl.absoluteString.hasPrefix(
                    "\(Self.repository.absoluteString)/releases/")
            {
                state = .available(version: newer.version, page: newer.htmlUrl)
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

    /// The newest release worth offering to someone running `current`, if
    /// it is newer: pre-releases only to someone running one.
    private static func offer(from releases: [Release], to current: String) -> Release? {
        let mine = releases.first { $0.version == current }
        let onPrerelease = current.contains("-") || mine?.prerelease == true
        return
            releases
            .filter { $0.draft != true && (onPrerelease || $0.prerelease != true) }
            .filter { isNewer($0.version, than: current) }
            .max { isNewer($1.version, than: $0.version) }
    }

    /// Compares dotted version numbers part by part, as numbers. A version
    /// with a suffix (`0.2.0-beta.2`) comes before the same version without
    /// one, and suffixes compare with their numbers as numbers.
    nonisolated static func isNewer(_ candidate: String, than current: String) -> Bool {
        let split = { (version: String) -> ([Int], String?) in
            let halves = version.split(separator: "-", maxSplits: 1)
            let numbers = (halves.first ?? "").split(separator: ".").map { Int($0) ?? 0 }
            return (numbers, halves.count > 1 ? String(halves[1]) : nil)
        }
        let ((new, newSuffix), (old, oldSuffix)) = (split(candidate), split(current))
        for index in 0..<max(new.count, old.count) {
            let (a, b) = (index < new.count ? new[index] : 0, index < old.count ? old[index] : 0)
            if a != b { return a > b }
        }
        switch (newSuffix, oldSuffix) {
        case (nil, nil), (_?, nil): return false
        case (nil, _?): return true
        case (let a?, let b?): return a.compare(b, options: .numeric) == .orderedDescending
        }
    }
}
